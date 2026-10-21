//! What the two exits hardware delivery raises are owed.
//!
//! Both are decisions over values and nothing else, so they are tables here and
//! the performing of them is the controller model's: an interrupt between the
//! guest's processors the hardware could not finish, and a register access it
//! did not perform.

use core::fmt;

use svm::avic::IpiFailure;
use vcpu::{Invalid, VcpuError};

use crate::{block::Face, page::Register};

/// What becomes of an interrupt between the guest's processors the hardware
/// could not finish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completion {
    /// The software path delivers the command whole. The hardware delivered
    /// nothing for these, or may have delivered part of a set — and a target
    /// given an interrupt twice handles it twice, where one never given it
    /// waits for good.
    Software,
    /// The hardware set every target's request bit and could not announce it
    /// to the ones not inside the guest: those are woken, and nothing is
    /// delivered again.
    Wake,
    /// The command names a vector no processor may be sent. Real hardware
    /// discards it and records the error against the sender.
    Discard,
}

/// Why the machine stopped trusting hardware delivery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Demotion {
    /// Arming a control block would have broken a rule the processor enforces.
    Refused(Invalid),
    /// The x2APIC registers the hardware answers could not be handed to the
    /// guest, or taken back from it.
    Registers(VcpuError),
    /// The hardware reported a table entry naming a register page it could
    /// not use, in tables only this hypervisor writes.
    InvalidBackingPage,
    /// The hardware reported the failure reserved for encrypted guests, which
    /// this machine does not run.
    SecureDelivery,
    /// The hardware exited for an x2APIC register it is never handed.
    UnperformableAccess,
}

impl fmt::Display for Demotion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(invalid) => {
                write!(formatter, "a control block would be refused: {invalid}")
            }
            Self::Registers(error) => write!(
                formatter,
                "the x2APIC registers could not be handed over or taken back: {error}"
            ),
            Self::InvalidBackingPage => {
                formatter.write_str("the hardware reported a table entry with an unusable page")
            }
            Self::SecureDelivery => {
                formatter.write_str("the hardware reported a secure-delivery failure")
            }
            Self::UnperformableAccess => {
                formatter.write_str("the hardware exited for a register it is never handed")
            }
        }
    }
}

/// What one cause of an unfinished interrupt is owed: what becomes of the
/// interrupt, and whether the machine stops trusting the hardware.
#[must_use]
pub const fn incomplete(cause: IpiFailure) -> (Completion, Option<Demotion>) {
    match cause {
        IpiFailure::TargetNotRunning => (Completion::Wake, None),
        IpiFailure::InvalidInterruptType | IpiFailure::InvalidTarget => {
            (Completion::Software, None)
        }
        IpiFailure::InvalidIpiVector => (Completion::Discard, None),
        IpiFailure::InvalidBackingPage => {
            (Completion::Software, Some(Demotion::InvalidBackingPage))
        }
        IpiFailure::UnacceleratedIpi => (Completion::Software, Some(Demotion::SecureDelivery)),
    }
}

/// What the hardware does with one access to a register while it drives the
/// controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Performed with no exit.
    Accelerated,
    /// Completed into the page, and then an exit for the bookkeeping.
    Trap,
    /// Not performed: the guest is still at the access.
    Fault,
}

/// What the hardware does with an access to `register`, by the architecture's
/// table.
///
/// `extended_lvt_traps` is whether the processor completes a write to an
/// extended local vector table entry before exiting, rather than exiting
/// without performing it.
#[must_use]
pub const fn access(register: Register, write: bool, extended_lvt_traps: bool) -> Access {
    if register.is_extended_lvt() {
        return match (write, extended_lvt_traps) {
            (false, true) => Access::Accelerated,
            (true, true) => Access::Trap,
            (_, false) => Access::Fault,
        };
    }
    let offset = register.offset();
    if !write {
        return match offset {
            0x90 | 0x390 | 0x400..=0x420 | 0x480..=0xFFF => Access::Fault,
            _ => Access::Accelerated,
        };
    }
    match offset {
        0x20 | 0xB0..=0xF0 | 0x280 | 0x300 | 0x320..=0x380 | 0x3E0 => Access::Trap,
        0x30 | 0x90 | 0xA0 | 0x100..=0x270 | 0x390 | 0x400..=0x420 | 0x480..=0xFFF => Access::Fault,
        _ => Access::Accelerated,
    }
}

/// What an unaccelerated-access exit is owed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unaccelerated {
    /// The hardware completed the access: what the register asks beyond the
    /// store is owed.
    Bookkeeping,
    /// The guest's instruction is owed, performed against the register page's
    /// device as a nested fault in that page would be.
    Memory,
    /// The access was an x2APIC register the guest was never handed, which
    /// interception should have kept: the machine stops trusting the
    /// hardware, and the guest retries the instruction intercepted.
    Registers,
}

/// What an unaccelerated access is owed, given the face the control block it
/// was raised from drives and what the hardware did with it.
#[must_use]
pub const fn unaccelerated(face: Option<Face>, access: Access) -> Unaccelerated {
    match (face, access) {
        (Some(_), Access::Trap) => Unaccelerated::Bookkeeping,
        (Some(Face::X2Avic), Access::Accelerated | Access::Fault) => Unaccelerated::Registers,
        (None | Some(Face::XAvic), _) => Unaccelerated::Memory,
    }
}

