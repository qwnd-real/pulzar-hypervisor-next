//! The machine's hardware delivery: its tables, every processor's seat in them,
//! and the one-way demotion.
//!
//! # Three states, and no mixture of them
//!
//! - **Software**: nothing was provisioned. Every interrupt is the host's to
//!   deliver and the register page traps every access.
//! - **Accelerated**: every running processor whose controller is enabled is
//!   armed in the face its controller is in, and the register page is given to
//!   the hardware.
//! - **Demoted**: something said the hardware cannot be trusted. The register
//!   page is withheld once, before any processor gives the hardware up, and
//!   every processor disarms at its next entry. Nothing ever lifts it.
//!
//! The register page is the reason for the order. It is given exactly while
//! processors in the older face are armed, because a processor in that face
//! running unarmed over a given page would read and write a frame nothing
//! answers for. A processor that is still armed when the page is withheld is
//! answered by the controller model on a nested fault — which is correct,
//! because the model's register file is that processor's register page.
//!
//! # Running
//!
//! A processor's running bit stays set across its ordinary exits: a doorbell
//! that lands while it is in the host is ignored, and entering the guest
//! evaluates the page anyway. It is withdrawn only where the processor stops
//! entering its guest for a while — a halt, its guest's own guest, the host's
//! own work run in the guest's place — and before the last look at the page
//! that decides to stop, which is what a peer's wake depends on: a request the
//! hardware set while the bit stood is one that look finds, and one set after
//! it is one whose sender exits and wakes this processor.

use alloc::boxed::Box;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use cpu::{ApicId, CpuIndex};
use log::{error, info, trace, warn};
use paging::{AddressSpace, DirectMap};
use spin::{Mutex, Once};
use svm::avic::{AvicPhysicalTable, MAX_PHYSICAL_ID, PhysicalApicEntry};
use thiserror::Error;
use vcpu::{AvicTables, Vcpu};
use x86_64::{PhysAddr, instructions::interrupts};

use crate::{
    AvicError,
    block::{Block, Face, Primary, face},
    doorbell,
    exit::Demotion,
    logical::{self, ENTRIES, Identity},
    physical::{Entries, Layout},
    policy::Policy,
};

/// One processor, as provisioning describes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Processor {
    /// Its position in the roster.
    pub index: CpuIndex,
    /// The identifier interrupts to it are addressed by.
    pub apic_id: ApicId,
    /// Where its register page is.
    pub page: PhysAddr,
}

/// Which face a guest's controller is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Switched off: no registers in either face.
    Disabled,
    /// The register page, with eight-bit identifiers.
    XApic,
    /// Model-specific registers, with 32-bit identifiers.
    X2Apic,
}

/// How the guest's memory is reached to withhold the register page.
pub trait GuestMemory {
    /// Stops the guest's memory describing the controllers' register page, so
    /// that every access to it faults, and makes every processor stop using the
    /// description it replaced — answering whether the page is now withheld.
    fn withhold_register_page(&self) -> bool;
}

/// A processor in the older face would run unarmed over a register page the
/// guest's memory still gives to the hardware, so it must not be entered.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error(
    "a controller in the older face cannot be armed and the register page cannot be withheld, so \
     its guest would reach a frame nothing answers for"
)]
pub struct Unenterable;

/// What the machine built hardware delivery on, read at an instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summary {
    /// The boot-time decision.
    pub policy: Policy,
    /// Where the physical table is.
    pub physical_table: PhysAddr,
    /// Where the logical table is.
    pub logical_table: PhysAddr,
    /// Whether the machine has stopped trusting the hardware.
    pub demoted: bool,
    /// Whether the register page has been withheld from the hardware.
    pub withheld: bool,
}

/// One processor's place in the machine's delivery.
#[derive(Debug)]
struct Seat {
    apic_id: ApicId,
    /// Whether this processor's running bit is set. Only this processor reads
    /// or writes it, so a locked operation on the shared entry is made only
    /// when the bit has to change.
    running: AtomicBool,
}

/// The machine's hardware delivery.
#[derive(Debug)]
pub struct Machine {
    policy: Policy,
    window: DirectMap,
    tables: AvicTables,
    physical: Entries<'static>,
    logical: &'static [AtomicU32; ENTRIES],
    relayout: Mutex<()>,
    seats: Box<[Option<Seat>]>,
    demoted: AtomicBool,
    withheld: AtomicBool,
    withholding: Mutex<()>,
    said_unwithheld: AtomicBool,
}

