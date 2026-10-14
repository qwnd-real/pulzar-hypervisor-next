//! The USB mice the hypervisor speaks for, as they travel to and from a tool.
//!
//! Three commands: a list of the mice and what each can report, a batch of
//! movement and button changes to inject into them, and the numbers of the
//! layer that does it.
//!
//! # Names
//!
//! A mouse is named by its place and its generation. The place is stable for
//! as long as the mouse is there; the generation grows every time the place
//! holds another mouse, so a name kept across an unplug and a replug is
//! refused ([`InjectStatus::StaleGeneration`]) rather than misdirected. An
//! event may carry generation 0 to name whatever mouse has the place.
//!
//! # Units
//!
//! Movement along X and Y is in the mouse's own counts, the logical units its
//! report descriptor gives the axes. The wheels are in detents, which the
//! hypervisor multiplies by the mouse's current Resolution Multiplier;
//! [`EventFlags::RAW_COUNTS`] says they are counts already. Button `i` of a
//! set is the Button page's usage `i + 1`.
//!
//! An image built without the layer answers every command with none of the
//! sections present.

use bitflags::bitflags;

use crate::{Dump, Wire, dump::DumpHeader};

/// The most events one injection carries.
pub const MAX_EVENTS: usize = 512;

/// The most mice the hypervisor speaks for at once.
pub const MAX_TARGETS: usize = 16;

/// How many axes a mouse's extents are given for: X, Y, Z, the wheel and the
/// horizontal wheel, in that order.
pub const AXES: usize = 5;

/// How many ways an event can end.
pub const INJECT_STATUSES: usize = InjectStatus::ALL.len();

/// The mice the hypervisor speaks for.
///
/// The answer to [`Command::XHCI_ENUMERATE`](crate::Command::XHCI_ENUMERATE).
#[derive(Debug)]
#[repr(C)]
pub struct XhciList {
    /// What this is, and whether the layer is in the image.
    pub header: DumpHeader<XhciPresent>,
    /// How many of `mice` hold a mouse, which come first.
    pub count: u32,
    /// Zero.
    pub reserved: u32,
    /// The mice.
    pub mice: [MouseRecord; MAX_TARGETS],
}

impl XhciList {
    /// A buffer with nothing in it, which is what a caller passes in.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            header: DumpHeader {
                magic: 0,
                present: XhciPresent::empty(),
                version: 0,
                bytes: 0,
                cpu_index: 0,
                apic_id: 0,
                cpl: 0,
                processors: 0,
            },
            count: 0,
            reserved: 0,
            mice: [MouseRecord::zeroed(); MAX_TARGETS],
        }
    }

    /// The mice the list holds.
    #[must_use]
    pub fn mice(&self) -> &[MouseRecord] {
        let count = usize::try_from(self.count).map_or(MAX_TARGETS, |count| count.min(MAX_TARGETS));
        &self.mice[..count]
    }
}

impl Dump for XhciList {
    type Present = XhciPresent;

    /// `"PULZXLST"`.
    const MAGIC: u64 = u64::from_le_bytes(*b"PULZXLST");

    fn header(&self) -> &DumpHeader<XhciPresent> {
        &self.header
    }
}

impl Wire for XhciList {}

impl Wire for DumpHeader<XhciPresent> {}

/// One mouse, and what its reports can say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct MouseRecord {
    /// The place that names it.
    pub place: u32,
    /// How many mice the place has held, this one included; never 0.
    pub generation: u32,
    /// The controller it is on, by the number the hypervisor bound it with.
    pub controller: u32,
    /// The slot of the device it is part of.
    pub slot: u32,
    /// The number of the interface it is part of.
    pub interface: u32,
    /// What is true of it.
    pub flags: MouseFlags,
    /// The ID its reports start with; meaningful only with
    /// [`MouseFlags::REPORT_ID`].
    pub report_id: u32,
    /// The buttons it can report held, a set of Button page usages.
    pub buttons: u32,
    /// Which of `axes` hold an extent, by bit `n` for axis `n`.
    pub axes_present: u32,
    /// Zero.
    pub reserved: u32,
    /// The logical extents of each axis, where `axes_present` says it has
    /// one.
    pub axes: [AxisExtent; AXES],
    /// The Resolution Multipliers of the vertical and the horizontal wheel.
    pub multipliers: [Fraction; 2],
}

