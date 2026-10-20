//! The doorbell: how the host tells a processor inside its guest that its
//! register page holds a new request.

use cpu::ApicId;
use svm::avic::{AVIC_DOORBELL, Doorbell};
use x86_64::registers::model_specific::Msr;

/// Rings the physical processor `target`, answering whether the doorbell
/// could name it.
///
/// The processor re-evaluates its register page without an exit if it is
/// running a guest the hardware drives, and ignores the ring otherwise — which
/// is safe for a ring that lands in the host, because entering a guest
/// evaluates the page anyway.
pub(crate) fn ring(target: ApicId) -> bool {
    let Some(doorbell) = u16::try_from(target.get())
        .ok()
        .and_then(|id| Doorbell::new().with_host_apic_id_checked(id).ok())
    else {
        return false;
    };
    // SAFETY: the register exists on every processor that provisioned hardware
    // delivery, which is the only kind a ring is made on; writing it signals the
    // physical processor named and changes nothing else.
    unsafe { Msr::new(AVIC_DOORBELL).write(doorbell.into_bits()) };
    true
}