/// The machine's hardware delivery, once provisioned.
static MACHINE: Once<Machine> = Once::new();

/// The machine's hardware delivery, or `None` where the policy chose the
/// software path.
#[must_use]
pub fn machine() -> Option<&'static Machine> {
    MACHINE.get()
}

/// Builds the tables hardware delivery runs on, over every processor's
/// register page, and publishes them.
///
/// `processors` are the startable ones; `apic_bar` is the guest physical
/// address the register page appears at. Nothing is armed and nothing is valid:
/// each processor arms itself at its first entry. Nothing is published on a
/// failure, and the frames taken are not returned — the caller halts the
/// machine on it.
///
/// # Errors
///
/// [`AvicError::AlreadyProvisioned`] on a second call, the table's refusals of
/// its sizing and of a processor's identifier, or [`AvicError::Paging`] if the
/// chunk cannot spare a frame.
pub fn provision(
    space: &mut AddressSpace,
    policy: Policy,
    apic_bar: PhysAddr,
    processors: impl IntoIterator<Item = Processor>,
) -> Result<&'static Machine, AvicError> {
    if MACHINE.is_completed() {
        return Err(AvicError::AlreadyProvisioned);
    }
    let mut layout = Layout::new(
        policy.max_index(),
        policy.x2avic_limit().unwrap_or(MAX_PHYSICAL_ID),
    )?;
    let processors: Box<[Processor]> = processors.into_iter().collect();
    for processor in &processors {
        layout.describe(processor.apic_id, processor.page)?;
    }
    let window = space.direct_map();
    let logical_frame = space.frames().allocate(0)?.start_address();
    let logical_table = window.ptr::<[AtomicU32; ENTRIES]>(logical_frame)?;
    // SAFETY: the frame was just allocated out of the reserved chunk for this
    // table and is never released, so it is RAM that lives as long as the
    // machine; the allocator zeroed it, which is a valid run of atomic words
    // and an empty table; and nothing reaches it except through this reference
    // and the hardware's own aligned reads.
    let logical: &'static [AtomicU32; ENTRIES] = unsafe { logical_table.as_ref() };
    let order = layout.order();
    let physical_frame = space.frames().allocate(order)?.start_address();
    let entries = layout.place(window, physical_frame)?;
    let count = processors
        .iter()
        .map(|processor| processor.index.get() + 1)
        .max()
        .unwrap_or(0);
    let mut seats: Box<[Option<Seat>]> = (0..count).map(|_| None).collect();
    for processor in &processors {
        if let Some(seat) = seats.get_mut(processor.index.get()) {
            *seat = Some(Seat {
                apic_id: processor.apic_id,
                running: AtomicBool::new(false),
            });
        }
    }
    let tables = AvicTables {
        apic_bar,
        logical_table: logical_frame,
        physical_table: AvicPhysicalTable::new()
            .with_max_index(policy.max_index())
            .with_address(physical_frame),
    };
    let machine =
        MACHINE.call_once(|| Machine::new(policy, window, tables, entries, logical, seats));
    info!(
        "avic: physical table at {physical_frame:#x} for {} processors, logical table at \
         {logical_frame:#x}",
        processors.len()
    );
    Ok(machine)
}

impl Machine {
    /// The machine over tables already built.
    const fn new(
        policy: Policy,
        window: DirectMap,
        tables: AvicTables,
        physical: &'static [AtomicU64],
        logical: &'static [AtomicU32; ENTRIES],
        seats: Box<[Option<Seat>]>,
    ) -> Self {
        Self {
            policy,
            window,
            tables,
            physical: Entries::new(physical),
            logical,
            relayout: Mutex::new(()),
            seats,
            demoted: AtomicBool::new(false),
            withheld: AtomicBool::new(false),
            withholding: Mutex::new(()),
            said_unwithheld: AtomicBool::new(false),
        }
    }

    /// The boot-time decision this machine was provisioned under.
    #[must_use]
    pub const fn policy(&self) -> Policy {
        self.policy
    }

    /// What every control block is told about the tables.
    #[must_use]
    pub const fn tables(&self) -> AvicTables {
        self.tables
    }

