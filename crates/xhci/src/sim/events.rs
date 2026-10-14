//! The Event Ring state machine (xHCI §4.9.4, Figure 4-12).
//!
//! The controller is the producer of an Event Ring and software the consumer.
//! The controller keeps four variables of its own, the Event Ring Enqueue
//! Pointer (EREP), the Producer Cycle State (PCS), the ERST Count and the TRB
//! Count, and reads ERSTSZ and ERDP as software last wrote them each time it
//! has an event to write. An event it may not write yet waits in a queue.

use alloc::{collections::VecDeque, vec::Vec};

use crate::{
    DmaError, DmaSpace, Iova,
    layout::{CompletionCode, EventRingSegmentTableEntry, HostControllerEventTrb, Trb, TrbView},
};

/// Bytes in a TRB, and so the step of the Enqueue Pointer.
const TRB: u64 = 16;

/// Bytes in an Event Ring Segment Table entry.
const ENTRY: u64 = 16;

/// What the controller could not do: the address of the memory it could not
/// reach, or of the table entry it found nonsensical.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Fault(pub(super) u64);

impl From<DmaError> for Fault {
    fn from(error: DmaError) -> Self {
        let (DmaError::NotRam { iova }
        | DmaError::Range { iova, .. }
        | DmaError::Unwritable { iova }
        | DmaError::Unaligned { iova, .. }
        | DmaError::Unreachable { iova, .. }) = error;
        Self(iova.as_u64())
    }
}

/// An event waiting to be written.
#[derive(Clone, Copy, Debug)]
struct Posted {
    /// The TRB, without its Cycle bit.
    trb: Trb,
    /// Whether it is a Non-blocking Event: one that may raise an interrupt
    /// (xHCI §4.17.5).
    interrupts: bool,
    /// The endpoint, as slot and Device Context Index, whose change of state
    /// the event explains and is written after it.
    explains: Option<(u8, u8)>,
}

/// Where the controller is in the ring it fills.
#[derive(Clone, Copy, Debug)]
struct Walk {
    /// The ERST Count: the table entry of the segment it fills.
    count: u16,
    /// The Event Ring Enqueue Pointer.
    enqueue: u64,
    /// The TRB Count: TRBs left in the segment.
    remaining: u16,
    /// The Producer Cycle State.
    cycle: bool,
}

/// An Event Ring's producer.
#[derive(Debug, Default)]
pub(super) struct EventRing {
    /// ERSTBA; zero until software writes it, and the ring is not enabled.
    table: u64,
    /// Where it is, once it has fetched the first table entry.
    walk: Option<Walk>,
    /// Events not written yet.
    queue: VecDeque<Posted>,
    /// Whether it has reported the ring full and waits for software to write
    /// ERDP.
    full: bool,
}

/// What writing events did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Written {
    /// Events written.
    pub(super) events: usize,
    /// Whether one of them was a Non-blocking Event.
    pub(super) interrupts: bool,
    /// The endpoints whose change of state an event written explains.
    pub(super) explained: Vec<(u8, u8)>,
}

impl EventRing {
    /// Software wrote ERSTBA, which starts the state machine over (xHCI
    /// §4.9.4, step 1). The first table entry is fetched when the first event
    /// is written, from memory software had to prepare before this write.
    pub(super) fn restart(&mut self, table: u64) {
        self.table = table;
        self.walk = None;
        self.full = false;
    }

    /// Whether ERSTBA has been written.
    pub(super) fn enabled(&self) -> bool {
        self.table != 0
    }

    /// Queues an event to write; `interrupts` if it is a Non-blocking Event,
    /// and `explains` the endpoint whose change of state it explains.
    pub(super) fn post(&mut self, trb: Trb, interrupts: bool, explains: Option<(u8, u8)>) {
        self.queue.push_back(Posted {
            trb,
            interrupts,
            explains,
        });
    }

    /// Events posted and not written yet.
    pub(super) fn queued(&self) -> usize {
        self.queue.len()
    }

    /// Whether it reported the ring full and still waits for room, which
    /// stops the Transfer and Command Rings.
    pub(super) fn waiting_for_room(&self) -> bool {
        self.full
    }

    /// Software wrote ERDP: the controller waits no longer.
    pub(super) fn dequeue_written(&mut self) {
        self.full = false;
    }

    /// The Event Ring Enqueue Pointer, if it has one yet.
    pub(super) fn enqueue(&self) -> Option<u64> {
        self.walk.map(|walk| walk.enqueue)
    }

