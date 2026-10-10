const _: () = assert!(
    carried().1
        & PageTableFlags::WRITE_THROUGH
            .union(PageTableFlags::NO_CACHE)
            .bits()
        == 0,
    "every leaf must be write-back, which is the nested memory type that leaves \
     the guest's own choice in force",
);
@@@@
const _: () = assert!(
    written_back(),
    "every leaf describing the guest's own memory must be write-back, which is the \
     nested memory type that leaves the guest's own choice in force",
);
@@@@
/// Whether `value` carries every one of `flags`.
@@@@
/// Whether every kind that is described at all, at every level a leaf can sit
/// at, selects the write-back entry of the page attribute table.
const fn written_back() -> bool {
    let mut level = 0;
    while level < LEVELS.len() {
        let mut kind = 0;
        while kind < KINDS.len() {
            let value = leaf_of(KINDS[kind], LEVELS[level]);
            if value != 0 && memory(value, LEVELS[level]).get() != PatIndex::WRITE_BACK.get() {
                return false;
            }
            kind += 1;
        }
        level += 1;
    }
    true
}

/// Whether `value` carries every one of `flags`.
