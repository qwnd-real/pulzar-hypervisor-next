//! Legacy PAE paging, whose four root pointers carry no permissions or A bit.

use super::{ADDRESS, LARGE, Mapped, PAGE_SHIFT, Tables, Walk, index9};
use crate::MemoryError;

/// Walks a legacy PAE hierarchy with its distinct root-entry format.
pub(super) fn walk<T: Tables>(walk: &mut Walk<'_, T>) -> Result<Mapped, MemoryError> {
    const POINTERS: u64 = 0xFFFF_FFE0;
    const POINTER_RESERVED_LOW: u64 = 0x1E6;
    let pointer = walk.entry64(walk.addressing.root() & POINTERS, (walk.linear >> 30) & 3)?;
    walk.reserved(pointer, !walk.physical_mask() | POINTER_RESERVED_LOW)?;
    let entry = walk.entry64(pointer & ADDRESS, index9(walk.linear, 21))?;
    let large = entry & LARGE != 0;
    walk.check64(entry, 21, large)?;
    walk.permissions.include(entry);
    if large {
        return walk.finish(entry, entry & ADDRESS, 21);
    }
    let entry = walk.entry64(entry & ADDRESS, index9(walk.linear, PAGE_SHIFT))?;
    walk.check64(entry, PAGE_SHIFT, true)?;
    walk.permissions.include(entry);
    walk.finish(entry, entry & ADDRESS, PAGE_SHIFT)
}
