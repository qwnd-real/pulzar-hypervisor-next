//! The items a report descriptor is made of.
//!
//! A report descriptor is a sequence of items, each a prefix byte saying what
//! the item is and how many data bytes follow it (HID 1.11 §5.2, §6.2.2.1). A
//! short item carries 0, 1, 2 or 4 data bytes; a long item, announced by the
//! prefix `0xFE`, carries up to 255 and has no tag defined for it yet
//! (§6.2.2.3). Data is little-endian (§5.8).
//!
//! The size of a short item's data is the encoder's choice: a value that fits
//! one byte may still be sent in two or four (§6.2.2.2), so the same item
//! may arrive in any of its sizes, and what a value means never depends on
//! it — except that a signed value is sign-extended from whatever size it
//! came in.
//!
//! The descriptor comes from a device and is not trusted. Iteration yields
//! every item that lies wholly inside it and stops at the first that does
//! not; each item consumes at least its prefix byte, so a descriptor of `n`
//! bytes holds at most `n` items.

use core::iter::FusedIterator;

use bitfield_struct::bitfield;
use thiserror::Error;

/// Tags of the main items (HID 1.11 §6.2.2.4).
pub(crate) mod main {
    /// `Input`.
    pub(crate) const INPUT: u8 = 0x8;
    /// `Output`.
    pub(crate) const OUTPUT: u8 = 0x9;
    /// `Collection`.
    pub(crate) const COLLECTION: u8 = 0xA;
    /// `Feature`.
    pub(crate) const FEATURE: u8 = 0xB;
    /// `End Collection`.
    pub(crate) const END_COLLECTION: u8 = 0xC;
}

/// Tags of the global items (HID 1.11 §6.2.2.7).
pub(crate) mod global {
    /// `Usage Page`.
    pub(crate) const USAGE_PAGE: u8 = 0x0;
    /// `Logical Minimum`.
    pub(crate) const LOGICAL_MINIMUM: u8 = 0x1;
    /// `Logical Maximum`.
    pub(crate) const LOGICAL_MAXIMUM: u8 = 0x2;
    /// `Physical Minimum`.
    pub(crate) const PHYSICAL_MINIMUM: u8 = 0x3;
    /// `Physical Maximum`.
    pub(crate) const PHYSICAL_MAXIMUM: u8 = 0x4;
    /// `Unit Exponent`.
    pub(crate) const UNIT_EXPONENT: u8 = 0x5;
    /// `Unit`.
    pub(crate) const UNIT: u8 = 0x6;
    /// `Report Size`.
    pub(crate) const REPORT_SIZE: u8 = 0x7;
    /// `Report ID`.
    pub(crate) const REPORT_ID: u8 = 0x8;
    /// `Report Count`.
    pub(crate) const REPORT_COUNT: u8 = 0x9;
    /// `Push`.
    pub(crate) const PUSH: u8 = 0xA;
    /// `Pop`.
    pub(crate) const POP: u8 = 0xB;
}

/// Tags of the local items (HID 1.11 §6.2.2.8).
pub(crate) mod local {
    /// `Usage`.
    pub(crate) const USAGE: u8 = 0x0;
    /// `Usage Minimum`.
    pub(crate) const USAGE_MINIMUM: u8 = 0x1;
    /// `Usage Maximum`.
    pub(crate) const USAGE_MAXIMUM: u8 = 0x2;
    /// `Designator Index`.
    pub(crate) const DESIGNATOR_INDEX: u8 = 0x3;
    /// `Designator Minimum`.
    pub(crate) const DESIGNATOR_MINIMUM: u8 = 0x4;
    /// `Designator Maximum`.
    pub(crate) const DESIGNATOR_MAXIMUM: u8 = 0x5;
    /// `String Index`.
    pub(crate) const STRING_INDEX: u8 = 0x7;
    /// `String Minimum`.
    pub(crate) const STRING_MINIMUM: u8 = 0x8;
    /// `String Maximum`.
    pub(crate) const STRING_MAXIMUM: u8 = 0x9;
    /// `Delimiter`.
    pub(crate) const DELIMITER: u8 = 0xA;
}

