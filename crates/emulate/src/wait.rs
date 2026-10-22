//! The monitor and wait instructions, as far as answering one needs them
//! decoded.
//!
//! `MONITOR` and `MONITORX` name a line of memory by an address in the
//! accumulator, through a segment — the data segment unless a prefix overrides
//! it — at the instruction's address size, and with the checks a one-byte read
//! there makes. Nothing in the exit says which segment or how wide the
//! address is, so the instruction is decoded, and the decoder names a separate
//! encoding for each size. `MWAIT` and `MWAITX` share one exit code and
//! differ in their last opcode byte alone, which is also only in the
//! instruction.

use iced_x86::{Code, Register};
use memory::{Access, GuestPhysical, Linear, Segment};
use vcpu::Vcpu;
use x86_64::PhysAddr;

use crate::{
    AddressSize, EmulateError, Undecodable, gpr,
    machine::{Cpu, Guest},
    mmio, operand, plan,
    value::Width,
};

/// A `MONITOR` or `MONITORX`, as the guest executed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Monitored {
    /// Where the address the guest named lands in what it calls physical
    /// memory.
    pub gpa: PhysAddr,
    /// Where the guest resumes once the instruction has completed.
    pub next_rip: u64,
}

/// An `MWAIT` or `MWAITX`, as the guest executed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waited {
    /// Whether it is `MWAITX`, whose extensions include a timer.
    pub extended: bool,
    /// Where the guest resumes once the instruction has completed.
    pub next_rip: u64,
}

/// The `MONITOR` or `MONITORX` the guest stopped on, with the address it names
/// checked and translated as a one-byte read there — or `None` if it stopped
/// on something else.
///
/// # Errors
///
/// [`EmulateError::Fault`] for the general-protection or stack fault the
/// address's segment raises, [`EmulateError::Memory`] for the page fault its
/// translation raises or memory the instruction could not be read out of, or
/// [`EmulateError::Undecodable`] if the bytes are not a whole instruction.
pub fn monitor<P: GuestPhysical>(
    vcpu: &Vcpu,
    guest: Linear<'_, P>,
) -> Result<Option<Monitored>, EmulateError> {
    monitored(vcpu, &guest)
}

/// The `MWAIT` or `MWAITX` the guest stopped on, or `None` if it stopped on
/// something else.
///
/// # Errors
///
/// [`EmulateError::Undecodable`] if the bytes available are not a whole
/// instruction, or [`EmulateError::Memory`] if they cannot be read out of the
/// guest.
pub fn waited<P: GuestPhysical>(
    vcpu: &Vcpu,
    guest: Linear<'_, P>,
) -> Result<Option<Waited>, EmulateError> {
    waiting(vcpu, &guest)
}

/// The same as [`monitor`], against any processor and guest memory.
fn monitored(cpu: &impl Cpu, guest: &impl Guest) -> Result<Option<Monitored>, EmulateError> {
    let instruction = mmio::decode::instruction(cpu, guest)?;
    let size = match instruction.code() {
        Code::Monitorw | Code::Monitorxw => AddressSize::Word,
        Code::Monitord | Code::Monitorxd => AddressSize::Dword,
        Code::Monitorq | Code::Monitorxq => AddressSize::Qword,
        _ => return Ok(None),
    };
    let segment = match instruction.segment_prefix() {
        Register::None => Segment::Ds,
        prefix => operand::segment(prefix).ok_or(EmulateError::Undecodable {
            rip: cpu.save().rip,
            bytes: instruction.len(),
            reason: Undecodable::Invalid,
        })?,
    };
    let offset = size.truncate(cpu.gpr(gpr::RAX));
    let linear = operand::checked_linear(
        cpu,
        guest,
        segment,
        offset,
        Width::Byte,
        plan::Direction::Read,
    )?;
    let gpa = guest.translate(linear, Access::Read)?;
    Ok(Some(Monitored {
        gpa,
        next_rip: completion(cpu, instruction.len())?,
    }))
}

/// The same as [`waited`], against any processor and guest memory.
fn waiting(cpu: &impl Cpu, guest: &impl Guest) -> Result<Option<Waited>, EmulateError> {
    let instruction = mmio::decode::instruction(cpu, guest)?;
    let extended = match instruction.code() {
        Code::Mwait => false,
        Code::Mwaitx => true,
        _ => return Ok(None),
    };
    Ok(Some(Waited {
        extended,
        next_rip: completion(cpu, instruction.len())?,
    }))
}

