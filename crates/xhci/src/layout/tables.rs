//! The tables of pointers a controller reads: xHCI §6.1, §6.5 and §6.6.
//!
//! Each entry is a bitfield that is also its memory image, so a table in
//! memory is a slice of them.

use bitfield_struct::bitfield;
use zerocopy::{
    FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned,
    little_endian::{U64, U128},
};

use super::{Ptr64, PtrPage};

/// Device Context Base Address Array element 1 to `MaxSlotsEn`: xHCI §6.1,
/// Table 6-2.
#[bitfield(u64, repr = U64, from = U64::new, into = U64::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct DcbaaEntry {
    /// RsvdZ, bits 5:0.
    #[bits(6)]
    __: u8,
    /// Device Context Base Address: the slot's output Device Context.
    #[bits(58)]
    pub device_context_base_address: Ptr64,
}

/// Device Context Base Address Array element 0: xHCI §6.1, Table 6-3.
///
/// Reserved and zero unless the controller asks for scratchpad buffers
/// (HCSPARAMS2 Max Scratchpad Buffers > 0).
#[bitfield(u64, repr = U64, from = U64::new, into = U64::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct DcbaaScratchpadEntry {
    /// RsvdZ, bits 5:0.
    #[bits(6)]
    __: u8,
    /// Scratchpad Buffer Array Base Address.
    #[bits(58)]
    pub scratchpad_buffer_array_base_address: Ptr64,
}

/// Event Ring Segment Table entry: xHCI §6.5, Figure 6-40, Tables 6-94 and
/// 6-95.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct EventRingSegmentTableEntry {
    /// RsvdZ, bits 5:0.
    #[bits(6)]
    __: u8,
    /// Ring Segment Base Address.
    #[bits(58)]
    pub ring_segment_base_address: Ptr64,
    /// Ring Segment Size: TRBs in the segment, 16 to 4096.
    pub ring_segment_size: u16,
    /// RsvdZ, offset 08h bits 31:16.
    __: u16,
    /// RsvdZ, offset 0Ch.
    __: u32,
}

/// Scratchpad Buffer Array element: xHCI §6.6, Table 6-96.
#[bitfield(u64, repr = U64, from = U64::new, into = U64::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct ScratchpadBufferEntry {
    /// RsvdZ, bits 11:0, and with a page size above 4 KiB the bits up to PSZ
    /// that the alignment of a page makes zero.
    #[bits(12)]
    __: u16,
    /// Scratchpad Buffer Base Address.
    #[bits(52)]
    pub scratchpad_buffer_base_address: PtrPage,
}

#[cfg(test)]
mod tests {
    use zerocopy::{IntoBytes, little_endian::U64};

    use super::{
        DcbaaEntry, DcbaaScratchpadEntry, EventRingSegmentTableEntry, ScratchpadBufferEntry,
    };
    use crate::{
        Iova,
        layout::{Ptr64, PtrPage},
    };

    /// A field at bits `high:low` of the Dword or Qword at byte `offset`, as
    /// `(first bit, width)`.
    const fn at(offset: usize, high: usize, low: usize) -> (usize, usize) {
        (offset * 8 + low, high - low + 1)
    }

    #[test]
    fn dcbaa_entries_are_tables_6_2_and_6_3() {
        assert_eq!(
            (
                DcbaaEntry::DEVICE_CONTEXT_BASE_ADDRESS_OFFSET,
                DcbaaEntry::DEVICE_CONTEXT_BASE_ADDRESS_BITS
            ),
            at(0x00, 63, 6)
        );
        assert_eq!(
            (
                DcbaaScratchpadEntry::SCRATCHPAD_BUFFER_ARRAY_BASE_ADDRESS_OFFSET,
                DcbaaScratchpadEntry::SCRATCHPAD_BUFFER_ARRAY_BASE_ADDRESS_BITS
            ),
            at(0x00, 63, 6)
        );
    }

    #[test]
    fn an_erst_entry_is_tables_6_94_and_6_95() {
        type E = EventRingSegmentTableEntry;
        let fields = [
            (
                E::RING_SEGMENT_BASE_ADDRESS_OFFSET,
                E::RING_SEGMENT_BASE_ADDRESS_BITS,
            ),
            (E::RING_SEGMENT_SIZE_OFFSET, E::RING_SEGMENT_SIZE_BITS),
        ];
        assert_eq!(fields, [at(0x00, 63, 6), at(0x08, 15, 0)]);
    }

    #[test]
    fn a_scratchpad_entry_is_table_6_96() {
        assert_eq!(
            (
                ScratchpadBufferEntry::SCRATCHPAD_BUFFER_BASE_ADDRESS_OFFSET,
                ScratchpadBufferEntry::SCRATCHPAD_BUFFER_BASE_ADDRESS_BITS
            ),
            at(0x00, 63, 12)
        );
    }

    #[test]
    fn entries_are_their_memory_images() {
        let segment = Ptr64::new(Iova::new(0x8_1234_5640)).expect("aligned");
        let entry = EventRingSegmentTableEntry::new()
            .with_ring_segment_base_address(segment)
            .with_ring_segment_size(256);
        let bytes: [u8; 16] = zerocopy::transmute!([U64::new(0x8_1234_5640), U64::new(256)]);
        assert_eq!(entry.as_bytes(), bytes);

        let context = Ptr64::new(Iova::new(0x7FC0)).expect("aligned");
        let slot = DcbaaEntry::new().with_device_context_base_address(context);
        assert_eq!(slot.as_bytes(), 0x7FC0_u64.to_le_bytes());

        let page = PtrPage::new(Iova::new(0x0003_0000)).expect("aligned");
        let buffer = ScratchpadBufferEntry::new().with_scratchpad_buffer_base_address(page);
        assert_eq!(buffer.as_bytes(), 0x0003_0000_u64.to_le_bytes());
    }
}
