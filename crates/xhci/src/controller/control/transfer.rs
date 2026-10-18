//! Snapshots of queued control transfers and their completion progress.
//!
//! A snapshot survives early events and endpoint stops. Only bytes proven
//! transferred are observed or patched, and a serial byte is patched once.
//! Capacity or DMA failures are returned to the controller to stop forwarding.

#[cfg(test)]
mod tests;

use alloc::boxed::Box;

use heapless::Vec;
use usb::{
    DescriptorRequest, DescriptorType, Direction, Request, SetupPacket, hid::ReportDescriptor,
};

use crate::{
    DmaSpace, Iova,
    device::{Device, Seen},
    layout::{
        CompletionCode, EventDataTrb, NormalTrb, Ptr16, SetupStageTrb, TransferEventTrb, Trb,
        TrbType, TrbView,
    },
    ring::Cursor,
};

/// Snapshotted TRBs per endpoint, including Links and Event Data.
const TRBS: usize = 512;
/// Requests that can share the snapshots.
const REQUESTS: usize = 32;

/// A TRB and whether an event it could produce has passed.
#[derive(Clone, Copy, Debug)]
struct Entry {
    slot: u8,
    at: Iova,
    trb: Trb,
    waiting: bool,
}

/// A request's span in the snapshot and its data progress.
#[derive(Debug)]
struct Transfer {
    slot: u8,
    setup: SetupPacket,
    start: usize,
    end: usize,
    moved: Option<usize>,
    patched: usize,
    finished: bool,
    failed: bool,
}

/// The buffer fields Data Stage and continuation Normal TRBs share.
#[derive(Clone, Copy, Debug)]
struct Buffer {
    /// Where the transfer's bytes live: somewhere in guest memory, or the
    /// bytes themselves where the data is immediate.
    pointer: u64,
    /// How many bytes move through it.
    bytes: usize,
    /// Whether the pointer is the data itself, not where it lives.
    immediate: bool,
}

impl Buffer {
    /// The buffer `trb` moves bytes through, or none for a TRB whose type
    /// carries no data.
    fn of(trb: Trb) -> Option<Self> {
        if !matches!(
            trb.trb_type().known(),
            Some(TrbType::DataStage | TrbType::Normal)
        ) {
            return None;
        }
        let buffer = NormalTrb::from_trb(trb);
        Some(Self {
            pointer: buffer.data_buffer_pointer(),
            bytes: usize::try_from(buffer.trb_transfer_length().get()).unwrap_or(0),
            immediate: buffer.immediate_data(),
        })
    }
}

/// One buffer within a request's payload: where its bytes live and how far
/// into the payload they lie.
#[derive(Clone, Copy, Debug)]
struct Span {
    pointer: u64,
    /// Bytes of the payload before this buffer's.
    offset: usize,
    /// Bytes this buffer holds.
    bytes: usize,
    /// Whether the pointer is the data itself, not where it lives.
    immediate: bool,
}

/// Why forwarding a control completion is unsafe.
#[derive(Clone, Copy, Debug)]
pub(super) enum Error {
    /// A snapshot or response could not be read or written.
    Memory,
    /// The endpoint exceeded its bounded snapshot capacity.
    Capacity,
    /// A completion or serial descriptor cannot be interpreted.
    Invalid,
}

/// One endpoint's control transfers, retained until their events pass.
#[derive(Debug, Default)]
pub(crate) struct Ep0 {
    cursor: Option<Cursor>,
}

impl Ep0 {
    /// An endpoint with no known dequeue pointer.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Whether this endpoint has been seated.
    pub(super) const fn observing(&self) -> bool {
        self.cursor.is_some()
    }
}

/// Bounded snapshots shared by every endpoint of one controller.
#[derive(Debug)]
pub(crate) struct Transfers {
    entries: Vec<Entry, TRBS>,
    requests: Vec<Transfer, REQUESTS>,
}

impl Transfers {
    /// Empty snapshots allocated once with the controller.
    pub(crate) fn new() -> Box<Self> {
        // Construct the empty backing arrays at compile time so setup does
        // not stack their temporaries on top of the controller's state.
        Box::new(
            const {
                Self {
                    entries: Vec::new(),
                    requests: Vec::new(),
                }
            },
        )
    }