    /// Brings this processor's primary block to what the machine's state and
    /// its guest's controller ask for, at an entry.
    ///
    /// Two loads and a comparison when nothing has changed.
    ///
    /// # Errors
    ///
    /// [`Unenterable`] where the processor must not be entered at all.
    pub fn reconcile(
        &self,
        vcpu: &mut Vcpu,
        cpu: CpuIndex,
        mode: Mode,
        memory: &impl GuestMemory,
    ) -> Result<(), Unenterable> {
        let Some(seat) = self.seat(cpu) else {
            return Ok(());
        };
        self.settle(&mut Primary::new(vcpu, self.window), seat, mode, memory)
    }

    /// Takes hardware delivery off this processor, for a processor whose guest
    /// is being reset, or has been and will not run until it is started again.
    ///
    /// Its entry stops being valid, so a peer's hardware no longer delivers
    /// fixed interrupts into a register page being cleared or into a controller
    /// its guest has not switched on, and the software path refuses them as a
    /// real controller would. The next entry arms it again.
    pub fn disarm(&self, vcpu: &mut Vcpu, cpu: CpuIndex) {
        let Some(seat) = self.seat(cpu) else {
            return;
        };
        if let Err(reason) = self.steer(&mut Primary::new(vcpu, self.window), seat, None) {
            self.demote(reason);
        }
    }

    /// Stops every peer's hardware delivering into this processor's register
    /// page, ahead of the disarm its next entry performs.
    ///
    /// For a processor whose guest has just switched its controller off, from
    /// the exit that did it: the register file is about to be cleared, and a
    /// request a peer's hardware set after the clear would outlive it into
    /// whatever the guest switches back on. The entry is invalidated exactly as
    /// a disarm invalidates it — the hardware ignores an invalid entry for a
    /// broadcast and exits for one it was directed at — and the block itself
    /// is left for the next entry, which finds the controller switched off and
    /// disarms it.
    pub fn withdraw(&self, cpu: CpuIndex) {
        if let Some(seat) = self.seat(cpu) {
            self.withdraw_seat(seat);
        }
    }

    /// Says this processor is entering its guest with the hardware driving its
    /// controller, so that a peer delivering to it rings it rather than
    /// exiting. The last thing an entry does.
    pub fn present(&self, vcpu: &Vcpu, cpu: CpuIndex) {
        if let Some(seat) = self.seat(cpu) {
            self.arrive(
                seat,
                face(vcpu.primary_control().interrupt_control).is_some(),
            );
        }
    }

    /// Says this processor is not running its guest for a while: it is about
    /// to halt, to run its guest's guest, or to run the host's own work in the
    /// guest's place.
    ///
    /// Before the last look at the register page that decides any of those,
    /// because a peer that sets a request bit and then finds the processor not
    /// running is what makes it exit and wake the processor.
    pub fn absent(&self, cpu: CpuIndex) {
        if let Some(seat) = self.seat(cpu) {
            self.leave(seat);
        }
    }

    /// Rings the processor `target` if it is inside its guest with the
    /// hardware driving its controller, answering whether it did.
    ///
    /// For a request the host has just set in `target`'s register page. A
    /// target that is not rung is one the caller has to interrupt instead.
    #[must_use]
    pub fn ring(&self, target: ApicId) -> bool {
        self.physical.running(target) && doorbell::ring(target)
    }

    /// Whether the processor `target` is inside its guest with the hardware
    /// driving its controller.
    #[must_use]
    pub fn running(&self, target: ApicId) -> bool {
        self.physical.running(target)
    }

    /// Stops the machine trusting hardware delivery, for good.
    ///
    /// Every processor disarms at its next entry, after the register page has
    /// been withheld.
    pub fn demote(&self, reason: Demotion) {
        if !self.demoted.swap(true, Ordering::Relaxed) {
            warn!("avic: hardware delivery is off for the machine: {reason}");
        }
    }

    /// Whether the machine has stopped trusting hardware delivery.
    #[must_use]
    pub fn demoted(&self) -> bool {
        self.demoted.load(Ordering::Relaxed)
    }

    /// Recomputes the logical table from the identities of every processor
    /// running the guest.
    ///
    /// The identities are read inside the lock, so that of two processors
    /// moving their identities at once the one that publishes last has read
    /// both. Host interrupts are held off for the length of it: nothing in it
    /// waits, and a holder must not be preempted while every other processor
    /// moving an identity spins.
    pub fn relayout<I: IntoIterator<Item = Identity>>(&self, identities: impl FnOnce() -> I) {
        interrupts::without_interrupts(|| self.relayout_held(identities));
    }