impl MouseRecord {
    /// A record with nothing in it.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            place: 0,
            generation: 0,
            controller: 0,
            slot: 0,
            interface: 0,
            flags: MouseFlags::empty(),
            report_id: 0,
            buttons: 0,
            axes_present: 0,
            reserved: 0,
            axes: [AxisExtent { min: 0, max: 0 }; AXES],
            multipliers: [Fraction {
                numerator: 0,
                denominator: 0,
            }; 2],
        }
    }
}

impl Wire for MouseRecord {}

/// The smallest and the largest value an axis reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct AxisExtent {
    /// The smallest.
    pub min: i32,
    /// The largest.
    pub max: i32,
}

/// A ratio, in lowest terms with a positive denominator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Fraction {
    /// The numerator.
    pub numerator: i64,
    /// The denominator.
    pub denominator: i64,
}

bitflags! {
    /// Which parts of a command's answer hold anything.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct XhciPresent: u64 {
        /// The image has the layer, and its records were read.
        const LAYER = 1 << 0;
    }

    /// What is true of a mouse.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct MouseFlags: u32 {
        /// An endpoint the hypervisor emulates carries its reports now.
        const ATTACHED = 1 << 0;
        /// The guest set its interface to the report protocol; clear, the
        /// boot protocol.
        const REPORT_PROTOCOL = 1 << 1;
        /// Its reports start with an ID.
        const REPORT_ID = 1 << 2;
        /// It has a report in the protocol the guest set, so it takes events.
        const INJECTABLE = 1 << 3;
    }

    /// What an event asks for beyond its movement and buttons.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct EventFlags: u32 {
        /// Every mouse that takes events, whatever the event names.
        const ALL_TARGETS = 1 << 0;
        /// Every button let go, whatever `buttons_clear` says.
        const RELEASE_ALL = 1 << 1;
        /// The wheels' movement is in the mouse's own counts already.
        const RAW_COUNTS = 1 << 2;
    }
}

/// A batch of events to inject, as the caller lays it out.
///
/// The input of [`Command::XHCI_INJECT`](crate::Command::XHCI_INJECT). Only
/// the first `count` events are read, so the caller passes
/// [`InjectBlock::bytes`] of it rather than all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C, align(8))]
pub struct InjectBlock {
    /// How many of `events` are the batch's.
    pub count: u32,
    /// Zero.
    pub flags: u32,
    /// The events, in the order they are applied.
    pub events: [InjectEvent; MAX_EVENTS],
}

impl InjectBlock {
    /// How many bytes come before the first event.
    pub const HEADER_BYTES: usize = core::mem::offset_of!(Self, events);

    /// A batch of no events.
    #[must_use]
    #[expect(
        clippy::large_stack_arrays,
        reason = "the wire form is one contiguous block; a caller boxes it, as the other buffers"
    )]
    pub const fn zeroed() -> Self {
        Self {
            count: 0,
            flags: 0,
            events: [InjectEvent::zeroed(); MAX_EVENTS],
        }
    }

    /// Adds `event` to the batch; hands it back if the batch is full.
    ///
    /// # Errors
    ///
    /// The event, if [`MAX_EVENTS`] are in the batch already.
    pub fn push(&mut self, event: InjectEvent) -> Result<(), InjectEvent> {
        let slot = usize::try_from(self.count)
            .ok()
            .and_then(|index| self.events.get_mut(index))
            .ok_or(event)?;
        *slot = event;
        self.count += 1;
        Ok(())
    }

    /// How many bytes of the block carry the batch: its header and the
    /// events counted.
    #[must_use]
    pub const fn bytes(&self) -> u64 {
        (Self::HEADER_BYTES + self.count as usize * size_of::<InjectEvent>()) as u64
    }
}

impl Wire for InjectBlock {}

impl Wire for InjectEvent {}

/// One change to inject into a mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct InjectEvent {
    /// The place of the mouse it is for.
    pub place: u32,
    /// The generation that place must be of, or 0 for whatever mouse has it.
    pub generation: u32,
    /// Movement along X, in the mouse's counts.
    pub dx: i32,
    /// Movement along Y, in the mouse's counts.
    pub dy: i32,
    /// Movement of the vertical wheel, in detents unless
    /// [`EventFlags::RAW_COUNTS`].
    pub wheel: i32,
    /// Movement of the horizontal wheel, in detents unless
    /// [`EventFlags::RAW_COUNTS`].
    pub hwheel: i32,
    /// Buttons to press, a set of Button page usages.
    pub buttons_set: u32,
    /// Buttons to let go.
    pub buttons_clear: u32,
    /// What else it asks for.
    pub flags: EventFlags,
    /// Zero.
    pub reserved: u32,
}

