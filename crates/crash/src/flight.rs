//! What each processor was last doing: its latest guest entries and exits.
//!
//! A failure in a guest is rarely explained by the exit it ended at alone.
//! What led up to it is the few dozen round trips before — which level ran,
//! what was injected, whether the guest's global interrupt flag was set, what
//! each exit was. So every processor keeps a ring of them, written as it goes
//! and read only once everything has stopped.
//!
//! # Cost
//!
//! One record per round trip: atomic stores into the processor's own cache
//! lines, a publication stamp and one timestamp read. Release stores compile
//! to ordinary moves on this target; they let a reader detect an interrupted
//! overwrite without an unsafe read of another processor's memory.
//!
//! # Who reads it
//!
//! Only the processor that stops the machine, and only once every other
//! processor is frozen or has been given up on. A record a processor was
//! part-way through writing when it froze is possible and is marked partial
//! rather than decoded as if all fields belonged to the previous round trip.

use core::{
    fmt::{self, Write},
    sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

use spin::Mutex;
use svm::{ControlArea, SaveArea};
use vcpu::{AuxiliarySlot, BlockId, Vcpu};

use crate::buffer::Buffer;

/// Round trips each processor remembers.
pub const DEPTH: usize = 32;

/// Bytes of the reason a processor gave for leaving its guest.
const NOTE_BYTES: usize = 512;

/// One round trip, as the stopped machine reads it back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Record {
    /// Every field belonged to this completed sequence across the read.
    pub coherent: bool,
    /// Which round trip of the processor's this was, counting from zero.
    pub sequence: u64,
    /// The block entered: zero for the guest's own, one more than the slot
    /// for a block its guest ran in.
    pub block: u64,
    /// The event injected at the entry.
    pub injected: u64,
    /// The virtual interrupt control at the entry: the global interrupt flag,
    /// the non-maskable interrupt state and the acceleration among it.
    pub interrupts: u64,
    /// The exit code.
    pub exit: u64,
    /// Where the guest was at the exit.
    pub rip: u64,
    /// The exit's first information word.
    pub info1: u64,
    /// The exit's second information word.
    pub info2: u64,
    /// The event the exit interrupted the delivery of.
    pub interrupted: u64,
    /// The time stamp at the exit.
    pub tsc: u64,
}

/// What one round trip is stored as.
#[derive(Debug)]
struct Slot {
    stamp: AtomicU64,
    block: AtomicU64,
    injected: AtomicU64,
    interrupts: AtomicU64,
    exit: AtomicU64,
    rip: AtomicU64,
    info1: AtomicU64,
    info2: AtomicU64,
    interrupted: AtomicU64,
    tsc: AtomicU64,
}

impl Slot {
    /// A slot never written.
    const fn new() -> Self {
        Self {
            stamp: AtomicU64::new(0),
            block: AtomicU64::new(0),
            injected: AtomicU64::new(0),
            interrupts: AtomicU64::new(0),
            exit: AtomicU64::new(0),
            rip: AtomicU64::new(0),
            info1: AtomicU64::new(0),
            info2: AtomicU64::new(0),
            interrupted: AtomicU64::new(0),
            tsc: AtomicU64::new(0),
        }
    }
}

/// One processor's record: its ring, the block it entered last, and where the
/// freeze found it.
#[derive(Debug)]
#[repr(align(64))]
pub struct Station {
    /// The vCPU's shared state, also readable from its NMI handler.
    #[cfg(not(feature = "no-crash"))]
    pub(crate) watchdog: vcpu::watchdog::Progress,
    ring: [Slot; DEPTH],
    /// Round trips begun: the next one goes in this modulo [`DEPTH`].
    started: AtomicU64,
    /// The address of the control block entered last, and of its state-save
    /// area, so that the stopped machine can read what a frozen processor's
    /// guest was doing.
    control: AtomicUsize,
    save: AtomicUsize,
    /// Set once this processor has frozen.
    frozen: AtomicBool,
    /// Where it was when it froze, and on what stack.
    frozen_rip: AtomicU64,
    frozen_rsp: AtomicU64,
    /// Why this processor last gave up on its guest, in its own words: the
    /// one record of it in an image built without logging.
    note: Mutex<Buffer<NOTE_BYTES>>,
}

