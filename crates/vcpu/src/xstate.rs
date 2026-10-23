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
//!
//! # The exchange
//!
//! [`exchange`] runs a closure with another area's state in place of the
//! guest's. `XCR0` is not swapped by `VMRUN` either, so the guest's value is
//! live too, and the instructions save and load only what it enables. It is
//! therefore widened by whatever components of the mask the guest has not
//! enabled — never narrowed, so nothing the guest enabled is lost — and put
//! back exactly afterwards. The guest's state is saved under the widened
//! value, which keeps the components it had not enabled as well, and they are
//! out of its reach again the moment its own value returns.
//!
//! In, around the closure:
//!
//! 1. Widen `XCR0`, if the guest's lacks part of the mask.
//! 2. Save the guest's components; load the other area's.
//!
//! And out, on every way the closure can be left:
//!
//! 1. Save the other area's components; load the guest's.
//! 2. Put the guest's `XCR0` back, if it was widened.

use alloc::{boxed::Box, vec};
use core::arch::{
    asm,
    x86_64::{_xrstor64, _xsavec64},
};

use x86_64::registers::{
    control::{Cr4, Cr4Flags},
    xcontrol::{XCr0, XCr0Flags},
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

/// How many of the guest's vector registers a call can carry its input in.
pub const INPUT_REGISTERS: usize = 6;

/// The guest's vector registers `XMM0` to `XMM5`, as it left them at its exit,
/// or `None` on a processor [`enable`] could not let read them.
///
/// They are the guest's still: nothing this image compiles touches them, and
/// code that does, run in the guest's place, puts them back.
#[must_use]
pub fn input_registers() -> Option<[u128; INPUT_REGISTERS]> {
    if !Cr4::read().contains(Cr4Flags::OSFXSR) {
        return None;
    }
    let mut registers = [0_u128; INPUT_REGISTERS];
    // SAFETY: `CR4.OSFXSR` is set, so the moves do not fault. Each is an
    // unaligned store of one register into its slot of the local array, which
    // is six registers long, and nothing else is written — the guest's values
    // stay where they are.
    unsafe {
        asm!(
            "movdqu [{0}], xmm0",
            "movdqu [{0} + 16], xmm1",
            "movdqu [{0} + 32], xmm2",
            "movdqu [{0} + 48], xmm3",
            "movdqu [{0} + 64], xmm4",
            "movdqu [{0} + 80], xmm5",
            in(reg) registers.as_mut_ptr(),
            options(nostack, preserves_flags),
        );
    }
    Some(registers)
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

/// Runs `body` with `own`'s extended state in place of the guest's, which is
/// saved to `guest` before and loaded back after.
///
/// `own` keeps what `body` leaves in the registers, so the next exchange with
/// it carries on from there.
///
/// # Errors
///
/// [`VcpuError::MismatchedAreas`] if the two areas hold different masks, in
/// which case nothing is saved or loaded and `body` is not run.
///
/// # Safety
///
/// [`enable`] has run on the calling processor, and nothing `body` runs writes
/// `XCR0`. And nothing running on the processor — the caller, `body`, or an
/// interrupt taken meanwhile — may keep a value in, or depend on, the x87,
/// vector or mask registers or their control words, which change under it on
/// the way in and on the way out. Code built for this image's soft-float target
/// never does; a build for a target with vector registers does.
pub unsafe fn exchange<R>(
    guest: &mut Area,
    own: &mut Area,
    body: impl FnOnce() -> R,
) -> Result<R, VcpuError> {
    if guest.mask != own.mask {
        return Err(VcpuError::MismatchedAreas {
            guest: guest.mask,
            own: own.mask,
        });
    }
    // SAFETY: the caller guarantees what entering requires, and the two areas
    // hold one mask.
    let _switched = unsafe { Switch::enter(guest, own) };
    Ok(body())
}

/// The guest's extended state set aside and another's in its place, until
/// this is dropped.
///
/// Made only by [`exchange`], which holds it for exactly as long as its closure
/// runs and never hands it out. Nothing can forget one, so the drop that puts
/// the guest's state back runs on every way out of the closure, an unwinding
/// panic included.
struct Switch<'a> {
    /// Where the guest's state is.
    guest: &'a mut Area,
    /// Where the state run in its place goes back to.
    own: &'a mut Area,
    /// The guest's `XCR0`, if it was widened and has to be put back.
    widened_from: Option<u64>,
}

impl<'a> Switch<'a> {
    /// Saves the guest's state into `guest` and loads `own`'s.
    ///
    /// # Safety
    ///
    /// As for [`exchange`], and the two areas hold one mask.
    unsafe fn enter(guest: &'a mut Area, own: &'a mut Area) -> Self {
        let xcr0 = XCr0::read_raw();
        let wide = widened(xcr0, own.mask);
        if let Some(wide) = wide {
            // SAFETY: `CR4.OSXSAVE` is set, as the caller guarantees. The value
            // is the guest's, which the processor accepted when the guest wrote
            // it, with a mask's components added: the x87 that is always set,
            // SSE with AVX and AVX-512's three together and with AVX, so it stays
            // a combination the processor accepts. Every component is one the
            // processor has, or no area for the mask could have been made.
            unsafe { XCr0::write_raw(wide) };
        }
        // SAFETY: `XCR0` now enables every component of the mask both areas
        // hold, `enable` has run, and nothing running here uses the registers
        // the restore loads — all as the caller guarantees.
        unsafe {
            guest.save();
            own.restore();
        }
        Self {
            guest,
            own,
            widened_from: wide.map(|_| xcr0),
        }
    }
}

impl Drop for Switch<'_> {
    fn drop(&mut self) {
        // SAFETY: `XCR0` still enables the mask, because `enter` made it so and
        // nothing run since writes it; `enable` has run; and what the restore
        // loads is the guest's state, into registers nothing running here uses.
        // The caller of `exchange` guarantees all three.
        unsafe {
            self.own.save();
            self.guest.restore();
        }
        if let Some(xcr0) = self.widened_from {
            // SAFETY: `CR4.OSXSAVE` is still set, and this is the guest's own
            // value, read before it was widened, which the processor accepted
            // when the guest wrote it.
            unsafe { XCr0::write_raw(xcr0) };
        }
    }
}

