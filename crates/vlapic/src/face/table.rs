//! Which register an access names, and what may be done with it.
//!
//! A guest reaches the same controller two ways. Through the memory-mapped page
//! a register is a byte offset; through x2APIC it is a model-specific register
//! index, and the index is *derived* from the offset as `0x800 + offset / 16`.
//! So there is one list of registers here, named by offset, and both faces
//! decode into it.
//!
//! What differs between the two faces is not which registers exist but what
//! happens when software gets one wrong, and that difference is the reason this
//! module answers with an [`Access`] rather than a bare yes or no:
//!
//! - Through the page, naming a reserved offset cannot fault. It sets the
//!   illegal-register-address bit in the error status register and the access
//!   otherwise does nothing.
//! - Through the model-specific registers, naming a reserved index is a general
//!   protection fault, and so is writing a read-only register, reading a
//!   write-only one, or putting a non-zero value in any reserved bit.
//!
//! Five registers exist on one face and not the other, and that asymmetry is in
//! [`Access::of`] rather than in a convention. The destination format register
//! and the high half of the interrupt command are gone in x2APIC because their
//! indices are reserved there — the format register has nothing left to select
//! between, and the destination is the upper half of one wide register. The
//! arbitration priority and remote read registers are gone with the bus they
//! belonged to. And the self-interrupt register exists only in x2APIC, because
//! there is no offset it would sit at.
//!
//! Those last two are answered as read-only through the page rather than as
//! absent, and the distinction is the architecture's own: the register table
//! names exactly those two as the registers for which the
//! illegal-register-access error is *not* raised. So a guest reading either
//! through the page gets a value and no error, where a guest naming a genuinely
//! reserved offset gets zero and the error.
//!
//! # Limitations
//!
//! The extended APIC register space AMD defines at 0x400–0x570 is not offered
//! to the guest, and that is a requirement rather than an omission: two of its
//! registers are how this hypervisor settles what real hardware is holding on
//! the guest's behalf — see [`crate::lifecycle::ledger::immediate`] — so a
//! guest able to reach them could retire an interrupt the host is accounting
//! for, or stop a vector the host has just unblocked from arriving.
//!
//! Three things keep it out, and each would do on its own.
//! `CPUID Fn8000_0001_ECX[3]` is cleared, so software that honours the
//! capability bit never looks. The bit the version register sets to announce
//! the space is dropped from what the emulated one reports, so software that
//! checks there does not look either. And every offset of the range is answered
//! here as reserved: a guest that probes regardless reads zero and records an
//! illegal-register error, exactly as it would on a controller that has no such
//! space.
//!
//! Modelling it instead would mean emulating the extended interrupt-enable and
//! extended local vector table registers, and the machine-check and
//! instruction-based-sampling sources that use them.

pub(crate) use avic::{Bank, Register, X2APIC_LAST_MSR};

use crate::{
    hardware::model::Model,
    registers::{base::Mode, lvt::Entry},
};

/// What software may do with a register, in the mode it is reaching it through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    /// Readable and writable.
    ReadWrite,
    /// Readable; a write is refused.
    ReadOnly,
    /// Writable; a read is refused.
    WriteOnly,
    /// Not a register in this mode at all.
    Absent,
}

