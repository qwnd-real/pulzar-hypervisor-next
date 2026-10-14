//! An interrupter: its registers (xHCI §5.5.2), its Event Ring and its
//! interrupt moderation (xHCI §4.17.2).

use super::{
    Nanos,
    events::{EventRing, Written},
    map::{Half, Part, merge},
};
use crate::layout::{
    EventRingDequeuePointerWrite, EventRingSegmentTableBaseAddress, EventRingSegmentTableSize,
    InterrupterManagementWrite, InterrupterModeration,
};

/// IMODI after a reset: 4000 intervals of 250 ns, one millisecond (xHCI
/// §4.17.2).
const DEFAULT_MODERATION_INTERVAL: u16 = 4000;

/// Nanoseconds in a count of IMODI and IMODC: 250 ns (xHCI Table 5-39).
pub(super) const MODERATION_TICK: Nanos = 250;

/// An interrupter, as software and the controller left it.
///
/// The register types are the layer's write views, which hold every bit
/// software can write or the controller can set.
#[derive(Debug)]
pub(super) struct Interrupter {
    /// IMAN: Interrupt Pending (IP) and Interrupt Enable (IE).
    management: InterrupterManagementWrite,
    /// IMODI.
    interval: u16,
    /// When IMODC reaches zero; IMODC reads as what remains until then.
    expiry: Nanos,
    /// ERSTSZ.
    table_size: EventRingSegmentTableSize,
    /// ERSTBA.
    table_base: EventRingSegmentTableBaseAddress,
    /// ERDP: DESI, Event Handler Busy (EHB) and the pointer.
    dequeue: EventRingDequeuePointerWrite,
    /// The last value written to ERDP's pointer, to tell a write that does not
    /// advance it.
    last_dequeue: Option<u64>,
    /// Interrupt Pending Enable: an internal flag, set by a Non-blocking Event
    /// and cleared when the ring goes empty (xHCI §4.17.5).
    pending_enable: bool,
    /// The Event Ring.
    ring: EventRing,
}

impl Interrupter {
    /// An interrupter as a reset leaves it.
    pub(super) fn new() -> Self {
        Self {
            management: InterrupterManagementWrite::new(),
            interval: DEFAULT_MODERATION_INTERVAL,
            expiry: 0,
            table_size: EventRingSegmentTableSize::new(),
            table_base: EventRingSegmentTableBaseAddress::new(),
            dequeue: EventRingDequeuePointerWrite::new(),
            last_dequeue: None,
            pending_enable: false,
            ring: EventRing::default(),
        }
    }

    /// The Event Ring.
    pub(super) fn ring(&mut self) -> &mut EventRing {
        &mut self.ring
    }

    /// The Event Ring, to look at.
    pub(super) fn ring_ref(&self) -> &EventRing {
        &self.ring
    }

    /// IMAN.
    pub(super) fn management(&self) -> u32 {
        self.management.into_bits()
    }

    /// IP.
    pub(super) fn pending(&self) -> bool {
        self.management.interrupt_pending()
    }

    /// Applies a write of IMAN: a `1` clears IP, and IE is written (xHCI
    /// Table 5-38). Clearing IE writes the counter to zero (Figure 4-22).
    pub(super) fn write_management(&mut self, value: u32, now: Nanos) {
        let written = InterrupterManagementWrite::from_bits(value);
        if written.interrupt_pending() {
            self.management.set_interrupt_pending(false);
        }
        self.management
            .set_interrupt_enable(written.interrupt_enable());
        if !written.interrupt_enable() {
            self.expiry = now;
        }
    }

    /// IMOD at `now`.
    pub(super) fn moderation(&self, now: Nanos) -> u32 {
        let remaining = self.expiry.saturating_sub(now).div_ceil(MODERATION_TICK);
        InterrupterModeration::new()
            .with_interrupt_moderation_interval(self.interval)
            .with_interrupt_moderation_counter(u16::try_from(remaining).unwrap_or(u16::MAX))
            .into_bits()
    }

    /// Applies a write of IMOD, whose counter software may write at any time
    /// (xHCI Table 5-39). The counter stays at zero while IE is clear
    /// (Figure 4-22).
    pub(super) fn write_moderation(&mut self, value: u32, now: Nanos) {
        let written = InterrupterModeration::from_bits(value);
        self.interval = written.interrupt_moderation_interval();
        self.expiry = if self.management.interrupt_enable() {
            now + Nanos::from(written.interrupt_moderation_counter()) * MODERATION_TICK
        } else {
            now
        };
    }