/// What `XCR0` has to be while `mask`'s components are exchanged, if the
/// guest's value `xcr0` lacks some of them: the guest's with them added.
///
/// Only ever adds. A component the guest enabled and the mask does not name is
/// state the exchange does not save, and turning it off could lose it.
fn widened(xcr0: u64, mask: Mask) -> Option<u64> {
    let wide = xcr0 | mask.components().bits();
    (wide != xcr0).then_some(wide)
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
    //! The masks' components, the area a new one starts as, and the `XCR0`
    //! an exchange runs under.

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

    /// The x87 component, which `XCR0` always enables.
    const X87: u64 = XCr0Flags::X87.bits();

    /// The SSE component.
    const SSE: u64 = XCr0Flags::SSE.bits();

    /// The AVX component.
    const AVX: u64 = XCr0Flags::AVX.bits();

    /// AVX-512's three components.
    const AVX512: u64 = XCr0Flags::OPMASK
        .union(XCr0Flags::ZMM_HI256)
        .union(XCr0Flags::HI16_ZMM)
        .bits();

    /// The protection-key component, which neither mask names.
    const PKRU: u64 = XCr0Flags::MPK.bits();

    /// AMX's two components, which neither mask names.
    const AMX: u64 = (1 << 17) | (1 << 18);

    #[test]
    fn xcr0_is_widened_only_where_the_guest_lacks_a_component() {
        for (guest, mask, expected) in [
            (X87, Mask::Avx2, Some(X87 | SSE | AVX)),
            (X87 | SSE, Mask::Avx2, Some(X87 | SSE | AVX)),
            (X87 | SSE | AVX, Mask::Avx2, None),
            (X87 | SSE | AVX | AVX512, Mask::Avx2, None),
            (X87 | SSE, Mask::Avx512, Some(X87 | SSE | AVX | AVX512)),
            (
                X87 | SSE | AVX,
                Mask::Avx512,
                Some(X87 | SSE | AVX | AVX512),
            ),
            (
                X87 | SSE | AVX | PKRU,
                Mask::Avx512,
                Some(X87 | SSE | AVX | AVX512 | PKRU),
            ),
            (X87 | SSE | AVX | AVX512 | PKRU | AMX, Mask::Avx512, None),
        ] {
            assert_eq!(widened(guest, mask), expected, "{guest:#x} under {mask:?}");
        }
    }

    #[test]
    fn a_widened_xcr0_keeps_the_guests_components_and_stays_valid() {
        let valid = |xcr0: u64| {
            xcr0 & X87 != 0
                && (xcr0 & AVX == 0 || xcr0 & SSE != 0)
                && (xcr0 & AVX512 == 0 || xcr0 & (AVX512 | AVX) == AVX512 | AVX)
        };
        for guest in (0..1 << 8).filter(|&xcr0| valid(xcr0)) {
            for mask in [Mask::Avx2, Mask::Avx512] {
                let during = widened(guest, mask).unwrap_or(guest);
                assert!(valid(during), "{guest:#x} under {mask:?}");
                assert_eq!(
                    during,
                    guest | mask.components().bits(),
                    "{guest:#x} under {mask:?}: the guest's and the mask's, nothing else"
                );
            }
        }
    }
}
