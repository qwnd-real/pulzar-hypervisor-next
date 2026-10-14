//! The Transfer Descriptor an endpoint is working on, as the controller keeps
//! it (xHCI §3.2.8, §4.10).
//!
//! A TD is the TRBs chained from its first to the one whose Chain bit is clear.
//! The controller reads them when it starts the TD, and goes on to use what it
//! read: a TRB software changes after that is not seen, which is why software
//! stops an endpoint before it edits the TD in progress (xHCI §4.6.9).

use alloc::vec::Vec;

use usb::SetupPacket;

use crate::layout::{
    DataStageTrb, EventDataTrb, LinkTrb, NormalTrb, SetupStageTrb, Trb, TrbType, TrbView,
};

/// A TRB of a TD, where it was read and where the ring goes after it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Entry {
    /// Where the TRB is.
    pub(super) at: u64,
    /// The TRB.
    pub(super) trb: Trb,
    /// Where the controller goes after this TRB: the next TRB, or a Link TRB's
    /// target.
    pub(super) next: u64,
    /// The Consumer Cycle State for the TRB at `next`.
    pub(super) cycle: bool,
}

/// What a TRB is, as the engine treats it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// A Normal TRB.
    Normal,
    /// A Setup Stage TRB.
    Setup,
    /// A Data Stage TRB.
    Data,
    /// A Status Stage TRB.
    Status,
    /// An Event Data TRB.
    EventData,
    /// A Link TRB.
    Link,
    /// A No-Op TRB.
    NoOp,
    /// Anything else, which a Transfer Ring may not hold.
    Invalid,
}

impl Kind {
    /// The kind of `trb`.
    pub(super) fn of(trb: Trb) -> Self {
        match trb.trb_type().known() {
            Some(TrbType::Normal) => Self::Normal,
            Some(TrbType::SetupStage) => Self::Setup,
            Some(TrbType::DataStage) => Self::Data,
            Some(TrbType::StatusStage) => Self::Status,
            Some(TrbType::EventData) => Self::EventData,
            Some(TrbType::Link) => Self::Link,
            Some(TrbType::NoOp) => Self::NoOp,
            _ => Self::Invalid,
        }
    }

    /// Whether the TRB moves data.
    pub(super) fn moves_data(self) -> bool {
        matches!(self, Self::Normal | Self::Data)
    }
}

/// The flags every Transfer TRB keeps in the same place (xHCI §6.4.1).
#[derive(Clone, Copy, Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the bits of a TRB, as the specification names them"
)]
pub(super) struct Flags {
    /// Chain bit.
    pub(super) chain: bool,
    /// Interrupt On Completion.
    pub(super) ioc: bool,
    /// Interrupt-on Short Packet.
    pub(super) isp: bool,
    /// Block Event Interrupt, where the TRB has one.
    pub(super) bei: bool,
    /// Interrupter Target.
    pub(super) target: u16,
}

impl Flags {
    /// The flags of `trb`.
    pub(super) fn of(trb: Trb) -> Self {
        let normal = NormalTrb::from_trb(trb);
        let kind = Kind::of(trb);
        Self {
            chain: normal.chain_bit(),
            ioc: normal.interrupt_on_completion(),
            isp: kind.moves_data() && normal.interrupt_on_short_packet(),
            bei: matches!(kind, Kind::Normal | Kind::EventData) && normal.block_event_interrupt(),
            target: normal.interrupter_target().get(),
        }
    }
}

/// The bytes a data-moving TRB is to move, and where they are.
#[derive(Clone, Copy, Debug)]
pub(super) struct Buffer {
    /// The TRB Transfer Length.
    pub(super) length: u32,
    /// The Data Buffer Pointer, or with IDT the data itself.
    pub(super) pointer: u64,
    /// Whether the data is in the TRB.
    pub(super) immediate: bool,
}

impl Buffer {
    /// The buffer of a Normal or Data Stage TRB.
    pub(super) fn of(trb: Trb) -> Self {
        let normal = NormalTrb::from_trb(trb);
        Self {
            length: normal.trb_transfer_length().get(),
            pointer: normal.data_buffer_pointer(),
            immediate: normal.immediate_data(),
        }
    }
}

/// The Setup Stage TRB `trb`.
pub(super) fn setup(trb: Trb) -> SetupStageTrb {
    SetupStageTrb::from_trb(trb)
}

/// The Data Stage TRB `trb`.
pub(super) fn data(trb: Trb) -> DataStageTrb {
    DataStageTrb::from_trb(trb)
}

/// The Event Data TRB `trb`.
pub(super) fn event_data(trb: Trb) -> EventDataTrb {
    EventDataTrb::from_trb(trb)
}

/// The Link TRB `trb`.
pub(super) fn link(trb: Trb) -> LinkTrb {
    LinkTrb::from_trb(trb)
}

/// A TD in progress.
#[derive(Clone, Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts the controller notes as the TD goes"
)]
pub(super) struct Td {
    /// The TRBs read so far, in order.
    pub(super) entries: Vec<Entry>,
    /// Whether the last of them ends the TD: its Chain bit is clear.
    pub(super) complete: bool,
    /// The TRB being executed.
    pub(super) index: usize,
    /// Bytes of it that were moved.
    pub(super) offset: u32,
    /// Bytes of the whole TD that were moved.
    pub(super) moved: u32,
    /// The Event Data Transfer Length Accumulator: bytes moved since the TD
    /// began or an Event Data TRB reported them (xHCI §4.11.5.2).
    pub(super) edtla: u32,
    /// Whether a Short Packet ended the data of the TD, so that its other TRBs
    /// are only parsed.
    pub(super) short: bool,
    /// Whether the Short Packet belongs to the next data TRB, as the data
    /// ended where this one did.
    pub(super) short_next: bool,
    /// Whether an event reported the Short Packet.
    pub(super) reported: bool,
    /// Whether an Event Data TRB was parsed since the Short Packet.
    pub(super) event_data_seen: bool,
}

impl Td {
    /// Bytes still to move in the data-moving TRBs from the current one on.
    pub(super) fn remaining(&self) -> u32 {
        self.entries
            .iter()
            .enumerate()
            .skip(self.index)
            .filter(|(_, entry)| Kind::of(entry.trb).moves_data())
            .map(|(index, entry)| {
                let length = Buffer::of(entry.trb).length;
                if index == self.index {
                    length.saturating_sub(self.offset)
                } else {
                    length
                }
            })
            .sum()
    }
}

/// A control transfer in progress, between its stages.
#[derive(Clone, Debug, Default)]
pub(super) struct Control {
    /// The request the Setup stage sent.
    pub(super) setup: Option<SetupPacket>,
    /// Whether the request waits for its data, to be sent at the Status stage.
    pub(super) deferred: bool,
    /// What the device answered, for an IN Data stage.
    pub(super) response: Vec<u8>,
    /// What the OUT Data stage sent.
    pub(super) data: Vec<u8>,
}