impl Access {
    /// What may be done with a register by a guest in this mode.
    ///
    /// The identifier register is read-only here on both faces. The
    /// architecture made it writable on the oldest processors and read-only
    /// from Nehalem onwards, software is told not to write it either way, and a
    /// guest that changed the identifier its interrupts are addressed by would
    /// be describing a machine this hypervisor cannot then deliver to — every
    /// passed-through interrupt is routed by the *real* identifier, which is
    /// not the guest's to move.
    pub(crate) fn of(register: Register, mode: Mode, model: Model) -> Self {
        // Matched exhaustively rather than compared against the one mode that
        // answers differently, so that a mode added later cannot silently be
        // answered for as though it were the older face.
        let x2apic = match mode {
            Mode::X2Apic => true,
            Mode::XApic => false,
            // A switched-off controller has no registers at all: the page
            // decodes to nothing and the indices are not assigned. Answered
            // here rather than left to the callers to know, so that the
            // function is total — both of them do establish the mode first, and
            // a third caller that did not would otherwise be handed the older
            // face's answers for a controller that has no face.
            Mode::Disabled => return Self::Absent,
        };
        match register {
            // An entry this controller does not have is not a register at all.
            // Three of the seven are optional, the model takes its count from
            // the hardware the sources actually live on, and a guest reaching
            // one it was never told about must find nothing there rather than a
            // register it can program and no source behind it.
            _ if Entry::absent(register, model) => Self::Absent,
            Register::ID
            | Register::VERSION
            | Register::PROCESSOR_PRIORITY
            | Register::TIMER_CURRENT_COUNT => Self::ReadOnly,
            Register::END_OF_INTERRUPT => Self::WriteOnly,
            // Arbitration and remote read are gone in x2APIC, and neither has
            // ever done anything on a processor this hypervisor runs on.
            Register::ARBITRATION_PRIORITY | Register::REMOTE_READ => {
                if x2apic {
                    Self::Absent
                } else {
                    Self::ReadOnly
                }
            }
            // Derived by hardware from the identifier in x2APIC, and so not the
            // guest's to write.
            Register::LOGICAL_DESTINATION => {
                if x2apic {
                    Self::ReadOnly
                } else {
                    Self::ReadWrite
                }
            }
            // x2APIC has only the cluster model, so there is nothing left for
            // the format register to select between; and the destination half of
            // the command is reachable only as the upper half of the one wide
            // register. Both indices are reserved there.
            Register::DESTINATION_FORMAT | Register::COMMAND_HIGH => {
                if x2apic {
                    Self::Absent
                } else {
                    Self::ReadWrite
                }
            }
            // No memory-mapped register sits at this offset at all.
            Register::SELF_IPI => {
                if x2apic {
                    Self::WriteOnly
                } else {
                    Self::Absent
                }
            }
            Register::TASK_PRIORITY
            | Register::SPURIOUS
            | Register::ERROR_STATUS
            | Register::COMMAND_LOW
            | Register::LVT_CORRECTED_MACHINE_CHECK
            | Register::LVT_TIMER
            | Register::LVT_THERMAL
            | Register::LVT_PERFORMANCE
            | Register::LVT_LINT0
            | Register::LVT_LINT1
            | Register::LVT_ERROR
            | Register::TIMER_INITIAL_COUNT
            | Register::TIMER_DIVIDE => Self::ReadWrite,
            other => banked(other),
        }
    }
}

/// What may be done with a register that is one slot of a bank, or
/// [`Access::Absent`] for an offset in none of them.
const fn banked(register: Register) -> Access {
    match register.bank() {
        // All three banks are read-only on both faces.
        Some(_) => Access::ReadOnly,
        None => Access::Absent,
    }
}

/// How long the memory-mapped register page is.
///
/// Where the page ends is what makes an offset past it a reserved address
/// rather than a register, so this belongs to the register table and the
/// aperture that answers for the page takes its length from here.
pub(crate) const PAGE: u64 = avic::PAGE_BYTES as u64;

#[cfg(test)]
mod tests {
    //! A table is the one kind of code a wrong hex digit survives review in, so
    //! every offset, every index derived from one, every bank boundary and
    //! every access class is asserted here rather than read.

    use apic::REGISTER_STRIDE;

    use super::{Access, PAGE, Register};
    use crate::{hardware::model, registers::base::Mode};

    /// Every register the table names, with what may be done with it through
    /// the page and through the model-specific registers.
    ///
    /// Written out rather than derived, so that a register added without a
    /// decision about either face, or a cell that changes, fails a test rather
    /// than being answered for by a fall-through. Two cells are worth naming
    /// here because they are the ones a reader is likely to take for a mistake:
    /// the identifier is read-only through the page as well, because every
    /// interrupt this hypervisor passes through is routed by the *real*
    /// identifier and a guest that renamed its controller could no longer be
    /// delivered to; and the error status register is writable although the
    /// architecture's table calls it read only, because a write is what latches
    /// it and software has to perform one before a read answers anything.
    const MATRIX: [(Register, Access, Access); 27] = [
        (Register::ID, Access::ReadOnly, Access::ReadOnly),
        (Register::VERSION, Access::ReadOnly, Access::ReadOnly),
        (
            Register::TASK_PRIORITY,
            Access::ReadWrite,
            Access::ReadWrite,
        ),
        (
            Register::ARBITRATION_PRIORITY,
            Access::ReadOnly,
            Access::Absent,
        ),
        (
            Register::PROCESSOR_PRIORITY,
            Access::ReadOnly,
            Access::ReadOnly,
        ),
        (
            Register::END_OF_INTERRUPT,
            Access::WriteOnly,
            Access::WriteOnly,
        ),
        (Register::REMOTE_READ, Access::ReadOnly, Access::Absent),
        (
            Register::LOGICAL_DESTINATION,
            Access::ReadWrite,
            Access::ReadOnly,
        ),
        (
            Register::DESTINATION_FORMAT,
            Access::ReadWrite,
            Access::Absent,
        ),
        (Register::SPURIOUS, Access::ReadWrite, Access::ReadWrite),
        (Register::IN_SERVICE, Access::ReadOnly, Access::ReadOnly),
        (Register::TRIGGER_MODE, Access::ReadOnly, Access::ReadOnly),
        (
            Register::INTERRUPT_REQUEST,
            Access::ReadOnly,
            Access::ReadOnly,
        ),
        (Register::ERROR_STATUS, Access::ReadWrite, Access::ReadWrite),
        (
            Register::LVT_CORRECTED_MACHINE_CHECK,
            Access::ReadWrite,
            Access::ReadWrite,
        ),
        (Register::COMMAND_LOW, Access::ReadWrite, Access::ReadWrite),
        (Register::COMMAND_HIGH, Access::ReadWrite, Access::Absent),
        (Register::LVT_TIMER, Access::ReadWrite, Access::ReadWrite),
        (Register::LVT_THERMAL, Access::ReadWrite, Access::ReadWrite),
        (
            Register::LVT_PERFORMANCE,
            Access::ReadWrite,
            Access::ReadWrite,
        ),
        (Register::LVT_LINT0, Access::ReadWrite, Access::ReadWrite),
        (Register::LVT_LINT1, Access::ReadWrite, Access::ReadWrite),
        (Register::LVT_ERROR, Access::ReadWrite, Access::ReadWrite),
        (
            Register::TIMER_INITIAL_COUNT,
            Access::ReadWrite,
            Access::ReadWrite,
        ),
        (
            Register::TIMER_CURRENT_COUNT,
            Access::ReadOnly,
            Access::ReadOnly,
        ),
        (Register::TIMER_DIVIDE, Access::ReadWrite, Access::ReadWrite),
        (Register::SELF_IPI, Access::Absent, Access::WriteOnly),
    ];

