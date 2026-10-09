//! How this processor saves and restores extended state.
//!
//! The extended state is the x87, vector and mask registers and their control
//! words, which `XSAVE` and its relatives store into an area of memory and
//! `XRSTOR` loads back. Each part of it is a numbered *component*, and which
//! components exist, how many bytes each occupies, and whether an area may be
//! *compacted* — holding only the components saved into it, packed one after
//! the other — are all reported by `CPUID` leaf 0DH.
//!
//! The leaf also reports sizes that follow whatever `XCR0` currently enables,
//! and those are deliberately not read here: they change whenever the guest
//! changes the register, so no answer about them could be cached. Everything
//! [`Xsave`] holds is fixed at reset.

use raw_cpuid::{CpuId, ExtendedRegisterStateLocation, FeatureInfo};
use spin::Once;
use x86_64::registers::xcontrol::XCr0Flags;

/// Bytes at the start of every area before the first component numbered
/// [`FIRST_EXTENDED`] or above: the legacy region `FXSAVE` defined, which holds
/// the first two components, then the header.
const LEGACY_AND_HEADER: usize = 512 + 64;

/// The first component with a place of its own in an area. The two below it
/// live in the legacy region.
const FIRST_EXTENDED: usize = 2;

/// One more than the highest component described here.
///
/// Covers every component [`XCr0Flags`] names but AMD's lightweight profiling,
/// whose number is 62. Asking for the size of an area holding a component at or
/// above this is answered with `None` rather than a size that leaves it out.
const COMPONENTS: usize = 10;

/// Bytes a component that asks to be aligned in a compacted area is aligned
/// to.
const COMPONENT_ALIGN: usize = 64;

/// What this processor's save and restore of extended state can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Xsave {
    /// The components `XCR0` may enable.
    supported: XCr0Flags,
    /// Whether `XSAVEC`, and the compacted form of `XRSTOR`, are implemented.
    compacted: bool,
    /// The place each component takes in a compacted area, by number. Zero
    /// for the two in the legacy region and for every one not supported.
    components: [Component; COMPONENTS],
}

/// The place one component takes in a compacted area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Component {
    /// How many bytes it occupies.
    size: usize,
    /// Whether it starts on the next 64-byte boundary rather than immediately
    /// after the component before it.
    aligned: bool,
}

impl Xsave {
    /// The components `XCR0` may enable.
    #[must_use]
    pub const fn supported(&self) -> XCr0Flags {
        self.supported
    }

    /// Whether `XSAVEC` and the compacted form of `XRSTOR` are implemented.
    #[must_use]
    pub const fn compacted(&self) -> bool {
        self.compacted
    }

    /// How many bytes a compacted area holding exactly `components` occupies,
    /// or `None` if this processor cannot compact one: it has no `XSAVEC`, or
    /// one of the components is not supported or not described here.
    ///
    /// The architecture's own rule: the legacy region and the header, and then
    /// every component the area holds in ascending order, each one starting
    /// where the one before ended or on the next 64-byte boundary if it asks
    /// to be aligned.
    #[must_use]
    pub fn compacted_size(&self, components: XCr0Flags) -> Option<usize> {
        if !self.compacted
            || !self.supported.contains(components)
            || components.bits() >> COMPONENTS != 0
        {
            return None;
        }
        Some(
            self.components
                .iter()
                .enumerate()
                .skip(FIRST_EXTENDED)
                .filter(|&(number, _)| components.bits() & (1 << number) != 0)
                .fold(LEGACY_AND_HEADER, |end, (_, component)| {
                    let start = if component.aligned {
                        end.next_multiple_of(COMPONENT_ALIGN)
                    } else {
                        end
                    };
                    start + component.size
                }),
        )
    }

