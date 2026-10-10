import sys

def edit(path, pairs):
    s = open(path, encoding='utf-8', newline='').read()
    nl = '\r\n' if '\r\n' in s else '\n'
    for old, new in pairs:
        o = old.replace('\n', nl)
        n = new.replace('\n', nl)
        assert s.count(o) == 1, old
        s = s.replace(o, n)
    open(path, 'w', encoding='utf-8', newline='').write(s)

edit('crates/vcpu/src/xstate.rs', [
("""//! component the guest has in its initial state takes no time to save and
//! restore in that form.
""", """//! component the guest has in its initial state takes no time to save and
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
"""),
("""use x86_64::registers::{
    control::{Cr4, Cr4Flags},
    xcontrol::XCr0Flags,
};
""", """use x86_64::registers::{
    control::{Cr4, Cr4Flags},
    xcontrol::{XCr0, XCr0Flags},
};
"""),
("""/// Bytes the instructions require an area to be aligned to.
const AREA_ALIGN: usize = 64;
""", """/// Runs `body` with `own`'s extended state in place of the guest's, which is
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
"""),
("""    #[test]
    fn an_area_covers_a_size_that_is_not_whole_lines() {
        assert_eq!(initial(Mask::Avx2, 833).len(), 14);
    }
""", """    #[test]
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
            (X87 | SSE | AVX, Mask::Avx512, Some(X87 | SSE | AVX | AVX512)),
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
"""),
("""    //! The masks' components and the area a new one starts as.""",
 """    //! The masks' components, the area a new one starts as, and the `XCR0`
    //! an exchange runs under."""),
])

edit('crates/vcpu/src/lib.rs', [
("""    /// The chunk's allocator would not take a page back.""",
 """    /// Extended state was to be exchanged between areas that hold different
    /// components.
    #[error("extended state of {guest:?} cannot be exchanged for {own:?}")]
    MismatchedAreas {
        /// The components the guest's area holds.
        guest: xstate::Mask,
        /// The components the other area holds.
        own: xstate::Mask,
    },
    /// The chunk's allocator would not take a page back."""),
("""//! and SSE and uses software floating point. Should that ever change, the world
//! switch is where the swap would have to go.""",
 """//! and SSE and uses software floating point. Should that ever change, the world
//! switch is where the swap would have to go. Code that does touch it — another
//! guest, run on a processor in this one's place — sets the guest's aside with
//! [`xstate::exchange`] for exactly as long as it runs."""),
])
