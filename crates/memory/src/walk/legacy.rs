//! Legacy two-level paging, including AMD's split 40-bit large-page addresses.

use super::{LARGE, Mapped, PAGE_SHIFT, Tables, Walk, WalkError, index10};

/// Walks legacy paging with optional split-address 4 MiB leaves.
pub(super) fn walk<T: Tables>(walk: &mut Walk<'_, T>) -> Result<Mapped, WalkError> {
    const ADDRESS: u64 = 0xFFFF_F000;
    let root = walk.addressing.root() & ADDRESS;
    let entry = walk.entry32(root, index10(walk.linear, 22))?;
    let value = u64::from(entry);
    walk.permissions.include(value);
    if walk.addressing.large_pages() && value & LARGE != 0 {
        const LOW: u64 = 0xFFC0_0000;
        const HIGH: u64 = 0x001F_E000;
        const RESERVED: u64 = 1 << 21;
        let base = (value & LOW) | ((value & HIGH) << 19);
        walk.reserved(value, RESERVED)?;
        walk.reserved(base, !walk.physical_mask())?;
        let mapped = walk.finish(value, base, 22)?;
        walk.mark32(root, index10(walk.linear, 22), entry, true)?;
        return Ok(mapped);
    }
    walk.mark32(root, index10(walk.linear, 22), entry, false)?;
    // Without PSE the PS bit is ignored and this entry still names a table.
    let table = value & ADDRESS;
    let entry = walk.entry32(table, index10(walk.linear, PAGE_SHIFT))?;
    let value = u64::from(entry);
    walk.permissions.include(value);
    let mapped = walk.finish(value, value & ADDRESS, PAGE_SHIFT)?;
    walk.mark32(table, index10(walk.linear, PAGE_SHIFT), entry, true)?;
    Ok(mapped)
}
