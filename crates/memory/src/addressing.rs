//! How a guest turns an address into a physical one.
//!
//! Control registers, privilege, protection state and segment bases determine
//! translation and access rights. They are gathered here
//! rather than passed around individually because they are only meaningful
//! together — paging enabled with the extension bit clear is a different
//! machine from paging enabled with it set, and reading one without the other
//! is how a walker ends up confidently walking the wrong shape of table.
//!
//! [`Addressing::from_save`] accepts a saved control block or firmware
//! snapshot. Runtime callers use [`Addressing::from_vcpu`] to include
//! protection-key rights left live in the physical processor by the world
//! switch.

use npt::nested::NptFormat;
use svm::SaveArea;
use x86_64::registers::{
    control::{Cr0Flags, Cr4Flags, EferFlags},
    rflags::RFlags,
};

use crate::NestedTables;

/// Bit of `CR0` that turns the guest's own page tables on.
const PG: u64 = 1 << 31;
/// Bit of `CR4` that widens a page table entry to eight bytes and adds a level.
const PAE: u64 = 1 << 5;
/// Bit of `CR4` that lets a page directory entry describe four megabytes.
const PSE: u64 = 1 << 4;
/// Bit of `CR4` that adds a fifth level of page table.
const LA57: u64 = 1 << 12;
/// Bit of `EFER` that says the processor is really in long mode, as opposed to
/// having merely been told to enter it.
const LMA: u64 = 1 << 10;

/// The privilege of a user access, which every access at the nested level is
/// but under the guest-mode execute trap.
const USER: u8 = 3;

/// The privilege a walk under the guest-mode execute trap is made at, which
/// no entry's user bit restricts.
const SUPERVISOR: u8 = 0;

/// How a guest translates its addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Addressing {
    cr0: u64,
    cr3: u64,
    cr4: u64,
    efer: u64,
    bases: [u64; 6],
    long: bool,
    default_size: bool,
    /// Effective guest privilege for explicit memory accesses.
    pub(crate) cpl: u8,
    /// Guest flags, including the explicit-access SMAP override.
    pub(crate) rflags: u64,
    /// Implemented physical-address width, bounded by the paging format.
    pub(crate) physical_bits: u8,
    /// Whether the exposed processor supports 1 GiB leaves.
    pub(crate) gib_pages: bool,
    /// Captured live protection-key rights, absent for introspection-only
    /// state.
    pub(crate) pkru: Option<u32>,
}

impl Addressing {
    /// How the guest a state-save area describes translates.
    #[must_use]
    pub fn from_save(save: &SaveArea) -> Self {
        Self {
            cr0: save.cr0,
            cr3: save.cr3,
            cr4: save.cr4,
            efer: save.efer,
            bases: [
                save.es.base,
                save.cs.base,
                save.ss.base,
                save.ds.base,
                save.fs.base,
                save.gs.base,
            ],
            long: save.cs.attributes.long(),
            default_size: save.cs.attributes.default_size(),
            cpl: if save.cr0 & Cr0Flags::PROTECTED_MODE_ENABLE.bits() == 0 {
                0
            } else if save.rflags & RFlags::VIRTUAL_8086_MODE.bits() != 0 {
                3
            } else {
                save.cpl
            },
            rflags: save.rflags,
            physical_bits: processor::physical_address_bits().min(52),
            gib_pages: processor::features().contains(processor::Features::GIB_PAGES),
            pkru: None,
        }
    }

