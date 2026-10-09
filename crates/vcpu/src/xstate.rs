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
//!
//! # Where it is set aside to
//!
//! An [`Area`] holds the components one [`Mask`] names — exactly those the
//! code run in the guest's place can change, and none it cannot — in the
//! compacted form `XSAVEC` writes, sized from what the processor reports. A
//! component the guest has in its initial state takes no time to save and
//! restore in that form.

use alloc::{boxed::Box, vec};
use core::arch::x86_64::{_xrstor64, _xsavec64};

use x86_64::registers::{
    control::{Cr4, Cr4Flags},
    xcontrol::XCr0Flags,
};

use crate::VcpuError;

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

/// Which components of the extended state are set aside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mask {
    /// The x87, SSE and AVX registers and their control words: everything
    /// code built for AVX2 can change.
    Avx2,
    /// Those, and the mask registers and the wider and further vector
    /// registers of AVX-512: everything code built for AVX-512 can change.
    Avx512,
}

impl Mask {
    /// The components, as `XCR0` names them.
    #[must_use]
    pub const fn components(self) -> XCr0Flags {
        let avx2 = XCr0Flags::X87.union(XCr0Flags::SSE).union(XCr0Flags::AVX);
        match self {
            Self::Avx2 => avx2,
            Self::Avx512 => avx2
                .union(XCr0Flags::OPMASK)
                .union(XCr0Flags::ZMM_HI256)
                .union(XCr0Flags::HI16_ZMM),
        }
    }
}

/// Memory one set of extended state is saved to.
///
/// In the compacted form, holding exactly the components of its [`Mask`], and
/// aligned as the instructions require. A new one holds those components as
/// they are at reset, so the first restore from it starts code with zeroed
/// registers and the default control words.
#[derive(Debug)]
pub struct Area {
    /// The components it holds.
    mask: Mask,
    /// The area itself, a whole number of aligned lines at least as long as
    /// the processor said the components take.
    lines: Box<[Line]>,
}

impl Area {
    /// An area for `mask`'s components, holding their state at reset.
    ///
    /// # Errors
    ///
    /// [`VcpuError::NoExtendedState`] if this processor cannot save those
    /// components in the compacted form: it has no `XSAVE` or no `XSAVEC`, or
    /// lacks one of the components.
    pub fn new(mask: Mask) -> Result<Self, VcpuError> {
        let size = processor::xsave()
            .and_then(|xsave| xsave.compacted_size(mask.components()))
            .ok_or(VcpuError::NoExtendedState { mask })?;
        Ok(Self {
            mask,
            lines: initial(mask, size),
        })
    }

    /// The components it holds.
    #[must_use]
    pub const fn mask(&self) -> Mask {
        self.mask
    }

    /// Saves the processor's state of this area's components into it, with
    /// `XSAVEC`.
    ///
    /// # Safety
    ///
    /// [`enable`] has run on the calling processor, and `XCR0` enables every
    /// component of this area's mask.
    pub unsafe fn save(&mut self) {
        let components = self.mask.components().bits();
        // SAFETY: the processor has `XSAVEC` and these components, or `new`
        // would have refused the area; `CR4.OSXSAVE` is set and `XCR0` enables
        // the components, as the caller guarantees, so the instruction neither
        // faults nor saves less than it is asked to. It writes the compacted
        // area of exactly these components, which this one is aligned for and
        // at least as long as, and changes no register.
        unsafe { _xsavec64(self.lines.as_mut_ptr().cast(), components) };
    }

    /// Loads this area's components into the processor, with `XRSTOR`.
    ///
    /// # Safety
    ///
    /// As for [`Area::save`]. And nothing running on the calling processor may
    /// keep a value in, or depend on, any register this loads: the x87, vector
    /// and mask registers and their control words. Code built for this image's
    /// soft-float target never does; a build for a target with vector
    /// registers does.
    pub unsafe fn restore(&self) {
        let components = self.mask.components().bits();
        // SAFETY: the processor has the compacted form of `XRSTOR` and
        // `CR4.OSXSAVE` is set, and `XCR0` enables every component the header
        // names, as the caller guarantees. The area holds either the initial
        // state `new` wrote or what `XSAVEC` saved into it, so its header is
        // one the instruction accepts and it loads nothing outside the area.
        // What it changes is registers nothing running here uses, as the
        // caller guarantees too.
        unsafe { _xrstor64(self.lines.as_ptr().cast(), components) };
    }
}

