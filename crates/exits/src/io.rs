//! Owned controller dispatch and native passthrough after operand validation.

use emulate::{Outcome, Ports};
use memory::NestedTables;
use partition::Partition;
use svm::permissions::IoWidth;
use vcpu::{Flow, Vcpu};
use x86_64::instructions::port::Port;

use crate::deliver::Deliver;

/// Executes only an I/O access already assigned to L0 by nested routing.
pub(crate) fn exit(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: Option<NestedTables>,
    deliver: &mut impl Deliver,
) -> Flow {
    let performed = partition.port(vcpu, &mut Native, nested);
    if let Ok(outcome) = &performed {
        crate::instruction::performed(vcpu, outcome);
    }
    match performed {
        Ok(Outcome::Stepped | Outcome::Repeating) => Flow::Resume,
        Ok(Outcome::DebugTrap { .. }) => crate::instruction::debug_trap(vcpu, deliver),
        Ok(Outcome::Faulted(fault)) => crate::npf::raise(vcpu, fault, deliver),
        Err(error) => crate::instruction::failed(vcpu, error, deliver),
    }
}

/// The physical operation; no observer or metadata probe adds another access.
struct Native;

impl Ports for Native {
    fn input(&mut self, port: u16, width: IoWidth) -> u32 {
        if let Some(value) = dimm::service::input(port, width) {
            return value;
        }
        // SAFETY: only the IOIO path constructs this backend. SVM checked the
        // running guest's I/O permissions; nested routing assigned the access
        // to L0 and the emulator validated its operands. This forwards the
        // physical operation the passthrough guest would otherwise perform.
        unsafe {
            match width {
                IoWidth::Byte => u32::from(Port::<u8>::new(port).read()),
                IoWidth::Word => u32::from(Port::<u16>::new(port).read()),
                IoWidth::Dword => Port::<u32>::new(port).read(),
            }
        }
    }

    fn output(&mut self, port: u16, width: IoWidth, value: u32) {
        if dimm::service::output(port, width, value) {
            return;
        }
        let bytes = value.to_le_bytes();
        // SAFETY: as for input, after the emulator also resolved and read any
        // OUTS source. The original width is retained, including accesses
        // spanning several physical registers and their native side effects.
        unsafe {
            match width {
                IoWidth::Byte => Port::<u8>::new(port).write(bytes[0]),
                IoWidth::Word => {
                    Port::<u16>::new(port).write(u16::from_le_bytes([bytes[0], bytes[1]]));
                }
                IoWidth::Dword => Port::<u32>::new(port).write(value),
            }
        }
    }
}