    /// Asks `CPUID` what the processor saves, or answers `None` on a processor
    /// without `XSAVE`.
    ///
    /// The enumeration leaf is only trusted once the feature leaf reports the
    /// instruction, because a processor may implement the leaf and still not
    /// the instructions it describes.
    fn read() -> Option<Self> {
        let cpuid = CpuId::new();
        if !cpuid
            .get_feature_info()
            .as_ref()
            .is_some_and(FeatureInfo::has_xsave)
        {
            return None;
        }
        let info = cpuid.get_extended_state_info()?;
        let mut supported = XCr0Flags::empty();
        supported.set(XCr0Flags::X87, info.xcr0_supports_legacy_x87());
        supported.set(XCr0Flags::SSE, info.xcr0_supports_sse_128());
        let mut components = [Component::default(); COMPONENTS];
        for state in info
            .iter()
            .filter(|state| state.location() == ExtendedRegisterStateLocation::Xcr0)
        {
            let Some(number) = usize::try_from(state.subleaf)
                .ok()
                .filter(|&number| number < COMPONENTS)
            else {
                continue;
            };
            components[number] = Component {
                size: usize::try_from(state.size()).ok()?,
                aligned: state.is_compacted_format(),
            };
            supported |= XCr0Flags::from_bits_truncate(1 << number);
        }
        Some(Self {
            supported,
            compacted: info.has_xsavec(),
            components,
        })
    }
}

/// What this processor's save and restore of extended state can do, or `None`
/// if it has no `XSAVE`.
///
/// Read on the first call and kept, which is sound for the same reason the
/// other feature answers are: this is fixed at reset and uniform across a
/// package.
#[must_use]
pub fn xsave() -> Option<Xsave> {
    *XSAVE.call_once(Xsave::read)
}

/// The extended state's description, read on first use.
static XSAVE: Once<Option<Xsave>> = Once::new();

#[cfg(test)]
mod tests {
    //! The compacted layout, against sizes processors report.

    use super::*;

    /// The x87, SSE and AVX components.
    const AVX: XCr0Flags = XCr0Flags::X87.union(XCr0Flags::SSE).union(XCr0Flags::AVX);

    /// Those, and the three components of AVX-512.
    const AVX512: XCr0Flags = AVX
        .union(XCr0Flags::OPMASK)
        .union(XCr0Flags::ZMM_HI256)
        .union(XCr0Flags::HI16_ZMM);

    /// A processor with AVX-512 and protection keys, none of whose components
    /// asks to be aligned, as AMD's processors report.
    fn unaligned() -> Xsave {
        let mut components = [Component::default(); COMPONENTS];
        for (number, size) in [(2, 256), (5, 64), (6, 512), (7, 1024), (9, 8)] {
            components[number] = Component {
                size,
                aligned: false,
            };
        }
        Xsave {
            supported: AVX512 | XCr0Flags::MPK,
            compacted: true,
            components,
        }
    }

    #[test]
    fn components_follow_one_another_from_the_header() {
        let xsave = unaligned();
        assert_eq!(
            xsave.compacted_size(XCr0Flags::X87 | XCr0Flags::SSE),
            Some(576)
        );
        assert_eq!(xsave.compacted_size(AVX), Some(576 + 256));
        assert_eq!(
            xsave.compacted_size(AVX512),
            Some(576 + 256 + 64 + 512 + 1024)
        );
        assert_eq!(
            xsave.compacted_size(AVX | XCr0Flags::MPK),
            Some(576 + 256 + 8),
            "a component left out takes no room"
        );
    }

    #[test]
    fn an_aligned_component_starts_on_a_boundary() {
        let mut xsave = unaligned();
        xsave.components[9].aligned = true;
        assert_eq!(
            xsave.compacted_size(XCr0Flags::X87 | XCr0Flags::MPK),
            Some(576 + 8),
            "the header already ends on a boundary"
        );
        assert_eq!(
            xsave.compacted_size(AVX512 | XCr0Flags::MPK),
            Some(576 + 256 + 64 + 512 + 1024 + 8),
            "the components before it end on a boundary too"
        );
        xsave.components[5].size = 8;
        assert_eq!(
            xsave.compacted_size(AVX | XCr0Flags::OPMASK | XCr0Flags::MPK),
            Some(576 + 256 + 8 + 56 + 8),
            "padding up to the boundary counts"
        );
    }

    #[test]
    fn what_cannot_be_compacted_has_no_size() {
        let mut xsave = unaligned();
        assert_eq!(
            xsave.compacted_size(AVX | XCr0Flags::BNDREG),
            None,
            "an unsupported component"
        );
        xsave.supported |= XCr0Flags::LWP;
        assert_eq!(
            xsave.compacted_size(AVX | XCr0Flags::LWP),
            None,
            "a component not described"
        );
        xsave.compacted = false;
        assert_eq!(
            xsave.compacted_size(AVX),
            None,
            "a processor without XSAVEC"
        );
    }
}
