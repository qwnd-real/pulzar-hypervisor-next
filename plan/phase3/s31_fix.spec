                assert_eq!(
                    value & PageTableFlags::HUGE_PAGE.bits() != 0,
                    !matches!(level, Level::Page),
                    "nor a page table entry's PAT bit for the bit saying it is a page"
                );
@@@@
                if !matches!(level, Level::Page) {
                    assert_ne!(
                        value & PageTableFlags::HUGE_PAGE.bits(),
                        0,
                        "nor the bit saying a large leaf is a page dropped for it"
                    );
                }
@@@@
        let page = narrowed(large, Level::Directory, Level::Page, 1);
        assert_eq!(super::memory(page, Level::Page), memory);
        assert_eq!(
            page & (1 << 12),
            0,
            "a page table entry's bit 12 is address"
        );
        assert_eq!(
            leaf_frame(page, Level::Page),
            SOMEWHERE + Level::Page.span()
        );
@@@@
        let page = narrowed(large, Level::Directory, Level::Page, 1);
        assert_eq!(super::memory(page, Level::Page), memory);
        assert_eq!(
            leaf_frame(page, Level::Page),
            SOMEWHERE + Level::Page.span(),
            "the large page's PAT bit moves to bit 7, leaving bit 12 to the address"
        );