#[cfg(test)]
mod tests {
    //! The architecture's tables, cell by cell.

    use apic::REGISTER_STRIDE;
    use svm::avic::IpiFailure;

    use super::{Access, Completion, Demotion, Unaccelerated, access, incomplete, unaccelerated};
    use crate::{
        block::Face,
        page::{PAGE_BYTES, Register},
    };

    #[test]
    fn every_cause_is_answered_by_its_own_rule() {
        for (cause, expected) in [
            (IpiFailure::TargetNotRunning, (Completion::Wake, None)),
            (
                IpiFailure::InvalidInterruptType,
                (Completion::Software, None),
            ),
            (IpiFailure::InvalidTarget, (Completion::Software, None)),
            (IpiFailure::InvalidIpiVector, (Completion::Discard, None)),
            (
                IpiFailure::InvalidBackingPage,
                (Completion::Software, Some(Demotion::InvalidBackingPage)),
            ),
            (
                IpiFailure::UnacceleratedIpi,
                (Completion::Software, Some(Demotion::SecureDelivery)),
            ),
        ] {
            assert_eq!(incomplete(cause), expected, "{cause:?}");
        }
    }

    /// The architecture's table as ranges covering the page once, in order:
    /// the first and last offset, then the read cell and the write cell.
    const TABLE: [(u32, u32, Access, Access); 22] = [
        (0x000, 0x010, Access::Accelerated, Access::Accelerated),
        (0x020, 0x020, Access::Accelerated, Access::Trap),
        (0x030, 0x030, Access::Accelerated, Access::Fault),
        (0x040, 0x070, Access::Accelerated, Access::Accelerated),
        (0x080, 0x080, Access::Accelerated, Access::Accelerated),
        (0x090, 0x090, Access::Fault, Access::Fault),
        (0x0A0, 0x0A0, Access::Accelerated, Access::Fault),
        (0x0B0, 0x0B0, Access::Accelerated, Access::Trap),
        (0x0C0, 0x0F0, Access::Accelerated, Access::Trap),
        (0x100, 0x270, Access::Accelerated, Access::Fault),
        (0x280, 0x280, Access::Accelerated, Access::Trap),
        (0x290, 0x2F0, Access::Accelerated, Access::Accelerated),
        (0x300, 0x300, Access::Accelerated, Access::Trap),
        (0x310, 0x310, Access::Accelerated, Access::Accelerated),
        (0x320, 0x380, Access::Accelerated, Access::Trap),
        (0x390, 0x390, Access::Fault, Access::Fault),
        (0x3A0, 0x3D0, Access::Accelerated, Access::Accelerated),
        (0x3E0, 0x3E0, Access::Accelerated, Access::Trap),
        (0x3F0, 0x3F0, Access::Accelerated, Access::Accelerated),
        (0x400, 0x420, Access::Fault, Access::Fault),
        (0x430, 0x470, Access::Accelerated, Access::Accelerated),
        (0x480, 0xFF0, Access::Fault, Access::Fault),
    ];

    #[test]
    fn the_transcription_covers_the_page_once_and_in_order() {
        let mut expected = 0;
        for (first, last, ..) in TABLE {
            assert_eq!(first, expected, "{first:#x}");
            assert!(first <= last && last.is_multiple_of(REGISTER_STRIDE));
            expected = last + REGISTER_STRIDE;
        }
        assert_eq!(expected as usize, PAGE_BYTES);
    }

    #[test]
    fn every_cell_of_a_processor_without_extended_traps_is_the_tables() {
        for offset in (0..PAGE_BYTES as u64).step_by(REGISTER_STRIDE as usize) {
            let register = Register::at(offset).expect("inside the page");
            let (.., read, write) = TABLE
                .into_iter()
                .find(|(first, last, ..)| (u64::from(*first)..=u64::from(*last)).contains(&offset))
                .expect("the transcription covers the page");
            assert_eq!(access(register, false, false), read, "read of {offset:#x}");
            assert_eq!(access(register, true, false), write, "write of {offset:#x}");
        }
    }

    #[test]
    fn a_processor_with_extended_traps_completes_writes_to_those_entries_only() {
        for offset in (0..PAGE_BYTES as u64).step_by(REGISTER_STRIDE as usize) {
            let register = Register::at(offset).expect("inside the page");
            if (0x500..0x580).contains(&offset) {
                assert_eq!(access(register, false, true), Access::Accelerated);
                assert_eq!(access(register, true, true), Access::Trap);
            } else {
                for write in [false, true] {
                    assert_eq!(
                        access(register, write, true),
                        access(register, write, false),
                        "{offset:#x}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_trap_is_bookkeeping_only_while_the_block_drives() {
        for face in [Face::XAvic, Face::X2Avic] {
            assert_eq!(
                unaccelerated(Some(face), Access::Trap),
                Unaccelerated::Bookkeeping
            );
        }
        for access in [Access::Accelerated, Access::Trap, Access::Fault] {
            assert_eq!(unaccelerated(None, access), Unaccelerated::Memory);
        }
    }

    #[test]
    fn a_fault_is_performed_at_the_face_the_guest_used() {
        for access in [Access::Accelerated, Access::Fault] {
            assert_eq!(
                unaccelerated(Some(Face::XAvic), access),
                Unaccelerated::Memory
            );
            assert_eq!(
                unaccelerated(Some(Face::X2Avic), access),
                Unaccelerated::Registers
            );
        }
    }
}
