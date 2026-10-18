//! Default Control Endpoint tracking and serial response interception.
//!
//! The controller DMA-writes guest buffers. Responses are sanitized before
//! completion events are published; this does not hide pre-interrupt DMA.

mod transfer;

pub(crate) use transfer::{Ep0, Transfers};
use zerocopy::FromBytes;

use super::{Census, Cx, State};
use crate::{
    DmaSpace,
    backend::Arena,
    device::MouseCandidate,
    layout::{Doorbell, Ptr16, TrDequeuePointer, TransferEventTrb},
    mmio::Commit,
    ring::RingMemory,
};

/// Contexts ahead of the Default Control Endpoint's within a Device Context:
/// the Slot Context is (xHCI §6.2.1).
const EP0_INDEX: u64 = 1;
/// Bytes into the Default Control Endpoint's context where the TR Dequeue
/// Pointer that a halt leaves behind lies (xHCI §6.2.1).
const TR_DEQUEUE_OFFSET: u64 = 8;

impl<A: Arena> State<A> {
    /// The guest rings doorbell `slot` with `doorbell`: before the controller
    /// sees it, the observer reads what the guest handed over on the Default
    /// Control Endpoint; a mouse's endpoint the layer takes over is the
    /// layer's to serve. Returns whether the doorbell reaches the controller.
    pub(super) fn ring_endpoint<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        slot: u8,
        doorbell: Doorbell,
    ) -> Commit {
        match doorbell.db_target() {
            1 => self
                .observe(cx, slot)
                .map_or(Commit::Done, |()| Commit::Hardware),
            target => self
                .mouse_doorbell(cx, slot, target)
                .unwrap_or(Commit::Hardware),
        }
    }

    /// Sanitizes a control completion before its event reaches the guest.
    pub(super) fn ep0_event<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        slot: u8,
        event: TransferEventTrb,
    ) -> bool {
        if self.observe(cx, slot).is_none() {
            return false;
        }
        let Self {
            slots,
            data,
            scratch,
            controls,
            ..
        } = self;
        let Some(record) = slots.get_mut(usize::from(slot).wrapping_sub(1)) else {
            return true;
        };
        if !record.ep0.observing() {
            return true;
        }
        if let Ok(observations) = controls.event(cx.guest, event, &mut record.device, data, scratch)
        {
            for observed in observations {
                self.seen(cx, slot, observed);
            }
            true
        } else {
            Census::count(&cx.shared.census().unobserved);
            self.fail_stop(cx);
            false
        }
    }

    /// Seats slot `slot`'s observer at `at`, with Consumer Cycle State `dcs`,
    /// and watches its doorbell.
    pub(super) fn re_seat<G>(&mut self, cx: &Cx<'_, G>, slot: u8, at: Ptr16, dcs: bool) {
        let Some(record) = self.slots.get_mut(usize::from(slot).wrapping_sub(1)) else {
            return;
        };
        if record.output.is_none() {
            return;
        }
        self.controls.re_seat(slot, &mut record.ep0, at, dcs);
        cx.shared.watch(slot, 1, true);
    }

    /// Seats slot `slot`'s observer where the controller stored the Default
    /// Control Endpoint's dequeue pointer: a guest address, written before the
    /// command's completion or the halt's event (xHCI §4.6.9, Table 6-10).
    pub(super) fn re_seat_from_shadow<G>(&mut self, cx: &Cx<'_, G>, slot: u8) {
        let stride = self.geometry.context_stride.bytes();
        let Some(output) = self
            .slot_mut(slot)
            .and_then(|record| record.output.as_ref())
        else {
            return;
        };
        let at = output
            .shadow
            .iova()
            .checked_add(EP0_INDEX * stride + TR_DEQUEUE_OFFSET);
        let mut bytes = [0; 8];
        let read = at.and_then(|at| output.shadow.read(at, &mut bytes).ok());
        if read.is_none() {
            return;
        }
        let Ok(dequeue) = TrDequeuePointer::read_from_bytes(&bytes) else {
            return;
        };
        self.re_seat(
            cx,
            slot,
            dequeue.tr_dequeue_pointer(),
            dequeue.dequeue_cycle_state(),
        );
    }

    /// The interfaces of slot `slot`'s device that could be mice.
    pub(crate) fn candidates(&self, slot: u8) -> heapless::Vec<MouseCandidate, 8> {
        self.slots
            .get(usize::from(slot).wrapping_sub(1))
            .map(|record| record.device.candidates())
            .unwrap_or_default()
    }

    /// Snapshots a slot's control ring; failures stop the controller.
    fn observe<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, slot: u8) -> Option<()> {
        let Some(record) = self.slots.get_mut(usize::from(slot).wrapping_sub(1)) else {
            return Some(());
        };
        if !record.ep0.observing() {
            return Some(());
        }
        if self.controls.read(cx.guest, slot, &mut record.ep0).is_err() {
            Census::count(&cx.shared.census().unobserved);
            self.fail_stop(cx);
            return None;
        }
        Some(())
    }
}