/// The prefix byte of a long item (HID 1.11 §6.2.2.3): tag `0xF`, type
/// reserved, size code 2.
const LONG_ITEM_PREFIX: u8 = 0xFE;

/// Bytes of a long item between its prefix and its data: `bDataSize` and
/// `bLongItemTag`.
const LONG_ITEM_HEADER: usize = 2;

/// The prefix byte of a short item: HID 1.11 §6.2.2.2.
///
/// Read-only: the parser reads descriptors and never writes one.
#[bitfield(u8, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct ItemPrefix {
    /// Bits 1..0: `bSize`, which codes the number of data bytes; see
    /// [`ItemPrefix::data_bytes`].
    #[bits(2, access = RO)]
    pub size: u8,
    /// Bits 3..2: `bType`.
    #[bits(2, access = RO)]
    pub kind: ItemKind,
    /// Bits 7..4: `bTag`, the item's function within its type.
    #[bits(4, access = RO)]
    pub tag: u8,
}

impl ItemPrefix {
    /// The number of data bytes the size code stands for: 0, 1, 2, or 4 for
    /// the code 3 (HID 1.11 §6.2.2.2).
    #[must_use]
    pub const fn data_bytes(self) -> usize {
        match self.size() {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 4,
        }
    }
}

/// What a short item is: `bType` (HID 1.11 §6.2.2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    /// A main item, which defines or groups data fields (0).
    Main,
    /// A global item, which sets state for every main item after it (1).
    Global,
    /// A local item, which sets state for the next main item only (2).
    Local,
    /// Reserved (3).
    Reserved,
}

impl ItemKind {
    /// The kind a two-bit field holds.
    const fn from_bits(bits: u8) -> Self {
        match bits {
            0 => Self::Main,
            1 => Self::Global,
            2 => Self::Local,
            _ => Self::Reserved,
        }
    }
}

/// One item of a report descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item<'a> {
    /// A short item, which is every item the specification defines.
    Short(ShortItem),
    /// A long item, which nothing interprets: no long tag is defined, and
    /// `0xF0` to `0xFF` are the vendor's (HID 1.11 §6.2.2.3).
    Long(LongItem<'a>),
}

/// A short item: its kind, its tag and its data (HID 1.11 §6.2.2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortItem {
    /// `bType`.
    pub kind: ItemKind,
    /// `bTag`.
    pub tag: u8,
    /// The data bytes, in the size they were sent in.
    pub data: ItemData,
}

/// The data of a short item, in the size it was sent in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemData {
    /// No data, which reads as zero (HID 1.11 §6.2.2.4).
    None,
    /// One byte.
    One([u8; 1]),
    /// Two bytes, little-endian.
    Two([u8; 2]),
    /// Four bytes, little-endian.
    Four([u8; 4]),
}

impl ItemData {
    /// The data as an unsigned value, zero-extended: what every local item,
    /// `Usage Page`, `Unit`, `Report Size`, `Report ID`, `Report Count` and the
    /// flags of a main item hold (HID 1.11 §6.2.2.4, §6.2.2.7, §6.2.2.8).
    #[must_use]
    pub const fn unsigned(self) -> u32 {
        match self {
            Self::None => 0,
            Self::One(bytes) => u8::from_le_bytes(bytes) as u32,
            Self::Two(bytes) => u16::from_le_bytes(bytes) as u32,
            Self::Four(bytes) => u32::from_le_bytes(bytes),
        }
    }

    /// The data as a two's complement value, sign-extended from the size it
    /// was sent in: what the logical and physical extents and the unit
    /// exponent hold (HID 1.11 §6.2.2.7, where a 400-dpi mouse sends −127 in
    /// one byte).
    #[must_use]
    pub const fn signed(self) -> i32 {
        match self {
            Self::None => 0,
            Self::One(bytes) => i8::from_le_bytes(bytes) as i32,
            Self::Two(bytes) => i16::from_le_bytes(bytes) as i32,
            Self::Four(bytes) => i32::from_le_bytes(bytes),
        }
    }

