//! The Device Context Base Address Array and output Device Contexts the
//! controller writes in place of the guest's (xHCI §6.1, §6.2.1).
//!
//! The controller writes contexts of the layer's own; the guest's follow them
//! at event boundaries, copied before the event that makes a change visible
//! reaches the guest. That is as current as the specification lets software
//! expect them to be: EP State may lag a doorbell or an error, and is current
//! only once a command's completion is (xHCI §4.8.3); a TR Dequeue Pointer is
//! defined only while its endpoint is Halted or Stopped (Table 6-10).
//!
//! The triggers, each copying what it names:
//!
//! - the completion of Address Device and Evaluate Context: the slot and the
//!   Default Control Endpoint; of Configure Endpoint: the slot and each context
//!   added or dropped, or every context to deconfigure; of Stop Endpoint, Reset
//!   Endpoint and Set TR Dequeue Pointer: that endpoint; of Reset Device: every
//!   context; of Disable Slot: the slot;
//! - a Transfer Event reporting an error that halts its endpoint: that
//!   endpoint, once the controller has written its EP State;
//! - a Transfer Event of an endpoint the guest's copy shows Stopped while the
//!   controller's shows Running: a doorbell restarted it, which the controller
//!   writes before any of its Transfer Events (§4.8.3).

use zerocopy::FromBytes;

use super::{
    Census, Cx, Nanos, Phase, State,
    commands::{self, unit},
    events::Fate,
};
use crate::{
    DmaSpace, Iova,
    arena::{Class, CommandId, Quiescence},
    backend::Arena,
    device::Slot,
    layout::{
        CompletionCode, DeviceContextBaseAddressArrayPointer, EndpointContext, EndpointState,
        Ptr16, Ptr64, TransferEventTrb, Trb, TrbView,
    },
    mmio::Half,
    ring::RingMemory,
};

/// Bytes of a Device Context Base Address Array with every entry a
/// controller can have: the scratchpad pointer and 255 slots (xHCI §6.1).
const DCBAA_BYTES: u64 = 256 * 8;

/// How long a copy waits for the controller to write EP State at most.
const DEFERRED_LIMIT: Nanos = 100_000_000;

/// Bytes of the largest context: 64 (xHCI §6.2.1, CSZ).
const LARGEST_CONTEXT: usize = 64;

/// Whether a Transfer Event with `code` reports an error that halts its
/// endpoint, or puts it in the Error state.
fn halts(code: CompletionCode) -> bool {
    !matches!(
        code,
        CompletionCode::Success
            | CompletionCode::ShortPacket
            | CompletionCode::Stopped
            | CompletionCode::StoppedLengthInvalid
            | CompletionCode::StoppedShortPacket
            | CompletionCode::RingUnderrun
            | CompletionCode::RingOverrun
            | CompletionCode::MissedServiceError
            | CompletionCode::IsochBufferOverrun
            | CompletionCode::EventRingFullError
            | CompletionCode::Reserved
    )
}

/// The EP State of the Endpoint Context at `at` in `memory`.
fn state_at(memory: &impl DmaSpace, at: Iova) -> Option<EndpointState> {
    let mut bytes = [0; 32];
    memory.read(at, &mut bytes).ok()?;
    let context = EndpointContext::read_from_bytes(&bytes).ok()?;
    context.dword0.endpoint_state().known()
}