    #[test]
    fn what_may_be_done_with_each_register_in_each_face() {
        for (register, xapic, x2apic) in MATRIX {
            assert_eq!(
                Access::of(register, Mode::XApic, model::tests::AMD),
                xapic,
                "{register:?} through the page"
            );
            assert_eq!(
                Access::of(register, Mode::X2Apic, model::tests::AMD),
                x2apic,
                "{register:?} through the model-specific registers"
            );
            // A controller its guest has switched off has no registers in either
            // face, and that is the whole of what switching one off means.
            assert_eq!(
                Access::of(register, Mode::Disabled, model::tests::AMD),
                Access::Absent,
                "{register:?} on a switched-off controller"
            );
        }
    }

    #[test]
    fn every_register_sits_on_a_128_bit_boundary_inside_the_page() {
        for (register, ..) in MATRIX {
            assert!(u64::from(register.offset()) < PAGE, "{register:?}");
            assert!(
                register.offset().is_multiple_of(REGISTER_STRIDE),
                "{register:?}"
            );
        }
    }

    #[test]
    fn a_register_and_its_index_round_trip() {
        // The derivation in either direction is one statement, and the two
        // statements must agree register by register: an index derived
        // wrongly is a permission-map bit set for a register nobody meant.
        for (register, ..) in MATRIX {
            assert_eq!(
                Register::from_msr(register.msr()),
                Some(register),
                "{register:?}"
            );
        }
        // The indices the architecture names rather than derives, checked
        // against the naming itself.
        assert_eq!(Register::COMMAND_LOW.msr(), 0x830);
        assert_eq!(Register::SELF_IPI.msr(), 0x83F);
    }

    #[test]
    fn the_offsets_the_architecture_assigns_nothing_to_are_registers_in_neither_face() {
        // Every reserved slot of the page, including the extended space AMD
        // defines from 0x400 and this crate does not model.
        let reserved = [0x000_u64, 0x010]
            .into_iter()
            .chain((0x040..0x080).step_by(0x10))
            .chain((0x290..0x2F0).step_by(0x10))
            .chain((0x3A0..0x3E0).step_by(0x10))
            .chain((0x400..PAGE).step_by(0x10));
        for offset in reserved {
            let register = Register::at(offset).expect("an aligned offset inside the page");
            for mode in [Mode::XApic, Mode::X2Apic, Mode::Disabled] {
                assert_eq!(
                    Access::of(register, mode, model::tests::AMD),
                    Access::Absent,
                    "{offset:#x} in {mode}"
                );
            }
        }
    }

    #[test]
    fn an_entry_the_controller_does_not_have_is_not_a_register() {
        // The three optional local vector table entries, on a controller
        // reporting the fewest the architecture describes. A guest reaching one
        // of these finds a reserved address through the page and a fault through
        // the model-specific registers, rather than a register it can program
        // with no source behind it.
        for register in [
            Register::LVT_PERFORMANCE,
            Register::LVT_THERMAL,
            Register::LVT_CORRECTED_MACHINE_CHECK,
        ] {
            for mode in [Mode::XApic, Mode::X2Apic] {
                assert_eq!(
                    Access::of(register, mode, model::tests::SPARSE),
                    Access::Absent,
                    "{register:?}"
                );
            }
        }
    }
}
