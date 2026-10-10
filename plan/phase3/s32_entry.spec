//! **Nothing at all is the only encoding that denies a read.** No present entry
@@@@
//! **A page whose writes are watched carries a mark of its own.** It is
//! described as the memory really there, readable and executable and not
//! writable, which is also how a page only reads of are let through would be
//! described — so one of the bits the architecture leaves to software says
//! which of the two it is, and no other entry ever carries it.
//!
//! **Nothing at all is the only encoding that denies a read.** No present entry
@@@@
    /// A run of `kind` beginning at `frame`, as much of it as one entry of
    /// `level` describes, of the memory type the page attribute table's entry
    /// `memory` names.
@@@@
    /// One page of the guest's own memory at `frame` whose writes are watched:
    /// described as the memory it is, but for writes, which fault so that
    /// whatever watches the page sees each of them.
    Tracked {
        /// Where the page really is.
        frame: PhysAddr,
    },
    /// A run of `kind` beginning at `frame`, as much of it as one entry of
    /// `level` describes, of the memory type the page attribute table's entry
    /// `memory` names.
@@@@
        Entry::Table { frame } => quadword(permissions(Access::all()), frame.as_u64()),
@@@@
        Entry::Table { frame } => quadword(permissions(Access::all()), frame.as_u64()),
        Entry::Tracked { frame } => {
            leaf_quadword(
                permissions(Access::EXECUTE),
                Level::Page,
                frame.as_u64(),
                PatIndex::WRITE_BACK,
            ) | TRACKED
        }
@@@@
/// Whether a guest may write what a leaf describes.
@@@@
/// Whether the entry describes a page whose writes are watched.
pub(crate) const fn tracked(value: u64) -> bool {
    present(value) && value & TRACKED != 0
}

/// Whether a guest may write what a leaf describes.
@@@@
/// The bits of an entry that are the address of what it names: bits 51 down to
@@@@
/// The mark of a page whose writes are watched: the first of the three bits
/// the architecture leaves to software in a present entry.
const TRACKED: u64 = PageTableFlags::BIT_9.bits();

/// The bits of an entry that are the address of what it names: bits 51 down to
@@@@
const _: () = assert!(
    present(TRAPPED) && !writable(TRAPPED),
@@@@
const _: () = assert!(
    tracked(WATCHED)
        && !writable(WATCHED)
        && WATCHED & PageTableFlags::NO_EXECUTE.bits() == 0
        && frame(WATCHED).as_u64() == SOMEWHERE.as_u64(),
    "a page whose writes are watched must be the memory it is, readable and executable, \
     with writes faulting",
);
const _: () = assert!(
    carried().1 & TRACKED == 0 && TABLE & TRACKED == 0,
    "no entry but a watched page's may carry its mark, or a page only reads of are let \
     through would be taken for one",
);
const _: () = assert!(
    present(TRAPPED) && !writable(TRAPPED),
@@@@
/// The entry a leaf of `kind` gets at `level`.
@@@@
/// The entry a watched page gets.
const WATCHED: u64 = encode(Entry::Tracked { frame: SOMEWHERE });

/// The entry a leaf of `kind` gets at `level`.
