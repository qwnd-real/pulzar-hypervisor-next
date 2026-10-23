//! The hypervisor interface the guest is shown, where it reaches the guest's
//! guests.
//!
//! A guest shown the interface ([`tlfs`]) that runs guests of its own writes
//! enlightenments into their control blocks, and three of them change how
//! those guests are run here:
//!
//! - **The register permission map** is trusted on the guest's word rather than
//!   watched ([`crate::slot`]).
//! - **The nested translation buffer** stops being flushed by flushing an
//!   address space identifier: a `VMRUN` that flushes, or moves its guest to
//!   another identifier, and an `INVLPGA`, are no flush points of the tables
//!   composed for the block ([`crate::tree`]). The guest flushes those by call
//!   instead, and its call flushes them on every processor at once
//!   ([`Nested::flush_guest_physical`]) — where without the enlightenment it
//!   would make every one of its processors flush its own.
//! - **Direct flushes**: a call its guest makes to flush its own translations
//!   is answered here ([`Nested::flush_virtual`]), and the guest never sees it
//!   — unless it holds its guests' translations in use, which it is then told
//!   of with an exit it did not otherwise see.
//!
//! The enlightenments are believed only from a guest that made the interface
//! its own by enabling its hypercall page: anything else's blocks hold in
//! that area whatever its software keeps there.
//!
//! # Flushing what a processor holds of a guest's guest
//!
//! Every processor records which guests' guests it enters
//! ([`tlfs::flush::Post`]), and a flush marks the ones that may hold what it
//! names. A processor that owes a flush discards everything it holds at its
//! next entry of a guest's guest, and one inside a guest's guest when it is
//! marked is made to leave first. The mark is published before the processors'
//! whereabouts are read, and an entering processor publishes its whereabouts
//! before it reads its mark: so a flush either finds a processor inside, or
//! the processor finds its mark.

use memory::{GuestPhysical, MemoryError, Written};
use npt::coherence::Tables;
use partition::{Partition, Space};
use svm::ControlArea;
use tlfs::{
    Shared,
    enlightenments::{ASSIST_NESTED_FEATURES, CLEAN, DIRECT_HYPERCALL, Enlightenments},
    flush::{MAX_BANKS, Tag, VpSet, virtual_flush, virtual_words},
    hypercall::{self, Code, Input},
    registers::PageRegister,
};
use vcpu::{AuxiliarySlot, Vcpu, xstate};
use x86_64::{
    PhysAddr,
    registers::{model_specific::EferFlags, rflags::RFlags},
};

use crate::{
    Nested, NestedError,
    slot::MsrSource,
    svm_insn::{described, read},
    tree::flush_point,
};

/// A flush call of the guest's guest this hypervisor took to answer, as it
/// was read when it was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Claimed {
    /// The processors it names.
    set: VpSet,
    /// How many elements of its list are done once it is answered.
    reps: u16,
}

impl Claimed {
    /// The result value the call is answered with.
    #[must_use]
    pub const fn result(&self) -> u64 {
        hypercall::result(hypercall::Status::Success, self.reps)
    }
}

/// What one processor keeps of the hypervisor interface the guest is shown.
#[derive(Clone, Copy, Debug)]
pub struct Enlightened {
    /// What every processor shares of it.
    shared: &'static Shared,
    /// The processor's position in the roster, which is the index of the
    /// guest's processor it runs.
    index: usize,
    /// The guest's processor assist page register.
    assist: PageRegister,
}

impl Enlightened {
    /// The interface `shared` describes, as the processor at `index` of the
    /// roster runs it before the guest has written any of its registers.
    #[must_use]
    pub const fn new(shared: &'static Shared, index: usize) -> Self {
        Self {
            shared,
            index,
            assist: PageRegister::new(),
        }
    }

