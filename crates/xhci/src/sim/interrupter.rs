//! An interrupter's registers (xHCI §5.5.2).

use super::map::{Half, Part, merge};
use crate::layout::{
    EventRingDequeuePointerWrite, EventRingSegmentTableBaseAddress, EventRingSegmentTableSize,
    InterrupterManagementWrite, InterrupterModeration,
};

/// IMODI after a reset: 4000 intervals of 250 ns, one millisecond (xHCI
/// §4.17.2).
const DEFAULT_MODERATION_INTERVAL: u16 = 4000;

/// The register set of one interrupter, as software and the controller left it.
///
/// The types are the layer's write views, which hold every bit software can
/// write or the controller can set.
#[derive(Clone, Copy, Debug)]
pub(super) struct Interrupter {
    /// IMAN: Interrupt Pending (IP) and Interrupt Enable (IE).
    management: InterrupterManagementWrite,
    /// IMOD: the interval and the counter.
    moderation: InterrupterModeration,
    /// ERSTSZ.
    table_size: EventRingSegmentTableSize,
    /// ERSTBA.
    table_base: EventRingSegmentTableBaseAddress,
    /// ERDP: DESI, Event Handler Busy (EHB) and the pointer.
    dequeue: EventRingDequeuePointerWrite,
}

impl Interrupter {
    /// An interrupter as a reset leaves it.
    pub(super) fn new() -> Self {
        Self {
            management: InterrupterManagementWrite::new(),
            moderation: InterrupterModeration::new()
                .with_interrupt_moderation_interval(DEFAULT_MODERATION_INTERVAL),
            table_size: EventRingSegmentTableSize::new(),
            table_base: EventRingSegmentTableBaseAddress::new(),
            dequeue: EventRingDequeuePointerWrite::new(),
        }
    }

    /// IMAN.
    pub(super) fn management(&self) -> u32 {
        self.management.into_bits()
    }

    /// Applies a write of IMAN: a `1` clears IP, and IE is written (xHCI
    /// Table 5-38).
    pub(super) fn write_management(&mut self, value: u32) {
        let written = InterrupterManagementWrite::from_bits(value);
        if written.interrupt_pending() {
            self.management.set_interrupt_pending(false);
        }
        self.management
            .set_interrupt_enable(written.interrupt_enable());
    }

    /// IMOD.
    pub(super) fn moderation(&self) -> u32 {
        self.moderation.into_bits()
    }

    /// Applies a write of IMOD, whose counter software may write at any time
    /// (xHCI Table 5-39).
    pub(super) fn write_moderation(&mut self, value: u32) {
        self.moderation = InterrupterModeration::from_bits(value);
    }

    /// ERSTSZ.
    pub(super) fn table_size(&self) -> u32 {
        self.table_size.into_bits()
    }

    /// Applies a write of ERSTSZ.
    pub(super) fn write_table_size(&mut self, value: u32) {
        self.table_size = EventRingSegmentTableSize::from_bits(value);
    }

    /// ERSTBA.
    pub(super) fn table_base(&self) -> u64 {
        self.table_base.into_bits()
    }

    /// Applies a write of `value` to `part` of ERSTBA.
    pub(super) fn write_table_base(&mut self, value: u64, part: Part, addressing_64: bool) {
        let merged = merge(self.table_base.into_bits(), value, part, addressing_64);
        self.table_base = EventRingSegmentTableBaseAddress::from_bits(merged);
    }

    /// ERDP.
    pub(super) fn dequeue(&self) -> u64 {
        self.dequeue.into_bits()
    }

    /// Applies a write of `value` to `part` of ERDP: the pointer and DESI are
    /// written, and a `1` in EHB clears it (xHCI Table 5-42).
    pub(super) fn write_dequeue(&mut self, value: u64, part: Part, addressing_64: bool) {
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
    }
}
