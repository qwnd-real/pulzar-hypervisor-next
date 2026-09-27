//! Legacy PAE paging, whose four root pointers carry no permissions or A bit.

use super::{ADDRESS, LARGE, Mapped, PAGE_SHIFT, Tables, Walk, WalkError, index9};

/// Walks a legacy PAE hierarchy with its distinct root-entry format.
pub(super) fn walk<T: Tables>(walk: &mut Walk<'_, T>) -> Result<Mapped, WalkError> {
    const POINTERS: u64 = 0xFFFF_FFE0;
    const POINTER_RESERVED_LOW: u64 = 0x1E6;
    let pointer = walk.entry64(walk.addressing.root() & POINTERS, (walk.linear >> 30) & 3)?;
    walk.reserved(pointer, !walk.physical_mask() | POINTER_RESERVED_LOW)?;
    let entry = walk.entry64(pointer & ADDRESS, index9(walk.linear, 21))?;
    let large = entry & LARGE != 0;
    walk.check64(entry, 21, large)?;
    walk.permissions.include(entry);
    if large {
        let mapped = walk.finish(entry, entry & ADDRESS, 21)?;
        walk.mark64(pointer & ADDRESS, index9(walk.linear, 21), entry, true)?;
        return Ok(mapped);
    }
    walk.mark64(pointer & ADDRESS, index9(walk.linear, 21), entry, false)?;
    let table = entry & ADDRESS;
    let entry = walk.entry64(table, index9(walk.linear, PAGE_SHIFT))?;
    walk.check64(entry, PAGE_SHIFT, true)?;
    walk.permissions.include(entry);
    let mapped = walk.finish(entry, entry & ADDRESS, PAGE_SHIFT)?;
    walk.mark64(table, index9(walk.linear, PAGE_SHIFT), entry, true)?;
    Ok(mapped)
}