/// Bytes the instructions require an area to be aligned to.
const AREA_ALIGN: usize = 64;

/// Bytes of the legacy region at the start of an area, which the header
/// follows.
const LEGACY: usize = 512;

/// Where in the legacy region `MXCSR` is kept.
const MXCSR: usize = 24;

/// `MXCSR` at reset: every exception masked, rounding to nearest.
const MXCSR_AT_RESET: u32 = 0x1F80;

/// Where in an area its header's `XCOMP_BV` field is kept, the components a
/// compacted area holds.
const XCOMP_BV: usize = LEGACY + 8;

/// The bit of `XCOMP_BV` saying an area is compacted.
const COMPACTED: u64 = 1 << 63;

/// One aligned line of an area.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(64))]
struct Line([u8; AREA_ALIGN]);

/// An area of `size` bytes for `mask`'s components, holding them as they are
/// at reset.
///
/// Its header says it is compacted and holds those components, and that every
/// one of them is in its initial state, so restoring from it initializes them
/// all: the vector registers zeroed and the x87 control word at its default.
/// `MXCSR` is written as well, because whether restoring the initial state
/// loads it from the area or sets its default is the one place the two forms
/// of the restore are described differently — this way both give the same.
fn initial(mask: Mask, size: usize) -> Box<[Line]> {
    let mut lines = vec![Line([0; AREA_ALIGN]); size.div_ceil(AREA_ALIGN)].into_boxed_slice();
    let mut put = |offset: usize, bytes: &[u8]| {
        lines[offset / AREA_ALIGN].0[offset % AREA_ALIGN..][..bytes.len()].copy_from_slice(bytes);
    };
    put(MXCSR, &MXCSR_AT_RESET.to_le_bytes());
    put(
        XCOMP_BV,
        &(COMPACTED | mask.components().bits()).to_le_bytes(),
    );
    lines
}

#[cfg(test)]
mod tests {
    //! The masks' components and the area a new one starts as.

    use super::*;

    /// The bytes of an area.
    fn bytes(lines: &[Line]) -> impl Iterator<Item = u8> {
        lines.iter().flat_map(|line| line.0)
    }

    #[test]
    fn the_wider_mask_is_the_narrower_and_avx512() {
        let avx512 = XCr0Flags::OPMASK | XCr0Flags::ZMM_HI256 | XCr0Flags::HI16_ZMM;
        assert_eq!(
            Mask::Avx2.components(),
            XCr0Flags::X87 | XCr0Flags::SSE | XCr0Flags::AVX
        );
        assert_eq!(Mask::Avx512.components(), Mask::Avx2.components() | avx512);
    }

    #[test]
    fn a_new_area_is_compacted_initial_state() {
        for (mask, size, lines) in [(Mask::Avx2, 832, 13), (Mask::Avx512, 2432, 38)] {
            let area = initial(mask, size);
            assert_eq!(area.len(), lines);
            let mut expected = [0; LEGACY + 64];
            expected[MXCSR..][..4].copy_from_slice(&0x1F80_u32.to_le_bytes());
            expected[XCOMP_BV..][..8]
                .copy_from_slice(&((1 << 63) | mask.components().bits()).to_le_bytes());
            assert!(
                bytes(&area).take(LEGACY + 64).eq(expected),
                "{mask:?}: everything initial, MXCSR at its default"
            );
            assert!(bytes(&area).skip(LEGACY + 64).all(|byte| byte == 0));
        }
    }

    #[test]
    fn an_area_covers_a_size_that_is_not_whole_lines() {
        assert_eq!(initial(Mask::Avx2, 833).len(), 14);
    }
}