impl InjectEvent {
    /// The event the bytes of a block hold, in the order the fields are
    /// declared and in the byte order of the processor that reads it.
    #[must_use]
    pub fn from_wire(bytes: &[u8; size_of::<Self>()]) -> Self {
        let mut words = bytes
            .as_chunks::<{ size_of::<u32>() }>()
            .0
            .iter()
            .map(|&word| u32::from_ne_bytes(word));
        let mut next = move || words.next().unwrap_or_default();
        Self {
            place: next(),
            generation: next(),
            dx: next().cast_signed(),
            dy: next().cast_signed(),
            wheel: next().cast_signed(),
            hwheel: next().cast_signed(),
            buttons_set: next(),
            buttons_clear: next(),
            flags: EventFlags::from_bits_retain(next()),
            reserved: next(),
        }
    }

    /// An event that names place 0, any generation, and changes nothing.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            place: 0,
            generation: 0,
            dx: 0,
            dy: 0,
            wheel: 0,
            hwheel: 0,
            buttons_set: 0,
            buttons_clear: 0,
            flags: EventFlags::empty(),
            reserved: 0,
        }
    }
}

/// What became of each event of a batch.
///
/// The answer to [`Command::XHCI_INJECT`](crate::Command::XHCI_INJECT).
#[derive(Debug)]
#[repr(C)]
pub struct InjectResult {
    /// What this is, and whether the layer is in the image.
    pub header: DumpHeader<XhciPresent>,
    /// How many events the batch had, and so how many of `statuses` say
    /// anything.
    pub count: u32,
    /// How many mice the events were queued into, summed over the batch.
    pub queued: u32,
    /// The status of each event, as [`InjectStatus`] encodes it.
    pub statuses: [u8; MAX_EVENTS],
}

impl InjectResult {
    /// A buffer with nothing in it, which is what a caller passes in.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            header: DumpHeader {
                magic: 0,
                present: XhciPresent::empty(),
                version: 0,
                bytes: 0,
                cpu_index: 0,
                apic_id: 0,
                cpl: 0,
                processors: 0,
            },
            count: 0,
            queued: 0,
            statuses: [0; MAX_EVENTS],
        }
    }

    /// What became of each event, in the batch's order; `None` for a status
    /// this build does not define.
    pub fn outcomes(&self) -> impl Iterator<Item = Option<InjectStatus>> + '_ {
        let count = usize::try_from(self.count).map_or(MAX_EVENTS, |count| count.min(MAX_EVENTS));
        self.statuses[..count]
            .iter()
            .map(|&status| InjectStatus::from_byte(status))
    }
}

impl Dump for InjectResult {
    type Present = XhciPresent;

    /// `"PULZXRES"`.
    const MAGIC: u64 = u64::from_le_bytes(*b"PULZXRES");

    fn header(&self) -> &DumpHeader<XhciPresent> {
        &self.header
    }
}

impl Wire for InjectResult {}

/// What became of one event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum InjectStatus {
    /// It was queued.
    Queued = 0,
    /// The mouse that had that name is gone, and another has its place.
    StaleGeneration = 1,
    /// No mouse has that place.
    UnknownTarget = 2,
    /// The mouse's queue had no room for the change of buttons; the movement
    /// was queued.
    QueueFull = 3,
    /// No endpoint the hypervisor emulates carries the mouse's reports now.
    NotAttached = 4,
    /// The mouse has no report in the protocol the guest set.
    NotInjectable = 5,
    /// The event asks for something this interface does not define: a flag
    /// it does not have, or a place no mouse could have.
    BadEvent = 6,
}

impl InjectStatus {
    /// Every status, in the order of the bytes they travel as.
    pub const ALL: [Self; 7] = [
        Self::Queued,
        Self::StaleGeneration,
        Self::UnknownTarget,
        Self::QueueFull,
        Self::NotAttached,
        Self::NotInjectable,
        Self::BadEvent,
    ];