/// Where an instruction `length` bytes long at the guest's instruction pointer
/// completes.
fn completion(cpu: &impl Cpu, length: usize) -> Result<u64, EmulateError> {
    plan::after(cpu.save(), length).ok_or(EmulateError::Undecodable {
        rip: cpu.save().rip,
        bytes: length,
        reason: Undecodable::Overlong,
    })
}

#[cfg(test)]
mod tests {
    //! Every form of both instructions, the segment a prefix names, and the
    //! faults the address raises.

    use memory::MemoryError;
    use x86_64::PhysAddr;

    use super::{Monitored, Waited, monitored, waiting};
    use crate::{
        EmulateError,
        machine::{
            Cpu,
            tests::{Machine, Memory},
        },
        plan::Fault,
    };

    #[test]
    fn a_monitor_names_its_address_through_the_data_segment() {
        for opcode in [0xC8, 0xFA] {
            let mut cpu = Machine::long_mode()
                .at(0x1000)
                .with_fetched(&[0x0F, 0x01, opcode]);
            cpu.set_gpr(0, 0x7000_0040);
            let mut memory = Memory::new(&cpu);
            memory.map(0x7000_0000);
            assert_eq!(
                monitored(&cpu, &memory).expect("a monitor"),
                Some(Monitored {
                    gpa: PhysAddr::new(memory.gpa_of(0x7000_0040)),
                    next_rip: 0x1003,
                })
            );
        }
    }

    #[test]
    fn an_address_size_prefix_narrows_the_accumulator() {
        let mut cpu = Machine::long_mode()
            .at(0x1000)
            .with_fetched(&[0x67, 0x0F, 0x01, 0xC8]);
        cpu.set_gpr(0, 0xFFFF_FFFF_0000_2010);
        let mut memory = Memory::new(&cpu);
        memory.map(0x2000);
        assert_eq!(
            monitored(&cpu, &memory).expect("a monitor"),
            Some(Monitored {
                gpa: PhysAddr::new(memory.gpa_of(0x2010)),
                next_rip: 0x1004,
            })
        );
    }

    #[test]
    fn a_segment_prefix_names_the_segment_and_its_base() {
        let mut cpu = Machine::long_mode()
            .at(0x1000)
            .with_fetched(&[0x65, 0x0F, 0x01, 0xC8]);
        cpu.save_mut().gs.base = 0x5000;
        cpu.set_gpr(0, 0x20);
        let mut memory = Memory::new(&cpu);
        memory.map(0x5000);
        assert_eq!(
            monitored(&cpu, &memory)
                .expect("a monitor")
                .map(|monitored| monitored.gpa),
            Some(PhysAddr::new(memory.gpa_of(0x5020)))
        );
    }

    #[test]
    fn an_address_outside_its_segment_is_a_protection_fault() {
        let mut cpu = Machine::protected()
            .at(0x1000)
            .with_fetched(&[0x0F, 0x01, 0xC8]);
        cpu.save_mut().ds.limit = 0x0FFF;
        cpu.set_gpr(0, 0x1000);
        let memory = Memory::new(&cpu);
        assert_eq!(
            monitored(&cpu, &memory),
            Err(EmulateError::Fault(Fault::protection()))
        );
    }

    #[test]
    fn an_unmapped_address_is_a_page_fault() {
        let mut cpu = Machine::long_mode()
            .at(0x1000)
            .with_fetched(&[0x0F, 0x01, 0xC8]);
        cpu.set_gpr(0, 0x9000);
        let memory = Memory::new(&cpu);
        assert!(matches!(
            monitored(&cpu, &memory),
            Err(EmulateError::Memory(MemoryError::PageFault {
                linear: 0x9000,
                ..
            }))
        ));
    }

    #[test]
    fn the_last_opcode_byte_tells_the_two_waits_apart() {
        for (opcode, extended) in [(0xC9, false), (0xFB, true)] {
            let cpu = Machine::long_mode()
                .at(0x1000)
                .with_fetched(&[0x0F, 0x01, opcode]);
            assert_eq!(
                waiting(&cpu, &Memory::new(&cpu)).expect("a wait"),
                Some(Waited {
                    extended,
                    next_rip: 0x1003
                })
            );
        }
    }

    #[test]
    fn other_instructions_are_neither() {
        let cpu = Machine::long_mode()
            .at(0x1000)
            .with_fetched(&[0x0F, 0x01, 0xD9]);
        let memory = Memory::new(&cpu);
        assert_eq!(monitored(&cpu, &memory).expect("decoded"), None);
        assert_eq!(waiting(&cpu, &memory).expect("decoded"), None);
    }
}