    /// What every processor shares of the interface.
    #[must_use]
    pub const fn shared(&self) -> &'static Shared {
        self.shared
    }

    /// The index of the guest's processor this one runs.
    #[must_use]
    pub const fn index(&self) -> usize {
        self.index
    }

    /// The guest's processor assist page register.
    #[must_use]
    pub const fn assist_page(&self) -> PageRegister {
        self.assist
    }

    /// Records the guest's write of its processor assist page register.
    pub const fn set_assist_page(&mut self, value: u64) {
        self.assist = PageRegister::from_bits(value);
    }

    /// Forgets the processor assist page, as a processor coming out of reset
    /// has none.
    pub(crate) const fn reset(&mut self) {
        self.assist = PageRegister::new();
    }
}

impl Nested {
    /// What this processor keeps of the hypervisor interface, where the guest
    /// is shown it.
    #[must_use]
    pub const fn enlightened(&self) -> Option<&Enlightened> {
        self.enlightened.as_ref()
    }

    /// The same, to change.
    pub const fn enlightened_mut(&mut self) -> Option<&mut Enlightened> {
        self.enlightened.as_mut()
    }

    /// The enlightenments a block of the guest's with `control` is entered
    /// with, and how its register permission map is known: those its
    /// software area holds where the guest is shown the interface and has
    /// enabled its hypercall page, and none otherwise.
    pub(crate) fn enlightenments(&self, control: &ControlArea) -> (Enlightenments, MsrSource) {
        let believed = self
            .enlightened
            .is_some_and(|enlightened| enlightened.shared.interface().hypercalls_enabled());
        if !believed {
            return (Enlightenments::NONE, MsrSource::Watched);
        }
        let enlightenments = Enlightenments::from_bytes(&control.host);
        let source = if enlightenments.controls.msr_bitmap() {
            MsrSource::Trusted {
                unchanged: control.clean.bits() & CLEAN != 0,
            }
        } else {
            MsrSource::Watched
        };
        (enlightenments, source)
    }

    /// Whether the guest's processor assist page asks for its guests' flush
    /// calls to be answered underneath it.
    ///
    /// # Errors
    ///
    /// [`NestedError`] if the guest's memory could not be reached.
    pub(crate) fn direct_hypercalls(&self, partition: &Partition) -> Result<bool, NestedError> {
        let Some(page) = self
            .enlightened
            .map(|enlightened| enlightened.assist)
            .filter(PageRegister::enabled)
        else {
            return Ok(false);
        };
        let mut features = [0; 4];
        read(
            partition,
            PhysAddr::new_truncate(page.address() + ASSIST_NESTED_FEATURES),
            &mut features,
        )?;
        Ok(u32::from_le_bytes(features) & DIRECT_HYPERCALL != 0)
    }

    /// Answers the guest's call to flush the nested translations of its
    /// tables at `l1_ncr3`, on every processor: what was composed from the
    /// guest's tables is brought up to date with them, the trees composed
    /// from those tables that could not be watched are emptied, and every
    /// processor discards what it holds of the guest's guests before it next
    /// runs one — the ones running one now made to leave first.
    ///
    /// # Errors
    ///
    /// [`NestedError`] if a processor did not leave the guest.
    pub fn flush_guest_physical(
        &mut self,
        partition: &Partition,
        l1_ncr3: u64,
    ) -> Result<(), NestedError> {
        let Some(enlightened) = self.enlightened else {
            return Ok(());
        };
        if let Some(composing) = partition.composing() {
            self.census.flush_point();
            composing.sync(crate::compose::keeps);
            composing.settle_pending(crate::compose::keeps)?;
            composing.flush_space(PhysAddr::new_truncate(l1_ncr3));
        }
        // Only the processors running a guest's guest on composed tables now
        // hold its nested translations in use; every other settles what it
        // owes on its way into one.
        let posts = enlightened.shared.posts();
        posts.owe_all();
        partition.kick(Some(Tables::Composed), |who| posts.owed(who))?;
        Ok(())
    }