    /// The same, with host interrupts already held off.
    fn relayout_held<I: IntoIterator<Item = Identity>>(&self, identities: impl FnOnce() -> I) {
        let _held = self.relayout.lock();
        logical::publish(self.logical, &logical::layout(identities()));
    }

    /// What the machine built hardware delivery on, at this instant.
    #[must_use]
    pub fn summary(&self) -> Summary {
        Summary {
            policy: self.policy,
            physical_table: self.tables.physical_table.address(),
            logical_table: self.tables.logical_table,
            demoted: self.demoted(),
            withheld: self.withheld.load(Ordering::Relaxed),
        }
    }

    /// The physical-table entry at `index`, if the table holds one.
    #[must_use]
    pub fn physical_entry(&self, index: usize) -> Option<PhysicalApicEntry> {
        self.physical.read(index)
    }

    /// How many entries the physical table holds.
    #[must_use]
    pub const fn physical_entries(&self) -> usize {
        self.physical.count()
    }

    /// The logical-table entry at `slot`, if the table holds one.
    #[must_use]
    pub fn logical_entry(&self, slot: usize) -> Option<u32> {
        self.logical
            .get(slot)
            .map(|entry| entry.load(Ordering::Relaxed))
    }

    /// Whether the hardware completes writes to the extended local vector
    /// table entries before exiting.
    #[must_use]
    pub const fn extended_lvt_traps(&self) -> bool {
        self.policy.extended_lvt_traps()
    }

    /// The seat of the processor at `cpu`.
    fn seat(&self, cpu: CpuIndex) -> Option<&Seat> {
        self.seats.get(cpu.get())?.as_ref()
    }

    /// Publishes that the processor in `seat` is running, where its block is
    /// `armed` and the silicon may be trusted with the bit.
    fn arrive(&self, seat: &Seat, armed: bool) {
        if armed && self.policy.ipi_virtual() && !seat.running.load(Ordering::Relaxed) {
            self.physical.set_running(seat.apic_id, true);
            seat.running.store(true, Ordering::Relaxed);
        }
    }

    /// Invalidates the entry of the processor in `seat`, and with it the
    /// running bit — see [`Machine::withdraw`].
    fn withdraw_seat(&self, seat: &Seat) {
        self.physical.invalidate(seat.apic_id);
        seat.running.store(false, Ordering::Relaxed);
    }

    /// Withdraws that the processor in `seat` is running, if it said so.
    fn leave(&self, seat: &Seat) {
        if seat.running.load(Ordering::Relaxed) {
            self.physical.set_running(seat.apic_id, false);
            seat.running.store(false, Ordering::Relaxed);
        }
    }

    /// The face a controller in `mode` is driven in while the machine is
    /// accelerated.
    const fn face_for(&self, mode: Mode) -> Option<Face> {
        match mode {
            Mode::XApic => Some(Face::XAvic),
            Mode::X2Apic if self.policy.x2avic_limit().is_some() => Some(Face::X2Avic),
            Mode::X2Apic | Mode::Disabled => None,
        }
    }

    /// How far the hardware may walk the physical table while driving a
    /// controller in `face`.
    ///
    /// The older face's destinations are eight bits wide and the all-ones one
    /// means every processor, so it reaches no further than the broadcast
    /// identifier less one however far the table goes.
    fn limit(&self, face: Face) -> u16 {
        match face {
            Face::XAvic => self.policy.max_index().min(MAX_PHYSICAL_ID),
            Face::X2Avic => self.policy.max_index(),
        }
    }

    /// The whole of an entry's decision, over any block.
    fn settle(
        &self,
        block: &mut impl Block,
        seat: &Seat,
        mode: Mode,
        memory: &impl GuestMemory,
    ) -> Result<(), Unenterable> {
        if !self.demoted() {
            match self.steer(block, seat, self.face_for(mode)) {
                Ok(()) => return Ok(()),
                Err(reason) => self.demote(reason),
            }
        }
        // Withheld before this processor gives the hardware up, so that no
        // controller in the older face is ever unarmed over a given page.
        if self.withhold(memory) {
            if let Err(reason) = self.steer(block, seat, None) {
                warn!(
                    "avic: {:?} could not give hardware delivery up: {reason}",
                    seat.apic_id
                );
            }
            return Ok(());
        }
        if mode == Mode::XApic && face(block.enables()).is_none() {
            return Err(Unenterable);
        }
        Ok(())
    }