    /// Whether the data is four bytes long, which makes a usage an extended
    /// one that names its own page (HID 1.11 §6.2.2.8).
    #[must_use]
    pub const fn is_four_bytes(self) -> bool {
        matches!(self, Self::Four(_))
    }

    /// The data of `bytes`, if they are a size a short item can have.
    fn new(bytes: &[u8]) -> Option<Self> {
        match bytes.len() {
            0 => Some(Self::None),
            1 => bytes.first_chunk().copied().map(Self::One),
            2 => bytes.first_chunk().copied().map(Self::Two),
            4 => bytes.first_chunk().copied().map(Self::Four),
            _ => None,
        }
    }
}

/// A long item: its tag and its data (HID 1.11 §6.2.2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LongItem<'a> {
    /// `bLongItemTag`.
    pub tag: u8,
    /// The `bDataSize` data bytes.
    pub data: &'a [u8],
}

/// The items of a report descriptor, in order.
#[derive(Clone, Debug)]
pub struct Items<'a> {
    rest: &'a [u8],
    offset: usize,
}

impl<'a> Items<'a> {
    /// The items `descriptor` holds.
    #[must_use]
    pub const fn new(descriptor: &'a [u8]) -> Self {
        Self {
            rest: descriptor,
            offset: 0,
        }
    }

    /// The item at the front of `rest`, and how many bytes it occupies.
    fn front(&self) -> Option<(Item<'a>, usize)> {
        let (&prefix, after) = self.rest.split_first()?;
        if prefix == LONG_ITEM_PREFIX {
            let [size, tag] = *after.first_chunk::<LONG_ITEM_HEADER>()?;
            let size = usize::from(size);
            let data = after.get(LONG_ITEM_HEADER..LONG_ITEM_HEADER + size)?;
            let item = Item::Long(LongItem { tag, data });
            return Some((item, 1 + LONG_ITEM_HEADER + size));
        }
        let prefix = ItemPrefix::from_bits(prefix);
        let size = prefix.data_bytes();
        let data = ItemData::new(after.get(..size)?)?;
        let item = Item::Short(ShortItem {
            kind: prefix.kind(),
            tag: prefix.tag(),
            data,
        });
        Some((item, 1 + size))
    }
}

impl<'a> Iterator for Items<'a> {
    type Item = Result<Item<'a>, Truncated>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        let Some((item, length)) = self.front() else {
            let offset = self.offset;
            self.rest = &[];
            return Some(Err(Truncated { offset }));
        };
        self.rest = &self.rest[length..];
        self.offset += length;
        Some(Ok(item))
    }
}

impl FusedIterator for Items<'_> {}

/// The descriptor ends inside an item.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error("the report descriptor ends inside the item at byte {offset}")]
pub struct Truncated {
    /// Where the item that does not fit starts.
    pub offset: usize,
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use super::{Item, ItemData, ItemKind, ItemPrefix, Items, LongItem, ShortItem, Truncated};

