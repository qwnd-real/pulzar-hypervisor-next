//! The Default Control Endpoint, observed: the controller runs the guest's own
//! ring, and the layer reads its TRBs to learn which requests the guest made
//! and what the device answered (xHCI §4.11.2.2).
//!
//! TRBs are read at the doorbell, before the controller can fetch them, and
//! at the latest when the event of one passes the event pump: the guest
//! cannot reuse a TRB before it sees its event. Reads never write, and a read
//! that fails leaves the slot unobserved, never the guest's transfer
//! affected.

use usb::SetupPacket;
use zerocopy::FromBytes;

use super::{Census, Cx, State};
use crate::{
    DmaSpace, Iova,
    backend::Arena,
    layout::{
        CompletionCode, DataStageTrb, Doorbell, EndpointId, EventDataTrb, NormalTrb, Ptr16,
        SetupStageTrb, TrDequeuePointer, TransferEventTrb, Trb, TrbType, TrbView,
    },
    mmio::Commit,
    ring::{Cursor, Expect, Expected, RingError, RingMemory},
};

/// TRBs one read takes at most, so that the time it takes is bounded.
const READ_BUDGET: usize = 256;

/// Buffers a request's data stage spreads over at most.
const BUFFERS: usize = 8;

/// A completion of the Default Control Endpoint the observer waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expecting {
    /// An Event Data TRB of the data stage: its event says how many bytes the
    /// stage moved.
    Data,
    /// An Event Data TRB of the status stage: its event completes the
    /// request.
    Status,
}

/// A buffer of a data stage: the TRB that gave it, where it is and how long.
#[derive(Clone, Copy, Debug)]
struct Buffer {
    /// The TRB.
    trb: Iova,
    /// Where the buffer is.
    at: Iova,
    /// Bytes it holds.
    bytes: u32,
}

/// Where a control transfer the guest queued is.
#[derive(Clone, Debug, Default)]
enum Stage {
    /// No transfer, or one the observer gave up on.
    #[default]
    Idle,
    /// The setup stage was read; the data stage, if any, follows.
    Setup(SetupPacket),
    /// The data stage is being read.
    Data(SetupPacket, heapless::Vec<Buffer, BUFFERS>, Option<u32>),
    /// The status stage was read: the TRB at the address given completes the
    /// request.
    Status(
        SetupPacket,
        heapless::Vec<Buffer, BUFFERS>,
        Option<u32>,
        Iova,
    ),
}

/// A request that completed, as far as the observer saw it.
pub(crate) struct Completed {
    /// The setup stage.
    pub(crate) setup: SetupPacket,
    /// The data stage's buffers.
    buffers: heapless::Vec<Buffer, BUFFERS>,
    /// Bytes the data stage moved, where an event said so.
    moved: Option<u32>,
}

impl Completed {
    /// Bytes the data stage moved: what an event said, else everything the
    /// buffers hold, and no more than the request asked for.
    fn length(&self) -> usize {
        let held: u32 = self.buffers.iter().map(|buffer| buffer.bytes).sum();
        let moved = self.moved.unwrap_or(held).min(held);
        usize::try_from(moved.min(u32::from(self.setup.w_length.get()))).unwrap_or(0)
    }

    /// Reads the data the stage moved into `into`, returning how much.
    fn read(&self, guest: &impl DmaSpace, into: &mut [u8]) -> Option<usize> {
        let length = self.length().min(into.len());
        let mut done = 0;
        for buffer in &self.buffers {
            if done == length {
                break;
            }
            let take = usize::try_from(buffer.bytes)
                .unwrap_or(0)
                .min(length - done);
            guest
                .read(buffer.at, into.get_mut(done..done + take)?)
                .ok()?;
            done += take;
        }
        Some(done)
    }
}

/// The observer of one slot's Default Control Endpoint.
#[derive(Debug, Default)]
pub(crate) struct Ep0 {
    /// Where the next TRB of the guest's ring is read from, once known.
    cursor: Option<Cursor>,
    /// The transfer being read.
    stage: Stage,
    /// The Event Data completions waited for.
    expect: Expected<Expecting>,
    /// Whether a read failed: nothing more is read until the cursor is seated
    /// again.
    unobserved: bool,
}

