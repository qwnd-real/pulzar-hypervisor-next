//! The virtualization extension's own instructions, as far as answering one
//! needs them decoded.
//!
//! Four of them name a guest physical address in the accumulator: `VMRUN`,
//! `VMLOAD`, `VMSAVE` and `INVLPGA`. How much of the register is that address
//! is the instruction's address size — sixteen, thirty-two or sixty-four bits,
//! set by the code segment and changed by an address-size prefix — and nothing
//! in an exit says which it was. So the instruction is decoded, and the decoder
//! names a separate encoding for each of the three sizes.
//!
//! Unless the exit settles it after all ([`reported`]). Each of the four is
//! three bytes of opcode and nothing else, and the processor saves the address
//! after the instruction it intercepted: one it found three bytes long carried
//! no prefix, so its address size is the code segment's own. Only a longer one
//! is read out of the guest and decoded — which reads it a byte at a time,
//! each through the guest's page tables, on the path every `VMRUN` takes.

use iced_x86::Code;
use memory::{Addressing, GuestPhysical, Linear};
use svm::{Reason, SaveArea};
use vcpu::Vcpu;

use crate::{
    EmulateError, Undecodable,
    machine::{Cpu, Guest},
    mmio, plan,
};

/// One of the extension's instructions that names an address in the
/// accumulator, as the guest executed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extension {
    /// Which instruction it is.
    pub operation: Operation,
    /// How much of the accumulator the address is.
    pub address_size: AddressSize,
    /// Where the guest resumes once the instruction has completed.
    pub next_rip: u64,
}

/// Which of the extension's instructions that take an address it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    /// Enters a guest of the guest's own.
    Vmrun,
    /// Loads the state a world switch leaves to software from a control block.
    Vmload,
    /// Saves that state into one.
    Vmsave,
    /// Invalidates one page's translations in one address space.
    Invlpga,
}

/// The width of the address an instruction forms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressSize {
    /// Sixteen bits.
    Word,
    /// Thirty-two bits.
    Dword,
    /// Sixty-four bits.
    Qword,
}

impl AddressSize {
    /// The address `register` holds at this size: its low bits, the rest
    /// ignored as the instruction ignores them.
    #[must_use]
    pub const fn truncate(self, register: u64) -> u64 {
        match self {
            Self::Word => register & 0xFFFF,
            Self::Dword => register & 0xFFFF_FFFF,
            Self::Qword => register,
        }
    }
}

/// The extension instruction the guest stopped on, or `None` if it stopped on
/// something else.
///
/// # Errors
///
/// [`EmulateError::Undecodable`] if the bytes available are not a whole
/// instruction, or [`EmulateError::Memory`] if they cannot be read out of the
/// guest.
pub fn extension<P: GuestPhysical>(
    vcpu: &Vcpu,
    guest: Linear<'_, P>,
) -> Result<Option<Extension>, EmulateError> {
    decoded(vcpu, &guest)
}

/// The extension instruction the guest stopped on, out of the exit alone and
/// without reading the guest's memory — or `None` where the exit does not
/// settle it: it is not one of the four, the processor saved no address after
/// it, or the instruction was longer than its opcode, and so may carry an
/// address-size prefix.
#[must_use]
pub fn reported(vcpu: &Vcpu) -> Option<Extension> {
    let operation = match vcpu.reason()? {
        Reason::Vmrun => Operation::Vmrun,
        Reason::Vmload => Operation::Vmload,
        Reason::Vmsave => Operation::Vmsave,
        Reason::Invlpga => Operation::Invlpga,
        _ => return None,
    };
    unprefixed(vcpu.save(), operation, crate::supplied(vcpu)?)
}

/// The instruction `operation` the processor found to end at `next_rip` in a
/// guest with `save`, where that is just past its opcode.
fn unprefixed(save: &SaveArea, operation: Operation, next_rip: u64) -> Option<Extension> {
    (plan::after(save, OPCODE_BYTES)? == next_rip).then(|| Extension {
        operation,
        address_size: natural(&Addressing::from_save(save)),
        next_rip,
    })
}

/// The address size an instruction without a prefix forms in a guest
/// translating as `addressing` says: the code segment's own.
const fn natural(addressing: &Addressing) -> AddressSize {
    if addressing.long_mode() {
        AddressSize::Qword
    } else if addressing.default_size() {
        AddressSize::Dword
    } else {
        AddressSize::Word
    }
}

/// Bytes in the opcode of each of the four: `0F 01` and one more.
const OPCODE_BYTES: usize = 3;

