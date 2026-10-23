//! Guest access intent and page-level protection, independent of table shape.

use x86_64::structures::idt::PageFaultErrorCode;

use crate::{Addressing, MemoryError};

/// The architectural access whose page permissions a software walk checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// An explicit data read at the guest's current privilege level.
    Read,
    /// An explicit data write at the guest's current privilege level.
    Write,
    /// An instruction fetch at the guest's current privilege level.
    Execute,
}

/// The bit of an entry permitting a write through it.
const WRITE: u64 = 1 << 1;
/// The bit of an entry marking what it describes user.
const USER: u64 = 1 << 2;
/// The bit of an entry denying execution through it.
const NO_EXECUTE: u64 = 1 << 63;

/// The page permissions accumulated over all traversed entries.
#[derive(Clone, Copy, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a separate right an entry can withhold"
)]
pub(crate) struct Permissions {
    writable: bool,
    /// What `writable` was before the entry last included.
    parents_writable: bool,
    user: bool,
    executable: bool,
}

/// Whether a leaf marks the page it describes for a supervisor shadow stack
/// of the second set of page tables: no-execute and supervisor, under
/// entries that all permit a write, `parents_writable` saying whether they
/// do.
pub(crate) const fn designates_shadow_stack(leaf: u64, parents_writable: bool) -> bool {
    parents_writable && leaf & NO_EXECUTE != 0 && leaf & USER == 0
}

impl Permissions {
    /// Starts a walk with no permission restriction.
    pub(crate) const fn new() -> Self {
        Self {
            writable: true,
            parents_writable: true,
            user: true,
            executable: true,
        }
    }

    /// Accumulates restrictions from one paging entry.
    pub(crate) fn include(&mut self, entry: u64) {
        self.parents_writable = self.writable;
        self.writable &= entry & WRITE != 0;
        self.user &= entry & USER != 0;
        self.executable &= entry & NO_EXECUTE == 0;
    }

    /// Whether `leaf`, the entry included last, marks its page for a
    /// supervisor shadow stack.
    pub(crate) const fn shadow_stack_page(self, leaf: u64) -> bool {
        designates_shadow_stack(leaf, self.parents_writable)
    }

    /// Checks the final effective rights against the attempted guest access.
    pub(crate) fn check(
        self,
        addressing: &Addressing,
        linear: u64,
        access: Access,
        leaf: u64,
    ) -> Result<(), MemoryError> {
        let user = addressing.cpl == 3;
        let write = access == Access::Write;
        let execute = access == Access::Execute;
        let denied = (user && !self.user)
            || (write && !self.writable && (user || addressing.write_protected()))
            || (execute && !self.executable)
            || (!user
                && self.user
                && if execute {
                    addressing.supervisor_execution_prevented()
                } else {
                    addressing.supervisor_access_prevented()
                });
        if denied {
            return Err(fault(addressing, linear, access, PROTECTION));
        }
        if self.user && !execute && addressing.protection_keys_enabled() {
            const KEY_SHIFT: u32 = 59;
            const KEY_MASK: u64 = 0xF;
            let pkru = addressing.pkru.ok_or(MemoryError::ProtectionKeyState)?;
            let pair = (u64::from(pkru) >> (2 * ((leaf >> KEY_SHIFT) & KEY_MASK))) & 3;
            if pair & 1 != 0 || (pair & 2 != 0 && write && (user || addressing.write_protected())) {
                return Err(fault(addressing, linear, access, PROTECTION | KEY));
            }
        }
        Ok(())
    }
}

/// A present entry denied the requested access.
pub(crate) const PROTECTION: PageFaultErrorCode = PageFaultErrorCode::PROTECTION_VIOLATION;
/// A present entry contains a reserved encoding.
pub(crate) const RESERVED: PageFaultErrorCode = PageFaultErrorCode::MALFORMED_TABLE;
const KEY: PageFaultErrorCode = PageFaultErrorCode::PROTECTION_KEY;

/// Builds the access-dependent page-fault error code. SMEP makes fetch faults
/// distinguishable even when no-execute paging is disabled.
pub(crate) fn fault(
    addressing: &Addressing,
    linear: u64,
    access: Access,
    mut reason: PageFaultErrorCode,
) -> MemoryError {
    reason.set(PageFaultErrorCode::CAUSED_BY_WRITE, access == Access::Write);
    reason.set(PageFaultErrorCode::USER_MODE, addressing.cpl == 3);
    reason.set(
        PageFaultErrorCode::INSTRUCTION_FETCH,
        access == Access::Execute
            && (addressing.no_execute_enabled() || addressing.supervisor_execution_prevented()),
    );
    // The architectural error code is 32 bits even though x86_64's flag type
    // uses a 64-bit backing integer. All flags composed above lie below bit 32.
    let [byte0, byte1, byte2, byte3, ..] = reason.bits().to_le_bytes();
    let error_code = u32::from_le_bytes([byte0, byte1, byte2, byte3]);
    MemoryError::PageFault { linear, error_code }
}