    /// The status a byte names, or `None` for one this build does not
    /// define.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        Some(match byte {
            0 => Self::Queued,
            1 => Self::StaleGeneration,
            2 => Self::UnknownTarget,
            3 => Self::QueueFull,
            4 => Self::NotAttached,
            5 => Self::NotInjectable,
            6 => Self::BadEvent,
            _ => return None,
        })
    }

    /// The byte this status travels as.
    #[must_use]
    pub const fn byte(self) -> u8 {
        self as u8
    }

    /// What to call it in a report.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::StaleGeneration => "the mouse is gone and another has its place",
            Self::UnknownTarget => "no mouse has that place",
            Self::QueueFull => "the mouse's queue is full",
            Self::NotAttached => "no endpoint carries the mouse's reports now",
            Self::NotInjectable => "the mouse has no report in the protocol the guest set",
            Self::BadEvent => "the event asks for something undefined",
        }
    }
}

/// The numbers of the layer that speaks for the mice.
///
/// The answer to [`Command::XHCI_DUMP`](crate::Command::XHCI_DUMP).
#[derive(Debug)]
#[repr(C)]
pub struct XhciDump {
    /// What this is, and whether the layer is in the image.
    pub header: DumpHeader<XhciPresent>,
    /// How many mice the hypervisor can speak for at once.
    pub capacity: u32,
    /// How many it speaks for now.
    pub mice: u32,
    /// How many of those an endpoint carries the reports of.
    pub attached: u32,
    /// How many of those take events.
    pub injectable: u32,
    /// How many events have been injected, on every processor, by what
    /// became of them as [`InjectStatus`] orders them.
    pub injected: [u64; INJECT_STATUSES],
}

impl XhciDump {
    /// A buffer with nothing in it, which is what a caller passes in.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            header: DumpHeader {
                magic: 0,
                present: XhciPresent::empty(),
                version: 0,
                bytes: 0,
                cpu_index: 0,
                apic_id: 0,
                cpl: 0,
                processors: 0,
            },
            capacity: 0,
            mice: 0,
            attached: 0,
            injectable: 0,
            injected: [0; INJECT_STATUSES],
        }
    }
}

impl Dump for XhciDump {
    type Present = XhciPresent;

    /// `"PULZXDMP"`.
    const MAGIC: u64 = u64::from_le_bytes(*b"PULZXDMP");

    fn header(&self) -> &DumpHeader<XhciPresent> {
        &self.header
    }
}

impl Wire for XhciDump {}

/// Every structure is a padding-free run of doublewords and quadwords, which
/// is what makes [`Wire`] sound for it.
const _: () = assert!(
    size_of::<DumpHeader<XhciPresent>>() == 40
        && size_of::<AxisExtent>() == 8
        && size_of::<Fraction>() == 16
        && size_of::<MouseRecord>() == 10 * 4 + AXES * 8 + 2 * 16
        && size_of::<InjectEvent>() == 10 * 4
        && size_of::<XhciList>() == 40 + 8 + MAX_TARGETS * size_of::<MouseRecord>()
        && size_of::<InjectBlock>() == 8 + MAX_EVENTS * size_of::<InjectEvent>()
        && size_of::<InjectResult>() == 40 + 8 + MAX_EVENTS
        && size_of::<XhciDump>() == 40 + 16 + INJECT_STATUSES * 8
        && align_of::<XhciList>() as u64 == crate::ALIGNMENT
        && align_of::<InjectBlock>() as u64 == crate::ALIGNMENT
        && align_of::<InjectResult>() as u64 == crate::ALIGNMENT
        && align_of::<XhciDump>() as u64 == crate::ALIGNMENT,
    "a structure of the mouse interface has changed size, so its fields no longer pack without padding",
);

#[cfg(test)]
mod tests {
    //! Headers a reader can tell from its own zeroes, encodings that round
    //! trip, and the sizes the wire is pinned to.

    use super::{
        EventFlags, InjectBlock, InjectEvent, InjectResult, InjectStatus, MAX_EVENTS, MouseRecord,
        XhciDump, XhciList, XhciPresent,
    };
    use crate::{Dump, DumpHeader, Mismatch, Wire};

