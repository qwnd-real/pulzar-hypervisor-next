//! What a report descriptor describes: its collections, its reports, and the
//! fields each report is made of.
//!
//! The model is the parser's output and keeps the descriptor's meaning, not
//! its items: every field has its place in its report, its extents and flags
//! and the usages of its controls resolved to full pages and IDs. Fields keep
//! their place even where their meaning is not taken — a field in a
//! collection the parser must ignore still occupies its bits, or every field
//! after it would be misplaced — and such a field is marked `ignored`.
//!
//! Everything has a fixed capacity, so the model can be filled where nothing
//! may allocate; a descriptor that does not fit is a parse error rather than
//! a model with something silently missing.

use bitfield_struct::bitfield;
use bitflags::bitflags;
use heapless::Vec;

use super::usage::{Usage, UsagePage};
use crate::request::ReportKind;

/// Bytes of a report descriptor the parser reads; a longer one is refused
/// whole. `wDescriptorLength` allows 65535, and 4096 is many times what any
/// mouse sends.
pub const DESCRIPTOR_BYTES: usize = 4096;

/// Collections a model holds.
pub const COLLECTIONS: usize = 256;

/// Collections that may be open inside one another.
pub const NESTING: usize = 16;

/// Reports a model holds, counting each kind of report with each ID as one.
pub const REPORTS: usize = 64;

/// Fields a model holds: one per `Input`, `Output` or `Feature` item that
/// adds bits to a report.
pub const FIELDS: usize = 512;

/// Usage ranges a model holds, for all its fields together.
pub const USAGE_RANGES: usize = 1024;

/// Bytes of data one report may hold, its ID not counted.
pub const REPORT_BYTES: usize = 1024;

/// Bits of data one report may hold.
pub(crate) const REPORT_BITS: u32 = 8192;

const _: () = assert!(REPORT_BITS as usize == 8 * REPORT_BYTES);

/// A parsed report descriptor.
///
/// Fill one with [`parse`](Self::parse). The model is large, so it is filled
/// in place rather than returned: keep one where it can live, rather than on
/// a stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportDescriptor {
    pub(crate) collections: Vec<Collection, COLLECTIONS>,
    pub(crate) reports: Vec<Report, REPORTS>,
    pub(crate) fields: Vec<Field, FIELDS>,
    pub(crate) usages: Vec<UsageRange, USAGE_RANGES>,
    pub(crate) uses_report_ids: bool,
    pub(crate) warnings: Warnings,
}