    /// Answers a call of the guest's guest in `slot` to flush its linear
    /// translations on the processors `set` names: every processor that may
    /// hold translations of a guest's guest of the same virtual machine and
    /// a processor in `set` discards what it holds before it next runs one —
    /// the ones running one now made to leave first.
    ///
    /// Where the guest's block keeps the nested translation buffer flushed
    /// with its identifier, which the guest would have done for the call, the
    /// call is also a flush point of the tree its guest runs on.
    ///
    /// # Errors
    ///
    /// [`NestedError`] if a processor did not leave the guest.
    pub fn flush_virtual(
        &mut self,
        partition: &Partition,
        slot: AuxiliarySlot,
        set: &VpSet,
    ) -> Result<(), NestedError> {
        let Some(enlightened) = self.enlightened else {
            return Ok(());
        };
        let held = self.slots.slot(slot);
        let enlightenments = held.enlightenments();
        if !enlightenments.controls.enlightened_npt_tlb()
            && let Some(paging) = held.paging()
        {
            self.census.flush_point();
            flush_point(partition, paging.root)?;
        }
        let posts = enlightened.shared.posts();
        posts.owe(enlightenments.vm_id, set);
        partition.kick(None, |who| posts.owed(who))?;
        Ok(())
    }

    /// Takes the flush call the guest's guest in `slot` is at to be answered
    /// here, where it is one this hypervisor can answer: made from the most
    /// privileged level of long mode, not single-stepped, and well formed —
    /// its input readable where it names it, and naming processors as one of
    /// the four calls does. Answers whether it was taken, keeping what it
    /// names for [`Nested::flush_claimed`].
    ///
    /// Anything else is the guest's to answer, as it would have been, with
    /// whatever it answers a call with: nothing has been done for the call
    /// here yet.
    pub(crate) fn claim_flush(
        &self,
        vcpu: &Vcpu,
        partition: &Partition,
        slot: AuxiliarySlot,
    ) -> bool {
        let save = vcpu.save();
        let long = save.efer & EferFlags::LONG_MODE_ACTIVE.bits() != 0 && save.cs.attributes.long();
        let stepped = RFlags::from_bits_retain(save.rflags).contains(RFlags::TRAP_FLAG);
        if save.cpl != 0 || !long || stepped {
            return false;
        }
        let registers = vcpu.registers();
        let input = Input::from_bits(registers.rcx);
        let code = Code::of(input);
        if !code.flushes_virtual() || hypercall::judge(code, input).is_err() {
            return false;
        }
        let named = virtual_words(input);
        if named > INPUT_WORDS {
            return false;
        }
        let mut words = [0; INPUT_WORDS];
        let read = if input.fast() {
            fast_input(registers.rdx, registers.r8, &mut words)
        } else {
            self.memory_input(partition, slot, registers.rdx, &mut words[..named])
        };
        if !read {
            return false;
        }
        let Ok(set) = virtual_flush(input, &words[..named]) else {
            return false;
        };
        let reps = if code.repeats() { input.rep_count() } else { 0 };
        self.claimed.set(Some(Claimed { set, reps }));
        true
    }

    /// The input of a call in the memory of the guest's guest in `slot` at
    /// `gpa`, as quadwords into `words`; answers whether it is there to read,
    /// placed as the convention requires.
    fn memory_input(
        &self,
        partition: &Partition,
        slot: AuxiliarySlot,
        gpa: u64,
        words: &mut [u64],
    ) -> bool {
        let bytes = size_of_val(words);
        if hypercall::placed(gpa, bytes as u64).is_err() {
            return false;
        }
        let Ok(memory) = partition.memory_in(Space::Running, self.tables(slot)) else {
            return false;
        };
        let mut raw = [0; INPUT_WORDS * size_of::<u64>()];
        if memory
            .read(PhysAddr::new_truncate(gpa), &mut raw[..bytes])
            .is_err()
        {
            return false;
        }
        for (word, quad) in words.iter_mut().zip(raw.as_chunks::<QUADWORD>().0) {
            *word = u64::from_le_bytes(*quad);
        }
        true
    }