    /// Writes the events that wait, for as long as the ring has room, and the
    /// Event Ring Full Error event when it has not. `size` is ERSTSZ and
    /// `dequeue` ERDP's pointer, as software wrote them.
    ///
    /// # Errors
    ///
    /// [`Fault`] if memory cannot be reached.
    pub(super) fn run(
        &mut self,
        memory: &impl DmaSpace,
        size: u16,
        dequeue: u64,
    ) -> Result<Written, Fault> {
        let mut written = Written::default();
        if !self.enabled() {
            return Ok(written);
        }
        while let Some(&event) = self.queue.front() {
            if self.full {
                break;
            }
            let walk = self.walk(memory)?;
            if self.is_full(memory, walk, size, dequeue)? {
                // Event Ring Full (Figure 4-12): the spare slot takes the
                // error event, and the controller waits for ERDP.
                let error = HostControllerEventTrb::typed()
                    .with_completion_code(CompletionCode::EventRingFullError.into());
                self.write(memory, walk, error.into_trb(), size)?;
                self.full = true;
                written.events += 1;
                written.interrupts = true;
                break;
            }
            self.write(memory, walk, event.trb, size)?;
            self.queue.pop_front();
            written.events += 1;
            written.interrupts |= event.interrupts;
            written.explained.extend(event.explains);
        }
        Ok(written)
    }

    /// Where the controller is, fetching the first table entry if it has not
    /// yet (xHCI §4.9.4, steps 2 to 4).
    fn walk(&mut self, memory: &impl DmaSpace) -> Result<Walk, Fault> {
        if let Some(walk) = self.walk {
            return Ok(walk);
        }
        let (enqueue, remaining) = self.entry(memory, 0)?;
        let walk = Walk {
            count: 0,
            enqueue,
            remaining,
            cycle: true,
        };
        self.walk = Some(walk);
        Ok(walk)
    }

    /// The base and the length in TRBs of the segment of table entry `index`.
    fn entry(&self, memory: &impl DmaSpace, index: u16) -> Result<(u64, u16), Fault> {
        let at = self.table + ENTRY * u64::from(index);
        let mut bytes = [0; 16];
        memory.read(Iova::new(at), &mut bytes)?;
        let entry: EventRingSegmentTableEntry = zerocopy::transmute!(bytes);
        let (base, trbs) = (
            entry.ring_segment_base_address().iova().as_u64(),
            entry.ring_segment_size(),
        );
        if trbs == 0 {
            return Err(Fault(at));
        }
        Ok((base, trbs))
    }

    /// The Event Ring Full check (Figure 4-12, right): whether the TRB at the
    /// Enqueue Pointer is the one slot kept spare for the error event.
    fn is_full(
        &self,
        memory: &impl DmaSpace,
        walk: Walk,
        size: u16,
        dequeue: u64,
    ) -> Result<bool, Fault> {
        if walk.remaining > 1 {
            return Ok(walk.enqueue + TRB == dequeue);
        }
        let next = if walk.count + 1 >= size {
            0
        } else {
            walk.count + 1
        };
        Ok(self.entry(memory, next)?.0 == dequeue)
    }

