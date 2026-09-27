//! Legacy two-level paging, including AMD's split 40-bit large-page addresses.

use super::{LARGE, Mapped, PAGE_SHIFT, Tables, Walk, index10};
use crate::MemoryError;

/// Walks legacy paging with optional split-address 4 MiB leaves.
pub(super) fn walk<T: Tables>(walk: &mut Walk<'_, T>) -> Result<Mapped, MemoryError> {
    const ADDRESS: u64 = 0xFFFF_F000;
    let entry =
        u64::from(walk.entry32(walk.addressing.root() & ADDRESS, index10(walk.linear, 22))?);
    walk.permissions.include(entry);
    if walk.addressing.large_pages() && entry & LARGE != 0 {
        const LOW: u64 = 0xFFC0_0000;
        const HIGH: u64 = 0x001F_E000;
        const RESERVED: u64 = 1 << 21;
        let base = (entry & LOW) | ((entry & HIGH) << 19);
        walk.reserved(entry, RESERVED)?;
        walk.reserved(base, !walk.physical_mask())?;
        return walk.finish(entry, base, 22);
    }
    // Without PSE the PS bit is ignored and this entry still names a table.
    let entry = u64::from(walk.entry32(entry & ADDRESS, index10(walk.linear, PAGE_SHIFT))?);
    walk.permissions.include(entry);
    walk.finish(entry, entry & ADDRESS, PAGE_SHIFT)
}
