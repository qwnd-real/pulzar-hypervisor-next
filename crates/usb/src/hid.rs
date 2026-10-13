//! HID: the reports a human interface device sends, and the report
//! descriptor that says how they are laid out (HID 1.11).

pub mod bits;
#[cfg(test)]
mod corpus;
mod item;
mod model;
mod parser;
mod usage;

pub use self::{
    item::{Item, ItemData, ItemKind, ItemPrefix, Items, LongItem, ShortItem, Truncated},
    model::{
        COLLECTIONS, Collection, CollectionKind, DESCRIPTOR_BYTES, Extent, FIELDS, Field,
        MainFlags, NESTING, REPORT_BYTES, REPORTS, Report, ReportDescriptor, USAGE_RANGES,
        UsageRange, Warnings,
    },
    parser::{ITEM_USAGES, ParseError, STACK_DEPTH},
    usage::{Usage, UsagePage},
};