    /// Writes `event` at the Enqueue Pointer with the Producer Cycle State, and
    /// advances the pointer (Figure 4-12, left).
    fn write(
        &mut self,
        memory: &impl DmaSpace,
        mut walk: Walk,
        event: Trb,
        size: u16,
    ) -> Result<(), Fault> {
        memory.publish_trb(Iova::new(walk.enqueue), event.with_cycle_bit(walk.cycle))?;
        walk.enqueue += TRB;
        walk.remaining -= 1;
        if walk.remaining == 0 {
            // ERSTSZ is read now, so a size software wrote while the ring ran
            // takes effect at the end of this segment (xHCI §4.9.4.1, §4.9.4.2).
            walk.count += 1;
            if walk.count >= size {
                walk.count = 0;
                walk.cycle = !walk.cycle;
            }
            (walk.enqueue, walk.remaining) = self.entry(memory, walk.count)?;
        }
        self.walk = Some(walk);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    //! The Event Ring state machine, driven as the controller drives it and
    //! read as software reads it.

    use alloc::vec::Vec;

    use super::super::bench::Bench;
    use crate::layout::{CompletionCode, TransferEventTrb, Trb, TrbView};

    /// An event that says `sequence`.
    fn event(sequence: u64) -> Trb {
        TransferEventTrb::typed()
            .with_trb_pointer(sequence * 16)
            .with_completion_code(CompletionCode::Success.into())
            .into_trb()
    }

    /// The sequence numbers `events` say.
    fn sequences(events: &[Trb]) -> Vec<u64> {
        events
            .iter()
            .map(|event| TransferEventTrb::from_trb(*event).trb_pointer() / 16)
            .collect()
    }

    /// The completion code of `event`.
    fn code(event: Trb) -> Option<CompletionCode> {
        TransferEventTrb::from_trb(event).completion_code().known()
    }

    /// Posts events `from` up to `to` and returns what was read.
    fn post(bench: &Bench, from: u64, to: u64) -> Vec<u64> {
        for sequence in from..to {
            bench.hc.inject_event(0, event(sequence), false);
        }
        sequences(&bench.drain(0))
    }

    #[test]
    fn events_wait_until_the_controller_runs() {
        let bench = Bench::with_events();
        bench.hc.inject_event(0, event(0), false);
        assert_eq!(bench.hc.events_waiting(0), 1);
        assert!(bench.read(0, 10).is_empty());
        // The Event Ring state machine waits for Run/Stop (xHCI §4.9.4,
        // step 5).
        bench.run();
        assert_eq!(bench.hc.events_waiting(0), 0);
        assert_eq!(sequences(&bench.read(0, 10)), [0]);
    }

    #[test]
    fn events_wait_until_the_ring_is_enabled() {
        let bench = Bench::standard();
        bench.run();
        bench.hc.inject_event(0, event(0), false);
        assert_eq!(bench.hc.events_waiting(0), 1);
        // Writing ERSTBA enables the ring; the event follows the next time the
        // controller has a reason to look.
        bench.ring_up(0, &[16]);
        bench.hc.advance(0);
        assert_eq!(sequences(&bench.read(0, 10)), [0]);
    }

    #[test]
    fn the_producer_cycle_state_toggles_when_the_ring_wraps() {
        let bench = Bench::with_events();
        bench.run();
        let mut next = 0;
        while next < 60 {
            assert_eq!(
                post(&bench, next, next + 12),
                (next..next + 12).collect::<Vec<_>>()
            );
            next += 12;
        }
        // The first slot was written on each pass, with the cycle state of
        // that pass: 1, 0, 1, 0. The last pass wrote event 48.
        let first = bench.first_trb(0);
        assert!(!first.cycle_bit());
        assert_eq!(TransferEventTrb::from_trb(first).trb_pointer() / 16, 48);
        assert!(bench.hc.violations().is_empty());
    }

    #[test]
    fn a_ring_of_several_segments_is_filled_in_order() {
        let bench = Bench::standard();
        bench.ring_up(0, &[16, 32, 16]);
        bench.run();
        let mut next = 0;
        for _ in 0..12 {
            assert_eq!(
                post(&bench, next, next + 23),
                (next..next + 23).collect::<Vec<_>>()
            );
            next += 23;
        }
        assert!(bench.hc.violations().is_empty());
    }

    #[test]
    fn a_full_ring_takes_an_event_ring_full_error_in_its_spare_slot() {
        let bench = Bench::with_events();
        bench.run();
        for sequence in 0..20 {
            bench.hc.inject_event(0, event(sequence), false);
        }
        // Fifteen events, and the error in the slot kept for it (xHCI §4.9.4,
        // Figure 4-12); the other five wait, and the rings are stopped.
        let events = bench.read(0, usize::MAX);
        assert_eq!(events.len(), 16);
        assert_eq!(sequences(&events[..15]), (0..15).collect::<Vec<_>>());
        assert_eq!(code(events[15]), Some(CompletionCode::EventRingFullError));
        assert_eq!(bench.hc.events_waiting(0), 5);
        assert!(bench.hc.event_ring_full(0));
        // Software reading everything makes room: the rest follow, and the
        // controller no longer waits.
        bench.acknowledge(0);
        assert!(!bench.hc.event_ring_full(0));
        assert_eq!(sequences(&bench.drain(0)), (15..20).collect::<Vec<_>>());
        assert!(bench.hc.violations().is_empty());
    }

    #[test]
    fn writing_the_dequeue_pointer_after_one_event_fills_the_ring_with_errors() {
        let bench = Bench::with_events();
        bench.run();
        for sequence in 0..20 {
            bench.hc.inject_event(0, event(sequence), false);
        }
        assert_eq!(bench.read(0, 1).len(), 1);
        bench.acknowledge(0);
        // One slot is free, and it is the spare one: the error takes it, and
        // no event progresses (xHCI §4.9.4).
        assert!(bench.hc.event_ring_full(0));
        assert_eq!(bench.hc.events_waiting(0), 5);
        let events = bench.read(0, usize::MAX);
        assert_eq!(events.len(), 15 + 1);
        assert_eq!(code(events[15]), Some(CompletionCode::EventRingFullError));
        assert_eq!(code(events[14]), Some(CompletionCode::EventRingFullError));
    }

    #[test]
    fn the_size_of_a_live_ring_changes_at_the_end_of_a_segment() {
        let bench = Bench::standard();
        bench.ring_up(0, &[16, 16]);
        bench.run();
        let mut next = 0;
        // Posts events until `change` succeeds, as often as software may try.
        let mut until = |change: &dyn Fn() -> bool| {
            for _ in 0..20 {
                if change() {
                    return;
                }
                assert_eq!(
                    post(&bench, next, next + 23),
                    (next..next + 23).collect::<Vec<_>>()
                );
                next += 23;
            }
            panic!("software may not change the ring");
        };
        for round in 0..8_u16 {
            until(&|| bench.grow(0, 16 + round % 3 * 8));
            until(&|| bench.shrink(0));
        }
        until(&|| bench.grow(0, 32));
        until(&|| bench.grow(0, 16) || bench.shrink(0));
        assert!(bench.hc.violations().is_empty());
        assert!(next >= 8 * 23);
    }
}
