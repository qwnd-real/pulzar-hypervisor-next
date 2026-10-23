//! What a Hyper-V writes into the control blocks of its own guests, and the
//! pages they name.
//!
//! The architecture leaves the last 32 bytes of a control block's control area
//! to software, with clean bit 31 to say they are unchanged, and a Hyper-V
//! under a hypervisor that speaks this interface puts its enlightenments
//! there: which of them the block's guest runs with, which of its virtual
//! machines and virtual processors the block is, and where the page is that it
//! holds a guest's translations still in use by.
//!
//! - **The register permission map**: where on, a block whose clean bit 31 is
//!   set has the map it had at its last entry, and it is not to be watched for
//!   changes.
//! - **The nested translation buffer**: where on, flushing the block's address
//!   space identifier — at `VMRUN`, by moving it to another, or with `INVLPGA`
//!   — flushes only translations of its linear addresses. The nested ones are
//!   flushed by call.
//! - **Direct flushes**: where on, and the guest's processor assist page says
//!   it wants them too, the block's guest's calls to flush its translations are
//!   answered underneath the guest. Afterwards, where the page the block names
//!   says the guest's translations are held in use, the guest is told with an
//!   exit of its guest it did not otherwise see.

use bitfield_struct::bitfield;

/// The clean bit saying the enlightenments, and the register permission map
/// they may cover, are unchanged since the block's last entry.
pub const CLEAN: u32 = 1 << 31;

/// The exit code of an exit of a guest's guest that the interface defines,
/// which the architecture reserves for software.
pub const EXIT_CODE: u64 = 0xF000_0000;

/// The first exit information of that exit after a direct flush, while the
/// guest holds its guest's translations in use.
pub const TRAP_AFTER_FLUSH: u64 = 1;

/// Where in the processor assist page the guest says which nested
/// enlightenments it wants for its guests.
pub const ASSIST_NESTED_FEATURES: u64 = 32;

/// The bit of that word saying it wants its guests' flush calls answered
/// underneath it.
pub const DIRECT_HYPERCALL: u32 = 1 << 0;

/// Which of the enlightenments a block's guest runs with.
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
pub struct Controls {
    /// Its calls to flush its translations are answered underneath its
    /// hypervisor.
    pub nested_flush_virtual_hypercall: bool,
    /// Its register permission map is unchanged where clean bit 31 says so.
    pub msr_bitmap: bool,
    /// Flushing its address space identifier leaves its nested translations.
    pub enlightened_npt_tlb: bool,
    #[bits(29)]
    __: u32,
}

/// The enlightenments of one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Enlightenments {
    /// Which of them the block's guest runs with.
    pub controls: Controls,
    /// The virtual processor the block is.
    pub vp_id: u32,
    /// The virtual machine it belongs to.
    pub vm_id: u64,
    /// Where the page is whose first doubleword counts the guest's holds on
    /// its guests' translations.
    pub partition_assist_page: u64,
}

impl Enlightenments {
    /// A block with none of them.
    pub const NONE: Self = Self {
        controls: Controls::new(),
        vp_id: 0,
        vm_id: 0,
        partition_assist_page: 0,
    };

    /// The enlightenments the 32 bytes software is left at the end of a
    /// control area hold.
    #[must_use]
    pub fn from_bytes(bytes: &[u8; AREA_BYTES]) -> Self {
        let dword = |at: usize| {
            let mut word = [0; 4];
            word.copy_from_slice(&bytes[at..at + 4]);
            u32::from_le_bytes(word)
        };
        let qword = |at: usize| {
            let mut word = [0; 8];
            word.copy_from_slice(&bytes[at..at + 8]);
            u64::from_le_bytes(word)
        };
        Self {
            controls: Controls::from_bits(dword(CONTROLS)),
            vp_id: dword(VP_ID),
            vm_id: qword(VM_ID),
            partition_assist_page: qword(PARTITION_ASSIST_PAGE),
        }
    }
}

/// Bytes the enlightenments take.
pub const AREA_BYTES: usize = 32;

/// Where in them the controls are.
const CONTROLS: usize = 0x00;

/// Where the virtual processor is.
const VP_ID: usize = 0x04;

/// Where the virtual machine is.
const VM_ID: usize = 0x08;

/// Where the partition assist page is.
const PARTITION_ASSIST_PAGE: usize = 0x10;

#[cfg(test)]
mod tests {
    //! The area's layout.

    use super::{AREA_BYTES, Enlightenments};

    #[test]
    fn every_field_is_where_the_specification_puts_it() {
        let mut bytes = [0; AREA_BYTES];
        bytes[0] = 0b101;
        bytes[4..8].copy_from_slice(&7_u32.to_le_bytes());
        bytes[8..16].copy_from_slice(&0x1122_3344_5566_7788_u64.to_le_bytes());
        bytes[16..24].copy_from_slice(&0xABC_D000_u64.to_le_bytes());
        bytes[24..].fill(0xFF);
        let enlightened = Enlightenments::from_bytes(&bytes);
        assert!(enlightened.controls.nested_flush_virtual_hypercall());
        assert!(!enlightened.controls.msr_bitmap());
        assert!(enlightened.controls.enlightened_npt_tlb());
        assert_eq!(enlightened.vp_id, 7);
        assert_eq!(enlightened.vm_id, 0x1122_3344_5566_7788);
        assert_eq!(enlightened.partition_assist_page, 0xABC_D000);
        assert_eq!(
            Enlightenments::from_bytes(&[0; AREA_BYTES]),
            Enlightenments::NONE
        );
    }
}
