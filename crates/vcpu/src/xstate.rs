//! The guest's extended state, and setting it aside while other code runs on
//! its processor.
//!
//! The extended state is the x87, vector and mask registers and their control
//! words. Nothing this image compiles touches them — see the crate's
//! documentation — so the guest's are live in the processor for as long as the
//! hypervisor runs. Code that does use them, run on a processor in the guest's
//! place, finds the guest's there and has to leave them as it found them.
//!
//! # The processor has to be told first
//!
//! `XSAVE` and its relatives fault unless `CR4.OSXSAVE` is set, and so does
//! reading or writing `XCR0`; vector instructions fault unless `CR4.OSFXSR`
//! is. Those are the host's bits: `VMRUN` loads the guest's `CR4` and
//! `#VMEXIT` puts the host's back, so the guest neither sees nor depends on
//! them. [`enable`] sets them, once on each processor.

use x86_64::registers::control::{Cr4, Cr4Flags};

/// The bits of `CR4` that let a processor save and restore extended state and
/// run code that uses it.
const EXTENDED: Cr4Flags = Cr4Flags::OSFXSR
    .union(Cr4Flags::OSXMMEXCPT_ENABLE)
    .union(Cr4Flags::OSXSAVE);

/// Lets the calling processor save and restore extended state, if it has
/// `XSAVE`.
///
/// Sets `CR4.OSFXSR`, `CR4.OSXMMEXCPT` and `CR4.OSXSAVE`, and on a processor
/// that does not implement all three sets none of them: without `XSAVE` there
/// is nothing they would enable.
pub fn enable() {
    if processor::implemented().cr4 & EXTENDED.bits() != EXTENDED.bits()
        || Cr4::read().contains(EXTENDED)
    {
        return;
    }
    // SAFETY: the processor implements all three bits, so setting them does not
    // fault. None of them changes a translation or a protection: they say that
    // extended state is saved by software and how an unmasked vector
    // floating-point exception is reported, and the host executes no vector
    // instruction. `CR4` is host state that `VMRUN` swaps for the guest's, and
    // the guest is told `CR4.OSXSAVE` from its own `CR4`, never this one.
    unsafe { Cr4::update(|flags| flags.insert(EXTENDED)) };
}
