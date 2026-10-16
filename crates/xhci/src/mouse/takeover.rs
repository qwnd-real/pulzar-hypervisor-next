//! Taking an endpoint over from the guest: where a Stop Endpoint Command of
//! the layer's own left it, read from the Transfer Event the stop generated,
//! or from the TR Dequeue Pointer the stop wrote where the controller posts
//! no event (xHCI §4.6.9, Table 4-2).
//!
//! An endpoint can change hands only between TDs: a TD the controller has
//! begun on the guest's ring, with data moved, ends there, or the report it
//! carries would be split between two owners. A stop that left a TD in the
//! middle is undone by ringing the endpoint's doorbell, which resumes it
//! where it was, and the takeover is tried again later.
//!
//! # Invariants
//!
//! - A stop is taken to be between TDs only when the event proves it, or —
//!   where the controller posts none — when the TR Dequeue Pointer begins a TD.
//!   Any other doubt, a ring that cannot be walked, makes it one inside a TD.

use crate::{
    DmaSpace, Iova,
    layout::{CompletionCode, NormalTrb, Ptr16, TransferEventTrb},
    mouse::emulate::StopStyle,
    ring::{Cursor, starts_td},
};

/// Where a stop left an endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    /// Between TDs: the guest's next TD begins at the cursor. A stop at a TD
    /// the controller had fetched and moved nothing of also shows how the
    /// controller reports such a stop.
    Between {
        /// Where the guest's ring goes on.
        at: Cursor,
        /// How the controller reported the stop, if the stop shows it.
        style: Option<StopStyle>,
    },
    /// Inside a TD that has moved data, or nowhere the event proves.
    Inside,
}

/// Where the stop left the endpoint on the guest's ring; `dequeue` is the TR
/// Dequeue Pointer and Dequeue Cycle State the controller wrote to the
/// endpoint's context before it completed the command, and `event` the
/// Transfer Event the stop generated, if the controller posted one.
///
/// Stopped - Length Invalid is a stop between TDs, or at a ring with none
/// (Table 4-2), and `dequeue` is where the ring goes on. Stopped at a TRB that
/// begins a TD, with all of the TRB's bytes left, is a stop at a TD fetched
/// that moved nothing: the TD begins there. Anything else — Stopped - Short
/// Packet, a TRB with some of its bytes moved, a TRB in the middle of a TD,
/// an Event Data event — is a stop inside a TD.
///
/// Some controllers post no event at all for a stop. Only `dequeue` says
/// where it left the endpoint then: between TDs where it begins a TD, and
/// inside one — or on a ring that cannot be walked — otherwise.
pub fn classify(
    guest: &impl DmaSpace,
    event: Option<TransferEventTrb>,
    dequeue: Cursor,
) -> Stopped {
    let Some(event) = event else {
        return if starts_td(guest, dequeue.at()).unwrap_or(false) {
            Stopped::Between {
                at: dequeue,
                style: None,
            }
        } else {
            Stopped::Inside
        };
    };
    match event.completion_code().known() {
        Some(CompletionCode::StoppedLengthInvalid) => Stopped::Between {
            at: dequeue,
            style: None,
        },
        Some(CompletionCode::Stopped) if !event.event_data() => {
            let at = Iova::new(event.trb_pointer());
            let untouched = guest.read_trb(at).ok().and_then(|trb| {
                let normal = trb.view::<NormalTrb>()?;
                let whole = normal.trb_transfer_length().get() == event.trb_transfer_length().get();
                whole.then_some(trb.cycle_bit())
            });
            match untouched {
                Some(cycle) if starts_td(guest, at).unwrap_or(false) => Stopped::Between {
                    at: Cursor::new(Ptr16::containing(at), cycle),
                    style: Some(StopStyle::Residual),
                },
                _ => Stopped::Inside,
            }
        }
        _ => Stopped::Inside,
    }
}

#[cfg(test)]
mod tests {
    use super::{Stopped, classify};
    use crate::{
        DmaSpace, Iova,
        iova::TestMemory,
        layout::{
            CompletionCode, LinkTrb, NormalTrb, Ptr16, ResidualLength, TransferEventTrb,
            TransferLength, Trb, TrbView,
        },
        mouse::emulate::StopStyle,
        ring::Cursor,
    };

