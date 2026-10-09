//! The image as the hypervisor will load it: its sections, where it starts,
//! and the memory around it.

use std::vec::Vec;

use crate::{
    Access, Region,
    image::{ENTRY, SECTIONS},
    layout::{self, IMAGE_BASE, MAPPED_END},
};

/// Bytes in a page.
const PAGE: u64 = 0x1000;

/// The fixed regions, in the order of their addresses.
const REGIONS: [Region; 4] = [
    layout::PAGING,
    layout::MAILBOX,
    layout::CRB_WINDOW,
    layout::STACK,
];

/// The memory the enclave may take of the hypervisor's own: the size of the
/// chunk the hypervisor reserves was left as it was for the TPM, on the
/// strength of the enclave's taking no more than this.
const BUDGET: u64 = 4 << 20;

/// The pages a range covers.
fn pages(size: u64) -> u64 {
    size.div_ceil(PAGE)
}

#[test]
fn places_each_section_on_its_own_pages_above_the_rest() {
    // The image's headers are its first page, which is not loaded.
    let mut end = IMAGE_BASE + PAGE;
    for section in SECTIONS {
        assert!(section.address.is_multiple_of(PAGE), "{section:x?}");
        assert!(
            section.address >= end,
            "{section:x?} overlaps what is below it"
        );
        assert!(section.bytes.len() as u64 <= section.size, "{section:x?}");
        end = section.address + pages(section.size) * PAGE;
    }
    assert!(
        end <= MAPPED_END,
        "the image ends past what the enclave maps"
    );
}

#[test]
fn starts_in_its_code() {
    assert!(SECTIONS.iter().any(|section| {
        section.access == Access::Execute
            && (section.address..section.address + section.size).contains(&ENTRY)
    }));
}

#[test]
fn has_code_constants_and_data() {
    let accesses: Vec<Access> = SECTIONS.iter().map(|section| section.access).collect();
    for access in [Access::Execute, Access::Read, Access::Write] {
        assert!(accesses.contains(&access), "{access:?}");
    }
}

#[test]
fn keeps_its_fixed_regions_apart_and_below_the_image() {
    let mut end = 0;
    for region in REGIONS {
        assert!(
            region.base.is_multiple_of(PAGE) && region.size.is_multiple_of(PAGE),
            "{region:x?}"
        );
        assert!(region.base > end, "{region:x?} is not apart from below");
        end = region.base + region.size;
    }
    assert!(end < IMAGE_BASE);
}

/// The largest command the TPM takes, which is what it reports as
/// `TPM_PT_MAX_COMMAND_SIZE`, fits the mailbox's input.
const _: () = assert!(layout::mailbox::INPUT_CAPACITY >= 4096 - 0x80);

#[test]
fn fits_the_memory_the_hypervisor_spares_it() {
    let image: u64 = SECTIONS
        .iter()
        .map(|section| pages(section.size) * PAGE)
        .sum();
    let bytes: u64 = SECTIONS
        .iter()
        .map(|section| section.bytes.len() as u64)
        .sum();
    // What the hypervisor's image carries, and what the enclave's memory
    // takes: the loaded sections and the regions of its own. The window's
    // pages are the guest's.
    let total = bytes + image + layout::PAGING.size + layout::MAILBOX.size + layout::STACK.size;
    assert!(
        total <= BUDGET,
        "the enclave takes {total:#x} bytes, carried {bytes:#x} and loaded {image:#x}"
    );
}