    /// Answers the flush call of the guest's guest in `slot` this hypervisor
    /// took — every processor it may name flushing what it holds — and gives
    /// back what it was taken as.
    ///
    /// # Errors
    ///
    /// As [`Nested::flush_virtual`].
    pub fn flush_claimed(
        &mut self,
        partition: &Partition,
        slot: AuxiliarySlot,
    ) -> Result<Claimed, NestedError> {
        // Taken on this processor for the exit being answered, so it is there;
        // and a flush of everything would be no less right were it not.
        let claimed = self.claimed.take().unwrap_or(Claimed {
            set: VpSet::ALL,
            reps: 0,
        });
        self.flush_virtual(partition, slot, &claimed.set)?;
        Ok(claimed)
    }

    /// Whether the guest holds the translations of the guest's guest in
    /// `slot` in use, which the page its block names counts.
    ///
    /// # Errors
    ///
    /// [`NestedError`] if the guest's memory could not be reached.
    pub fn translations_held(
        &self,
        partition: &Partition,
        slot: AuxiliarySlot,
    ) -> Result<bool, NestedError> {
        let page = self.slots.slot(slot).enlightenments().partition_assist_page;
        let mut count = [0; 4];
        read(partition, PhysAddr::new_truncate(page), &mut count)?;
        Ok(u32::from_le_bytes(count) != 0)
    }

    /// Reads `into.len()` bytes of the guest's physical memory at `gpa` the way
    /// its own access would: what is not ordinary memory of the guest's reads
    /// as zeroes.
    ///
    /// # Errors
    ///
    /// [`NestedError`] if the guest's memory could not be described or
    /// reached for a reason that has nothing to do with `gpa`.
    pub fn read_guest(partition: &Partition, gpa: u64, into: &mut [u8]) -> Result<(), NestedError> {
        read(partition, PhysAddr::new_truncate(gpa), into)
    }

    /// Writes `from` into the guest's physical memory at `gpa` the way its own
    /// access would, answering whether it was written: what is not memory the
    /// guest may write is left as it is.
    ///
    /// # Errors
    ///
    /// As [`Nested::read_guest`].
    pub fn write_guest(partition: &Partition, gpa: u64, from: &[u8]) -> Result<bool, NestedError> {
        let gpa = PhysAddr::new_truncate(gpa);
        described(partition, gpa, true)?;
        match partition.with_physical(|memory| memory.write(gpa, from)) {
            Ok(Written::Committed) => Ok(true),
            Ok(Written::Discarded)
            | Err(MemoryError::NonRam { .. } | MemoryError::Undescribed { .. }) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    /// Settles what this processor owes of the guest's guests' translations
    /// on its way into the guest's guest in `slot`, and records that it is
    /// entering it.
    ///
    /// Asked after the processor has published that it is entering, which is
    /// what lets a flush that marked it be read here.
    pub(crate) fn enter_enlightened(&self, vcpu: &mut Vcpu, slot: AuxiliarySlot) {
        let Some(post) = self
            .enlightened
            .and_then(|enlightened| enlightened.shared.posts().post(enlightened.index))
        else {
            return;
        };
        if post.settle() {
            vcpu.flush();
        }
        let enlightenments = self.slots.slot(slot).enlightenments();
        post.record(Tag {
            vm: enlightenments.vm_id,
            vp: enlightenments.vp_id,
        });
    }
}

/// The input of a fast call, in `RDX`, `R8` and the vector registers after
/// them, as quadwords into `words`; answers whether the vector registers could
/// be read.
fn fast_input(rdx: u64, r8: u64, words: &mut [u64; INPUT_WORDS]) -> bool {
    let Some(vectors) = xstate::input_registers() else {
        return false;
    };
    words[0] = rdx;
    words[1] = r8;
    for (pair, vector) in words[2..].as_chunks_mut::<2>().0.iter_mut().zip(vectors) {
        let bytes = vector.to_le_bytes();
        for (word, half) in pair.iter_mut().zip(bytes.as_chunks::<QUADWORD>().0) {
            *word = u64::from_le_bytes(*half);
        }
    }
    true
}

/// Bytes in a quadword.
const QUADWORD: usize = size_of::<u64>();

/// The most quadwords of a flush call's input read: the fixed header of a
/// call naming a sparse set, and a quadword for each bank it may have.
const INPUT_WORDS: usize = 4 + MAX_BANKS;