    /// Brings `block` to `want`, and this processor's entry with it.
    ///
    /// Every step that can fail comes before the enable bits change, and a
    /// failure leaves the block as it was: armed with the registers its face
    /// justifies, or unarmed with none handed over. So the guest never runs
    /// with x2APIC registers handed to it while the hardware does not
    /// answer them.
    fn steer(
        &self,
        block: &mut impl Block,
        seat: &Seat,
        want: Option<Face>,
    ) -> Result<(), Demotion> {
        let enables = block.enables();
        let have = face(enables);
        if have == want {
            if want.is_none() && enables.x2avic_enable() {
                // The one encoding of the bits the processor refuses outright.
                block.enable(None, 0);
            }
            return Ok(());
        }
        let granted = matches!(have, Some(Face::X2Avic));
        let Some(to) = want else {
            if granted {
                block.grant(false).map_err(Demotion::Registers)?;
            }
            block.enable(None, 0);
            self.withdraw_seat(seat);
            trace!("avic: {:?} disarmed", seat.apic_id);
            return Ok(());
        };
        let limit = self.limit(to);
        if let Some(invalid) = block.refusal(to, limit) {
            return Err(Demotion::Refused(invalid));
        }
        let grant = matches!(to, Face::X2Avic);
        if grant != granted {
            block.grant(grant).map_err(Demotion::Registers)?;
        }
        block.enable(Some(to), limit);
        self.physical.validate(seat.apic_id);
        trace!(
            "avic: {:?} armed in {to:?} over {} entries",
            seat.apic_id,
            usize::from(limit) + 1
        );
        Ok(())
    }

    /// Withholds the register page once for the machine, answering whether it
    /// is withheld.
    ///
    /// The withholding waits for every processor inside the guest to leave
    /// it, under a lock only entry boundaries take — and a processor spinning
    /// on it is at its own entry boundary, out of the guest, so nothing the
    /// holder waits for is waiting on the holder.
    fn withhold(&self, memory: &impl GuestMemory) -> bool {
        if self.withheld.load(Ordering::Acquire) {
            return true;
        }
        let _held = self.withholding.lock();
        if self.withheld.load(Ordering::Acquire) {
            return true;
        }
        if memory.withhold_register_page() {
            self.withheld.store(true, Ordering::Release);
            info!("avic: the register page is withheld; the controller model answers it");
            return true;
        }
        if !self.said_unwithheld.swap(true, Ordering::Relaxed) {
            error!(
                "avic: the register page could not be withheld, so armed processors stay armed \
                 until it can be"
            );
        }
        false
    }
}

#[cfg(test)]
mod tests {
    //! The machine's decisions, against a control block that records what was
    //! asked of it and tables in memory of the test's own.

    use alloc::{boxed::Box, vec::Vec};
    use core::{
        cell::Cell,
        sync::atomic::{AtomicBool, AtomicU32, AtomicU64},
    };

    use cpu::ApicId;
    use paging::DirectMap;
    use processor::{MemoryEncryption, Svm, SvmFeatures};
    use svm::{
        avic::{AvicPhysicalTable, MAX_PHYSICAL_ID, PhysicalApicEntry},
        control::InterruptControl,
    };
    use vcpu::{AvicTables, Invalid, VcpuError};
    use x86_64::PhysAddr;

    use super::{GuestMemory, Machine, Mode, Seat, Unenterable};
    use crate::{
        block::{Block, Face, face},
        exit::Demotion,
        logical::{ENTRIES, Identity},
        physical::{Layout, RUNNING, VALID},
        policy::{Policy, decide},
    };

    /// A control block that remembers its bits, what it was handed and what it
    /// will refuse.
    #[derive(Default)]
    struct Fake {
        enables: InterruptControl,
        max_index: u16,
        granted: bool,
        cr8_intercepted: bool,
        fails: Fails,
    }

    /// What a [`Fake`] is told to refuse.
    #[derive(Default)]
    struct Fails {
        /// Arming, as the processor's rules would.
        arming: bool,
        /// Handing over or taking back the x2APIC registers.
        grant: bool,
    }

    impl Block for Fake {
        fn enables(&self) -> InterruptControl {
            self.enables
        }

        fn refusal(&self, _: Face, _: u16) -> Option<Invalid> {
            self.fails.arming.then_some(Invalid::AvicUnsupported)
        }