    /// How the processor translates through a guest's nested page tables
    /// `tables`: in the shape the guest's own paging mode gives them, as a
    /// user access that the guest's write protection does not concern, with
    /// no-execute where the guest enabled it and nothing else of the guest's
    /// protection state.
    ///
    /// Under the guest-mode execute trap the access is a supervisor's instead,
    /// which every entry's user bit permits and a read-only entry still
    /// refuses a write — with the protection from executing user pages
    /// standing for the trap where `supervisor` says the guest's guest made
    /// it at a supervisor privilege.
    ///
    /// A supervisor shadow-stack access, which only a page marked for one
    /// permits, is a supervisor's that neither an entry's user bit nor its
    /// write protection restricts: the page's marking is what is judged.
    ///
    /// The physical address width and 1 GiB pages are what the guest is shown
    /// of the machine, which is what its entries are judged against.
    pub(crate) const fn nested(
        tables: &NestedTables,
        supervisor: bool,
        shadow_stack: bool,
    ) -> Self {
        let NestedTables {
            format,
            root,
            nxe,
            physical_bits,
            gib_pages,
            gmet,
            ..
        } = *tables;
        let no_execute = if nxe {
            EferFlags::NO_EXECUTE_ENABLE.bits()
        } else {
            0
        };
        let long = EferFlags::LONG_MODE_ENABLE.bits() | LMA | no_execute;
        let (cr4, efer) = match format {
            NptFormat::Legacy2 { pse: true } => (PSE, 0),
            NptFormat::Legacy2 { pse: false } => (0, 0),
            NptFormat::Pae3 => (PAE, no_execute),
            NptFormat::Long4 => (PAE, long),
            NptFormat::Long5 => (PAE | LA57, long),
        };
        let (cr0, cr4, cpl) = match (shadow_stack, gmet, supervisor) {
            (true, ..) => (0, cr4, SUPERVISOR),
            (false, false, _) => (0, cr4, USER),
            (false, true, false) => (Cr0Flags::WRITE_PROTECT.bits(), cr4, SUPERVISOR),
            (false, true, true) => (
                Cr0Flags::WRITE_PROTECT.bits(),
                cr4 | Cr4Flags::SUPERVISOR_MODE_EXECUTION_PROTECTION.bits(),
                SUPERVISOR,
            ),
        };
        Self {
            cr0: PG | Cr0Flags::PROTECTED_MODE_ENABLE.bits() | cr0,
            cr3: root,
            cr4,
            efer,
            bases: [0; 6],
            long: false,
            default_size: false,
            cpl,
            rflags: 0,
            physical_bits,
            gib_pages,
            pkru: None,
        }
    }

    /// Captures addressing and live protection-key rights from the guest
    /// currently assigned to this physical processor.
    ///
    /// The `FS` and `GS` bases come from where the virtual processor keeps the
    /// registers `VMLOAD` carries, which is the same place whichever control
    /// block it is running; everything else from the guest that exited.
    #[must_use]
    pub fn from_vcpu(vcpu: &vcpu::Vcpu) -> Self {
        let mut state = Self::from_save(vcpu.save());
        let vmload = vcpu.vmload_set();
        state.bases[Segment::Fs as usize] = vmload.fs().base;
        state.bases[Segment::Gs as usize] = vmload.gs().base;
        vcpu.protection_key_rights()
            .map_or(state, |rights| state.with_protection_key_rights(rights))
    }

    /// Adds the guest's live protection-key rights, which ordinary SVM state
    /// saves do not contain. Callers must capture them before changing PKRU.
    #[must_use]
    pub const fn with_protection_key_rights(mut self, pkru: u32) -> Self {
        self.pkru = Some(pkru);
        self
    }

    /// The same guest translating through the page tables at `root` instead,
    /// as a `CR3` value holds them.
    #[must_use]
    pub const fn with_root(mut self, root: u64) -> Self {
        self.cr3 = root;
        self
    }

    /// The effective current privilege, including real and virtual-8086 modes.
    #[must_use]
    pub const fn cpl(&self) -> u8 {
        self.cpl
    }

    /// Whether an address is canonical for the guest's active paging mode.
    /// Legacy and unpaged address formation does not impose canonicality.
    #[must_use]
    pub const fn canonical(&self, linear: u64) -> bool {
        let sign = match self.mode() {
            Mode::Long => 47,
            Mode::FiveLevel => 56,
            _ => return true,
        };
        let upper = linear >> sign;
        upper == 0 || upper == u64::MAX >> sign
    }

    /// Whether supervisor writes obey read-only page permissions.
    pub(crate) const fn write_protected(&self) -> bool {
        self.cr0 & Cr0Flags::WRITE_PROTECT.bits() != 0
    }

    /// Whether paging entries contain an active no-execute bit.
    pub(crate) const fn no_execute_enabled(&self) -> bool {
        self.cr4 & PAE != 0 && self.efer & EferFlags::NO_EXECUTE_ENABLE.bits() != 0
    }

    /// Whether supervisor instruction fetches from user pages are prohibited.
    pub(crate) const fn supervisor_execution_prevented(&self) -> bool {
        self.cr4 & Cr4Flags::SUPERVISOR_MODE_EXECUTION_PROTECTION.bits() != 0
    }

    /// Whether explicit supervisor data accesses to user pages are prohibited.
    pub(crate) const fn supervisor_access_prevented(&self) -> bool {
        self.cr4 & Cr4Flags::SUPERVISOR_MODE_ACCESS_PREVENTION.bits() != 0
            && self.rflags & RFlags::ALIGNMENT_CHECK.bits() == 0
    }

    /// Whether long-mode user pages use their protection-key field.
    pub(crate) const fn protection_keys_enabled(&self) -> bool {
        self.efer & LMA != 0 && self.cr4 & Cr4Flags::PROTECTION_KEY_USER.bits() != 0
    }

