//! HID: the reports a human interface device sends, and the report
//! descriptor that says how they are laid out (HID 1.11).

mod item;
mod usage;

pub use self::{
    item::{Item, ItemData, ItemKind, ItemPrefix, Items, LongItem, ShortItem, Truncated},
    usage::{Usage, UsagePage},
};