impl Ep0 {
    /// An observer that knows nothing yet.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Restarts at `at`, with Consumer Cycle State `dcs`: what was read ahead
    /// is dropped, the guest being free to rewrite it now (xHCI §4.6.9).
    fn re_seat(&mut self, at: Ptr16, dcs: bool) {
        self.cursor = Some(Cursor::new(at, dcs));
        self.stage = Stage::Idle;
        self.expect.clear();
        self.unobserved = false;
    }

    /// Whether the observer reads the ring.
    const fn observing(&self) -> bool {
        self.cursor.is_some() && !self.unobserved
    }

    /// Reads the TRBs the guest handed over, up to and including the one at
    /// `until` if one is named.
    fn read(&mut self, guest: &impl DmaSpace, until: Option<Iova>) -> Result<(), RingError> {
        for _ in 0..READ_BUDGET {
            let Some(cursor) = &mut self.cursor else {
                return Ok(());
            };
            let Some((at, trb)) = cursor.next(guest)? else {
                return Ok(());
            };
            self.feed(at, trb);
            if Some(at) == until {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Takes the TRB `trb`, which was at `at`, into the transfer being read.
    fn feed(&mut self, at: Iova, trb: Trb) {
        let stage = core::mem::take(&mut self.stage);
        self.stage = match (trb.trb_type().known(), stage) {
            (Some(TrbType::SetupStage), _) => {
                self.expect.clear();
                Stage::Setup(SetupStageTrb::from_trb(trb).setup_packet())
            }
            (Some(TrbType::DataStage), Stage::Setup(setup)) => {
                let data = DataStageTrb::from_trb(trb);
                let mut buffers = heapless::Vec::new();
                push_buffer(
                    &mut buffers,
                    at,
                    data.data_buffer_pointer(),
                    data.trb_transfer_length().get(),
                    data.immediate_data(),
                );
                Stage::Data(setup, buffers, None)
            }
            (Some(TrbType::Normal), Stage::Data(setup, mut buffers, moved)) => {
                let normal = NormalTrb::from_trb(trb);
                push_buffer(
                    &mut buffers,
                    at,
                    normal.data_buffer_pointer(),
                    normal.trb_transfer_length().get(),
                    normal.immediate_data(),
                );
                Stage::Data(setup, buffers, moved)
            }
            (Some(TrbType::EventData), stage) => {
                let data = EventDataTrb::from_trb(trb);
                let status = matches!(stage, Stage::Status(..));
                if data.interrupt_on_completion() {
                    let expecting = if status {
                        Expecting::Status
                    } else {
                        Expecting::Data
                    };
                    let _ = self.expect.push(Expect::Data(data.event_data()), expecting);
                }
                stage
            }
            (Some(TrbType::StatusStage), Stage::Setup(setup)) => {
                Stage::Status(setup, heapless::Vec::new(), None, at)
            }
            (Some(TrbType::StatusStage), Stage::Data(setup, buffers, moved)) => {
                Stage::Status(setup, buffers, moved, at)
            }
            // A No Op TD, or a TRB out of the order a control transfer has:
            // the controller would not take it as part of one either.
            (Some(TrbType::NoOp), stage) => stage,
            _ => Stage::Idle,
        };
    }

    /// The Transfer Event `event` of the endpoint passed: the request it
    /// completes, if it completes one.
    fn event(&mut self, event: TransferEventTrb) -> Option<Completed> {
        let code = event.completion_code().known();
        if event.event_data() {
            match self.expect.fulfil(event) {
                Some(Expecting::Data) => {
                    if let Stage::Data(_, _, moved) | Stage::Status(_, _, moved, _) =
                        &mut self.stage
                    {
                        *moved = Some(event.trb_transfer_length().get());
                    }
                    None
                }
                Some(Expecting::Status) if code == Some(CompletionCode::Success) => self.complete(),
                Some(Expecting::Status) => {
                    self.stage = Stage::Idle;
                    None
                }
                None => None,
            }
        } else {
            let at = event.trb_pointer();
            match code {
                Some(CompletionCode::Success) => match &self.stage {
                    Stage::Status(.., status) if status.as_u64() == at => self.complete(),
                    _ => None,
                },
                Some(CompletionCode::ShortPacket) => {
                    if let Stage::Data(_, buffers, moved) | Stage::Status(_, buffers, moved, _) =
                        &mut self.stage
                    {
                        let mut before = 0;
                        for buffer in buffers.iter() {
                            if buffer.trb.as_u64() == at {
                                let residual = event.trb_transfer_length().get();
                                *moved = Some(before + buffer.bytes.saturating_sub(residual));
                                break;
                            }
                            before += buffer.bytes;
                        }
                    }
                    None
                }
                // A stall or an error on any stage ends the request, which the
                // device did not complete.
                _ => {
                    self.stage = Stage::Idle;
                    self.expect.clear();
                    None
                }
            }
        }
    }

    /// The request being read completed.
    fn complete(&mut self) -> Option<Completed> {
        match core::mem::take(&mut self.stage) {
            Stage::Status(setup, buffers, moved, _) => Some(Completed {
                setup,
                buffers,
                moved,
            }),
            _ => None,
        }
    }
}

/// Adds the buffer a data TRB at `at` gives, of `bytes` at `pointer`, unless
/// its data is in the TRB itself or there are too many.
fn push_buffer(
    buffers: &mut heapless::Vec<Buffer, BUFFERS>,
    at: Iova,
    pointer: u64,
    bytes: u32,
    immediate: bool,
) {
    if !immediate {
        let _ = buffers.push(Buffer {
            trb: at,
            at: Iova::new(pointer),
            bytes,
        });
    }
}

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
            1 => {
                self.observe(cx, slot, None);
                Commit::Hardware
            }
            target => self
                .mouse_doorbell(cx, slot, target)
                .unwrap_or(Commit::Hardware),
        }
    }