        fn grant(&mut self, granted: bool) -> Result<(), VcpuError> {
            if self.fails.grant {
                return Err(UNREACHABLE);
            }
            self.granted = granted;
            Ok(())
        }

        fn enable(&mut self, face: Option<Face>, max_index: u16) {
            self.cr8_intercepted = face.is_none();
            if face.is_some() {
                self.max_index = max_index;
            }
            self.enables = InterruptControl::new()
                .with_avic_enable(face.is_some())
                .with_x2avic_enable(matches!(face, Some(Face::X2Avic)));
        }
    }

    /// What a failed grant reports.
    const UNREACHABLE: VcpuError = VcpuError::Unreachable { phys: 0 };

    /// Guest memory whose register page can or cannot be withheld, counting
    /// the attempts.
    struct Memory {
        withholds: bool,
        attempts: Cell<u32>,
    }

    impl Memory {
        fn new(withholds: bool) -> Self {
            Self {
                withholds,
                attempts: Cell::new(0),
            }
        }
    }

    impl GuestMemory for Memory {
        fn withhold_register_page(&self) -> bool {
            self.attempts.set(self.attempts.get() + 1);
            self.withholds
        }
    }

    /// The processor every test drives.
    const ID: ApicId = ApicId::new(3);

    /// The largest identifier on the test machine: past what the older face
    /// can address, inside what the wider one can.
    const MAX_INDEX: u32 = 0x100;

    /// A policy the decision produces for a processor of `family` with these
    /// features, whose largest identifier is `max_index`.
    fn policy(features: SvmFeatures, family: u8, max_index: u32) -> Policy {
        let svm = Svm {
            revision: 1,
            asids: 16,
            features,
            encryption: MemoryEncryption::empty(),
        };
        decide(Some(&svm), family, Some(max_index), false)
    }

    fn x2avic() -> Policy {
        policy(SvmFeatures::AVIC | SvmFeatures::X2AVIC, 0x19, MAX_INDEX)
    }

    fn build(policy: Policy) -> (Machine, Seat) {
        let mut layout = Layout::new(policy.max_index(), 0xFFF).expect("a table");
        layout
            .describe(ID, PhysAddr::new(0x0012_3000))
            .expect("in range");
        let physical: &'static [AtomicU64] = Box::leak(layout.into_words());
        let logical: &'static [AtomicU32; ENTRIES] =
            Box::leak(Box::new([const { AtomicU32::new(0) }; ENTRIES]));
        let tables = AvicTables {
            apic_bar: PhysAddr::new(0xFEE0_0000),
            logical_table: PhysAddr::new(0x1000),
            physical_table: AvicPhysicalTable::new().with_address(PhysAddr::new(0x2000)),
        };
        let machine = Machine::new(
            policy,
            DirectMap::identity(),
            tables,
            physical,
            logical,
            Box::new([]),
        );
        let seat = Seat {
            apic_id: ID,
            running: AtomicBool::new(false),
        };
        (machine, seat)
    }

    /// The two promise bits of the test processor's entry.
    fn promises(machine: &Machine) -> u64 {
        machine
            .physical_entry(3)
            .map_or(0, PhysicalApicEntry::into_bits)
            & (VALID | RUNNING)
    }

    #[test]
    fn a_controller_is_armed_in_the_face_its_mode_names() {
        let (machine, seat) = build(x2avic());
        let memory = Memory::new(true);
        let mut block = Fake::default();

        assert_eq!(
            machine.settle(&mut block, &seat, Mode::XApic, &memory),
            Ok(())
        );
        assert_eq!(face(block.enables()), Some(Face::XAvic));
        assert_eq!(
            block.max_index, MAX_PHYSICAL_ID,
            "the older face stops short"
        );
        assert!(!block.granted && !block.cr8_intercepted);
        assert_eq!(promises(&machine), VALID);

        assert_eq!(
            machine.settle(&mut block, &seat, Mode::X2Apic, &memory),
            Ok(())
        );
        assert_eq!(face(block.enables()), Some(Face::X2Avic));
        assert_eq!(
            u32::from(block.max_index),
            MAX_INDEX,
            "the wider face reaches all"
        );
        assert!(block.granted);

        assert_eq!(
            machine.settle(&mut block, &seat, Mode::Disabled, &memory),
            Ok(())
        );
        assert_eq!(face(block.enables()), None);
        assert!(!block.granted && block.cr8_intercepted);
        assert_eq!(promises(&machine), 0);
        assert_eq!(
            memory.attempts.get(),
            0,
            "nothing is withheld while accelerated"
        );
    }

