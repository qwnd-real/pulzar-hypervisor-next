//! Four- and five-level guest paging with shared permission accumulation.

use super::{ADDRESS, LARGE, Mapped, PAGE_SHIFT, Tables, Walk, WalkError, index9};

/// Walks a long-mode hierarchy, including the optional fifth level.
pub(super) fn walk<T: Tables>(
    walk: &mut Walk<'_, T>,
    five_level: bool,
) -> Result<Mapped, WalkError> {
    let mut table = walk.addressing.root() & ADDRESS;
    for shift in [48, 39, 30, 21].into_iter().skip(usize::from(!five_level)) {
        let entry = walk.entry64(table, index9(walk.linear, shift))?;
        let leaf = matches!(shift, 21 | 30) && entry & LARGE != 0;
        walk.check64(entry, shift, leaf)?;
        walk.permissions.include(entry);
        if leaf {
            let mapped = walk.finish(entry, entry & ADDRESS, shift)?;
            walk.mark64(table, index9(walk.linear, shift), entry, true)?;
            return Ok(mapped);
        }
        walk.mark64(table, index9(walk.linear, shift), entry, false)?;
        table = entry & ADDRESS;
    }
    let entry = walk.entry64(table, index9(walk.linear, PAGE_SHIFT))?;
    walk.check64(entry, PAGE_SHIFT, true)?;
    walk.permissions.include(entry);
    let mapped = walk.finish(entry, entry & ADDRESS, PAGE_SHIFT)?;
    walk.mark64(table, index9(walk.linear, PAGE_SHIFT), entry, true)?;
    Ok(mapped)
}