    const RING: u64 = 0x1_0000;

    fn at(index: u64) -> u64 {
        RING + 16 * index
    }

    fn normal(length: u32, chain: bool) -> Trb {
        NormalTrb::typed()
            .with_trb_transfer_length(TransferLength::new(length).unwrap())
            .with_chain_bit(chain)
            .with_interrupt_on_completion(!chain)
            .into_trb()
            .with_cycle_bit(true)
    }

    /// A ring of a one-TRB TD and a two-TRB TD, closed by a Link TRB.
    fn memory() -> TestMemory {
        let memory = TestMemory::new();
        memory.ram(Iova::new(RING), 0x1000);
        let link = LinkTrb::typed()
            .with_ring_segment_pointer(Ptr16::new(Iova::new(RING)).unwrap())
            .with_toggle_cycle(true)
            .into_trb();
        for (index, trb) in [normal(8, false), normal(8, true), normal(8, false), link]
            .into_iter()
            .enumerate()
        {
            memory
                .publish_trb(Iova::new(at(index as u64)), trb)
                .unwrap();
        }
        memory
    }

    fn stopped(code: CompletionCode, pointer: u64, residual: u32) -> TransferEventTrb {
        TransferEventTrb::typed()
            .with_trb_pointer(pointer)
            .with_trb_transfer_length(ResidualLength::new(residual).unwrap())
            .with_completion_code(code.into())
    }

    fn dequeue() -> Cursor {
        Cursor::new(Ptr16::new(Iova::new(at(1))).unwrap(), true)
    }

    #[test]
    fn length_invalid_is_between_tds_where_the_context_says() {
        let memory = memory();
        let event = stopped(CompletionCode::StoppedLengthInvalid, at(1), 0);
        assert_eq!(
            classify(&memory, Some(event), dequeue()),
            Stopped::Between {
                at: dequeue(),
                style: None
            }
        );
    }

    #[test]
    fn a_stop_at_the_first_trb_of_a_td_with_nothing_moved_is_between_tds() {
        let memory = memory();
        for index in [0, 1] {
            let event = stopped(CompletionCode::Stopped, at(index), 8);
            assert_eq!(
                classify(&memory, Some(event), dequeue()),
                Stopped::Between {
                    at: Cursor::new(Ptr16::new(Iova::new(at(index))).unwrap(), true),
                    style: Some(StopStyle::Residual),
                }
            );
        }
    }

    #[test]
    fn no_event_is_between_tds_where_the_dequeue_begins_one() {
        let memory = memory();
        for index in [0, 1] {
            let at = Cursor::new(Ptr16::new(Iova::new(at(index))).unwrap(), true);
            assert_eq!(
                classify(&memory, None, at),
                Stopped::Between { at, style: None }
            );
        }
    }

    #[test]
    fn a_stop_with_data_moved_or_in_the_middle_of_a_td_is_inside_it() {
        let memory = memory();
        for event in [
            // Some of the TRB's bytes moved.
            stopped(CompletionCode::Stopped, at(0), 3),
            // The second TRB of a TD: the first moved its data.
            stopped(CompletionCode::Stopped, at(2), 8),
            stopped(CompletionCode::StoppedShortPacket, at(0), 1),
            stopped(CompletionCode::Stopped, at(0), 8).with_event_data(true),
            // A TRB the ring does not have.
            stopped(CompletionCode::Stopped, 0x9_0000, 8),
        ] {
            assert_eq!(classify(&memory, Some(event), dequeue()), Stopped::Inside);
        }
    }

    #[test]
    fn no_event_in_the_middle_of_a_td_or_on_an_unwalkable_ring_is_inside() {
        let memory = memory();
        for dequeue in [
            // The second TRB of a two-TRB TD.
            Cursor::new(Ptr16::new(Iova::new(at(2))).unwrap(), true),
            // A place the ring does not have.
            Cursor::new(Ptr16::new(Iova::new(0x9_0000)).unwrap(), true),
        ] {
            assert_eq!(classify(&memory, None, dequeue), Stopped::Inside);
        }
    }
}