impl ReportDescriptor {
    /// A model of an empty descriptor.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            collections: Vec::new(),
            reports: Vec::new(),
            fields: Vec::new(),
            usages: Vec::new(),
            uses_report_ids: false,
            warnings: Warnings::empty(),
        }
    }

    /// The collections, in the order the descriptor opens them; a
    /// collection's index is its position here.
    #[must_use]
    pub fn collections(&self) -> &[Collection] {
        &self.collections
    }

    /// The reports, in the order the descriptor first adds to them; a
    /// report's index is its position here.
    #[must_use]
    pub fn reports(&self) -> &[Report] {
        &self.reports
    }

    /// The fields, in the order the descriptor declares them.
    #[must_use]
    pub fn fields(&self) -> &[Field] {
        &self.fields
    }

    /// Whether the descriptor declares report IDs, which prefixes every
    /// report it describes with its ID (HID 1.11 §6.2.2.7).
    #[must_use]
    pub const fn uses_report_ids(&self) -> bool {
        self.uses_report_ids
    }

    /// What the descriptor does that the specification does not allow but
    /// the parser could read past.
    #[must_use]
    pub const fn warnings(&self) -> Warnings {
        self.warnings
    }

    /// The report a field belongs to.
    #[must_use]
    pub fn report(&self, field: &Field) -> &Report {
        &self.reports[usize::from(field.report)]
    }

    /// The usages a field declares, in declaration order.
    #[must_use]
    pub fn usages(&self, field: &Field) -> &[UsageRange] {
        let start = usize::from(field.usages.start);
        &self.usages[start..start + usize::from(field.usages.len)]
    }

    /// The usage of one control of a variable field: the usages declared go
    /// to its controls in order, and when there are fewer of them than
    /// controls the last repeats (HID 1.11 §6.2.2.8). `None` for a field
    /// that declares none, which is padding (§6.2.2.9).
    #[must_use]
    pub fn control_usage(&self, field: &Field, control: u16) -> Option<Usage> {
        let usages = self.usages(field);
        let mut index = u32::from(control);
        for range in usages {
            match range.get(index) {
                Some(usage) => return Some(usage),
                None => index -= range.len(),
            }
        }
        usages.last().map(UsageRange::last)
    }

    /// The usage an array field's value selects: the field's logical minimum
    /// selects its first usage, the next value the next (HID 1.11 §6.2.2.5).
    /// `None` for a value that selects nothing, which means no control is
    /// asserted (§8.3).
    #[must_use]
    pub fn array_usage(&self, field: &Field, value: i64) -> Option<Usage> {
        if !field.logical.contains(value) {
            return None;
        }
        let mut index = u32::try_from(value - i64::from(field.logical.min)).ok()?;
        for range in self.usages(field) {
            match range.get(index) {
                Some(usage) => return Some(usage),
                None => index -= range.len(),
            }
        }
        None
    }

    /// A collection and the collections it lies in, innermost first.
    pub fn lineage(&self, collection: Option<u16>) -> impl Iterator<Item = u16> + '_ {
        core::iter::successors(collection, |&index| {
            self.collections[usize::from(index)].parent
        })
    }

    /// Empties the model, keeping nothing of what it held.
    pub(crate) fn clear(&mut self) {
        *self = Self::new();
    }
}

impl Default for ReportDescriptor {
    fn default() -> Self {
        // Keep the empty backing arrays out of nested runtime constructors.
        const { Self::new() }
    }
}

/// A collection: a group of fields and collections with a meaning of its
/// own (HID 1.11 §6.2.2.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Collection {
    /// What kind of grouping it is.
    pub kind: CollectionKind,
    /// The usage declared for it, if any.
    pub usage: Option<Usage>,
    /// The collection it lies in; `None` for a top-level collection.
    pub parent: Option<u16>,
    /// Whether its meaning is unknown, which makes the parser ignore what it
    /// holds (HID 1.11 §6.2.2.6): its kind is vendor-defined or reserved, its
    /// usage is on a vendor-defined page, or it lies in such a collection.
    pub ignored: bool,
}

/// The kind of a collection: the data of its `Collection` item (HID 1.11
/// §6.2.2.6).
///
/// A newtype rather than an enum, so that a reserved or vendor-defined kind
/// keeps its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CollectionKind(u8);

impl CollectionKind {
    /// Physical: data collected at one geometric point (0x00).
    pub const PHYSICAL: Self = Self(0x00);
    /// Application: a group of controls an application knows as one, such as
    /// a mouse (0x01).
    pub const APPLICATION: Self = Self(0x01);
    /// Logical: data items that belong together (0x02).
    pub const LOGICAL: Self = Self(0x02);
    /// Report: wraps the fields of one report (0x03).
    pub const REPORT: Self = Self(0x03);
    /// Named Array: an array of selector usages (0x04).
    pub const NAMED_ARRAY: Self = Self(0x04);
    /// Usage Switch: modifies the meaning of the usages it holds (0x05).
    pub const USAGE_SWITCH: Self = Self(0x05);
    /// Usage Modifier: modifies the meaning of the usage it holds (0x06).
    pub const USAGE_MODIFIER: Self = Self(0x06);

    /// The kind this code names.
    #[must_use]
    pub const fn new(code: u8) -> Self {
        Self(code)
    }

    /// The kind's code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self.0
    }

    /// Whether HID 1.11 defines the kind: not one of the reserved codes
    /// `0x07` to `0x7F`, nor one of the vendor's, `0x80` to `0xFF`.
    #[must_use]
    pub const fn is_defined(self) -> bool {
        self.0 <= Self::USAGE_MODIFIER.0
    }
}

