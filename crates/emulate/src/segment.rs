//! Cached segment checks for software memory operands and instruction fetches.
//!
//! Segment registers already contain expanded limits and attributes. Accesses
//! validate that cached state; they do not reload descriptors or reproduce the
//! selector-load exceptions that hardware has already handled.

use memory::{Access, Segment};
use svm::SaveArea;
use x86_64::registers::{control::Cr0Flags, model_specific::EferFlags, rflags::RFlags};

use crate::{plan::Fault, value::Width};

/// Validates the requested span before translation or device side effects.
pub(crate) fn check(
    save: &SaveArea,
    segment: Segment,
    offset: u64,
    linear: u64,
    width: Width,
    access: Access,
) -> Result<(), Fault> {
    let cached = match segment {
        Segment::Es => &save.es,
        Segment::Cs => &save.cs,
        Segment::Ss => &save.ss,
        Segment::Ds => &save.ds,
        Segment::Fs => &save.fs,
        Segment::Gs => &save.gs,
    };
    let fault = || {
        if segment == Segment::Ss {
            Fault::stack()
        } else {
            Fault::protection()
        }
    };
    let code = cached.attributes.kind() & EXECUTABLE != 0;
    let expanding = !code && cached.attributes.kind() & EXPAND_DOWN != 0;
    if save.efer & EferFlags::LONG_MODE_ACTIVE.bits() != 0 && save.cs.attributes.long() {
        // LMSLE is a deprecated, optional limit check for data accesses at
        // nonzero CPL. Its null/expand-down cases are architecturally undefined.
        if save.efer & EferFlags::LONG_MODE_SEGMENT_LIMIT_ENABLE.bits() != 0
            && save.cpl != 0
            && !matches!(segment, Segment::Cs | Segment::Gs)
            && cached.attributes.present()
            && !expanding
        {
            let limit = TOP_FOUR_GIB | u64::from(cached.limit);
            if linear
                .checked_add(width.span() - 1)
                .is_none_or(|last| last > limit)
            {
                return Err(fault());
            }
        }
        return Ok(());
    }

    let protected = save.cr0 & Cr0Flags::PROTECTED_MODE_ENABLE.bits() != 0
        && save.rflags & RFlags::VIRTUAL_8086_MODE.bits() == 0;
    if protected {
        // CS cannot be null; its cached present bit is ignored by VMRUN.
        if segment != Segment::Cs && !cached.attributes.present() {
            return Err(fault());
        }
        let readable_or_writable = cached.attributes.kind() & READ_WRITE != 0;
        if match access {
            Access::Read => code && !readable_or_writable,
            Access::Write => code || !readable_or_writable,
            Access::Execute => false,
        } {
            return Err(fault());
        }
    }
    let limit = u64::from(cached.limit);
    // Cached limits and their expand-down interpretation apply outside 64-bit
    // code even with CR0.PE clear; real-mode segment loads retain these fields.
    let maximum = if expanding {
        if offset <= limit {
            return Err(fault());
        }
        if cached.attributes.default_size() {
            u64::from(u32::MAX)
        } else {
            u64::from(u16::MAX)
        }
    } else {
        limit
    };
    if offset
        .checked_add(width.span() - 1)
        .is_none_or(|last| last > maximum)
    {
        return Err(fault());
    }
    Ok(())
}

/// The segment-type bit distinguishing executable code from data.
const EXECUTABLE: u8 = 1 << 3;
/// The data-segment type bit selecting a lower, rather than upper, limit.
const EXPAND_DOWN: u8 = 1 << 2;
/// The code-readable or data-writable segment-type bit.
const READ_WRITE: u8 = 1 << 1;
/// Base of the region checked by legacy LMSLE in 64-bit mode.
const TOP_FOUR_GIB: u64 = 0xFFFF_FFFF_0000_0000;

#[cfg(test)]
mod tests {
    //! Cached-limit and mode-specific segment-access regressions.

    use memory::{Access, Segment};
    use x86_64::registers::model_specific::EferFlags;

    use super::check;
    use crate::{
        machine::{Cpu, tests::Machine},
        plan::Fault,
        value::Width,
    };

    #[test]
    fn expand_down_segments_check_both_the_exclusive_lower_and_inclusive_upper_bounds() {
        for large in [false, true] {
            let mut machine = Machine::protected();
            machine.save_mut().ds.attributes = machine
                .save()
                .ds
                .attributes
                .with_kind(7)
                .with_default_size(large);
            machine.save_mut().ds.limit = 0x2000;
            let maximum = if large {
                u64::from(u32::MAX)
            } else {
                u64::from(u16::MAX)
            };
            for (offset, width, expected) in [
                (0x2000, Width::Byte, Err(Fault::protection())),
                (0x2001, Width::Byte, Ok(())),
                (maximum, Width::Byte, Ok(())),
                (maximum, Width::Word, Err(Fault::protection())),
                (maximum + 1, Width::Byte, Err(Fault::protection())),
            ] {
                assert_eq!(
                    check(
                        machine.save(),
                        Segment::Ds,
                        offset,
                        offset,
                        width,
                        Access::Read
                    ),
                    expected
                );
            }
        }
    }

    #[test]
    fn ordinary_sixty_four_bit_segments_ignore_cached_null_type_and_limit_fields() {
        let machine = Machine::long_mode();
        for segment in [
            Segment::Es,
            Segment::Cs,
            Segment::Ss,
            Segment::Ds,
            Segment::Fs,
            Segment::Gs,
        ] {
            let mut save = *machine.save();
            save.es = svm::Segment::null();
            save.ss = svm::Segment::null();
            save.ds = svm::Segment::null();
            save.fs = svm::Segment::null();
            save.gs = svm::Segment::null();
            save.cs.limit = 0;
            assert_eq!(
                check(&save, segment, 0x1000, 0x1000, Width::Quad, Access::Write),
                Ok(())
            );
        }
    }

    #[test]
    fn inactive_long_mode_keeps_legacy_segment_limit_checks() {
        for mut machine in [Machine::real(), Machine::protected()] {
            machine.save_mut().cs.attributes = machine.save().cs.attributes.with_long(true);
            machine.save_mut().ds.limit = 0x1000;
            assert_eq!(
                check(
                    machine.save(),
                    Segment::Ds,
                    0x1001,
                    0x1001,
                    Width::Byte,
                    Access::Read
                ),
                Err(Fault::protection())
            );
        }
    }

    #[test]
    fn enabled_lmsle_checks_only_its_documented_data_segments_and_privileges() {
        let mut machine = Machine::long_mode();
        machine.save_mut().efer |= EferFlags::LONG_MODE_SEGMENT_LIMIT_ENABLE.bits();
        machine.save_mut().cpl = 3;
        machine.save_mut().ds.limit = 0x1000;
        machine.save_mut().gs.limit = 0x1000;
        let at = super::TOP_FOUR_GIB + 0x1000;
        assert_eq!(
            check(
                machine.save(),
                Segment::Ds,
                at,
                at,
                Width::Byte,
                Access::Read
            ),
            Ok(())
        );
        assert_eq!(
            check(
                machine.save(),
                Segment::Ds,
                at,
                at,
                Width::Word,
                Access::Read
            ),
            Err(Fault::protection())
        );
        assert_eq!(
            check(
                machine.save(),
                Segment::Gs,
                at,
                at,
                Width::Word,
                Access::Read
            ),
            Ok(())
        );
        machine.save_mut().cpl = 0;
        assert_eq!(
            check(
                machine.save(),
                Segment::Ds,
                at,
                at,
                Width::Word,
                Access::Read
            ),
            Ok(())
        );
    }
}
