//! Reading the protection-key state the world switch leaves live.
//!
//! The host maps its code, data, stack and interrupt-handler storage as
//! supervisor pages. Temporarily enabling user-page protection keys therefore
//! cannot restrict a host access, including one made by an NMI handler.

use core::arch::asm;

use processor::Features;
use svm::SaveArea;
use x86_64::{
    instructions::interrupts,
    registers::control::{Cr4, Cr4Flags, EferFlags},
};

/// Reads the current guest's rights only when its mode applies them.
pub(crate) fn read(save: &SaveArea) -> Option<u32> {
    if !processor::features().contains(Features::PROTECTION_KEYS)
        || save.efer & EferFlags::LONG_MODE_ACTIVE.bits() == 0
        || save.cr4 & Cr4Flags::PROTECTION_KEY_USER.bits() == 0
    {
        return None;
    }

    Some(interrupts::without_interrupts(|| {
        let original = Cr4::read_raw();
        let enabled = original | Cr4Flags::PROTECTION_KEY_USER.bits();
        if original != enabled {
            // SAFETY: the feature check proves PKE is supported. Only that bit
            // changes, and the host's supervisor mappings are unaffected by
            // PKRU, including during an NMI. Ordinary interrupts are masked.
            unsafe { Cr4::write_raw(enabled) };
        }

        let rights: u32;
        // SAFETY: this processor implements PKRU, CR4.PKE is set and ECX is
        // zero. RDPKRU changes only the declared outputs and leaves PKRU live
        // for the same guest that owns this processor across the world switch.
        unsafe {
            asm!(
                "rdpkru",
                in("ecx") 0_u32,
                out("eax") rights,
                out("edx") _,
                options(nomem, nostack, preserves_flags),
            );
        }

        if original != enabled {
            // SAFETY: this restores the exact CR4 value read above. Ordinary
            // interrupts stayed masked and no intervening code changes CR4.
            unsafe { Cr4::write_raw(original) };
        }
        rights
    }))
}