    #[test]
    fn an_entry_that_changes_nothing_asks_nothing_of_the_block() {
        let (machine, seat) = build(x2avic());
        let memory = Memory::new(true);
        let mut block = Fake::default();
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::XApic, &memory),
            Ok(())
        );
        // A grant would fail and a refusal would demote: neither is reached.
        block.fails.grant = true;
        block.fails.arming = true;
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::XApic, &memory),
            Ok(())
        );
        assert!(!machine.demoted());
    }

    #[test]
    fn a_refused_arming_demotes_the_machine_and_withholds_the_page_first() {
        let (machine, seat) = build(x2avic());
        let memory = Memory::new(true);
        let mut block = Fake {
            fails: Fails {
                arming: true,
                grant: false,
            },
            ..Fake::default()
        };
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::XApic, &memory),
            Ok(())
        );
        assert!(machine.demoted());
        assert_eq!(memory.attempts.get(), 1);
        assert_eq!(face(block.enables()), None);
        assert_eq!(promises(&machine), 0);
    }

    #[test]
    fn a_demoted_machine_disarms_every_processor_after_withholding_the_page_once() {
        let (machine, seat) = build(x2avic());
        let memory = Memory::new(true);
        let mut block = Fake::default();
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::X2Apic, &memory),
            Ok(())
        );
        machine.arrive(&seat, true);
        assert_eq!(promises(&machine), VALID | RUNNING);

        machine.demote(Demotion::InvalidBackingPage);
        for _ in 0..3 {
            assert_eq!(
                machine.settle(&mut block, &seat, Mode::X2Apic, &memory),
                Ok(())
            );
        }
        assert_eq!(face(block.enables()), None);
        assert!(!block.granted, "the registers come back with the bits");
        assert_eq!(promises(&machine), 0, "neither valid nor running");
        assert_eq!(memory.attempts.get(), 1);
        assert!(machine.summary().withheld);
    }

    #[test]
    fn a_page_that_cannot_be_withheld_keeps_an_armed_processor_armed() {
        let (machine, seat) = build(x2avic());
        let memory = Memory::new(false);
        let mut block = Fake::default();
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::XApic, &memory),
            Ok(())
        );
        machine.demote(Demotion::SecureDelivery);
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::XApic, &memory),
            Ok(())
        );
        assert_eq!(face(block.enables()), Some(Face::XAvic));
        assert_eq!(promises(&machine), VALID);
        // And it is tried again at the next entry rather than given up on.
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::XApic, &memory),
            Ok(())
        );
        assert_eq!(memory.attempts.get(), 2);
    }

    #[test]
    fn an_unarmable_processor_over_a_given_page_is_not_entered() {
        let (machine, seat) = build(x2avic());
        let memory = Memory::new(false);
        let mut block = Fake {
            fails: Fails {
                arming: true,
                grant: false,
            },
            ..Fake::default()
        };
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::XApic, &memory),
            Err(Unenterable)
        );
        // A controller with no memory-mapped face never reaches the page.
        for mode in [Mode::X2Apic, Mode::Disabled] {
            assert_eq!(machine.settle(&mut block, &seat, mode, &memory), Ok(()));
        }
    }

    #[test]
    fn a_failed_grant_leaves_the_block_as_it_was() {
        let (machine, seat) = build(x2avic());
        let memory = Memory::new(true);
        let mut block = Fake::default();
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::XApic, &memory),
            Ok(())
        );

        // Into the wider face: the grant fails before the bits change, so the
        // block stays in the older face with nothing handed over.
        block.fails.grant = true;
        assert_eq!(
            machine.steer(&mut block, &seat, Some(Face::X2Avic)),
            Err(Demotion::Registers(UNREACHABLE))
        );
        assert_eq!(face(block.enables()), Some(Face::XAvic));
        assert!(!block.granted);

        // Out of it: taking the registers back fails, so the block stays armed
        // in the face its handed registers are safe in.
        block.fails.grant = false;
        assert_eq!(machine.steer(&mut block, &seat, Some(Face::X2Avic)), Ok(()));
        block.fails.grant = true;
        assert_eq!(
            machine.steer(&mut block, &seat, None),
            Err(Demotion::Registers(UNREACHABLE))
        );
        assert_eq!(face(block.enables()), Some(Face::X2Avic));
        assert!(block.granted);
        assert_eq!(promises(&machine), VALID);
    }

    #[test]
    fn the_encoding_the_processor_refuses_is_cleared_where_nothing_is_armed() {
        let (machine, seat) = build(x2avic());
        let mut block = Fake {
            enables: InterruptControl::new().with_x2avic_enable(true),
            ..Fake::default()
        };
        assert_eq!(machine.steer(&mut block, &seat, None), Ok(()));
        assert_eq!(block.enables, InterruptControl::new());
    }

    #[test]
    fn running_is_published_only_while_armed() {
        let (machine, seat) = build(x2avic());
        let memory = Memory::new(true);
        let mut block = Fake::default();
        machine.arrive(&seat, false);
        assert_eq!(
            promises(&machine),
            0,
            "an unarmed processor is never running"
        );

        assert_eq!(
            machine.settle(&mut block, &seat, Mode::XApic, &memory),
            Ok(())
        );
        machine.arrive(&seat, true);
        assert_eq!(promises(&machine), VALID | RUNNING);
        assert!(machine.running(ID));

        machine.leave(&seat);
        assert_eq!(promises(&machine), VALID);
        assert!(!machine.running(ID));
        machine.leave(&seat);
        assert_eq!(promises(&machine), VALID);

        machine.arrive(&seat, true);
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::Disabled, &memory),
            Ok(())
        );
        assert_eq!(
            promises(&machine),
            0,
            "disarming withdraws running with valid"
        );
        // The record of the bit went with it, so a later arrival publishes again.
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::XApic, &memory),
            Ok(())
        );
        machine.arrive(&seat, true);
        assert_eq!(promises(&machine), VALID | RUNNING);
    }

    #[test]
    fn a_withdrawn_processor_takes_no_hardware_delivery_until_it_is_armed_again() {
        let (machine, seat) = build(x2avic());
        let memory = Memory::new(true);
        let mut block = Fake::default();
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::XApic, &memory),
            Ok(())
        );
        machine.arrive(&seat, true);
        assert_eq!(promises(&machine), VALID | RUNNING);

        // The guest switched its controller off: peers must stop delivering at
        // once, while the block waits for the next entry to disarm it.
        machine.withdraw_seat(&seat);
        assert_eq!(promises(&machine), 0, "neither valid nor running");
        assert!(!machine.running(ID));
        assert_eq!(
            face(block.enables()),
            Some(Face::XAvic),
            "the block is untouched"
        );

        // The next entry finds the controller off and disarms the block; the
        // one after it, back on, arms it and publishes it again.
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::Disabled, &memory),
            Ok(())
        );
        assert_eq!(face(block.enables()), None);
        assert_eq!(promises(&machine), 0);
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::XApic, &memory),
            Ok(())
        );
        machine.arrive(&seat, true);
        assert_eq!(promises(&machine), VALID | RUNNING);
    }

    #[test]
    fn the_erratum_families_never_publish_running() {
        let (machine, seat) = build(policy(SvmFeatures::AVIC, 0x17, 0x10));
        let memory = Memory::new(true);
        let mut block = Fake::default();
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::XApic, &memory),
            Ok(())
        );
        machine.arrive(&seat, true);
        assert_eq!(promises(&machine), VALID);
    }

    #[test]
    fn a_machine_without_the_wider_face_does_not_arm_a_controller_in_it() {
        let (machine, seat) = build(policy(SvmFeatures::AVIC, 0x19, 0x10));
        let memory = Memory::new(true);
        let mut block = Fake::default();
        assert_eq!(
            machine.settle(&mut block, &seat, Mode::X2Apic, &memory),
            Ok(())
        );
        assert_eq!(face(block.enables()), None);
        assert!(!machine.demoted());
    }

    #[test]
    fn relayout_publishes_the_layout_of_the_identities_it_reads() {
        let (machine, _) = build(x2avic());
        machine.relayout_held(|| {
            [Identity::XApic {
                apic_id: ID,
                logical: 0x0100_0000,
                format: u32::MAX,
            }]
        });
        let named: Vec<usize> = (0..ENTRIES)
            .filter(|slot| machine.logical_entry(*slot).is_some_and(|entry| entry != 0))
            .collect();
        assert_eq!(named, [0]);
        machine.relayout_held(|| [Identity::X2Apic]);
        assert!((0..ENTRIES).all(|slot| machine.logical_entry(slot) == Some(0)));
    }
}
