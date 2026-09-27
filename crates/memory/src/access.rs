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

/// The page permissions accumulated over all traversed entries.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Permissions {
    writable: bool,
    user: bool,
    executable: bool,
}

impl Permissions {
    /// Starts a walk with no permission restriction.
    pub(crate) const fn new() -> Self {
        Self {
            writable: true,
            user: true,
            executable: true,
        }
    }

    /// Accumulates restrictions from one paging entry.
    pub(crate) fn include(&mut self, entry: u64) {
        const WRITE: u64 = 1 << 1;
        const USER: u64 = 1 << 2;
        const NX: u64 = 1 << 63;
        self.writable &= entry & WRITE != 0;
        self.user &= entry & USER != 0;
        self.executable &= entry & NX == 0;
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
