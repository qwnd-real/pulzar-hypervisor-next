//! A move to or from a control register, as far as answering one needs it
//! decoded.
//!
//! The processor names the general-purpose register an intercepted move goes
//! through in the exit, where it has the decode assists. Where it has not, the
//! instruction is decoded for the same answer: the register's number, which is
//! all a move to or from a control register names besides the control register
//! the exit code already says.

use iced_x86::Code;
use memory::{GuestPhysical, Linear};
use vcpu::Vcpu;

use crate::{
    EmulateError, gpr,
    machine::{Cpu, Guest},
    mmio,
};

/// The general-purpose register a move to or from a control register at the
/// guest's instruction pointer names, by the number the architecture encodes
/// it as — or `None` if the guest stopped on anything else.
///
/// # Errors
///
/// [`EmulateError::Undecodable`] if the bytes available are not a whole
/// instruction, or [`EmulateError::Memory`] if they cannot be read out of the
/// guest.
pub fn control_register_operand<P: GuestPhysical>(
    vcpu: &Vcpu,
    guest: Linear<'_, P>,
) -> Result<Option<u8>, EmulateError> {
    operand(vcpu, &guest)
}

/// The same, against any processor and guest memory.
fn operand(cpu: &impl Cpu, guest: &impl Guest) -> Result<Option<u8>, EmulateError> {
    let instruction = mmio::decode::instruction(cpu, guest)?;
    let register = match instruction.code() {
        Code::Mov_r32_cr | Code::Mov_r64_cr => instruction.op0_register(),
        Code::Mov_cr_r32 | Code::Mov_cr_r64 => instruction.op1_register(),
        _ => return Ok(None),
    };
    gpr::number(register).map(Some)
}

#[cfg(test)]
mod tests {
    //! Both directions, through registers that need a prefix to be named and
    //! ones that do not, and instructions that are not such a move.

    use super::operand;
    use crate::machine::tests::{Machine, Memory};

    /// What decoding `bytes` at 0x1000 in long mode finds.
    fn decode(bytes: &[u8]) -> Option<u8> {
        let cpu = Machine::long_mode().at(0x1000).with_fetched(bytes);
        operand(&cpu, &Memory::new(&cpu)).expect("a whole instruction")
    }

    #[test]
    fn the_register_moved_through_is_named_by_its_number() {
        // mov rax, cr8
        assert_eq!(decode(&[0x44, 0x0F, 0x20, 0xC0]), Some(0));
        // mov cr8, rbx
        assert_eq!(decode(&[0x44, 0x0F, 0x22, 0xC3]), Some(3));
        // mov cr8, r15
        assert_eq!(decode(&[0x4D, 0x0F, 0x22, 0xC7]), Some(15));
        // mov r9, cr3
        assert_eq!(decode(&[0x41, 0x0F, 0x20, 0xD9]), Some(9));
    }

    #[test]
    fn other_instructions_are_not_such_a_move() {
        for bytes in [&[0x90][..], &[0x0F, 0x06][..], &[0x0F, 0x21, 0xC0][..]] {
            assert_eq!(decode(bytes), None);
        }
    }
}
