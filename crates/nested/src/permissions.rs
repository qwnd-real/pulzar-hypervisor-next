//! The register permission map a guest's guest runs with.
//!
//! Every model-specific register this hypervisor answers for the guest — its
//! interrupt controller, its memory-type ranges, the extension's registers,
//! the timestamp — would be reached by the guest's guest directly wherever the
//! guest did not intercept it, and what it reached would be the machine's. So
//! the map the processor is given intercepts the union of what the guest asked
//! for and what this hypervisor intercepts for the guest.
//!
//! What this hypervisor intercepts is taken from a map built once, from the
//! same lists the guest's own block is built from, and never edited. The
//! guest's own block's live map is no substitute: it hands registers to the
//! guest while the hardware drives its interrupt controller, and the guest's
//! guest never has that hardware — a register let through there would reach
//! the machine's controller.

use svm::permissions::{MSRPM_BYTES, MsrAccess, msrpm_position};

/// A register permission map, as its bytes.
pub type MsrMap = [u8; MSRPM_BYTES];

/// Adds every register `l0` intercepts to `map`, which holds what the guest
/// asked for — or nothing, where it asked for no register to be intercepted.
///
/// A quadword at a time: the image has no vector registers, and a byte at a
/// time is eight times the operations for the same bits.
pub fn compose(map: &mut MsrMap, l0: &MsrMap) {
    let words = map.as_chunks_mut::<QUADWORD>().0;
    for (word, required) in words.iter_mut().zip(l0.as_chunks::<QUADWORD>().0) {
        *word = (u64::from_ne_bytes(*word) | u64::from_ne_bytes(*required)).to_ne_bytes();
    }
}

/// Bytes in a quadword.
const QUADWORD: usize = size_of::<u64>();

const _: () = assert!(
    MSRPM_BYTES.is_multiple_of(QUADWORD),
    "a map is whole quadwords, so composing them leaves no byte out"
);

/// Whether `map` intercepts `access` of register `msr`, or `None` for a
/// register no map covers — which a map that is in force intercepts always.
#[must_use]
pub fn intercepts(map: &MsrMap, msr: u32, access: MsrAccess) -> Option<bool> {
    let permission = msrpm_position(msr)?;
    let bit = match access {
        MsrAccess::Read => permission.read,
        MsrAccess::Write => permission.write,
    };
    Some(map[bit.byte] & bit.mask() != 0)
}

#[cfg(test)]
mod tests {
    //! The union against the registers this hypervisor answers for the guest's
    //! interrupt controller, which are the ones a guest's guest would reach
    //! the machine's controller through.

    use svm::permissions::{MSRPM_BYTES, MsrAccess};

    use super::{MsrMap, compose, intercepts};

    /// What this hypervisor intercepts for the guest's controller.
    fn l0() -> MsrMap {
        let mut map = [0; MSRPM_BYTES];
        vcpu::guest_permissions(&mut map, vlapic::intercepted());
        map
    }

    #[test]
    fn the_controllers_registers_stay_intercepted_whatever_the_guest_asks() {
        let l0 = l0();
        for asked in [[0; MSRPM_BYTES], [0xFF; MSRPM_BYTES]] {
            let mut map: MsrMap = asked;
            compose(&mut map, &l0);
            // The task priority, end of interrupt, interrupt command and self
            // interrupt registers: the four a guest's guest could send or
            // retire interrupts on the machine's controller through.
            for msr in [0x808, 0x80B, 0x830, 0x83F] {
                for access in [MsrAccess::Read, MsrAccess::Write] {
                    assert_eq!(intercepts(&map, msr, access), Some(true), "{msr:#x}");
                }
            }
        }
    }

    #[test]
    fn what_the_guest_asks_for_is_kept() {
        let mut map: MsrMap = [0; MSRPM_BYTES];
        map[0] = 0b10;
        compose(&mut map, &l0());
        assert_eq!(intercepts(&map, 0, MsrAccess::Write), Some(true));
        assert_eq!(intercepts(&map, 0, MsrAccess::Read), Some(false));
        assert_eq!(intercepts(&map, 0x4000_0000, MsrAccess::Read), None);
    }
}
