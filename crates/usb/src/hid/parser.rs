//! Reading a report descriptor into its model.
//!
//! One linear pass over the items (HID 1.11 §5.4): global items set state
//! that lasts until changed, and that `Push` and `Pop` save and restore;
//! local items set state for the next main item only; each main item takes
//! the state as it then stands. Usages are resolved when the main item is
//! reached, with the usage page current *then* (§6.2.2.8), so a page declared
//! after a usage but before its main item applies to it.
//!
//! The descriptor comes from a device and is not trusted. Work is bounded by
//! its length, which is capped, and every structure is too; whatever breaks
//! the specification in a way that leaves no sensible reading stops the
//! parse with a [`ParseError`], and the rest is read past and recorded as
//! [`Warnings`].

use heapless::Vec;
use thiserror::Error;

use super::{
    item::{self, Item, ItemData, ItemKind, Items, ShortItem, Truncated},
    model::{
        Collection, CollectionKind, DESCRIPTOR_BYTES, Extent, Field, MainFlags, NESTING,
        REPORT_BITS, Report, ReportDescriptor, UsageRange, UsageSpan, Warnings,
    },
    usage::{Usage, UsagePage},
};
use crate::request::ReportKind;

/// Depth of the stack `Push` saves the global state on.
pub const STACK_DEPTH: usize = 16;

/// Usages and usage ranges one main item may declare.
pub const ITEM_USAGES: usize = 256;

/// The widest control the layer reads as a value (HID 1.11 §8.4: a control
/// may not span more than four bytes).
const CONTROL_BITS: u32 = 32;

/// Controls after which the alignment of a field's controls repeats, since
/// alignment is counted in bits within a byte.
const ALIGNMENTS: u16 = 8;

/// A `Unit Exponent` from 0 to 15 is a code of HID 1.11 §6.2.2.7's table,
/// where 8 to 15 stand for −8 to −1.
const UNIT_EXPONENT_CODES: i32 = 16;

/// Why a report descriptor could not be read to its end.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum ParseError {
    /// The descriptor is longer than the parser reads; nothing of it was.
    #[error("the report descriptor is longer than {DESCRIPTOR_BYTES} bytes")]
    TooLong,
    /// The descriptor ends inside an item.
    #[error(transparent)]
    Truncated(#[from] Truncated),
    /// The descriptor ends with a collection still open.
    #[error("the report descriptor ends inside a collection")]
    UnterminatedCollection,
    /// An `End Collection` closes no collection.
    #[error("an End Collection closes no collection")]
    UnbalancedCollection,
    /// Collections are nested deeper than the parser follows.
    #[error("collections are nested deeper than {NESTING}")]
    TooDeep,
    /// `Push` was used deeper than the parser's stack.
    #[error("Push saves state deeper than {STACK_DEPTH}")]
    StackOverflow,
    /// `Pop` found nothing to restore.
    #[error("Pop restores state that was never pushed")]
    StackUnderflow,
    /// A `Report ID` is 0, which is reserved, or does not fit its one byte
    /// (HID 1.11 §6.2.2.7).
    #[error("a Report ID is 0 or greater than 255")]
    BadReportId,
    /// `Report Size` times `Report Count` does not fit 32 bits.
    #[error("Report Size times Report Count overflows")]
    Overflow,
    /// A report grows past the bytes the parser allows one.
    #[error("a report is longer than the parser allows")]
    ReportTooLong,
    /// More collections than the model holds.
    #[error("more collections than the model holds")]
    TooManyCollections,
    /// More reports than the model holds.
    #[error("more reports than the model holds")]
    TooManyReports,
    /// More fields than the model holds.
    #[error("more fields than the model holds")]
    TooManyFields,
    /// More usages than one main item or the model holds.
    #[error("more usages than the model holds")]
    TooManyUsages,
}

impl ReportDescriptor {
    /// Reads `descriptor` into this model, replacing what it held.
    ///
    /// # Errors
    ///
    /// A [`ParseError`] if the descriptor cannot be read to its end. The
    /// model then holds everything before the item that stopped the parse,
    /// which is consistent but may not describe whole reports.
    pub fn parse(&mut self, descriptor: &[u8]) -> Result<(), ParseError> {
        self.clear();
        if descriptor.len() > DESCRIPTOR_BYTES {
            return Err(ParseError::TooLong);
        }
        let mut parser = Parser::new(self);
        for item in Items::new(descriptor) {
            if let Item::Short(item) = item? {
                parser.item(item)?;
            }
        }
        parser.finish()
    }
}

/// The global item state table (HID 1.11 §6.2.2.7).
#[derive(Clone, Copy, Debug)]
struct Globals {
    page: UsagePage,
    logical: Extent,
    /// Physical extents are undefined until declared.
    physical_min: Option<i32>,
    physical_max: Option<i32>,
    unit_exponent: i32,
    unit: u32,
    size: u32,
    id: Option<u8>,
    count: u32,
}

impl Globals {
    const fn new() -> Self {
        Self {
            page: UsagePage::new(0),
            logical: Extent::new(0, 0),
            physical_min: None,
            physical_max: None,
            unit_exponent: 0,
            unit: 0,
            size: 0,
            id: None,
            count: 0,
        }
    }
}

/// A usage as a local item declares it: an ID on whatever page is current
/// at the main item, or an extended usage with its own page.
#[derive(Clone, Copy, Debug)]
enum Declared {
    Id(u16),
    Extended(Usage),
}

impl Declared {
    const fn new(data: ItemData) -> Self {
        match data {
            ItemData::None => Self::Id(0),
            ItemData::One(bytes) => Self::Id(u8::from_le_bytes(bytes) as u16),
            ItemData::Two(bytes) => Self::Id(u16::from_le_bytes(bytes)),
            ItemData::Four(bytes) => {
                Self::Extended(Usage::from_extended(u32::from_le_bytes(bytes)))
            }
        }
    }

    const fn is_extended(self) -> bool {
        matches!(self, Self::Extended(_))
    }

    const fn resolve(self, page: UsagePage) -> Usage {
        match self {
            Self::Id(id) => Usage::new(page, id),
            Self::Extended(usage) => usage,
        }
    }
}

/// A run of declared usages: one `Usage`, or a `Usage Minimum` and
/// `Usage Maximum` paired.
#[derive(Clone, Copy, Debug)]
struct DeclaredRange {
    first: Declared,
    last: Declared,
}

/// Where the local items are with respect to delimiter sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Delimiter {
    /// Outside any set.
    Closed,
    /// Inside a set, which has or has not yet supplied its usage.
    Open { taken: bool },
}

/// The local item state (HID 1.11 §6.2.2.8), as far as the model uses it.
#[derive(Clone, Debug)]
struct Locals {
    usages: Vec<DeclaredRange, ITEM_USAGES>,
    minimum: Option<Declared>,
    maximum: Option<Declared>,
    delimiter: Delimiter,
    /// Whether a delimiter set was opened for this main item.
    delimited: bool,
}

impl Locals {
    const fn new() -> Self {
        Self {
            usages: Vec::new(),
            minimum: None,
            maximum: None,
            delimiter: Delimiter::Closed,
            delimited: false,
        }
    }
}

/// The parse in progress.
struct Parser<'d> {
    model: &'d mut ReportDescriptor,
    globals: Globals,
    stack: Vec<Globals, STACK_DEPTH>,
    locals: Locals,
    open: Vec<u16, NESTING>,
}

impl<'d> Parser<'d> {
    const fn new(model: &'d mut ReportDescriptor) -> Self {
        Self {
            model,
            globals: Globals::new(),
            stack: Vec::new(),
            locals: Locals::new(),
            open: Vec::new(),
        }
    }

    fn item(&mut self, item: ShortItem) -> Result<(), ParseError> {
        match item.kind {
            ItemKind::Main => {
                let result = self.main(item);
                // Local state lasts until the next main item, whatever it is
                // (HID 1.11 §5.4).
                self.locals = Locals::new();
                result
            }
            ItemKind::Global => self.global(item),
            ItemKind::Local => self.local(item),
            ItemKind::Reserved => {
                self.warn(Warnings::RESERVED_ITEM);
                Ok(())
            }
        }
    }

    fn finish(self) -> Result<(), ParseError> {
        if self.open.is_empty() {
            Ok(())
        } else {
            Err(ParseError::UnterminatedCollection)
        }
    }