/// One report: the data a device sends or is sent in one transfer
/// (HID 1.11 §5.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    /// Its report ID; `None` in a descriptor without report IDs.
    pub id: Option<u8>,
    /// Which way it goes.
    pub kind: ReportKind,
    /// Bits of data its fields add up to, its ID not counted.
    pub bits: u16,
}

impl Report {
    /// The report's length on the wire: its ID byte, if it has one, and its
    /// data padded to a whole byte (HID 1.11 §5.6, §8.4).
    #[must_use]
    pub const fn length(&self) -> usize {
        let id = if self.id.is_some() { 1 } else { 0 };
        id + (self.bits as usize).div_ceil(8)
    }
}

/// One field: what one `Input`, `Output` or `Feature` item adds to a report,
/// `count` controls of `size` bits each, back to back (HID 1.11 §5.7, §8.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    /// The index of its report.
    pub report: u8,
    /// Where its first control starts, in bits from the start of the
    /// report's data, after any ID byte.
    pub bit_offset: u16,
    /// Bits of each control: `Report Size`.
    pub size: u16,
    /// Number of controls: `Report Count`.
    pub count: u16,
    /// The logical extents: the values its controls report.
    pub logical: Extent,
    /// The physical extents the logical ones map to, or `None` where the
    /// logical ones stand for themselves: none were declared, or both were
    /// declared zero (HID 1.11 §6.2.2.7).
    pub physical: Option<Extent>,
    /// `Unit`, as declared (HID 1.11 §6.2.2.7).
    pub unit: u32,
    /// `Unit Exponent`: the power of ten the physical extents are in.
    pub unit_exponent: i32,
    /// The data of its main item.
    pub flags: MainFlags,
    /// The innermost collection it lies in; `None` outside every
    /// collection.
    pub collection: Option<u16>,
    /// Whether its meaning is not to be taken: it lies in an ignored
    /// collection, or it is laid out in a way nothing may read as a value
    /// (see [`Warnings`]). It still occupies its bits.
    pub ignored: bool,
    pub(crate) usages: UsageSpan,
}

impl Field {
    /// Where one of its controls starts, in bits from the start of the
    /// report's data.
    #[must_use]
    pub const fn control_offset(&self, control: u16) -> u32 {
        self.bit_offset as u32 + control as u32 * self.size as u32
    }

    /// Bits it occupies.
    #[must_use]
    pub const fn bits(&self) -> u32 {
        self.size as u32 * self.count as u32
    }

    /// Whether its values are two's complement: unless both logical extents
    /// are 0 or greater (HID 1.11 §5.8, §6.2.2.7).
    #[must_use]
    pub const fn is_signed(&self) -> bool {
        self.logical.min < 0 || self.logical.max < 0
    }
}

/// Where a field's usages are among the model's usage ranges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UsageSpan {
    pub(crate) start: u16,
    pub(crate) len: u16,
}

/// A pair of extents, both included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent {
    /// The smallest value.
    pub min: i32,
    /// The largest value.
    pub max: i32,
}

impl Extent {
    /// The extents `min` and `max`.
    #[must_use]
    pub const fn new(min: i32, max: i32) -> Self {
        Self { min, max }
    }

    /// Whether `value` lies within them.
    #[must_use]
    pub const fn contains(self, value: i64) -> bool {
        self.min as i64 <= value && value <= self.max as i64
    }
}

/// A run of usages on one page, `first` to `last`; a single usage is a run
/// of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UsageRange {
    /// The page all of them are on.
    pub page: UsagePage,
    /// The first ID.
    pub first: u16,
    /// The last ID, `first` or greater.
    pub last: u16,
}

impl UsageRange {
    /// The number of usages in the run.
    #[must_use]
    pub const fn len(&self) -> u32 {
        self.last as u32 - self.first as u32 + 1
    }

    /// Always `false`: a run holds at least one usage.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        false
    }

    /// The usage at `index` in the run.
    #[must_use]
    pub fn get(&self, index: u32) -> Option<Usage> {
        (index < self.len())
            .then(|| u16::try_from(u32::from(self.first) + index).ok())
            .flatten()
            .map(|id| Usage::new(self.page, id))
    }

    /// The run's last usage.
    #[must_use]
    pub const fn last(&self) -> Usage {
        Usage::new(self.page, self.last)
    }
}

