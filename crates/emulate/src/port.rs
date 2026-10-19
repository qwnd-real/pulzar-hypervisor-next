//! Scalar and string port instructions, validated before their native effects.

use iced_x86::{Code, Instruction, Register};
use memory::{GuestPhysical, Linear};
use svm::{exit::IoAccess, permissions::IoWidth};
use vcpu::Vcpu;

use crate::{
    Data, EmulateError, Mmio, Outcome, Width,
    machine::{Cpu, Guest},
    retire::Retirement,
};

/// The port operations performed by one guest instruction.
///
/// Each call represents one guest access at the stated width. A passthrough
/// backend preserves that native operation; an owned controller supplies its
/// virtual register semantics. Calls from INS into RAM hold backing mappings;
/// implementations must not acquire or modify those nested mappings.
pub trait Ports {
    /// Reads one byte, word or doubleword from the port.
    fn input(&mut self, port: u16, width: IoWidth) -> u32;

    /// Writes the low `width` bytes of `value` to the port once.
    fn output(&mut self, port: u16, width: IoWidth, value: u32);
}

impl Mmio {
    /// Performs an IOIO exit using EXITINFO1 and the EXITINFO2 completion RIP.
    ///
    /// SVM has already checked IOPL and the guest's TSS I/O permissions. String
    /// operands still receive segment, paging and alignment checks here.
    ///
    /// # Errors
    ///
    /// Invalid exit metadata, an instruction that disagrees with it, or a
    /// failure reaching guest memory. An irreversible input is never replayed.
    pub fn port<P: GuestPhysical>(
        &self,
        cpu: &mut Vcpu,
        guest: Linear<'_, P>,
        ports: &mut impl Ports,
        access: IoAccess,
        next_rip: u64,
    ) -> Result<Outcome, EmulateError> {
        execute(self, cpu, &guest, ports, access, next_rip)
    }
}

/// Executes an access against either the live machine or the host test model.
pub(crate) fn execute(
    mmio: &Mmio,
    cpu: &mut impl Cpu,
    guest: &impl Guest,
    ports: &mut impl Ports,
    access: IoAccess,
    next_rip: u64,
) -> Result<Outcome, EmulateError> {
    let invalid = EmulateError::PortInstruction {
        rip: cpu.save().rip,
    };
    let width = access
        .operand_bytes()
        .and_then(IoWidth::from_bytes)
        .ok_or(invalid)?;
    if access.string() {
        let instruction = crate::mmio::decode::instruction(cpu, guest)?;
        if !matches_string(cpu, &instruction, access, width) {
            return Err(invalid);
        }
        return crate::string::perform_io(mmio, cpu, guest, ports, &instruction, access, next_rip);
    }
    if access.repeated() {
        return Err(invalid);
    }
    let mut retirement = Retirement::capture(cpu);
    if access.is_input() {
        let value = Data::from_u64(
            u64::from(ports.input(access.port(), width)),
            data_width(width),
        );
        cpu.set_gpr(ACCUMULATOR, crate::gpr::merge(cpu.gpr(ACCUMULATOR), value)?);
    } else {
        let bytes = cpu.gpr(ACCUMULATOR).to_le_bytes();
        ports.output(
            access.port(),
            width,
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        );
    }
    retirement.record_io(access.port(), width.bytes());
    cpu.save_mut().rip = next_rip;
    Ok(retirement.finish(cpu, true))
}

/// Converts the three architectural port widths to the shared operand widths.
pub(crate) const fn data_width(width: IoWidth) -> Width {
    match width {
        IoWidth::Byte => Width::Byte,
        IoWidth::Word => Width::Word,
        IoWidth::Dword => Width::Long,
    }
}

/// Checks the implicit operands without performing an I/O or memory access.
fn matches_string(
    cpu: &impl Cpu,
    instruction: &Instruction,
    access: IoAccess,
    width: IoWidth,
) -> bool {
    let encoding = match instruction.code() {
        Code::Insb_m8_DX => (true, IoWidth::Byte),
        Code::Insw_m16_DX => (true, IoWidth::Word),
        Code::Insd_m32_DX => (true, IoWidth::Dword),
        Code::Outsb_DX_m8 => (false, IoWidth::Byte),
        Code::Outsw_DX_m16 => (false, IoWidth::Word),
        Code::Outsd_DX_m32 => (false, IoWidth::Dword),
        _ => return false,
    };
    let repeated = instruction.has_rep_prefix() || instruction.has_repne_prefix();
    let port_bytes = cpu.gpr(PORT_REGISTER).to_le_bytes();
    let segment = if access.is_input() {
        Register::ES
    } else {
        instruction.memory_segment()
    };
    let segment_number = match segment {
        Register::ES => 0,
        Register::CS => 1,
        Register::SS => 2,
        Register::DS => 3,
        Register::FS => 4,
        Register::GS => 5,
        _ => return false,
    };
    encoding == (access.is_input(), width)
        && repeated == access.repeated()
        && u16::from_le_bytes([port_bytes[0], port_bytes[1]]) == access.port()
        && access.segment() == segment_number
        && crate::string::address_width(instruction).map(Width::bytes)
            == access.address_bytes().map(usize::from)
}

/// Architectural GPR encodings used by scalar and implicit port operations.
const ACCUMULATOR: u8 = 0;
const PORT_REGISTER: u8 = 2;

#[cfg(test)]
mod tests;