    fn main(&mut self, item: ShortItem) -> Result<(), ParseError> {
        match item.tag {
            item::main::INPUT => self.data(ReportKind::Input, item.data),
            item::main::OUTPUT => self.data(ReportKind::Output, item.data),
            item::main::FEATURE => self.data(ReportKind::Feature, item.data),
            item::main::COLLECTION => self.collection(item.data),
            item::main::END_COLLECTION => self
                .open
                .pop()
                .map(drop)
                .ok_or(ParseError::UnbalancedCollection),
            _ => {
                self.warn(Warnings::RESERVED_ITEM);
                Ok(())
            }
        }
    }

    fn global(&mut self, item: ShortItem) -> Result<(), ParseError> {
        let globals = &mut self.globals;
        match item.tag {
            item::global::USAGE_PAGE => globals.page = UsagePage::new(low_half(item.data)),
            item::global::LOGICAL_MINIMUM => globals.logical.min = item.data.signed(),
            item::global::LOGICAL_MAXIMUM => globals.logical.max = item.data.signed(),
            item::global::PHYSICAL_MINIMUM => globals.physical_min = Some(item.data.signed()),
            item::global::PHYSICAL_MAXIMUM => globals.physical_max = Some(item.data.signed()),
            item::global::UNIT_EXPONENT => globals.unit_exponent = unit_exponent(item.data),
            item::global::UNIT => globals.unit = item.data.unsigned(),
            item::global::REPORT_SIZE => globals.size = item.data.unsigned(),
            item::global::REPORT_COUNT => globals.count = item.data.unsigned(),
            item::global::REPORT_ID => return self.report_id(item.data),
            item::global::PUSH => {
                return self
                    .stack
                    .push(self.globals)
                    .map_err(|_| ParseError::StackOverflow);
            }
            item::global::POP => {
                self.globals = self.stack.pop().ok_or(ParseError::StackUnderflow)?;
            }
            _ => self.warn(Warnings::RESERVED_ITEM),
        }
        Ok(())
    }

    fn local(&mut self, item: ShortItem) -> Result<(), ParseError> {
        let declared = Declared::new(item.data);
        match item.tag {
            item::local::USAGE => {
                return self.declare(DeclaredRange {
                    first: declared,
                    last: declared,
                });
            }
            item::local::USAGE_MINIMUM => {
                if self.locals.minimum.replace(declared).is_some() {
                    self.warn(Warnings::UNPAIRED_RANGE);
                }
                return self.pair();
            }
            item::local::USAGE_MAXIMUM => {
                if self.locals.maximum.replace(declared).is_some() {
                    self.warn(Warnings::UNPAIRED_RANGE);
                }
                return self.pair();
            }
            item::local::DELIMITER => self.delimiter(item.data),
            item::local::DESIGNATOR_INDEX
            | item::local::DESIGNATOR_MINIMUM
            | item::local::DESIGNATOR_MAXIMUM
            | item::local::STRING_INDEX
            | item::local::STRING_MINIMUM
            | item::local::STRING_MAXIMUM => {}
            _ => self.warn(Warnings::RESERVED_ITEM),
        }
        Ok(())
    }

    /// An `Input`, `Output` or `Feature` item: adds a field of `Report Count`
    /// controls of `Report Size` bits to the report of the current ID and
    /// this kind (HID 1.11 §6.2.2.5, §8.1).
    fn data(&mut self, kind: ReportKind, data: ItemData) -> Result<(), ParseError> {
        let flags = MainFlags::from_bits(data.unsigned());
        // Delimiters may not set aliases for an array's usages (§6.2.2.8).
        let usages = self.resolve(!flags.variable())?;
        let globals = self.globals;
        let bits = globals
            .size
            .checked_mul(globals.count)
            .ok_or(ParseError::Overflow)?;
        if bits == 0 {
            // No controls: the item's local items applied to it and are gone
            // (§6.2.2.8), and it adds nothing to any report.
            self.model.usages.truncate(usize::from(usages.start));
            return Ok(());
        }
        let report = self.report(kind)?;
        let start = self.model.reports[usize::from(report)].bits;
        let end = u32::from(start)
            .checked_add(bits)
            .filter(|&end| end <= REPORT_BITS)
            .ok_or(ParseError::ReportTooLong)?;
        // Every control has at least one bit, so neither its size nor the
        // count can exceed the report's bits, which fit 16.
        let (Ok(size), Ok(count), Ok(end)) = (
            u16::try_from(globals.size),
            u16::try_from(globals.count),
            u16::try_from(end),
        ) else {
            return Err(ParseError::ReportTooLong);
        };

        let collection = self.open.last().copied();
        if collection.is_none() {
            self.warn(Warnings::ORPHAN_ITEM);
        }
        let mut ignored =
            collection.is_some_and(|index| self.model.collections[usize::from(index)].ignored);
        if self.model.uses_report_ids && globals.id.is_none() {
            self.warn(Warnings::UNNUMBERED_BEFORE_NUMBERED);
            ignored = true;
        }
        if !flags.constant() {
            if too_wide(start, size, count) {
                self.warn(Warnings::FIELD_TOO_WIDE);
                ignored = true;
            }
            if globals.logical.min > globals.logical.max {
                self.warn(Warnings::BAD_LOGICAL_RANGE);
            }
        }
        if flags.buffered_bytes() {
            // A stream of bytes is not a value.
            ignored = true;
            if !start.is_multiple_of(8) || !size.is_multiple_of(8) {
                self.warn(Warnings::MISALIGNED_BUFFERED_BYTES);
            }
        }
        // Physical extents stand for the logical ones while either is
        // undefined or both are zero (§6.2.2.7).
        let physical = match (globals.physical_min, globals.physical_max) {
            (Some(min), Some(max)) if (min, max) != (0, 0) => Some(Extent::new(min, max)),
            _ => None,
        };
        let field = Field {
            report,
            bit_offset: start,
            size,
            count,
            logical: globals.logical,
            physical,
            unit: globals.unit,
            unit_exponent: globals.unit_exponent,
            flags,
            collection,
            ignored,
            usages,
        };
        self.model
            .fields
            .push(field)
            .map_err(|_| ParseError::TooManyFields)?;
        self.model.reports[usize::from(report)].bits = end;
        Ok(())
    }

    /// A `Collection` item: opens a collection named by the first usage
    /// declared for it (HID 1.11 §6.2.2.6).
    fn collection(&mut self, data: ItemData) -> Result<(), ParseError> {
        let [code, ..] = data.unsigned().to_le_bytes();
        let kind = CollectionKind::new(code);
        // Delimiters may not set aliases for an application collection's
        // usage (§6.2.2.8).
        let usages = self.resolve(kind == CollectionKind::APPLICATION)?;
        let start = usize::from(usages.start);
        let usage = (usages.len > 0)
            .then(|| self.model.usages[start].get(0))
            .flatten();
        self.model.usages.truncate(start);
        if usage.is_none() {
            self.warn(Warnings::UNNAMED_COLLECTION);
        }
        let parent = self.open.last().copied();
        let ignored = parent
            .is_some_and(|index| self.model.collections[usize::from(index)].ignored)
            || !kind.is_defined()
            || usage.is_some_and(|usage| usage.page.is_vendor_defined());
        let index = u16::try_from(self.model.collections.len())
            .map_err(|_| ParseError::TooManyCollections)?;
        if self.open.is_full() {
            return Err(ParseError::TooDeep);
        }
        self.model
            .collections
            .push(Collection {
                kind,
                usage,
                parent,
                ignored,
            })
            .map_err(|_| ParseError::TooManyCollections)?;
        self.open.push(index).map_err(|_| ParseError::TooDeep)
    }

    /// A `Report ID` item. The first one makes the descriptor one that uses
    /// report IDs, which no report without one may then be part of
    /// (HID 1.11 §6.2.2.7).
    fn report_id(&mut self, data: ItemData) -> Result<(), ParseError> {
        let id = u8::try_from(data.unsigned())
            .ok()
            .filter(|&id| id != 0)
            .ok_or(ParseError::BadReportId)?;
        self.globals.id = Some(id);
        if !self.model.uses_report_ids {
            self.model.uses_report_ids = true;
            let reports = &self.model.reports;
            let mut unnumbered = false;
            for field in &mut self.model.fields {
                if reports[usize::from(field.report)].id.is_none() {
                    field.ignored = true;
                    unnumbered = true;
                }
            }
            if unnumbered {
                self.warn(Warnings::UNNUMBERED_BEFORE_NUMBERED);
            }
        }
        Ok(())
    }