impl<A: Arena> State<A> {
    /// The guest writes `value` to `half` of DCBAAP: the controller is given
    /// an array of the layer's own, which it reads instead (xHCI §6.1).
    pub(super) fn write_dcbaap<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        half: Option<Half>,
        value: u64,
    ) {
        let old = self.virt.dcbaap;
        let Some(written) =
            self.virt
                .dcbaap_pair
                .write(old, half, value, self.geometry.addressing_64)
        else {
            return;
        };
        self.virt.dcbaap = written;
        if self.dcbaa.is_none() {
            let Ok(memory) = self.arena.alloc(Class::DeviceContextArray, DCBAA_BYTES) else {
                self.fail_stop(cx);
                return;
            };
            self.dcbaa = Some(memory);
        }
        if let Some(pointer) = self
            .dcbaa
            .as_ref()
            .and_then(|dcbaa| Ptr64::new(dcbaa.iova()))
        {
            cx.hc.set_dcbaap(
                DeviceContextBaseAddressArrayPointer::new()
                    .with_device_context_base_address_array_pointer(pointer),
            );
        }
    }

    /// Copies the contexts `units` names of slot `id` from the controller's
    /// output Device Context to the guest's: one bit per Device Context
    /// Index, the Slot Context at bit 0. Copies waiting for them wait no more.
    pub(crate) fn publish<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, id: u8, units: u32) {
        let stride = self.geometry.context_stride.bytes();
        // An endpoint the layer takes over shows as the guest sees it.
        let views: [_; 32] = core::array::from_fn(|dci| {
            u8::try_from(dci)
                .ok()
                .filter(|&dci| units & unit(dci) != 0)
                .and_then(|dci| self.mouse_view(id, dci))
        });
        let Some(slot) = self.slot_mut(id) else {
            return;
        };
        slot.deferred &= !units;
        let Some(output) = &slot.output else {
            return;
        };
        let length = usize::try_from(stride)
            .unwrap_or(LARGEST_CONTEXT)
            .min(LARGEST_CONTEXT);
        let mut bytes = [0; LARGEST_CONTEXT];
        for dci in 0..32_u8 {
            if units & unit(dci) == 0 {
                continue;
            }
            let offset = u64::from(dci) * stride;
            let (Some(from), Some(to)) = (
                output.shadow.iova().checked_add(offset),
                output.guest.checked_add(offset),
            ) else {
                continue;
            };
            if output.shadow.read(from, &mut bytes[..length]).is_err() {
                continue;
            }
            if let Some(Some((state, cursor))) = views.get(usize::from(dci))
                && let Ok((context, _)) = EndpointContext::mut_from_prefix(&mut bytes[..length])
            {
                context.dword0 = context.dword0.with_endpoint_state((*state).into());
                if let Some(cursor) = cursor {
                    context.tr_dequeue = context
                        .tr_dequeue
                        .with_tr_dequeue_pointer(Ptr16::containing(cursor.at()))
                        .with_dequeue_cycle_state(cursor.ccs());
                }
            }
            // A guest that gave no memory for its context loses the copy, as
            // it would lose the controller's write.
            let _ = cx.guest.write(to, &bytes[..length]);
        }
    }

    /// What `event`, a Transfer Event the controller wrote, comes to: the
    /// guest sees it, after the contexts it makes visible are copied.
    pub(super) fn transfer_event<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, event: Trb) -> Fate {
        let transfer = TransferEventTrb::from_trb(event);
        if let Some(fate) = self.mouse_event(cx, transfer) {
            return fate;
        }
        let (slot, dci) = (transfer.slot_id(), transfer.endpoint_id().get());
        if dci == 1 && !self.ep0_event(cx, slot, transfer) {
            return Fate::Hide;
        }
        let managed = self
            .slot_mut(slot)
            .is_some_and(|record| record.output.is_some());
        if !managed {
            return Fate::Forward(event);
        }
        let halting = transfer.completion_code().known().is_some_and(halts);
        if halting {
            if self.written_halt(slot, dci) {
                self.publish_halt(cx, slot, dci);
            } else if let Some(record) = self.slot_mut(slot) {
                if record.deferred == 0 {
                    record.deferred_since = cx.now;
                }
                record.deferred |= unit(dci);
                Census::count(&cx.shared.census().deferred);
            }
        } else if self.restarted(cx, slot, dci) {
            self.publish(cx, slot, unit(dci));
        }
        Fate::Forward(event)
    }

    /// Whether the controller wrote slot `id`'s endpoint `dci` Halted or in
    /// the Error state.
    fn written_halt(&mut self, id: u8, dci: u8) -> bool {
        let stride = self.geometry.context_stride.bytes();
        let Some(output) = self.slot_mut(id).and_then(|record| record.output.as_ref()) else {
            return false;
        };
        let at = output.shadow.iova().checked_add(u64::from(dci) * stride);
        matches!(
            at.and_then(|at| state_at(&output.shadow, at)),
            Some(EndpointState::Halted | EndpointState::Error)
        )
    }

    /// Whether slot `id`'s endpoint `dci` shows Stopped to the guest while
    /// the controller wrote it Running.
    fn restarted<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, id: u8, dci: u8) -> bool {
        let stride = self.geometry.context_stride.bytes();
        let Some(output) = self.slot_mut(id).and_then(|record| record.output.as_ref()) else {
            return false;
        };
        let offset = u64::from(dci) * stride;
        let shadow = output
            .shadow
            .iova()
            .checked_add(offset)
            .and_then(|at| state_at(&output.shadow, at));
        let guest = output
            .guest
            .checked_add(offset)
            .and_then(|at| state_at(cx.guest, at));
        shadow == Some(EndpointState::Running) && guest == Some(EndpointState::Stopped)
    }

    /// Copies slot `id`'s endpoint `dci`, halted; the Default Control
    /// Endpoint's observer starts again where it halted.
    fn publish_halt<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, id: u8, dci: u8) {
        self.publish(cx, id, unit(dci));
        if dci == 1 {
            self.re_seat_from_shadow(cx, id);
        }
    }

    /// Makes the copies that wait for the controller to write EP State, once
    /// it has, or, with `watchdog`, once they have waited too long.
    pub(super) fn copy_deferred<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, watchdog: bool) {
        for index in 0..self.slots.len() {
            let Ok(id) = u8::try_from(index + 1) else {
                continue;
            };
            let (deferred, since) = (self.slots[index].deferred, self.slots[index].deferred_since);
            if deferred == 0 {
                continue;
            }
            let expired = watchdog && cx.now.saturating_sub(since) >= DEFERRED_LIMIT;
            for dci in 0..32_u8 {
                if deferred & unit(dci) != 0 && (expired || self.written_halt(id, dci)) {
                    self.publish_halt(cx, id, dci);
                }
            }
        }
    }

    /// When a waiting copy is made whatever the controller wrote.
    pub(super) fn deferred_deadline(&self) -> Option<Nanos> {
        self.slots
            .iter()
            .filter(|slot| slot.deferred != 0)
            .map(|slot| slot.deferred_since + DEFERRED_LIMIT)
            .min()
    }

    /// The guest disabled slot `id` with command number `number`, which
    /// completed: the controller no longer reaches its output Device Context
    /// (xHCI §4.6.4), which is reclaimed, and the slot is forgotten.
    pub(super) fn release_slot<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, id: u8, number: u64) {
        let until = Quiescence::Completed(CommandId::new(number));
        self.release_mice(cx, id, commands::ALL_UNITS, until);
        self.forget_mice(cx, id);
        self.controls.forget(id);
        if let Some(dcbaa) = &self.dcbaa
            && let Some(at) = dcbaa.iova().checked_add(8 * u64::from(id))
        {
            let _ = dcbaa.write(at, &[0; 8]);
        }
        let Some(slot) = self.slot_mut(id) else {
            return;
        };
        let output = core::mem::replace(slot, Slot::new()).output;
        if let Some(output) = output {
            let until = Quiescence::Completed(CommandId::new(number));
            self.arena.retire(output.shadow, until);
            self.arena.reclaim(until);
        }
        for dci in 0..32 {
            cx.shared.watch(id, dci, false);
        }
    }

    /// The guest sets Run/Stop: the controller is given the guest's
    /// scratchpad array, which it uses once running (xHCI §4.20), and every
    /// Event Ring the guest programmed has a shadow.
    pub(super) fn reconcile<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) {
        if let Some(dcbaa) = &self.dcbaa {
            let mut entry = [0; 8];
            if cx
                .guest
                .read(Iova::new(self.virt.dcbaap), &mut entry)
                .is_ok()
            {
                let _ = dcbaa.write(dcbaa.iova(), &entry);
            }
        }
        self.build_missing_shadows(cx);
    }

    /// The guest started the controller without having given the layer its
    /// command ring: the controller is handed back as the guest programmed
    /// it, and passed through until the guest resets it.
    pub(super) fn enter_legacy<G>(&mut self, cx: &Cx<'_, G>) {
        Census::count(&cx.shared.census().legacy);
        log::info!(
            "xhci: the guest started the controller without programming it; passing it through"
        );
        cx.hc
            .set_dcbaap(DeviceContextBaseAddressArrayPointer::from_bits(
                self.virt.dcbaap,
            ));
        self.give_back_interrupters(cx);
        self.tear_down(cx, Quiescence::Halted);
        self.arena.reclaim(Quiescence::Halted);
        cx.shared.watch_none();
        self.set_phase(cx, Phase::Legacy);
    }
}