    /// Reads slot `slot`'s Default Control Endpoint up to `until`, giving the
    /// slot up as unobserved if that fails.
    fn observe<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, slot: u8, until: Option<Iova>) {
        let Some(record) = self.slot_mut(slot) else {
            return;
        };
        if !record.ep0.observing() {
            return;
        }
        if record.ep0.read(cx.guest, until).is_err() {
            record.ep0.unobserved = true;
            Census::count(&cx.shared.census().unobserved);
            cx.shared.watch(slot, 1, false);
        }
    }

    /// A Transfer Event of slot `slot`'s Default Control Endpoint passes the
    /// pump: the TRBs up to it are read, and a request it completes reaches
    /// the device model.
    pub(super) fn ep0_event<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        slot: u8,
        event: TransferEventTrb,
    ) {
        let until = (!event.event_data()).then(|| Iova::new(event.trb_pointer()));
        self.observe(cx, slot, until);
        let Self {
            slots,
            data,
            scratch,
            ..
        } = self;
        let Some(record) = slots.get_mut(usize::from(slot).wrapping_sub(1)) else {
            return;
        };
        if !record.ep0.observing() {
            return;
        }
        let Some(completed) = record.ep0.event(event) else {
            return;
        };
        let Some(length) = completed.read(cx.guest, data) else {
            return;
        };
        let seen = record
            .device
            .observe(completed.setup, &data[..length], scratch);
        self.seen(cx, slot, seen);
    }

    /// Seats slot `slot`'s observer at `at`, with Consumer Cycle State `dcs`,
    /// and watches its doorbell.
    pub(super) fn re_seat<G>(&mut self, cx: &Cx<'_, G>, slot: u8, at: Ptr16, dcs: bool) {
        let Some(record) = self.slot_mut(slot) else {
            return;
        };
        if record.output.is_none() {
            return;
        }
        record.ep0.re_seat(at, dcs);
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
        let Some(first) = EndpointId::new(1) else {
            return;
        };
        let at = output
            .shadow
            .iova()
            .checked_add(u64::from(first.get()) * stride + 8);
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
    pub(crate) fn candidates(&self, slot: u8) -> heapless::Vec<crate::device::MouseCandidate, 8> {
        self.slots
            .get(usize::from(slot).wrapping_sub(1))
            .map(|record| record.device.candidates())
            .unwrap_or_default()
    }
}