impl Station {
    /// A processor that has recorded nothing.
    pub(crate) const fn new() -> Self {
        Self {
            #[cfg(not(feature = "no-crash"))]
            watchdog: vcpu::watchdog::Progress::new(crate::watchdog::check),
            ring: [const { Slot::new() }; DEPTH],
            started: AtomicU64::new(0),
            control: AtomicUsize::new(0),
            save: AtomicUsize::new(0),
            frozen: AtomicBool::new(false),
            frozen_rip: AtomicU64::new(0),
            frozen_rsp: AtomicU64::new(0),
            note: Mutex::new(Buffer::new()),
        }
    }

    /// Replaces this processor's note with `reason`, cut short at
    /// [`NOTE_BYTES`].
    ///
    /// Only ever written by the processor the station is for; the lock is
    /// there for the reader on the stopping processor. Dropped rather than
    /// waited for if it is held, which is either that reader for a moment or
    /// this processor itself, failing part-way through writing a note.
    pub(crate) fn note(&self, reason: fmt::Arguments<'_>) {
        let Some(mut note) = self.note.try_lock() else {
            return;
        };
        note.clear();
        // A note cut short is still the start of the reason, and a buffer
        // never fails a write.
        let _ = note.write_fmt(reason);
    }

    /// This processor's note, handed to `read`, unless it is being written.
    pub(crate) fn read_note(&self, read: impl FnOnce(&str)) {
        if let Some(note) = self.note.try_lock()
            && !note.text().is_empty()
        {
            read(note.text());
        }
    }

    /// Records the entry `vcpu` is about to make, as its control block now
    /// stands.
    pub fn entering(&self, vcpu: &Vcpu) {
        let sequence = self.started.load(Ordering::Relaxed);
        let slot = self.slot(sequence);
        slot.stamp
            .store(sequence.wrapping_mul(2).wrapping_add(1), Ordering::Release);
        let control = vcpu.control();
        slot.block.store(block(vcpu.selected()), Ordering::Release);
        slot.injected
            .store(control.event_injection.into_bits(), Ordering::Release);
        slot.interrupts
            .store(control.interrupt_control.into_bits(), Ordering::Release);
        self.control
            .store(core::ptr::from_ref(control).addr(), Ordering::Relaxed);
        self.save
            .store(core::ptr::from_ref(vcpu.save()).addr(), Ordering::Relaxed);
    }

    /// Records the exit `vcpu` has just taken, closing the round trip.
    pub fn exited(&self, vcpu: &Vcpu) {
        let started = self.started.load(Ordering::Relaxed);
        let slot = self.slot(started);
        let control = vcpu.control();
        slot.exit.store(control.exit_code.bits(), Ordering::Release);
        slot.rip.store(vcpu.save().rip, Ordering::Release);
        slot.info1.store(control.exit_info_1, Ordering::Release);
        slot.info2.store(control.exit_info_2, Ordering::Release);
        slot.interrupted
            .store(control.exit_interrupt_info.into_bits(), Ordering::Release);
        slot.tsc.store(processor::timestamp(), Ordering::Release);
        slot.stamp
            .store(started.wrapping_mul(2).wrapping_add(2), Ordering::Release);
        self.started
            .store(started.wrapping_add(1), Ordering::Release);
    }