    /// Forgets every snapshot after controller teardown.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.requests.clear();
    }

    /// Forgets a slot whose controller context was released.
    pub(crate) fn forget(&mut self, slot: u8) {
        for owner in (0..self.requests.len()).rev() {
            if self.requests[owner].slot == slot {
                self.remove(owner);
            }
        }
    }

    /// Seats the observer, preserving a partially completed transfer on resume.
    pub(super) fn re_seat(&mut self, slot: u8, ep0: &mut Ep0, at: Ptr16, dcs: bool) {
        let resumes = self.entries.iter().position(|entry| {
            entry.slot == slot
                && entry.at == at.iova()
                && entry.trb.cycle_bit() == dcs
                && entry.trb.trb_type().known() != Some(TrbType::SetupStage)
        });
        if let Some(position) = resumes {
            let partial = self.requests.iter().enumerate().any(|(owner, request)| {
                request.slot == slot
                    && (request.start..request.end).contains(&position)
                    && request.patched > self.before(owner, position)
            });
            let from = position + usize::from(partial);
            // Stop gives the guest ownership of the unconsumed suffix. Keep
            // only the prefix already sanitized and reread the rest when
            // the ring resumes, including any cancelled or replaced TDs.
            for owner in (0..self.requests.len()).rev() {
                if self.requests[owner].slot == slot && self.requests[owner].start >= from {
                    self.remove(owner);
                }
            }
            self.discard(slot, from, self.entries.len());
        } else {
            self.forget(slot);
        }
        ep0.cursor = Some(Cursor::new(at, dcs));
    }

    /// Snapshots everything currently handed to the controller.
    pub(super) fn read(
        &mut self,
        guest: &impl DmaSpace,
        slot: u8,
        ep0: &mut Ep0,
    ) -> Result<(), Error> {
        self.release();
        for _ in 0..TRBS {
            let Some(cursor) = &mut ep0.cursor else {
                return Ok(());
            };
            let Some((at, trb)) = cursor.next_with_links(guest).map_err(|_| Error::Memory)? else {
                return Ok(());
            };
            // A stopped endpoint may resume in a TRB already snapshotted.
            if let Some(entry) = self.entries.iter().find(|entry| {
                entry.slot == slot && entry.at == at && entry.trb.cycle_bit() == trb.cycle_bit()
            }) {
                // Rewriting a partially completed TRB would lose which
                // bytes of its buffer were already sanitized.
                if entry.trb != trb {
                    return Err(Error::Invalid);
                }
                continue;
            }
            self.feed(slot, at, trb)?;
        }
        // Reaching the budget must never turn into an unobserved transfer.
        let mut next = ep0.cursor.ok_or(Error::Invalid)?;
        if next
            .next_with_links(guest)
            .map_err(|_| Error::Memory)?
            .is_some()
        {
            return Err(Error::Capacity);
        }
        Ok(())
    }

    /// Adds one snapshot, beginning a request at each Setup Stage.
    fn feed(&mut self, slot: u8, at: Iova, trb: Trb) -> Result<(), Error> {
        let start = self.entries.len();
        if trb.trb_type().known() == Some(TrbType::SetupStage) {
            let setup = SetupStageTrb::from_trb(trb).setup_packet();
            self.requests
                .push(Transfer {
                    slot,
                    setup,
                    start,
                    end: start,
                    moved: None,
                    patched: 0,
                    finished: false,
                    failed: false,
                })
                .map_err(|_| Error::Capacity)?;
        }
        let Some(request) = self
            .requests
            .iter_mut()
            .rfind(|request| request.slot == slot)
        else {
            return Ok(());
        };
        let flags = NormalTrb::from_trb(trb);
        self.entries
            .push(Entry {
                slot,
                at,
                trb,
                waiting: flags.interrupt_on_completion()
                    || (Buffer::of(trb).is_some() && flags.interrupt_on_short_packet()),
            })
            .map_err(|_| Error::Capacity)?;
        request.end = self.entries.len();
        Ok(())
    }

    /// Processes a completion before its event can be published to the guest:
    /// requests the events ahead of it on the interrupter completed are
    /// observed and reported first, then the request this event names.
    pub(super) fn event(
        &mut self,
        guest: &impl DmaSpace,
        event: TransferEventTrb,
        device: &mut Device,
        data: &mut [u8],
        scratch: &mut ReportDescriptor,
    ) -> Result<Vec<Seen, REQUESTS>, Error> {
        let mut seen = Vec::new();
        let Some(position) = self.locate(guest, event)? else {
            return Ok(seen);
        };
        let slot = event.slot_id();
        let owner = self.owning(slot, position)?;
        self.swept(slot, position);
        for earlier in 0..owner {
            if self.requests[earlier].slot == slot && !self.requests[earlier].finished {
                let observed = self.finish(guest, earlier, device, data, scratch)?;
                seen.push(observed).map_err(|_| Error::Capacity)?;
            }
        }
        if self.requests[owner].finished {
            return Ok(seen);
        }
        let code = event.completion_code().known();
        let failed = !matches!(
            code,
            Some(
                CompletionCode::Success
                    | CompletionCode::ShortPacket
                    | CompletionCode::Stopped
                    | CompletionCode::StoppedShortPacket
                    | CompletionCode::StoppedLengthInvalid
            )
        );
        self.requests[owner].failed |= failed;
        let status = self.entries[self.requests[owner].start..=position]
            .iter()
            .any(|entry| {
                entry.slot == self.requests[owner].slot
                    && entry.trb.trb_type().known() == Some(TrbType::StatusStage)
            });
        let moved = self.progress(owner, position, event)?;
        if let Some(moved) = moved
            && (failed
                || matches!(
                    code,
                    Some(CompletionCode::ShortPacket | CompletionCode::StoppedShortPacket)
                ))
        {
            let request = &mut self.requests[owner];
            request.moved = Some(request.moved.map_or(moved, |stale| stale.min(moved)));
        }
        if status && code == Some(CompletionCode::Success) {
            let observed = self.finish(guest, owner, device, data, scratch)?;
            seen.push(observed).map_err(|_| Error::Capacity)?;
        } else {
            let length = moved.unwrap_or_else(|| self.before(owner, position));
            let length = self.requests[owner]
                .moved
                .map_or(length, |limit| length.min(limit));
            self.patch(guest, owner, length, device, data)?;
        }
        Ok(seen)
    }

    /// The snapshot entry `event` completes, if one. Events of none may
    /// stand alone: a stop between TDs names the unconsumed dequeue pointer,
    /// and the completions of the `NoOp` and `Link` TRBs are watched by no
    /// request. Anything else is unverifiable.
    fn locate(
        &self,
        guest: &impl DmaSpace,
        event: TransferEventTrb,
    ) -> Result<Option<usize>, Error> {
        let slot = event.slot_id();
        let event_data = event.event_data();
        let pointer = event.trb_pointer();
        let reached = self.entries.iter().position(|entry| {
            if entry.slot != slot {
                return false;
            }
            if event_data {
                entry.waiting
                    && entry
                        .trb
                        .view::<EventDataTrb>()
                        .is_some_and(|trb| trb.event_data() == pointer)
            } else {
                entry.at.as_u64() == pointer
            }
        });
        if let Some(position) = reached {
            return Ok(Some(position));
        }
        // A stop between TDs names the unconsumed dequeue pointer.
        if event.completion_code().known() == Some(CompletionCode::StoppedLengthInvalid) {
            return Ok(None);
        }
        let harmless = !event_data
            && guest.read_trb(Iova::new(pointer)).is_ok_and(|trb| {
                matches!(trb.trb_type().known(), Some(TrbType::NoOp | TrbType::Link))
            });
        if harmless {
            Ok(None)
        } else {
            Err(Error::Invalid)
        }
    }

    /// The request that the snapshot entry at `position` is a part of.
    fn owning(&self, slot: u8, position: usize) -> Result<usize, Error> {
        self.requests
            .iter()
            .position(|request| {
                request.slot == slot && (request.start..request.end).contains(&position)
            })
            .ok_or(Error::Invalid)
    }

    /// Marks the events of slot `slot`'s transfers that the controller
    /// published ahead of the one at `position` as no longer waiting.
    /// Events on one interrupter are ordered even when other interrupters
    /// are pumped in a different order, so events the snapshot had missed
    /// were skipped long since.
    fn swept(&mut self, slot: u8, position: usize) {
        let target = NormalTrb::from_trb(self.entries[position].trb).interrupter_target();
        for entry in &mut self.entries[..=position] {
            if entry.slot == slot && NormalTrb::from_trb(entry.trb).interrupter_target() == target {
                entry.waiting = false;
            }
        }
    }

    /// Bytes preceding one TRB in its request's data stage.
    fn before(&self, owner: usize, position: usize) -> usize {
        let request = &self.requests[owner];
        self.entries[request.start..position]
            .iter()
            .filter(|entry| entry.slot == request.slot)
            .filter_map(|entry| Buffer::of(entry.trb))
            .map(|buffer| buffer.bytes)
            .sum()
    }

    /// The data prefix this event proves, if it describes data progress.
    fn progress(
        &self,
        owner: usize,
        position: usize,
        event: TransferEventTrb,
    ) -> Result<Option<usize>, Error> {
        let request = &self.requests[owner];
        let residual =
            usize::try_from(event.trb_transfer_length().get()).map_err(|_| Error::Invalid)?;
        if event.event_data() {
            if self.entries[request.start..position].iter().any(|entry| {
                entry.slot == request.slot
                    && entry.trb.trb_type().known() == Some(TrbType::StatusStage)
            }) {
                return Ok(None);
            }
            // EDTLA restarts at each Event Data TRB, not at the request.
            let earlier = (request.start..position).rev().find(|&index| {
                self.entries[index].slot == request.slot
                    && self.entries[index].trb.trb_type().known() == Some(TrbType::EventData)
            });
            let base = earlier.map_or(0, |index| self.before(owner, index));
            return Ok(Some(base + residual));
        }
        let Some(Buffer { bytes: length, .. }) = Buffer::of(self.entries[position].trb) else {
            return Ok(None);
        };
        if event.completion_code().known() == Some(CompletionCode::StoppedLengthInvalid) {
            return Err(Error::Invalid);
        }
        Ok(Some(
            self.before(owner, position) + length.checked_sub(residual).ok_or(Error::Invalid)?,
        ))
    }

    /// Observes and sanitizes a request whose status stage succeeded.
    fn finish(
        &mut self,
        guest: &impl DmaSpace,
        owner: usize,
        device: &mut Device,
        data: &mut [u8],
        scratch: &mut ReportDescriptor,
    ) -> Result<Seen, Error> {
        let request = &self.requests[owner];
        let held = self.before(owner, request.end);
        let length = request
            .moved
            .unwrap_or(held)
            .min(held)
            .min(usize::from(request.setup.w_length.get()));
        let setup = request.setup;
        self.patch(guest, owner, length, device, data)?;
        let length = self.read_data(guest, owner, length, data)?;
        // A device can reuse one string index for its product and serial.
        // Such a product name must be learned only after sanitizing it.
        let observed = if self.requests[owner].failed {
            Seen::Nothing
        } else {
            device.observe(setup, &data[..length], scratch)
        };
        self.requests[owner].finished = true;
        Ok(observed)
    }

    /// Reads the response across every snapshotted data buffer.
    fn read_data(
        &self,
        guest: &impl DmaSpace,
        owner: usize,
        length: usize,
        data: &mut [u8],
    ) -> Result<usize, Error> {
        let request = &self.requests[owner];
        let length = length
            .min(data.len())
            .min(usize::from(request.setup.w_length.get()));
        let mut done = 0;
        for span in self.spans(owner) {
            let take = span.bytes.min(length - done);
            if take == 0 {
                continue;
            }
            if span.immediate {
                if request.setup.bm_request_type.direction() == Direction::In || take > 8 {
                    return Err(Error::Invalid);
                }
                data[done..done + take].copy_from_slice(&span.pointer.to_le_bytes()[..take]);
            } else {
                guest
                    .read(Iova::new(span.pointer), &mut data[done..done + take])
                    .map_err(|_| Error::Memory)?;
            }
            done += take;
        }
        Ok(done)
    }

    /// The data buffers of the request at `owner`, in ring order, each
    /// telling where its bytes live and where they lie within the payload.
    fn spans(&self, owner: usize) -> impl Iterator<Item = Span> + '_ {
        let (start, end, slot) = (
            self.requests[owner].start,
            self.requests[owner].end,
            self.requests[owner].slot,
        );
        self.entries[start..end]
            .iter()
            .filter(move |entry| entry.slot == slot)
            .filter_map(|entry| Buffer::of(entry.trb))
            .scan(0usize, |offset, buffer| {
                let span = Span {
                    pointer: buffer.pointer,
                    offset: *offset,
                    bytes: buffer.bytes,
                    immediate: buffer.immediate,
                };
                *offset += buffer.bytes;
                Some(span)
            })
    }

    /// Replaces only the newly completed payload bytes of a serial descriptor.
    fn patch(
        &mut self,
        guest: &impl DmaSpace,
        owner: usize,
        length: usize,
        device: &Device,
        data: &mut [u8],
    ) -> Result<(), Error> {
        let request = &self.requests[owner];
        let Request::GetDescriptor(DescriptorRequest::String { index, .. }) =
            Request::classify(request.setup)
        else {
            return Ok(());
        };
        if index == 0 {
            return Ok(());
        }
        let descriptor = device.evidence().device().ok_or(Error::Invalid)?;
        if descriptor.i_serial_number != index {
            return Ok(());
        }
        let length = self.read_data(guest, owner, length, data)?;
        if length < 2 {
            return Ok(());
        }
        let declared = usize::from(data[0]);
        if data[1] != DescriptorType::STRING.code() || declared < 2 || !declared.is_multiple_of(2) {
            return Err(Error::Invalid);
        }
        let end = length.min(declared);
        let sanitized = self.requests[owner].patched.max(2).min(end);
        spoof::serial_fragment(
            &mut data[sanitized..end],
            sanitized - 2,
            &config::serial_seed(),
        );
        for span in self.spans(owner) {
            let from = sanitized.max(span.offset);
            let to = end.min(span.offset + span.bytes);
            if from >= to {
                continue;
            }
            if span.immediate {
                return Err(Error::Invalid);
            }
            let within = u64::try_from(from - span.offset).map_err(|_| Error::Invalid)?;
            let Some(at) = Iova::new(span.pointer).checked_add(within) else {
                return Err(Error::Invalid);
            };
            guest
                .write(at, &data[from..to])
                .map_err(|_| Error::Memory)?;
        }
        self.requests[owner].patched = self.requests[owner].patched.max(end);
        Ok(())
    }

    /// Retires completed requests once their potentially outstanding events
    /// pass.
    fn release(&mut self) {
        for owner in (0..self.requests.len()).rev() {
            let request = &self.requests[owner];
            if request.finished
                && self.entries[request.start..request.end]
                    .iter()
                    .all(|entry| entry.slot != request.slot || !entry.waiting)
            {
                self.remove(owner);
            }
        }
    }

    /// Removes one request while keeping interleaved slots' spans valid.
    fn remove(&mut self, owner: usize) {
        let removed = self.requests.remove(owner);
        self.discard(removed.slot, removed.start, removed.end);
    }

    /// Removes a slot's snapshots from a span, rebasing every remaining span.
    fn discard(&mut self, slot: u8, start: usize, end: usize) {
        let discard =
            |index: usize, entry: &Entry| (start..end).contains(&index) && entry.slot == slot;
        for request in &mut self.requests {
            let preceding = |bound: usize| {
                self.entries[..bound]
                    .iter()
                    .enumerate()
                    .filter(|(index, entry)| discard(*index, entry))
                    .count()
            };
            request.start -= preceding(request.start);
            request.end -= preceding(request.end);
        }
        let mut index = 0;
        self.entries.retain(|entry| {
            let keep = !discard(index, entry);
            index += 1;
            keep
        });
    }
}