/// The data of an `Input`, `Output` or `Feature` item: HID 1.11 §6.2.2.5.
///
/// Read-only, as the descriptor declared it. Bits 9 to 31 are reserved.
#[bitfield(u32, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct MainFlags {
    /// Bit 0: Constant (1) or Data (0); a constant field is typically
    /// padding.
    #[bits(1, access = RO)]
    pub constant: bool,
    /// Bit 1: Variable (1), one control per value, or Array (0), values that
    /// each select a usage.
    #[bits(1, access = RO)]
    pub variable: bool,
    /// Bit 2: Relative (1), a change since the last report, or Absolute (0).
    #[bits(1, access = RO)]
    pub relative: bool,
    /// Bit 3: Wrap (1) or No Wrap (0).
    #[bits(1, access = RO)]
    pub wrap: bool,
    /// Bit 4: Nonlinear (1) or Linear (0).
    #[bits(1, access = RO)]
    pub nonlinear: bool,
    /// Bit 5: No Preferred State (1) or Preferred State (0).
    #[bits(1, access = RO)]
    pub no_preferred: bool,
    /// Bit 6: Null State (1), the control may send values outside its
    /// logical extents meaning no value, or No Null Position (0).
    #[bits(1, access = RO)]
    pub null_state: bool,
    /// Bit 7: Volatile (1) or Non Volatile (0); reserved for `Input`.
    #[bits(1, access = RO)]
    pub volatile: bool,
    /// Bit 8: Buffered Bytes (1), a stream of bytes, or Bit Field (0).
    #[bits(1, access = RO)]
    pub buffered_bytes: bool,
    /// Bits 31..9: reserved.
    #[bits(23)]
    __: u32,
}

bitflags! {
    /// What a descriptor does that HID 1.11 does not allow, where the parser
    /// can still read past it. Nothing that carries one of these is taken as
    /// part of a mouse.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Warnings: u16 {
        /// An item of the reserved type, or with a reserved tag, was skipped.
        const RESERVED_ITEM = 0x0001;
        /// A collection declared no usage (HID 1.11 §6.2.2.6 requires one).
        /// It is kept, and is not ignored.
        const UNNAMED_COLLECTION = 0x0002;
        /// A data item lies outside every collection, where only an
        /// application collection may be (HID 1.11 §8.4).
        const ORPHAN_ITEM = 0x0004;
        /// A `Usage Minimum` and `Usage Maximum` were on different pages, or
        /// the maximum was below the minimum; the range was dropped.
        const BAD_USAGE_RANGE = 0x0008;
        /// A `Usage Minimum` or `Usage Maximum` had no partner before the next
        /// one or the main item; it was dropped.
        const UNPAIRED_RANGE = 0x0010;
        /// Only one of a `Usage Minimum` and `Usage Maximum` was an extended
        /// usage (HID 1.11 §6.2.2.8 requires both or neither); the range was
        /// dropped.
        const EXTENDED_MISMATCH = 0x0020;
        /// A `Delimiter` closed no set, opened one inside another, held a
        /// value other than 0 or 1, was left open at a main item, or set
        /// aliases for an application collection or an array (HID 1.11
        /// §6.2.2.8). The first usage of a set was taken.
        const BAD_DELIMITER = 0x0040;
        /// A report without an ID was described in a descriptor that uses
        /// report IDs; its fields are ignored (HID 1.11 §6.2.2.7).
        const UNNUMBERED_BEFORE_NUMBERED = 0x0080;
        /// A data field's controls are wider than 32 bits or span more than
        /// four bytes (HID 1.11 §8.4); the field is ignored.
        const FIELD_TOO_WIDE = 0x0100;
        /// A Buffered Bytes field does not start or end on a byte boundary
        /// (HID 1.11 §6.2.2.5).
        const MISALIGNED_BUFFERED_BYTES = 0x0200;
        /// A data field's logical minimum is greater than its maximum.
        const BAD_LOGICAL_RANGE = 0x0400;
    }
}