    /// Through what, if anything, this guest's addresses are translated.
    #[must_use]
    pub const fn mode(&self) -> Mode {
        if self.cr0 & PG == 0 {
            Mode::Unpaged
        } else if self.cr4 & PAE == 0 {
            Mode::Legacy
        } else if self.efer & LMA == 0 {
            Mode::Pae
        } else if self.cr4 & LA57 == 0 {
            Mode::Long
        } else {
            Mode::FiveLevel
        }
    }

    /// The root of the guest's own page tables, as a guest physical address.
    ///
    /// The low bits are the caller's to interpret, because what they hold
    /// depends on the mode: a process-context identifier under one control
    /// register bit, cache hints without it, and under the page-address
    /// extension a thirty-two-byte-aligned pointer rather than a page-aligned
    /// one.
    #[must_use]
    pub const fn root(&self) -> u64 {
        self.cr3
    }

    /// Whether the guest is executing 64-bit code: long mode must be active
    /// and the cached code segment must select it. A compatibility segment
    /// clears L, and a legacy guest ignores that cached attribute.
    #[must_use]
    pub const fn long_mode(&self) -> bool {
        self.efer & LMA != 0 && self.long
    }

    /// Whether the code segment's default operand and address size is the wider
    /// of the two it can be. Meaningless together with
    /// [`Addressing::long_mode`], which the architecture forbids.
    #[must_use]
    pub const fn default_size(&self) -> bool {
        self.default_size
    }

    /// Whether a page directory entry of this guest may describe four
    /// megabytes.
    ///
    /// Without the size extension, the directory page-size bit is ignored
    /// and the entry continues to describe the next table.
    #[must_use]
    pub const fn large_pages(&self) -> bool {
        self.cr4 & PSE != 0
    }

    /// The saved hidden base of this segment.
    ///
    /// The caller applies execution-mode rules when forming an address. A
    /// saved base can remain nonzero even when 64-bit code ignores it.
    #[must_use]
    pub const fn base(&self, segment: Segment) -> u64 {
        self.bases[segment as usize]
    }
}

/// Through what, if anything, a guest's addresses are translated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Not translated at all: what the guest computes is what it reaches. Real
    /// mode and protected mode without paging both look like this, and a
    /// processor being brought up spends its first instructions here.
    Unpaged,
    /// Two levels of four-byte entries, describing four kilobytes or, with the
    /// size extension, four megabytes.
    Legacy,
    /// Four pointers, then two levels of eight-byte entries: four kilobytes or
    /// two megabytes, with thirty-two-bit addresses reaching physical memory
    /// above four gigabytes.
    Pae,
    /// Four levels of eight-byte entries: four kilobytes, two megabytes or one
    /// gigabyte.
    Long,
    /// Five levels, with 57-bit canonical linear addresses. The host's own
    /// address space remains independent of the guest's paging mode.
    FiveLevel,
}

/// Which segment an address is an offset within.
///
/// The order is the architecture's own encoding of them, which is what lets the
/// base be an index rather than a match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Segment {
    /// The extra segment, which the writing string instructions always use.
    Es,
    /// The code segment.
    Cs,
    /// The stack segment.
    Ss,
    /// The data segment, which an ordinary memory operand uses unless a prefix
    /// says otherwise.
    Ds,
    /// The first of the two segments whose base is fully 64-bit.
    Fs,
    /// The second, and the one the swap-base instruction exchanges.
    Gs,
}

const _: () = assert!(
    Segment::Es as usize == 0 && Segment::Gs as usize == 5,
    "the segments must index the array of bases in the architecture's own order",
);

#[cfg(test)]
mod tests {
    //! Execution width and paging shape are independent mode decisions.

    use svm::SaveArea;
    use x86_64::registers::control::Cr0Flags;

    use super::{Addressing, LMA, Mode, PAE, PG};

    #[test]
    fn sixty_four_bit_code_requires_active_long_mode_and_the_code_attribute() {
        for (active, code_long) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut save = SaveArea::zeroed();
            save.cr0 = Cr0Flags::PROTECTED_MODE_ENABLE.bits() | PG;
            save.cr4 = PAE;
            save.efer = if active { LMA } else { 0 };
            save.cs.attributes = save.cs.attributes.with_long(code_long);
            let addressing = Addressing::from_save(&save);
            assert_eq!(addressing.long_mode(), active && code_long);
            assert_eq!(
                addressing.mode(),
                if active { Mode::Long } else { Mode::Pae }
            );
        }
    }
}