/// The same, against any processor and guest memory.
fn decoded(cpu: &impl Cpu, guest: &impl Guest) -> Result<Option<Extension>, EmulateError> {
    let instruction = mmio::decode::instruction(cpu, guest)?;
    let (operation, address_size) = match instruction.code() {
        Code::Vmrunw => (Operation::Vmrun, AddressSize::Word),
        Code::Vmrund => (Operation::Vmrun, AddressSize::Dword),
        Code::Vmrunq => (Operation::Vmrun, AddressSize::Qword),
        Code::Vmloadw => (Operation::Vmload, AddressSize::Word),
        Code::Vmloadd => (Operation::Vmload, AddressSize::Dword),
        Code::Vmloadq => (Operation::Vmload, AddressSize::Qword),
        Code::Vmsavew => (Operation::Vmsave, AddressSize::Word),
        Code::Vmsaved => (Operation::Vmsave, AddressSize::Dword),
        Code::Vmsaveq => (Operation::Vmsave, AddressSize::Qword),
        Code::Invlpgaw => (Operation::Invlpga, AddressSize::Word),
        Code::Invlpgad => (Operation::Invlpga, AddressSize::Dword),
        Code::Invlpgaq => (Operation::Invlpga, AddressSize::Qword),
        _ => return Ok(None),
    };
    let next_rip = plan::after(cpu.save(), instruction.len()).ok_or(EmulateError::Undecodable {
        rip: cpu.save().rip,
        bytes: instruction.len(),
        reason: Undecodable::Overlong,
    })?;
    Ok(Some(Extension {
        operation,
        address_size,
        next_rip,
    }))
}

#[cfg(test)]
mod tests {
    //! Every instruction at every address size, in each mode that has it, and
    //! the instructions that are not one of them.

    use super::{AddressSize, Extension, Operation, decoded, unprefixed};
    use crate::machine::{
        Cpu,
        tests::{Machine, Memory},
    };

    /// What decoding `bytes` at 0x1000 on `machine` finds.
    fn decode(machine: &Machine, bytes: &[u8]) -> Option<Extension> {
        let cpu = machine.clone().at(0x1000).with_fetched(bytes);
        decoded(&cpu, &Memory::new(&cpu)).expect("a whole instruction")
    }

    #[test]
    fn the_address_size_is_the_modes_unless_a_prefix_changes_it() {
        let cases = [
            (Machine::long_mode(), AddressSize::Qword, AddressSize::Dword),
            (Machine::protected(), AddressSize::Dword, AddressSize::Word),
            (Machine::real(), AddressSize::Word, AddressSize::Dword),
        ];
        let operations = [
            (0xD8, Operation::Vmrun),
            (0xDA, Operation::Vmload),
            (0xDB, Operation::Vmsave),
            (0xDF, Operation::Invlpga),
        ];
        for (machine, natural, prefixed) in cases {
            for (opcode, operation) in operations {
                assert_eq!(
                    decode(&machine, &[0x0F, 0x01, opcode]),
                    Some(Extension {
                        operation,
                        address_size: natural,
                        next_rip: 0x1003,
                    })
                );
                assert_eq!(
                    decode(&machine, &[0x67, 0x0F, 0x01, opcode]),
                    Some(Extension {
                        operation,
                        address_size: prefixed,
                        next_rip: 0x1004,
                    })
                );
            }
        }
    }

    #[test]
    fn an_instruction_no_longer_than_its_opcode_is_settled_by_the_exit() {
        for (machine, natural) in [
            (Machine::long_mode(), AddressSize::Qword),
            (Machine::protected(), AddressSize::Dword),
            (Machine::real(), AddressSize::Word),
        ] {
            let cpu = machine.at(0x1000);
            assert_eq!(
                unprefixed(cpu.save(), Operation::Vmrun, 0x1003),
                Some(Extension {
                    operation: Operation::Vmrun,
                    address_size: natural,
                    next_rip: 0x1003,
                }),
                "what decoding the same bytes finds"
            );
            assert_eq!(
                unprefixed(cpu.save(), Operation::Vmrun, 0x1004),
                None,
                "a prefix, which may change the address size, is decoded"
            );
        }
        let wrapping = Machine::real().at(0xFFFE);
        assert_eq!(
            unprefixed(wrapping.save(), Operation::Invlpga, 0x0001)
                .map(|extension| extension.next_rip),
            Some(0x0001),
            "the instruction pointer wraps at the mode's width"
        );
    }

    #[test]
    fn other_instructions_are_not_one_of_them() {
        let machine = Machine::long_mode();
        for bytes in [
            &[0x0F, 0x01, 0xD9][..],
            &[0x0F, 0x01, 0xDC][..],
            &[0x0F, 0x01, 0xDE][..],
            &[0x0F, 0xA2][..],
        ] {
            assert_eq!(decode(&machine, bytes), None);
        }
    }

    #[test]
    fn truncation_keeps_the_low_bits_of_the_size() {
        let register = 0xDEAD_BEEF_1234_5678;
        assert_eq!(AddressSize::Word.truncate(register), 0x5678);
        assert_eq!(AddressSize::Dword.truncate(register), 0x1234_5678);
        assert_eq!(AddressSize::Qword.truncate(register), register);
    }
}