    #[test]
    fn a_written_header_is_the_one_this_build_reads() {
        let mut list = XhciList::zeroed();
        assert_eq!(list.validate(), Err(Mismatch::Magic { magic: 0 }));
        list.header = DumpHeader::new::<XhciList>(XhciPresent::LAYER, 0, 0, 3, 1);
        assert_eq!(list.validate(), Ok(()));
        let mut result = InjectResult::zeroed();
        result.header = DumpHeader::new::<InjectResult>(XhciPresent::LAYER, 0, 0, 3, 1);
        assert_eq!(result.validate(), Ok(()));
        let mut dump = XhciDump::zeroed();
        dump.header = DumpHeader::new::<XhciDump>(XhciPresent::LAYER, 0, 0, 3, 1);
        assert_eq!(dump.validate(), Ok(()));
        // A header of one kind is not another's.
        dump.header.magic = XhciList::MAGIC;
        assert_eq!(
            dump.validate(),
            Err(Mismatch::Magic {
                magic: XhciList::MAGIC
            })
        );
    }

    #[test]
    fn wire_sizes_are_pinned() {
        assert_eq!(size_of::<MouseRecord>(), 112);
        assert_eq!(size_of::<InjectEvent>(), 40);
        assert_eq!(size_of::<XhciList>(), 48 + 16 * 112);
        assert_eq!(size_of::<InjectBlock>(), 8 + 512 * 40);
        assert_eq!(size_of::<InjectResult>(), 48 + 512);
        assert_eq!(size_of::<XhciDump>(), 56 + 7 * 8);
        assert_eq!(InjectBlock::HEADER_BYTES, 8);
    }

    #[test]
    fn a_block_carries_only_the_events_pushed() {
        let mut block = InjectBlock::zeroed();
        assert_eq!(block.bytes(), 8);
        for index in 0..MAX_EVENTS {
            let event = InjectEvent {
                dx: i32::try_from(index).unwrap(),
                ..InjectEvent::zeroed()
            };
            assert_eq!(block.push(event), Ok(()));
        }
        assert_eq!(block.bytes(), size_of::<InjectBlock>() as u64);
        let overflow = InjectEvent::zeroed();
        assert_eq!(block.push(overflow), Err(overflow));
        assert_eq!(block.events[MAX_EVENTS - 1].dx, 511);
    }

    #[test]
    fn an_event_is_read_back_from_the_bytes_it_travels_as() {
        let event = InjectEvent {
            place: 3,
            generation: 9,
            dx: -5,
            dy: 7,
            wheel: -1,
            hwheel: 2,
            buttons_set: 0b101,
            buttons_clear: 0b10,
            flags: EventFlags::RAW_COUNTS | EventFlags::RELEASE_ALL,
            reserved: 0,
        };
        assert_eq!(
            InjectEvent::from_wire(event.wire().try_into().unwrap()),
            event
        );
        let unknown = InjectEvent {
            flags: EventFlags::from_bits_retain(1 << 31),
            ..event
        };
        let read = InjectEvent::from_wire(unknown.wire().try_into().unwrap());
        assert_eq!(read.flags.bits(), 1 << 31);
    }

    #[test]
    fn every_status_round_trips_through_its_byte() {
        for (index, status) in InjectStatus::ALL.into_iter().enumerate() {
            assert_eq!(InjectStatus::from_byte(status.byte()), Some(status));
            assert_eq!(
                usize::from(status.byte()),
                index,
                "the list is in byte order"
            );
            assert!(!status.name().is_empty());
        }
        assert_eq!(InjectStatus::from_byte(u8::MAX), None);
    }

    #[test]
    fn the_outcomes_are_the_events_counted() {
        let mut result = InjectResult::zeroed();
        result.count = 3;
        result.statuses[1] = InjectStatus::QueueFull.byte();
        result.statuses[2] = u8::MAX;
        result.statuses[3] = InjectStatus::NotAttached.byte();
        assert!(result.outcomes().eq([
            Some(InjectStatus::Queued),
            Some(InjectStatus::QueueFull),
            None
        ]));
        result.count = u32::MAX;
        assert_eq!(result.outcomes().count(), MAX_EVENTS);
    }

    #[test]
    fn a_structure_travels_as_exactly_its_own_bytes() {
        assert_eq!(XhciList::zeroed().wire().len(), size_of::<XhciList>());
        assert_eq!(XhciDump::zeroed().wire().len(), size_of::<XhciDump>());
        let mut list = XhciList::zeroed();
        list.count = u32::MAX;
        assert_eq!(list.mice().len(), 16);
    }
}