    fn items(descriptor: &[u8]) -> Vec<Result<Item<'_>, Truncated>> {
        Items::new(descriptor).collect()
    }

    fn short(kind: ItemKind, tag: u8, data: ItemData) -> Item<'static> {
        Item::Short(ShortItem { kind, tag, data })
    }

    #[test]
    fn prefix_fields_sit_where_section_6_2_2_2_puts_them() {
        let size = (ItemPrefix::SIZE_OFFSET, ItemPrefix::SIZE_BITS);
        let kind = (ItemPrefix::KIND_OFFSET, ItemPrefix::KIND_BITS);
        let tag = (ItemPrefix::TAG_OFFSET, ItemPrefix::TAG_BITS);
        assert_eq!(size, (0, 2));
        assert_eq!(kind, (2, 2));
        assert_eq!(tag, (4, 4));
    }

    #[test]
    fn size_code_three_means_four_bytes() {
        let sizes =
            [0x04, 0x05, 0x06, 0x07].map(|prefix| ItemPrefix::from_bits(prefix).data_bytes());
        assert_eq!(sizes, [0, 1, 2, 4]);
    }

    #[test]
    fn the_same_item_arrives_in_every_size() {
        // Logical Maximum (1), sent in zero, one, two and four bytes; the
        // empty one reads as zero.
        let descriptor = [
            0x24, 0x25, 0x01, 0x26, 0x01, 0x00, 0x27, 0x01, 0x00, 0x00, 0x00,
        ];
        let values: Vec<_> = Items::new(&descriptor)
            .map(|item| match item {
                Ok(Item::Short(item)) => (item.kind, item.tag, item.data.unsigned()),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            values,
            [
                (ItemKind::Global, 0x2, 0),
                (ItemKind::Global, 0x2, 1),
                (ItemKind::Global, 0x2, 1),
                (ItemKind::Global, 0x2, 1),
            ]
        );
    }

    #[test]
    fn signed_data_extends_from_its_own_size() {
        assert_eq!(ItemData::One([0x81]).signed(), -127);
        assert_eq!(ItemData::One([0x81]).unsigned(), 0x81);
        assert_eq!(ItemData::Two([0x81, 0x00]).signed(), 0x81);
        assert_eq!(ItemData::Two([0x01, 0x80]).signed(), -32767);
        assert_eq!(ItemData::Four([0xFF; 4]).signed(), -1);
        assert_eq!(ItemData::Four([0xFF; 4]).unsigned(), u32::MAX);
        assert_eq!(ItemData::None.signed(), 0);
    }

    #[test]
    fn kinds_and_tags_decode() {
        // Usage Page (Generic Desktop), Usage (Mouse), Collection
        // (Application), a reserved-type item, End Collection.
        let descriptor = [0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x3C, 0xC0];
        assert_eq!(
            items(&descriptor),
            [
                Ok(short(ItemKind::Global, 0x0, ItemData::One([0x01]))),
                Ok(short(ItemKind::Local, 0x0, ItemData::One([0x02]))),
                Ok(short(ItemKind::Main, 0xA, ItemData::One([0x01]))),
                Ok(short(ItemKind::Reserved, 0x3, ItemData::None)),
                Ok(short(ItemKind::Main, 0xC, ItemData::None)),
            ]
        );
    }

    #[test]
    fn a_long_item_is_stepped_over_whole() {
        // A long item with tag 0xF0 and three data bytes, then End Collection.
        let descriptor = [0xFE, 0x03, 0xF0, 0xAA, 0xBB, 0xCC, 0xC0];
        assert_eq!(
            items(&descriptor),
            [
                Ok(Item::Long(LongItem {
                    tag: 0xF0,
                    data: &[0xAA, 0xBB, 0xCC]
                })),
                Ok(short(ItemKind::Main, 0xC, ItemData::None)),
            ]
        );
    }

    #[test]
    fn a_long_item_may_be_empty() {
        assert_eq!(
            items(&[0xFE, 0x00, 0xF1]),
            [Ok(Item::Long(LongItem {
                tag: 0xF1,
                data: &[]
            }))]
        );
    }

    #[test]
    fn a_descriptor_ending_inside_an_item_stops_there() {
        // Usage Page, then a two-byte Usage with one byte left.
        assert_eq!(
            items(&[0x05, 0x01, 0x0A, 0x38]),
            [
                Ok(short(ItemKind::Global, 0x0, ItemData::One([0x01]))),
                Err(Truncated { offset: 2 }),
            ]
        );
        // A long item whose header or data runs past the end.
        assert_eq!(items(&[0xFE, 0x05]), [Err(Truncated { offset: 0 })]);
        assert_eq!(
            items(&[0xFE, 0x05, 0xF0, 0x00]),
            [Err(Truncated { offset: 0 })]
        );
    }

    #[test]
    fn an_empty_descriptor_has_no_items() {
        assert!(items(&[]).is_empty());
    }
}