    /// A `Delimiter` item: 1 opens a set of aliases, 0 closes it
    /// (HID 1.11 §6.2.2.8).
    fn delimiter(&mut self, data: ItemData) {
        let locals = &mut self.locals;
        match (data.unsigned(), locals.delimiter) {
            (1, Delimiter::Closed) => {
                locals.delimiter = Delimiter::Open { taken: false };
                locals.delimited = true;
            }
            (0, Delimiter::Open { .. }) => locals.delimiter = Delimiter::Closed,
            _ => self.warn(Warnings::BAD_DELIMITER),
        }
    }

    /// Completes a usage range once both its ends are declared.
    fn pair(&mut self) -> Result<(), ParseError> {
        let (Some(first), Some(last)) = (self.locals.minimum, self.locals.maximum) else {
            return Ok(());
        };
        self.locals.minimum = None;
        self.locals.maximum = None;
        if first.is_extended() != last.is_extended() {
            self.warn(Warnings::EXTENDED_MISMATCH);
            return Ok(());
        }
        self.declare(DeclaredRange { first, last })
    }

    /// Adds a usage or a range to the next main item's. Inside a delimiter
    /// set only the first counts: the rest are aliases of it, which a parser
    /// may ignore.
    fn declare(&mut self, range: DeclaredRange) -> Result<(), ParseError> {
        let locals = &mut self.locals;
        match locals.delimiter {
            Delimiter::Open { taken: true } => return Ok(()),
            Delimiter::Open { taken: false } => locals.delimiter = Delimiter::Open { taken: true },
            Delimiter::Closed => {}
        }
        locals
            .usages
            .push(range)
            .map_err(|_| ParseError::TooManyUsages)
    }

    /// Resolves the usages declared for the main item being read against the
    /// current usage page, appends them to the model's, and says where they
    /// are. `no_aliases` is whether the main item is one delimiters may not
    /// be used for.
    fn resolve(&mut self, no_aliases: bool) -> Result<UsageSpan, ParseError> {
        let locals = &self.locals;
        let mut warnings = Warnings::empty();
        if locals.minimum.is_some() || locals.maximum.is_some() {
            warnings |= Warnings::UNPAIRED_RANGE;
        }
        if locals.delimiter != Delimiter::Closed || (locals.delimited && no_aliases) {
            warnings |= Warnings::BAD_DELIMITER;
        }
        let page = self.globals.page;
        let usages = &mut self.model.usages;
        let start = usages.len();
        for range in &locals.usages {
            let (first, last) = (range.first.resolve(page), range.last.resolve(page));
            if first.page != last.page || first.id > last.id {
                warnings |= Warnings::BAD_USAGE_RANGE;
                continue;
            }
            usages
                .push(UsageRange {
                    page: first.page,
                    first: first.id,
                    last: last.id,
                })
                .map_err(|_| ParseError::TooManyUsages)?;
        }
        let end = usages.len();
        self.warn(warnings);
        // The model's capacity fits 16 bits, so both do.
        let (Ok(start), Ok(len)) = (u16::try_from(start), u16::try_from(end - start)) else {
            return Err(ParseError::TooManyUsages);
        };
        Ok(UsageSpan { start, len })
    }

    /// The index of the report of the current ID and `kind`, added if this is
    /// its first field.
    fn report(&mut self, kind: ReportKind) -> Result<u8, ParseError> {
        let id = self.globals.id;
        let reports = &mut self.model.reports;
        if let Some(index) = reports
            .iter()
            .position(|report| report.id == id && report.kind == kind)
        {
            return u8::try_from(index).map_err(|_| ParseError::TooManyReports);
        }
        reports
            .push(Report { id, kind, bits: 0 })
            .map_err(|_| ParseError::TooManyReports)?;
        u8::try_from(reports.len() - 1).map_err(|_| ParseError::TooManyReports)
    }

    fn warn(&mut self, warnings: Warnings) {
        self.model.warnings |= warnings;
    }
}

/// The low 16 bits of an item's data, which is all a usage page has.
const fn low_half(data: ItemData) -> u16 {
    let [low, high, ..] = data.unsigned().to_le_bytes();
    u16::from_le_bytes([low, high])
}

/// A `Unit Exponent`. HID 1.11 §6.2.2.7 gives both a table of codes, where 0
/// to 7 are themselves and 8 to 15 stand for −8 to −1, and an example that
/// declares −4 as a plain value; a value from 0 to 15 is read as a code, and
/// anything else as the signed value it is.
const fn unit_exponent(data: ItemData) -> i32 {
    match data.signed() {
        code @ 0..8 => code,
        code @ 8..UNIT_EXPONENT_CODES => code - UNIT_EXPONENT_CODES,
        value => value,
    }
}

