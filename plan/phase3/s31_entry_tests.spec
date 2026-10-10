/// The entry a leaf of `kind` gets at `level`.
const fn leaf_of(kind: Kind, level: Level) -> u64 {
    encode(Entry::Leaf {
        kind,
        level,
        frame: SOMEWHERE,
    })
}
@@@@
/// The entry a leaf of `kind` gets at `level`.
const fn leaf_of(kind: Kind, level: Level) -> u64 {
    encode(Entry::Leaf {
        kind,
        level,
        frame: SOMEWHERE,
        memory: PatIndex::WRITE_BACK,
    })
}
@@@@
    use x86_64::{PhysAddr, structures::paging::PageTableFlags};

    use super::{
        Access, Entry, KINDS, Kind, LEVELS, Level, NAMED, OPEN, SOMEWHERE, Trap, encode, frame,
        leaf_of, narrowed, present, unchanged, writable,
    };
@@@@
    use paging::cpu::PatIndex;
    use x86_64::{PhysAddr, structures::paging::PageTableFlags};

    use super::{
        Access, Entry, KINDS, Kind, LEVELS, Level, NAMED, OPEN, SOMEWHERE, Trap, encode,
        leaf_frame, leaf_of, memory, narrowed, present, unchanged, writable,
    };
@@@@
                assert_eq!(frame(value), SOMEWHERE, "where {kind:?} really is");
@@@@
                assert_eq!(
                    leaf_frame(value, level),
                    SOMEWHERE,
                    "where {kind:?} really is"
                );
@@@@
    #[test]
    fn narrowing_a_leaf_describes_the_same_memory_one_level_down() {
        let large = leaf_of(OPEN, Level::Directory);
        for slot in [0, 1, 511] {
            let page = narrowed(large, Level::Page, slot);
            assert_eq!(
                frame(page),
                SOMEWHERE + slot * Level::Page.span(),
                "the slice of the region this entry describes"
            );
@@@@
    #[test]
    fn the_guests_own_memory_is_described_exactly_as_it_always_was() {
        // Written out by hand rather than computed: these are the quadwords the
        // tables held before a leaf could carry a memory type, and the
        // partition's own leaves must still be exactly these.
        for (kind, level, golden) in [
            (OPEN, Level::Page, 0x4000_0007),
            (OPEN, Level::Directory, 0x4000_0087),
            (OPEN, Level::Pointer, 0x4000_0087),
            (Kind::Shadow, Level::Page, 0x4000_0005),
            (Kind::Sink { spa: SOMEWHERE }, Level::Page, 0x4000_0007),
            (
                Kind::Exposed {
                    spa: SOMEWHERE,
                    access: Access::empty(),
                },
                Level::Page,
                0x8000_0000_4000_0005,
            ),
            (
                Kind::Interposed {
                    tag: NAMED,
                    trap: Trap::Writes,
                },
                Level::Page,
                0x4000_0005,
            ),
        ] {
            assert_eq!(
                leaf_of(kind, level),
                golden,
                "{kind:?} at {level:?} must encode as it did before leaves had a type"
            );
        }
    }

    #[test]
    fn a_leaf_carries_its_memory_type_in_the_bits_its_level_puts_it() {
        for index in 0..8 {
            let memory = PatIndex::new_truncate(index);
            for level in LEVELS {
                let value = encode(Entry::Leaf {
                    kind: OPEN,
                    level,
                    frame: SOMEWHERE,
                    memory,
                });
                let pat = if matches!(level, Level::Page) {
                    1 << 7
                } else {
                    1 << 12
                };
                assert_eq!(
                    (
                        value & (1 << 3) != 0,
                        value & (1 << 4) != 0,
                        value & pat != 0
                    ),
                    (index & 1 != 0, index & 2 != 0, index & 4 != 0),
                    "entry {index} at {level:?} is selected by PWT, PCD and PAT in that order"
                );
                assert_eq!(memory(value, level), memory, "and reads back as itself");
                assert_eq!(
                    leaf_frame(value, level),
                    SOMEWHERE,
                    "without a large page's PAT bit being taken for part of its address"
                );
                assert_eq!(
                    value & PageTableFlags::HUGE_PAGE.bits() != 0,
                    !matches!(level, Level::Page),
                    "nor a page table entry's PAT bit for the bit saying it is a page"
                );
            }
        }
    }

    #[test]
    fn narrowing_a_leaf_keeps_its_memory_type() {
        // Entry five: PAT and PWT, which is the one where the PAT bit moves.
        let memory = PatIndex::new_truncate(5);
        let large = encode(Entry::Leaf {
            kind: OPEN,
            level: Level::Directory,
            frame: SOMEWHERE,
            memory,
        });
        let page = narrowed(large, Level::Directory, Level::Page, 1);
        assert_eq!(super::memory(page, Level::Page), memory);
        assert_eq!(page & (1 << 12), 0, "a page table entry's bit 12 is address");
        assert_eq!(
            leaf_frame(page, Level::Page),
            SOMEWHERE + Level::Page.span()
        );

        let huge = encode(Entry::Leaf {
            kind: OPEN,
            level: Level::Pointer,
            frame: SOMEWHERE,
            memory,
        });
        let kept = narrowed(huge, Level::Pointer, Level::Directory, 2);
        assert_eq!(super::memory(kept, Level::Directory), memory);
        assert_eq!(
            leaf_frame(kept, Level::Directory),
            SOMEWHERE + 2 * Level::Directory.span()
        );
    }

    #[test]
    fn narrowing_a_leaf_describes_the_same_memory_one_level_down() {
        let large = leaf_of(OPEN, Level::Directory);
        for slot in [0, 1, 511] {
            let page = narrowed(large, Level::Directory, Level::Page, slot);
            assert_eq!(
                leaf_frame(page, Level::Page),
                SOMEWHERE + slot * Level::Page.span(),
                "the slice of the region this entry describes"
            );
@@@@
        let huge = leaf_of(OPEN, Level::Pointer);
        let kept = narrowed(huge, Level::Directory, 3);
        assert_eq!(frame(kept), SOMEWHERE + 3 * Level::Directory.span());
@@@@
        let huge = leaf_of(OPEN, Level::Pointer);
        let kept = narrowed(huge, Level::Pointer, Level::Directory, 3);
        assert_eq!(
            leaf_frame(kept, Level::Directory),
            SOMEWHERE + 3 * Level::Directory.span()
        );
@@@@
        let stray = Entry::Leaf {
            kind: OPEN,
            level: Level::Directory,
            frame: PhysAddr::new(SOMEWHERE.as_u64() + Level::Page.span() - 1),
        };
@@@@
        let stray = Entry::Leaf {
            kind: OPEN,
            level: Level::Directory,
            frame: PhysAddr::new(SOMEWHERE.as_u64() + Level::Page.span() - 1),
            memory: PatIndex::WRITE_BACK,
        };