    /// ERSTSZ.
    pub(super) fn table_size(&self) -> u32 {
        self.table_size.into_bits()
    }

    /// ERSTSZ as the Event Ring reads it.
    pub(super) fn segments(&self) -> u16 {
        self.table_size.event_ring_segment_table_size()
    }

    /// Applies a write of ERSTSZ.
    pub(super) fn write_table_size(&mut self, value: u32) {
        self.table_size = EventRingSegmentTableSize::from_bits(value);
    }

    /// ERSTBA.
    pub(super) fn table_base(&self) -> u64 {
        self.table_base.into_bits()
    }

    /// Applies a write of `value` to `part` of ERSTBA, which starts the Event
    /// Ring over (xHCI §4.9.4) and clears IPE (xHCI §4.17.5).
    pub(super) fn write_table_base(&mut self, value: u64, part: Part, addressing_64: bool) {
        let merged = merge(self.table_base.into_bits(), value, part, addressing_64);
        self.table_base = EventRingSegmentTableBaseAddress::from_bits(merged);
        self.ring.restart(
            self.table_base
                .event_ring_segment_table_base_address()
                .iova()
                .as_u64(),
        );
        self.last_dequeue = None;
        self.pending_enable = false;
    }

    /// ERDP.
    pub(super) fn dequeue(&self) -> u64 {
        self.dequeue.into_bits()
    }

    /// ERDP's pointer.
    pub(super) fn dequeue_pointer(&self) -> u64 {
        self.dequeue.event_ring_dequeue_pointer().iova().as_u64()
    }

    /// Whether the Event Handler is busy: EHB.
    pub(super) fn handler_busy(&self) -> bool {
        self.dequeue.event_handler_busy()
    }

    /// Applies a write of `value` to `part` of ERDP: the pointer and DESI are
    /// written, and a `1` in EHB clears it (xHCI Table 5-42). A pointer that
    /// equals the Enqueue Pointer says the ring is empty, which clears IPE.
    ///
    /// Returns whether the write repeated the previous value, which software
    /// may not do unless the ring went from full to empty.
    pub(super) fn write_dequeue(&mut self, value: u64, part: Part, addressing_64: bool) -> bool {
        let old = self.dequeue;
        let merged = EventRingDequeuePointerWrite::from_bits(merge(
            old.into_bits(),
            value,
            part,
            addressing_64,
        ));
        let clears = part != Part::Half(Half::High)
            && EventRingDequeuePointerWrite::from_bits(value).event_handler_busy();
        self.dequeue = merged.with_event_handler_busy(old.event_handler_busy() && !clears);
        let pointer = self.dequeue_pointer();
        let repeated = part != Part::Half(Half::High)
            && self.last_dequeue == Some(pointer)
            && !self.ring.waiting_for_room();
        if part != Part::Half(Half::High) {
            self.last_dequeue = Some(pointer);
        }
        if self.ring.enqueue() == Some(pointer) {
            self.pending_enable = false;
        }
        self.ring.dequeue_written();
        repeated
    }

    /// Notes events written: a Non-blocking Event sets IPE (xHCI §4.17.5).
    pub(super) fn written(&mut self, written: &Written) {
        self.pending_enable |= written.interrupts;
    }

    /// Whether the interrupter asserts its interrupt at `now` (xHCI §4.17.2,
    /// Figure 4-22): IE and IPE are set, the Event Handler is not busy, and the
    /// counter has reached zero.
    pub(super) fn asserts(&self, now: Nanos) -> bool {
        self.management.interrupt_enable()
            && self.pending_enable
            && !self.handler_busy()
            && self.expiry <= now
    }

    /// When the counter reaches zero, if an interrupt is waiting for it.
    pub(super) fn deadline(&self, now: Nanos) -> Option<Nanos> {
        (self.management.interrupt_enable()
            && self.pending_enable
            && !self.handler_busy()
            && self.expiry > now)
            .then_some(self.expiry)
    }

    /// Asserts the interrupt: IP and EHB are set and the counter is loaded
    /// with IMODI. Returns whether IP rose.
    pub(super) fn assert(&mut self, now: Nanos) -> bool {
        let rose = !self.pending();
        self.management.set_interrupt_pending(true);
        self.dequeue.set_event_handler_busy(true);
        self.expiry = now + Nanos::from(self.interval) * MODERATION_TICK;
        rose
    }

    /// Clears IP, as the completion of a message's write does (xHCI
    /// §4.17.5).
    pub(super) fn clear_pending(&mut self) {
        self.management.set_interrupt_pending(false);
    }
}