/// Whether a field starting at bit `start` has a control wider than the
/// layer reads as a value, or one that spans more than four bytes
/// (HID 1.11 §8.4).
fn too_wide(start: u16, size: u16, count: u16) -> bool {
    let size = u32::from(size);
    size > CONTROL_BITS
        || (0..count.min(ALIGNMENTS)).any(|control| {
            let offset = u32::from(start) + u32::from(control) * size;
            offset % 8 + size > CONTROL_BITS
        })
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use proptest::prelude::*;

    use super::{ITEM_USAGES, ParseError, STACK_DEPTH};
    use crate::{
        hid::{
            COLLECTIONS, Collection, CollectionKind, DESCRIPTOR_BYTES, Extent, FIELDS, NESTING,
            REPORTS, ReportDescriptor, USAGE_RANGES, Usage, UsagePage, Warnings, corpus::*,
            item::Truncated, model::REPORT_BITS,
        },
        request::ReportKind,
    };

    const GD: u16 = 0x01;
    const BUTTON: u16 = 0x09;
    const KEYBOARD: u16 = 0x07;
    const CONSUMER: u16 = 0x0C;
    const DIGITIZERS: u16 = 0x0D;
    const VENDOR: u16 = 0xFF00;

    const ARRAY: u32 = 0x00;
    const CONSTANT: u32 = 0x01;
    const DATA_VAR_ABS: u32 = 0x02;
    const CONST_VAR: u32 = 0x03;
    const DATA_VAR_REL: u32 = 0x06;
    const DATA_VAR_REL_NULL: u32 = 0x46;
    const DATA_VAR_ABS_BUFFERED: u32 = 0x102;

    const BUTTONS_1_3: (u16, u16, u16) = (BUTTON, 1, 3);
    const X: (u16, u16, u16) = (GD, 0x30, 0x30);
    const Y: (u16, u16, u16) = (GD, 0x31, 0x31);
    const WHEEL: (u16, u16, u16) = (GD, 0x38, 0x38);
    const MULTIPLIER: (u16, u16, u16) = (GD, 0x48, 0x48);
    const AC_PAN: (u16, u16, u16) = (CONSUMER, 0x238, 0x238);

    const MOUSE: Option<(u16, u16)> = Some((GD, 0x02));
    const POINTER: Option<(u16, u16)> = Some((GD, 0x01));

    /// A field as a test expects it, its usages as `(page, first, last)`.
    #[derive(Clone, Debug, PartialEq)]
    struct Expected {
        report: u8,
        at: u16,
        size: u16,
        count: u16,
        usages: Vec<(u16, u16, u16)>,
        logical: (i32, i32),
        flags: u32,
        collection: Option<u16>,
        ignored: bool,
    }

    fn field(
        report: u8,
        at: u16,
        size: u16,
        count: u16,
        logical: (i32, i32),
        flags: u32,
        collection: Option<u16>,
    ) -> Expected {
        Expected {
            report,
            at,
            size,
            count,
            usages: Vec::new(),
            logical,
            flags,
            collection,
            ignored: false,
        }
    }

    impl Expected {
        fn usages(mut self, usages: &[(u16, u16, u16)]) -> Self {
            self.usages = usages.to_vec();
            self
        }

        fn ignored(mut self) -> Self {
            self.ignored = true;
            self
        }
    }

    fn collection(
        kind: CollectionKind,
        usage: Option<(u16, u16)>,
        parent: Option<u16>,
    ) -> Collection {
        Collection {
            kind,
            usage: usage.map(|(page, id)| Usage::new(UsagePage::new(page), id)),
            parent,
            ignored: false,
        }
    }

    fn ignored(collection: Collection) -> Collection {
        Collection {
            ignored: true,
            ..collection
        }
    }

    /// Case 1's collections: Mouse, and Pointer inside it.
    fn mouse_collections() -> Vec<Collection> {
        vec![
            collection(CollectionKind::APPLICATION, MOUSE, None),
            collection(CollectionKind::PHYSICAL, POINTER, Some(0)),
        ]
    }

    /// Case 1's buttons and padding, in `collection`.
    fn three_buttons(collection: Option<u16>) -> [Expected; 2] {
        [
            field(0, 0, 1, 3, (0, 1), DATA_VAR_ABS, collection).usages(&[BUTTONS_1_3]),
            field(0, 3, 5, 1, (0, 1), CONSTANT, collection),
        ]
    }

    fn parse(descriptor: &[u8]) -> (ReportDescriptor, Result<(), ParseError>) {
        let mut model = ReportDescriptor::new();
        let result = model.parse(descriptor);
        (model, result)
    }

    fn parsed(descriptor: &[u8]) -> ReportDescriptor {
        let (model, result) = parse(descriptor);
        assert_eq!(result, Ok(()));
        well_formed(&model);
        model
    }

    fn fields(model: &ReportDescriptor) -> Vec<Expected> {
        model
            .fields()
            .iter()
            .map(|field| Expected {
                report: field.report,
                at: field.bit_offset,
                size: field.size,
                count: field.count,
                usages: model
                    .usages(field)
                    .iter()
                    .map(|range| (range.page.code(), range.first, range.last))
                    .collect(),
                logical: (field.logical.min, field.logical.max),
                flags: field.flags.into_bits(),
                collection: field.collection,
                ignored: field.ignored,
            })
            .collect()
    }

    fn reports(model: &ReportDescriptor) -> Vec<(Option<u8>, ReportKind, u16)> {
        model
            .reports()
            .iter()
            .map(|report| (report.id, report.kind, report.bits))
            .collect()
    }

    /// What every model must satisfy, whatever it was parsed from: indices
    /// lead somewhere, ranges are ordered, and each report's fields tile it
    /// in order from bit 0.
    fn well_formed(model: &ReportDescriptor) {
        for (index, collection) in model.collections().iter().enumerate() {
            if let Some(parent) = collection.parent {
                assert!(usize::from(parent) < index);
            }
        }
        let mut cursors = vec![0_u32; model.reports().len()];
        for field in model.fields() {
            let report = usize::from(field.report);
            assert!(report < model.reports().len());
            assert_eq!(u32::from(field.bit_offset), cursors[report]);
            assert!(field.bits() > 0);
            cursors[report] += field.bits();
            if let Some(collection) = field.collection {
                assert!(usize::from(collection) < model.collections().len());
            }
            for range in model.usages(field) {
                assert!(range.first <= range.last);
            }
        }
        for (report, cursor) in model.reports().iter().zip(cursors) {
            assert_eq!(u32::from(report.bits), cursor);
            assert!(cursor <= REPORT_BITS);
        }
    }

    #[test]
    fn case_01_appendix_e10() {
        let model = parsed(C01_APPENDIX_E10);
        assert_eq!(model.collections(), mouse_collections());
        assert_eq!(reports(&model), [(None, ReportKind::Input, 24)]);
        let [buttons, padding] = three_buttons(Some(1));
        assert_eq!(
            fields(&model),
            [
                buttons,
                padding,
                field(0, 8, 8, 2, (-127, 127), DATA_VAR_REL, Some(1)).usages(&[X, Y]),
            ]
        );
        assert!(!model.uses_report_ids());
        assert_eq!(model.warnings(), Warnings::empty());
        assert_eq!(model.reports()[0].length(), 3);
    }

    #[test]
    fn case_02_appendix_b2_is_the_same_mouse() {
        assert_eq!(parsed(C02_APPENDIX_B2), parsed(C01_APPENDIX_E10));
    }

    #[test]
    fn case_03_section_8_5_verbatim() {
        let (model, result) = parse(C03_SECTION_8_5);
        assert_eq!(result, Err(ParseError::UnterminatedCollection));
        well_formed(&model);
        assert!(model.uses_report_ids());
        assert_eq!(reports(&model), [(Some(0x0A), ReportKind::Input, 34)]);
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 8, 2, (-127, 127), DATA_VAR_REL, Some(1)).usages(&[X, Y]),
                field(0, 16, 1, 3, (0, 1), DATA_VAR_ABS, Some(1)).usages(&[BUTTONS_1_3]),
                field(0, 19, 5, 3, (0, 1), CONSTANT, Some(1)),
            ]
        );
        assert_eq!(model.reports()[0].length(), 6);
    }

    #[test]
    fn case_04_wheel() {
        let model = parsed(C04_WHEEL);
        let [buttons, padding] = three_buttons(Some(1));
        assert_eq!(
            fields(&model),
            [
                buttons,
                padding,
                field(0, 8, 8, 3, (-127, 127), DATA_VAR_REL, Some(1)).usages(&[X, Y, WHEEL]),
            ]
        );
        assert_eq!(reports(&model), [(None, ReportKind::Input, 32)]);
    }

    #[test]
    fn case_05_sixteen_bit_axes() {
        let model = parsed(C05_WIDE_AXES);
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 1, 3, (0, 1), DATA_VAR_ABS, Some(1)).usages(&[BUTTONS_1_3]),
                field(0, 3, 5, 1, (0, 1), CONST_VAR, Some(1)),
                field(0, 8, 16, 2, (-32767, 32767), DATA_VAR_REL, Some(1)).usages(&[X, Y]),
                field(0, 40, 8, 1, (-127, 127), DATA_VAR_REL, Some(1)).usages(&[WHEEL]),
            ]
        );
        assert_eq!(reports(&model), [(None, ReportKind::Input, 48)]);
    }

    #[test]
    fn case_06_five_buttons() {
        let model = parsed(C06_FIVE_BUTTONS);
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 1, 5, (0, 1), DATA_VAR_ABS, Some(1)).usages(&[(BUTTON, 1, 5)]),
                field(0, 5, 3, 1, (0, 1), CONSTANT, Some(1)),
                field(0, 8, 8, 2, (-127, 127), DATA_VAR_REL, Some(1)).usages(&[X, Y]),
            ]
        );
    }

    #[test]
    fn case_07_sixteen_buttons() {
        let model = parsed(C07_SIXTEEN_BUTTONS);
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 1, 16, (0, 1), DATA_VAR_ABS, Some(1)).usages(&[(BUTTON, 1, 16)]),
                field(0, 16, 8, 2, (-127, 127), DATA_VAR_REL, Some(1)).usages(&[X, Y]),
            ]
        );
        let buttons = &model.fields()[0];
        assert_eq!(model.control_usage(buttons, 15), Some(Usage::button(16)));
    }

    #[test]
    fn case_08_button_array() {
        let model = parsed(C08_BUTTON_ARRAY);
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 8, 2, (1, 5), ARRAY, Some(1)).usages(&[(BUTTON, 1, 5)]),
                field(0, 16, 8, 2, (-127, 127), DATA_VAR_REL, Some(1)).usages(&[X, Y]),
            ]
        );
        let array = &model.fields()[0];
        assert_eq!(model.array_usage(array, 1), Some(Usage::button(1)));
        assert_eq!(model.array_usage(array, 5), Some(Usage::button(5)));
        assert_eq!(model.array_usage(array, 0), None);
        assert_eq!(model.array_usage(array, 6), None);
    }

    #[test]
    fn case_09_ac_pan() {
        let model = parsed(C09_AC_PAN);
        let [buttons, padding] = three_buttons(Some(1));
        assert_eq!(
            fields(&model),
            [
                buttons,
                padding,
                field(0, 8, 8, 3, (-127, 127), DATA_VAR_REL, Some(1)).usages(&[X, Y, WHEEL]),
                field(0, 32, 8, 1, (-127, 127), DATA_VAR_REL, Some(1)).usages(&[AC_PAN]),
            ]
        );
        assert_eq!(
            model.control_usage(&model.fields()[3], 0),
            Some(Usage::AC_PAN)
        );
    }

    #[test]
    fn case_10_hut_multiplier_verbatim() {
        let model = parsed(C10_HUT_MULTIPLIER);
        assert_eq!(
            model.collections(),
            [collection(CollectionKind::LOGICAL, None, None)]
        );
        assert_eq!(model.warnings(), Warnings::UNNAMED_COLLECTION);
        assert_eq!(
            reports(&model),
            [(None, ReportKind::Feature, 4), (None, ReportKind::Input, 8)]
        );
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 4, 1, (0, 15), DATA_VAR_ABS, Some(0)).usages(&[MULTIPLIER]),
                field(1, 0, 8, 1, (-127, 127), DATA_VAR_REL, Some(0)).usages(&[WHEEL]),
            ]
        );
        // Physical extents are global: the wheel keeps the multiplier's.
        for field in model.fields() {
            assert_eq!(field.physical, Some(Extent::new(1, 16)));
        }
    }

    #[test]
    fn case_11_mouse_and_keyboard() {
        let model = parsed(C11_MOUSE_AND_KEYBOARD);
        let mut collections = mouse_collections();
        collections.push(collection(
            CollectionKind::APPLICATION,
            Some((GD, 0x06)),
            None,
        ));
        assert_eq!(model.collections(), collections);
        assert_eq!(
            reports(&model),
            [
                (Some(1), ReportKind::Input, 24),
                (Some(2), ReportKind::Input, 64)
            ]
        );
        let [buttons, padding] = three_buttons(Some(1));
        assert_eq!(
            fields(&model),
            [
                buttons,
                padding,
                field(0, 8, 8, 2, (-127, 127), DATA_VAR_REL, Some(1)).usages(&[X, Y]),
                field(1, 0, 1, 8, (0, 1), DATA_VAR_ABS, Some(2)).usages(&[(KEYBOARD, 0xE0, 0xE7)]),
                field(1, 8, 8, 1, (0, 1), CONSTANT, Some(2)),
                field(1, 16, 8, 6, (0, 0x65), ARRAY, Some(2)).usages(&[(KEYBOARD, 0, 0x65)]),
            ]
        );
        assert_eq!(model.reports()[0].length(), 4);
        assert_eq!(model.reports()[1].length(), 9);
    }

    #[test]
    fn case_12_vendor_collection_is_ignored_but_its_globals_persist() {
        let model = parsed(C12_VENDOR_BEFORE_MOUSE);
        assert_eq!(
            model.collections(),
            [
                ignored(collection(
                    CollectionKind::APPLICATION,
                    Some((VENDOR, 0x0201)),
                    None
                )),
                collection(CollectionKind::APPLICATION, MOUSE, None),
                collection(CollectionKind::PHYSICAL, POINTER, Some(1)),
            ]
        );
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 8, 4, (-127, 127), DATA_VAR_ABS, Some(0))
                    .usages(&[(VENDOR, 1, 1)])
                    .ignored(),
                field(1, 0, 8, 2, (-127, 127), DATA_VAR_REL, Some(2)).usages(&[X, Y]),
            ]
        );
        assert_eq!(
            reports(&model),
            [
                (Some(2), ReportKind::Input, 32),
                (Some(1), ReportKind::Input, 16)
            ]
        );
    }

    #[test]
    fn case_13_push_and_pop_around_a_unit() {
        let model = parsed(C13_PUSH_POP);
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 8, 2, (-127, 127), DATA_VAR_REL, Some(1)).usages(&[X, Y]),
                field(0, 16, 8, 1, (-127, 127), DATA_VAR_REL, Some(1)).usages(&[WHEEL]),
            ]
        );
        let [axes, wheel] = [model.fields()[0], model.fields()[1]];
        assert_eq!(
            (axes.unit, axes.unit_exponent, axes.physical),
            (0x13, -2, Some(Extent::new(-127, 127)))
        );
        assert_eq!(
            (wheel.unit, wheel.unit_exponent, wheel.physical),
            (0, 0, None)
        );
    }

    #[test]
    fn case_14_usage_page_applies_at_the_main_item() {
        let model = parsed(C14_PAGE_AFTER_USAGE);
        assert_eq!(
            fields(&model),
            [field(0, 0, 8, 2, (-127, 127), DATA_VAR_REL, Some(0)).usages(&[X, Y])]
        );
    }

    #[test]
    fn case_15_extended_usages() {
        let model = parsed(C15_EXTENDED_USAGES);
        assert_eq!(
            model.collections(),
            [collection(CollectionKind::APPLICATION, MOUSE, None)]
        );
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 8, 2, (-127, 127), DATA_VAR_REL, Some(0)).usages(&[X, (0, 0x31, 0x31)]),
                field(0, 16, 1, 3, (0, 1), DATA_VAR_ABS, Some(0)).usages(&[BUTTONS_1_3]),
            ]
        );
    }

    #[test]
    fn case_16_aliases_count_as_their_first_usage() {
        let model = parsed(C16_DELIMITED_ALIASES);
        assert_eq!(
            fields(&model),
            [field(0, 0, 8, 2, (-127, 127), DATA_VAR_REL, Some(0)).usages(&[X, Y])]
        );
        assert_eq!(model.warnings(), Warnings::empty());
    }

    #[test]
    fn case_17_report_ids_reused_per_kind() {
        let model = parsed(C17_REUSED_REPORT_ID);
        assert_eq!(
            reports(&model),
            [
                (Some(1), ReportKind::Input, 16),
                (Some(1), ReportKind::Feature, 8),
                (Some(2), ReportKind::Input, 8),
            ]
        );
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 8, 1, (-127, 127), DATA_VAR_REL, Some(0)).usages(&[X]),
                field(1, 0, 8, 1, (0, 1), DATA_VAR_ABS, Some(0)).usages(&[MULTIPLIER]),
                field(2, 0, 8, 1, (-127, 127), DATA_VAR_REL, Some(0)).usages(&[Y]),
                field(0, 8, 8, 1, (-127, 127), DATA_VAR_REL, Some(0)).usages(&[Y]),
            ]
        );
    }

    #[test]
    fn case_18_twelve_bit_axes() {
        let model = parsed(C18_TWELVE_BIT_AXES);
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 1, 8, (0, 1), DATA_VAR_ABS, Some(1)).usages(&[(BUTTON, 1, 8)]),
                field(0, 8, 12, 2, (-2047, 2047), DATA_VAR_REL, Some(1)).usages(&[X, Y]),
            ]
        );
        assert_eq!(model.fields()[1].control_offset(1), 20);
    }

    #[test]
    fn case_19_every_data_size() {
        let model = parsed(C19_EVERY_DATA_SIZE);
        assert_eq!(
            fields(&model),
            [field(0, 0, 8, 2, (0, 127), DATA_VAR_REL, Some(0)).usages(&[X, Y])]
        );
        assert!(!model.fields()[0].is_signed());
    }

    #[test]
    fn case_20_a_long_item_changes_nothing() {
        assert_eq!(parsed(C20_LONG_ITEM), parsed(C01_APPENDIX_E10));
    }

    #[test]
    fn case_21_an_input_without_data_is_an_array() {
        let model = parsed(C21_EMPTY_INPUT);
        assert_eq!(
            fields(&model),
            [field(0, 0, 8, 1, (1, 3), ARRAY, Some(0)).usages(&[BUTTONS_1_3])]
        );
    }

    #[test]
    fn case_22_unbalanced_end_collection() {
        let (model, result) = parse(C22_UNBALANCED);
        assert_eq!(result, Err(ParseError::UnbalancedCollection));
        assert_eq!(
            model.collections(),
            [collection(CollectionKind::APPLICATION, MOUSE, None)]
        );
    }

    #[test]
    fn case_23_truncated_inside_an_item() {
        let (model, result) = parse(C23_TRUNCATED);
        assert_eq!(result, Err(ParseError::Truncated(Truncated { offset: 18 })));
        assert_eq!(model.collections(), mouse_collections());
        assert!(model.fields().is_empty());
    }

    #[test]
    fn case_24_an_input_of_no_controls_takes_the_usages_before_it() {
        let model = parsed(C24_COUNT_ZERO);
        assert_eq!(
            model.collections(),
            [
                collection(CollectionKind::APPLICATION, MOUSE, None),
                collection(CollectionKind::LOGICAL, None, Some(0)),
            ]
        );
        assert!(model.fields().is_empty());
        assert!(model.reports().is_empty());
        assert_eq!(model.warnings(), Warnings::UNNAMED_COLLECTION);
    }

    #[test]
    fn case_25_inverted_logical_extents() {
        let model = parsed(C25_INVERTED_LOGICAL);
        assert_eq!(
            fields(&model),
            [field(0, 0, 8, 1, (5, 1), DATA_VAR_REL, Some(0)).usages(&[X])]
        );
        assert_eq!(model.warnings(), Warnings::BAD_LOGICAL_RANGE);
    }

    #[test]
    fn case_26_report_id_zero() {
        assert_eq!(parse(C26_REPORT_ID_ZERO).1, Err(ParseError::BadReportId));
        // Nor does a Report ID that needs two bytes fit one.
        let descriptor = [0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x86, 0x00, 0x01, 0xC0];
        assert_eq!(parse(&descriptor).1, Err(ParseError::BadReportId));
    }

    #[test]
    fn case_27_absolute_pointer() {
        let model = parsed(C27_ABSOLUTE_POINTER);
        let [buttons, padding] = three_buttons(Some(1));
        assert_eq!(
            fields(&model),
            [
                buttons,
                padding,
                field(0, 8, 16, 2, (0, 32767), DATA_VAR_ABS, Some(1)).usages(&[X, Y]),
            ]
        );
    }

    #[test]
    fn case_28_digitizer() {
        let model = parsed(C28_DIGITIZER);
        assert_eq!(
            model.collections(),
            [
                collection(CollectionKind::APPLICATION, Some((DIGITIZERS, 0x02)), None),
                collection(CollectionKind::PHYSICAL, Some((DIGITIZERS, 0x20)), Some(0)),
            ]
        );
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 1, 1, (0, 1), DATA_VAR_ABS, Some(1))
                    .usages(&[(DIGITIZERS, 0x42, 0x42)]),
                field(0, 1, 7, 1, (0, 1), CONSTANT, Some(1)),
                field(0, 8, 16, 2, (0, 32767), DATA_VAR_ABS, Some(1)).usages(&[X, Y]),
            ]
        );
    }

    #[test]
    fn case_29_pushes_beyond_the_stack() {
        assert_eq!(parse(&[0xA4; 300]).1, Err(ParseError::StackOverflow));
        let mut balanced = vec![0xA4; STACK_DEPTH];
        balanced.extend([0xB4; STACK_DEPTH]);
        assert_eq!(parse(&balanced).1, Ok(()));
        balanced.push(0xB4);
        assert_eq!(parse(&balanced).1, Err(ParseError::StackUnderflow));
    }

    #[test]
    fn case_31_vendor_collection_inside_the_mouse_keeps_its_bits() {
        let model = parsed(C31_VENDOR_INSIDE_MOUSE);
        let mut collections = mouse_collections();
        collections.push(ignored(collection(
            CollectionKind::LOGICAL,
            Some((VENDOR, 0x01)),
            Some(1),
        )));
        assert_eq!(model.collections(), collections);
        let [buttons, padding] = three_buttons(Some(1));
        assert_eq!(
            fields(&model),
            [
                buttons,
                padding,
                field(0, 8, 8, 2, (0, 1), DATA_VAR_ABS, Some(2))
                    .usages(&[(VENDOR, 0x02, 0x02)])
                    .ignored(),
                field(0, 24, 8, 2, (-127, 127), DATA_VAR_REL, Some(1)).usages(&[X, Y]),
            ]
        );
    }

    #[test]
    fn case_32_two_multipliers() {
        let model = parsed(C32_TWO_MULTIPLIERS);
        let mut collections = mouse_collections();
        collections.push(collection(CollectionKind::LOGICAL, None, Some(1)));
        collections.push(collection(CollectionKind::LOGICAL, None, Some(1)));
        assert_eq!(model.collections(), collections);
        assert_eq!(
            reports(&model),
            [
                (None, ReportKind::Input, 40),
                (None, ReportKind::Feature, 16)
            ]
        );
        let [buttons, padding] = three_buttons(Some(1));
        assert_eq!(
            fields(&model),
            [
                buttons,
                padding,
                field(0, 8, 8, 2, (-127, 127), DATA_VAR_REL, Some(1)).usages(&[X, Y]),
                field(1, 0, 2, 1, (0, 1), DATA_VAR_ABS, Some(2)).usages(&[MULTIPLIER]),
                field(1, 2, 6, 1, (0, 1), CONSTANT, Some(2)),
                field(0, 24, 8, 1, (-127, 127), DATA_VAR_REL, Some(2)).usages(&[WHEEL]),
                field(1, 8, 2, 1, (0, 1), DATA_VAR_ABS, Some(3)).usages(&[MULTIPLIER]),
                field(1, 10, 6, 1, (0, 1), CONSTANT, Some(3)),
                field(0, 32, 8, 1, (-127, 127), DATA_VAR_REL, Some(3)).usages(&[AC_PAN]),
            ]
        );
        assert_eq!(model.fields()[3].physical, Some(Extent::new(1, 4)));
        assert_eq!(model.fields()[4].physical, None);
    }

    #[test]
    fn case_33_multiplier_outside_a_logical_collection() {
        let model = parsed(C33_REPORT_MULTIPLIER);
        assert_eq!(
            reports(&model),
            [
                (Some(1), ReportKind::Input, 32),
                (Some(1), ReportKind::Feature, 8)
            ]
        );
        assert_eq!(
            fields(&model)[3],
            field(1, 0, 8, 1, (0, 1), DATA_VAR_ABS, Some(1)).usages(&[MULTIPLIER])
        );
        assert_eq!(model.fields()[3].physical, Some(Extent::new(1, 8)));
    }

    #[test]
    fn case_34_usage_minimum_without_maximum() {
        let model = parsed(C34_UNPAIRED_MINIMUM);
        assert_eq!(
            fields(&model),
            [field(0, 0, 1, 3, (0, 1), DATA_VAR_ABS, Some(0))]
        );
        assert_eq!(model.warnings(), Warnings::UNPAIRED_RANGE);
        assert_eq!(model.control_usage(&model.fields()[0], 0), None);
    }

    #[test]
    fn case_35_delimiters_where_they_are_not_allowed() {
        let model = parsed(C35_FORBIDDEN_DELIMITERS);
        assert_eq!(
            model.collections(),
            [collection(CollectionKind::APPLICATION, MOUSE, None)]
        );
        assert_eq!(
            fields(&model),
            [field(0, 0, 8, 1, (1, 3), ARRAY, Some(0)).usages(&[BUTTONS_1_3])]
        );
        assert_eq!(model.warnings(), Warnings::BAD_DELIMITER);
    }

    #[test]
    fn case_36_report_id_after_the_first_input() {
        let model = parsed(C36_LATE_REPORT_ID);
        assert_eq!(
            reports(&model),
            [
                (None, ReportKind::Input, 8),
                (Some(1), ReportKind::Input, 8)
            ]
        );
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 8, 1, (-127, 127), DATA_VAR_REL, Some(0))
                    .usages(&[X])
                    .ignored(),
                field(1, 0, 8, 1, (-127, 127), DATA_VAR_REL, Some(0)).usages(&[Y]),
            ]
        );
        assert_eq!(model.warnings(), Warnings::UNNUMBERED_BEFORE_NUMBERED);
    }

    #[test]
    fn case_37_explicit_buttons_in_declaration_order() {
        let model = parsed(C37_EXPLICIT_BUTTONS);
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 1, 4, (0, 1), DATA_VAR_ABS, Some(0)).usages(&[
                    (BUTTON, 1, 1),
                    (BUTTON, 2, 2),
                    (BUTTON, 3, 3),
                    (BUTTON, 5, 5)
                ]),
                field(0, 4, 1, 5, (0, 1), DATA_VAR_ABS, Some(0)).usages(&[
                    (BUTTON, 7, 7),
                    (BUTTON, 8, 10),
                    (BUTTON, 6, 6)
                ]),
                field(0, 9, 1, 7, (0, 1), CONSTANT, Some(0)),
            ]
        );
        let second = &model.fields()[1];
        let buttons: Vec<_> = (0..5)
            .map(|control| model.control_usage(second, control).map(|usage| usage.id))
            .collect();
        assert_eq!(buttons, [Some(7), Some(8), Some(9), Some(10), Some(6)]);
    }

    #[test]
    fn case_38_null_state() {
        let model = parsed(C38_NULL_STATE);
        assert_eq!(
            fields(&model),
            [field(0, 0, 8, 2, (-127, 127), DATA_VAR_REL_NULL, Some(0)).usages(&[X, Y])]
        );
        assert!(model.fields()[0].flags.null_state());
    }

    #[test]
    fn case_39_fields_too_wide_to_read() {
        let model = parsed(C39_TOO_WIDE);
        let all = (0, i32::MAX);
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 33, 1, all, DATA_VAR_ABS, Some(0))
                    .usages(&[X])
                    .ignored(),
                field(0, 33, 3, 1, all, CONSTANT, Some(0)),
                field(0, 36, 32, 1, all, DATA_VAR_ABS, Some(0))
                    .usages(&[Y])
                    .ignored(),
            ]
        );
        assert_eq!(model.warnings(), Warnings::FIELD_TOO_WIDE);
    }

    #[test]
    fn case_40_pointer_only() {
        let model = parsed(C40_POINTER_ONLY);
        assert_eq!(
            model.collections(),
            [collection(CollectionKind::APPLICATION, POINTER, None)]
        );
        let [buttons, padding] = three_buttons(Some(0));
        assert_eq!(
            fields(&model),
            [
                buttons,
                padding,
                field(0, 8, 8, 2, (-127, 127), DATA_VAR_REL, Some(0)).usages(&[X, Y]),
            ]
        );
    }

    #[test]
    fn case_41_one_byte_255_is_minus_one() {
        let model = parsed(C41_ONE_BYTE_255);
        assert_eq!(
            fields(&model),
            [field(0, 0, 8, 1, (0, -1), DATA_VAR_ABS, Some(0)).usages(&[X])]
        );
        assert_eq!(model.warnings(), Warnings::BAD_LOGICAL_RANGE);
    }

    #[test]
    fn case_42_misaligned_buffered_bytes() {
        let model = parsed(C42_MISALIGNED_BUFFER);
        assert_eq!(
            fields(&model),
            [
                field(0, 0, 1, 1, (0, 0), CONSTANT, Some(0)),
                field(0, 1, 8, 2, (0, 0), DATA_VAR_ABS_BUFFERED, Some(0))
                    .usages(&[X])
                    .ignored(),
            ]
        );
        assert_eq!(model.warnings(), Warnings::MISALIGNED_BUFFERED_BYTES);
    }

    #[test]
    fn case_43_reserved_collection_type() {
        let model = parsed(C43_RESERVED_COLLECTION);
        assert_eq!(
            model.collections(),
            [
                collection(CollectionKind::APPLICATION, MOUSE, None),
                ignored(collection(CollectionKind::new(0x07), POINTER, Some(0))),
            ]
        );
        assert_eq!(
            fields(&model),
            [field(0, 0, 8, 1, (-127, 127), DATA_VAR_REL, Some(1))
                .usages(&[X])
                .ignored()]
        );
    }

    #[test]
    fn case_44_physical_zero_reverts_to_logical() {
        let model = parsed(C44_PHYSICAL_ZERO);
        let physical: Vec<_> = model.fields().iter().map(|field| field.physical).collect();
        assert_eq!(physical, [Some(Extent::new(-10, 10)), None]);
    }

    #[test]
    fn physical_extents_need_both_ends_declared() {
        // Physical Maximum (10) alone: the minimum is undefined.
        let descriptor = [
            0x09, 0x01, 0xA1, 0x01, 0x45, 0x0A, 0x75, 0x08, 0x95, 0x01, 0x81, 0x01, 0xC0,
        ];
        assert_eq!(parsed(&descriptor).fields()[0].physical, None);
    }

    #[test]
    fn a_descriptor_too_long_is_not_read() {
        let mut descriptor = C01_APPENDIX_E10.to_vec();
        descriptor.resize(DESCRIPTOR_BYTES + 1, 0xA4);
        let (model, result) = parse(&descriptor);
        assert_eq!(result, Err(ParseError::TooLong));
        assert_eq!(model, ReportDescriptor::new());
    }

    #[test]
    fn reserved_items_are_skipped() {
        // A reserved-type item, a reserved main tag, a reserved global tag
        // and a reserved local tag, each with a byte of data, before case 21.
        let mut descriptor = vec![0x0D, 0x55, 0xD1, 0x00, 0xC5, 0x00, 0xB9, 0x00];
        descriptor.extend_from_slice(C21_EMPTY_INPUT);
        let model = parsed(&descriptor);
        assert_eq!(model.warnings(), Warnings::RESERVED_ITEM);
        assert_eq!(fields(&model), fields(&parsed(C21_EMPTY_INPUT)));
    }

    #[test]
    fn designators_and_strings_are_accepted_and_unused() {
        // Designator Index, Minimum and Maximum, and String Index, Minimum
        // and Maximum, before case 21's input.
        let mut descriptor = C21_EMPTY_INPUT.to_vec();
        let input = descriptor.len() - 2;
        descriptor.splice(
            input..input,
            [
                0x39, 0x01, 0x49, 0x01, 0x59, 0x02, 0x79, 0x01, 0x89, 0x01, 0x99, 0x02,
            ],
        );
        let model = parsed(&descriptor);
        assert_eq!(model.warnings(), Warnings::empty());
        assert_eq!(fields(&model), fields(&parsed(C21_EMPTY_INPUT)));
    }

    #[test]
    fn a_field_outside_every_collection_is_an_orphan() {
        let descriptor = [
            0x09, 0x30, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x01, 0x81, 0x06,
        ];
        let model = parsed(&descriptor);
        assert_eq!(model.warnings(), Warnings::ORPHAN_ITEM);
        assert_eq!(
            fields(&model),
            [field(0, 0, 8, 1, (-127, 127), DATA_VAR_REL, None).usages(&[(0, 0x30, 0x30)])]
        );
    }

    #[test]
    fn bad_usage_ranges_are_dropped() {
        // Buttons 5 to 3, which is inverted; then an extended range from a
        // button to a Generic Desktop usage.
        let descriptor = [
            0x05, 0x09, 0xA1, 0x01, 0x19, 0x05, 0x29, 0x03, //
            0x1B, 0x01, 0x00, 0x09, 0x00, 0x2B, 0x03, 0x00, 0x01, 0x00, //
            0x75, 0x01, 0x95, 0x01, 0x81, 0x02, 0xC0,
        ];
        let model = parsed(&descriptor);
        assert_eq!(
            model.warnings(),
            Warnings::BAD_USAGE_RANGE | Warnings::UNNAMED_COLLECTION
        );
        assert!(model.usages(&model.fields()[0]).is_empty());
    }

    #[test]
    fn an_extended_minimum_needs_an_extended_maximum() {
        let descriptor = [
            0xA1, 0x01, 0x1B, 0x01, 0x00, 0x09, 0x00, 0x29, 0x03, //
            0x75, 0x01, 0x95, 0x01, 0x81, 0x02, 0xC0,
        ];
        let model = parsed(&descriptor);
        assert_eq!(
            model.warnings(),
            Warnings::EXTENDED_MISMATCH | Warnings::UNNAMED_COLLECTION
        );
        assert!(model.usages(&model.fields()[0]).is_empty());
    }

    #[test]
    fn a_minimum_replaced_before_its_maximum_is_unpaired() {
        // Usage Minimum (1), Usage Minimum (4), Usage Maximum (6).
        let descriptor = [
            0x05, 0x09, 0x09, 0x02, 0xA1, 0x01, 0x19, 0x01, 0x19, 0x04, 0x29, 0x06, //
            0x75, 0x01, 0x95, 0x03, 0x81, 0x02, 0xC0,
        ];
        let model = parsed(&descriptor);
        assert_eq!(model.warnings(), Warnings::UNPAIRED_RANGE);
        assert_eq!(fields(&model)[0].usages, [(BUTTON, 4, 6)]);
    }

    #[test]
    fn malformed_delimiters_are_flagged() {
        let cases: [&[u8]; 4] = [
            &[0xA9, 0x00],             // a close with nothing open
            &[0xA9, 0x01, 0xA9, 0x01], // an open inside a set
            &[0xA9, 0x02],             // neither open nor close
            &[0xA9, 0x01, 0x09, 0x30], // a set left open at the main item
        ];
        for locals in cases {
            let mut descriptor = vec![0x05, 0x01, 0x09, 0x01, 0xA1, 0x02];
            descriptor.extend_from_slice(locals);
            descriptor.extend([0x75, 0x08, 0x95, 0x01, 0x81, 0x02, 0xC0]);
            let model = parsed(&descriptor);
            assert_eq!(model.warnings(), Warnings::BAD_DELIMITER, "{locals:02X?}");
        }
    }

    #[test]
    fn unit_exponent_codes_and_values() {
        let exponent = |item: &[u8]| {
            let mut descriptor = vec![0x09, 0x01, 0xA1, 0x01];
            descriptor.extend_from_slice(item);
            descriptor.extend([0x75, 0x08, 0x95, 0x01, 0x81, 0x01, 0xC0]);
            parsed(&descriptor).fields()[0].unit_exponent
        };
        assert_eq!(exponent(&[0x55, 0x07]), 7);
        assert_eq!(exponent(&[0x55, 0x08]), -8);
        assert_eq!(exponent(&[0x55, 0x0C]), -4);
        assert_eq!(exponent(&[0x55, 0x0F]), -1);
        assert_eq!(exponent(&[0x55, 0xFC]), -4);
        assert_eq!(exponent(&[0x56, 0x10, 0x00]), 16);
        assert_eq!(exponent(&[0x57, 0xF0, 0xFF, 0xFF, 0xFF]), -16);
    }

    #[test]
    fn nesting_beyond_the_limit_is_too_deep() {
        let deep = [0xA1, 0x02].repeat(NESTING + 1);
        assert_eq!(parse(&deep).1, Err(ParseError::TooDeep));
        let mut deepest = [0x09, 0x01, 0xA1, 0x02].repeat(NESTING);
        deepest.extend([0xC0].repeat(NESTING));
        assert_eq!(parse(&deepest).1, Ok(()));
    }

    #[test]
    fn a_field_of_more_than_32_bits_of_bits_overflows() {
        // Report Size (65536), Report Count (65536).
        let descriptor = [
            0xA1, 0x01, 0x77, 0x00, 0x00, 0x01, 0x00, 0x97, 0x00, 0x00, 0x01, 0x00, 0x81, 0x01,
            0xC0,
        ];
        assert_eq!(parse(&descriptor).1, Err(ParseError::Overflow));
    }

    #[test]
    fn a_report_longer_than_allowed_is_refused() {
        // 1024 bytes are allowed; one more bit is not.
        let fits = [
            0x09, 0x01, 0xA1, 0x01, 0x75, 0x08, 0x96, 0x00, 0x04, 0x81, 0x01, 0xC0,
        ];
        assert_eq!(parse(&fits).1, Ok(()));
        let over = [
            0x09, 0x01, 0xA1, 0x01, 0x75, 0x08, 0x96, 0x00, 0x04, 0x81, 0x01, 0x75, 0x01, 0x95,
            0x01, 0x81, 0x01, 0xC0,
        ];
        assert_eq!(parse(&over).1, Err(ParseError::ReportTooLong));
    }

    #[test]
    fn capacities_are_errors() {
        let header = [0xA1, 0x01, 0x75, 0x01, 0x95, 0x01];
        let input = [0x81, 0x01];

        let mut fields = header.to_vec();
        fields.extend(input.repeat(FIELDS + 1));
        assert_eq!(parse(&fields).1, Err(ParseError::TooManyFields));

        let collections = [0xA1, 0x02, 0xC0].repeat(COLLECTIONS + 1);
        assert_eq!(parse(&collections).1, Err(ParseError::TooManyCollections));

        let mut reports = header.to_vec();
        for id in 1..=u8::try_from(REPORTS + 1).unwrap() {
            reports.extend([0x85, id, 0x81, 0x01]);
        }
        assert_eq!(parse(&reports).1, Err(ParseError::TooManyReports));

        let mut one_item = header.to_vec();
        one_item.extend([0x09, 0x01].repeat(ITEM_USAGES + 1));
        one_item.extend(input);
        assert_eq!(parse(&one_item).1, Err(ParseError::TooManyUsages));

        let mut model = header.to_vec();
        for _ in 0..=USAGE_RANGES / ITEM_USAGES {
            model.extend([0x09, 0x01].repeat(ITEM_USAGES));
            model.extend(input);
        }
        assert_eq!(parse(&model).1, Err(ParseError::TooManyUsages));
    }

    /// A field of a generated descriptor.
    #[derive(Clone, Debug)]
    struct Generated {
        kind: ReportKind,
        id: u8,
        size: u16,
        count: u16,
        logical: (i32, i32),
        flags: u32,
        usages: Vec<u16>,
        nested: bool,
    }

    fn generated_field() -> impl Strategy<Value = Generated> {
        (
            prop_oneof![
                Just(ReportKind::Input),
                Just(ReportKind::Output),
                Just(ReportKind::Feature)
            ],
            1..=3_u8,
            1..=32_u16,
            1..=4_u16,
            any::<i32>(),
            any::<i32>(),
            prop_oneof![
                Just(ARRAY),
                Just(CONSTANT),
                Just(DATA_VAR_ABS),
                Just(CONST_VAR),
                Just(DATA_VAR_REL),
                Just(DATA_VAR_REL_NULL)
            ],
            proptest::collection::vec(any::<u16>(), 0..=3),
            any::<bool>(),
        )
            .prop_map(
                |(kind, id, size, count, a, b, flags, usages, nested)| Generated {
                    kind,
                    id,
                    size,
                    count,
                    logical: (a.min(b), a.max(b)),
                    flags,
                    usages,
                    nested,
                },
            )
    }

    /// What a generated descriptor should parse to.
    struct Layout {
        fields: Vec<Expected>,
        reports: Vec<(Option<u8>, ReportKind, u16)>,
        too_wide: bool,
    }

    /// Writes a descriptor of `applications`, each a top-level Mouse
    /// collection of the fields given, and works out the layout it describes
    /// from the rules of HID 1.11 §8 rather than with the parser.
    fn serialize(applications: &[Vec<Generated>], numbered: bool) -> (Vec<u8>, Layout) {
        let mut bytes = Vec::new();
        let mut layout = Layout {
            fields: Vec::new(),
            reports: Vec::new(),
            too_wide: false,
        };
        let mut collections = 0_u16;
        for fields in applications {
            bytes.extend([0x05, 0x01, 0x09, 0x02, 0xA1, 0x01]);
            let application = collections;
            collections += 1;
            for generated in fields {
                let mut collection = application;
                if generated.nested {
                    bytes.extend([0x09, 0x01, 0xA1, 0x02]);
                    collection = collections;
                    collections += 1;
                }
                let id = numbered.then_some(generated.id);
                if let Some(id) = id {
                    bytes.extend([0x85, id]);
                }
                bytes.push(0x17);
                bytes.extend(generated.logical.0.to_le_bytes());
                bytes.push(0x27);
                bytes.extend(generated.logical.1.to_le_bytes());
                bytes.extend([0x75, u8::try_from(generated.size).unwrap()]);
                bytes.extend([0x95, u8::try_from(generated.count).unwrap()]);
                for &usage in &generated.usages {
                    bytes.push(0x0A);
                    bytes.extend(usage.to_le_bytes());
                }
                bytes.push(match generated.kind {
                    ReportKind::Input => 0x82,
                    ReportKind::Output => 0x92,
                    ReportKind::Feature => 0xB2,
                });
                bytes.extend(u16::try_from(generated.flags).unwrap().to_le_bytes());
                if generated.nested {
                    bytes.push(0xC0);
                }

                let report = layout
                    .reports
                    .iter()
                    .position(|&(report, kind, _)| report == id && kind == generated.kind)
                    .unwrap_or_else(|| {
                        layout.reports.push((id, generated.kind, 0));
                        layout.reports.len() - 1
                    });
                let at = layout.reports[report].2;
                layout.reports[report].2 += generated.size * generated.count;
                // A control spans more than four bytes if its first and last
                // bits lie more than three bytes apart.
                let wide = generated.flags != CONSTANT
                    && generated.flags != CONST_VAR
                    && (0..generated.count).any(|control| {
                        let first = u32::from(at + control * generated.size);
                        let last = first + u32::from(generated.size) - 1;
                        last / 8 - first / 8 > 3
                    });
                layout.too_wide |= wide;
                layout.fields.push(Expected {
                    report: u8::try_from(report).unwrap(),
                    at,
                    size: generated.size,
                    count: generated.count,
                    usages: generated
                        .usages
                        .iter()
                        .map(|&usage| (GD, usage, usage))
                        .collect(),
                    logical: generated.logical,
                    flags: generated.flags,
                    collection: Some(collection),
                    ignored: wide,
                });
            }
            bytes.push(0xC0);
        }
        (bytes, layout)
    }

    proptest! {
        #[test]
        fn a_generated_descriptor_parses_to_its_layout(
            applications in proptest::collection::vec(
                proptest::collection::vec(generated_field(), 1..=6),
                1..=3,
            ),
            numbered in any::<bool>(),
        ) {
            let (bytes, layout) = serialize(&applications, numbered);
            let model = parsed(&bytes);
            prop_assert_eq!(fields(&model), layout.fields);
            prop_assert_eq!(reports(&model), layout.reports);
            prop_assert_eq!(model.uses_report_ids(), numbered);
            let expected = if layout.too_wide {
                Warnings::FIELD_TOO_WIDE
            } else {
                Warnings::empty()
            };
            prop_assert_eq!(model.warnings(), expected);
        }

        #[test]
        fn arbitrary_bytes_never_break_the_parser(
            bytes in proptest::collection::vec(any::<u8>(), 0..=DESCRIPTOR_BYTES),
        ) {
            let (model, _) = parse(&bytes);
            well_formed(&model);
        }

        #[test]
        fn mutated_descriptors_never_break_the_parser(
            case in 0..CORPUS.len(),
            flips in proptest::collection::vec((any::<usize>(), 0..8_u8), 0..=4),
            cut in any::<usize>(),
        ) {
            let mut bytes = CORPUS[case].to_vec();
            for (at, bit) in flips {
                let at = at % bytes.len();
                bytes[at] ^= 2_u8.pow(u32::from(bit));
            }
            bytes.truncate(cut % (bytes.len() + 1));
            let (model, _) = parse(&bytes);
            well_formed(&model);
        }
    }
}