    /// The newest `count` round trips, newest first, of those recorded.
    pub fn latest(&self, count: usize) -> impl Iterator<Item = Record> + '_ {
        let started = self.started.load(Ordering::Acquire);
        let recorded = usize::try_from(started).unwrap_or(usize::MAX).min(DEPTH);
        (0..count.min(recorded)).map(move |back| {
            let sequence = started - 1 - back as u64;
            let slot = self.slot(sequence);
            let stamp = slot.stamp.load(Ordering::Acquire);
            let mut record = Record {
                coherent: false,
                sequence,
                block: slot.block.load(Ordering::Acquire),
                injected: slot.injected.load(Ordering::Acquire),
                interrupts: slot.interrupts.load(Ordering::Acquire),
                exit: slot.exit.load(Ordering::Acquire),
                rip: slot.rip.load(Ordering::Acquire),
                info1: slot.info1.load(Ordering::Acquire),
                info2: slot.info2.load(Ordering::Acquire),
                interrupted: slot.interrupted.load(Ordering::Acquire),
                tsc: slot.tsc.load(Ordering::Acquire),
            };
            record.coherent = stamp == sequence.wrapping_mul(2).wrapping_add(2)
                && stamp == slot.stamp.load(Ordering::Acquire);
            record
        })
    }

    /// The control block this processor entered last, as it stands now.
    ///
    /// Read only once the processor is frozen: it is then stopped for good
    /// inside the handler that froze it, and the block is not written again.
    pub(crate) fn last_block(&self) -> Option<(ControlArea, SaveArea)> {
        let control = self.control.load(Ordering::Relaxed);
        let save = self.save.load(Ordering::Relaxed);
        if control == 0 || save == 0 || !self.frozen() {
            return None;
        }
        // SAFETY: both addresses are of a control block's areas, taken from the
        // virtual processor that entered it; blocks are never freed while a
        // processor runs. The processor that owns it is frozen, so nothing
        // writes the block while it is copied, and nothing it still holds is
        // used again.
        Some(unsafe {
            (
                core::ptr::with_exposed_provenance::<ControlArea>(control).read_volatile(),
                core::ptr::with_exposed_provenance::<SaveArea>(save).read_volatile(),
            )
        })
    }

    /// Records that this processor has frozen at `rip`, on the stack at `rsp`.
    pub(crate) fn freeze(&self, rip: u64, rsp: u64) {
        self.frozen_rip.store(rip, Ordering::Relaxed);
        self.frozen_rsp.store(rsp, Ordering::Relaxed);
        self.frozen.store(true, Ordering::Release);
    }

    /// Whether this processor has frozen.
    pub(crate) fn frozen(&self) -> bool {
        self.frozen.load(Ordering::Acquire)
    }

    /// Where this processor froze, and on what stack.
    pub(crate) fn frozen_at(&self) -> (u64, u64) {
        (
            self.frozen_rip.load(Ordering::Relaxed),
            self.frozen_rsp.load(Ordering::Relaxed),
        )
    }

    /// The slot round trip `sequence` is stored in.
    fn slot(&self, sequence: u64) -> &Slot {
        // The remainder is below `DEPTH`, so it is an index.
        let index = usize::try_from(sequence % DEPTH as u64).unwrap_or(0);
        &self.ring[index]
    }
}

/// A block's name as a record stores it.
pub(crate) fn block(id: BlockId) -> u64 {
    match id {
        BlockId::Primary => 0,
        BlockId::Auxiliary(slot) => AuxiliarySlot::ALL
            .iter()
            .position(|place| *place == slot)
            .map_or(0, |index| index as u64 + 1),
    }
}

#[cfg(test)]
mod tests {
    //! An in-progress reuse must not be reported as the previous round trip.

    use super::*;

    #[test]
    fn an_incomplete_wrapped_slot_is_not_a_coherent_old_record() {
        let station = Station::new();
        for sequence in 0..DEPTH as u64 {
            let slot = station.slot(sequence);
            slot.rip.store(sequence, Ordering::Release);
            slot.stamp.store(sequence * 2 + 2, Ordering::Release);
        }
        station.started.store(DEPTH as u64, Ordering::Release);
        assert!(station.latest(DEPTH).all(|record| record.coherent));
        let slot = station.slot(DEPTH as u64);
        slot.stamp.store(DEPTH as u64 * 2 + 1, Ordering::Release);
        slot.block.store(1, Ordering::Release);
        let records: alloc::vec::Vec<_> = station.latest(DEPTH).collect();
        assert!(records[..DEPTH - 1].iter().all(|record| record.coherent));
        assert!(!records[DEPTH - 1].coherent);
    }
}
