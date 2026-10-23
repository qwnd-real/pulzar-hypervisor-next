//! The three registers a hypervisor interface offers as model-specific
//! registers of its own, whichever face the controller is in.
//!
//! Hyper-V's interface gives a guest the end of interrupt, the interrupt
//! command and the task priority at indices of its own range, in both modes:
//! the command as one 64-bit value, high half above low, as the two halves sit
//! in the page or as the wide face's one register holds it. They are the same
//! registers, so they are answered by the face the controller is in — an
//! x2APIC controller exactly as its own indices are, faults and all, and an
//! older one as its page is, but for the faults a model-specific register
//! owes: a write the registers cannot hold and a read of the write-only one.

use crate::{
    VlapicError,
    face::{
        dispatch::{self, acted},
        msr,
        table::Register,
    },
    machine::current,
    registers::base::Mode,
};

/// One of the three.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Synthetic {
    /// The end of interrupt, which is written and never read; what is written
    /// is not looked at.
    EndOfInterrupt,
    /// The interrupt command, both halves.
    Command,
    /// The task priority.
    TaskPriority,
}

/// What the guest reads from `register`.
///
/// # Errors
///
/// [`VlapicError::NotInstalled`] before [`crate::install`],
/// [`VlapicError::NoLapic`] on a processor with no controller, or
/// [`VlapicError::Fault`] for a disabled controller or a read of the end of
/// interrupt.
pub fn read_synthetic(register: Synthetic) -> Result<u64, VlapicError> {
    let vlapic = current()?;
    match (vlapic.mode(), register) {
        (Mode::Disabled, _) | (_, Synthetic::EndOfInterrupt) => Err(VlapicError::Fault),
        (Mode::X2Apic, Synthetic::Command) => msr_read(Register::COMMAND_LOW),
        (Mode::X2Apic, Synthetic::TaskPriority) => msr_read(Register::TASK_PRIORITY),
        (Mode::XApic, Synthetic::Command) => Ok((u64::from(dispatch::read(
            vlapic,
            Register::COMMAND_HIGH,
        )) << u32::BITS)
            | u64::from(dispatch::read(vlapic, Register::COMMAND_LOW))),
        (Mode::XApic, Synthetic::TaskPriority) => {
            Ok(u64::from(dispatch::read(vlapic, Register::TASK_PRIORITY)))
        }
    }
}

/// What a write of `value` to `register` does.
///
/// # Errors
///
/// As [`read_synthetic`], with [`VlapicError::Fault`] for a disabled
/// controller or a value the register cannot hold.
pub fn write_synthetic(register: Synthetic, value: u64) -> Result<(), VlapicError> {
    let vlapic = current()?;
    match (vlapic.mode(), register) {
        (Mode::Disabled, _) => Err(VlapicError::Fault),
        (Mode::X2Apic, Synthetic::EndOfInterrupt) => msr_write(Register::END_OF_INTERRUPT, 0),
        (Mode::X2Apic, Synthetic::Command) => msr_write(Register::COMMAND_LOW, value),
        (Mode::X2Apic, Synthetic::TaskPriority) => msr_write(Register::TASK_PRIORITY, value),
        (Mode::XApic, Synthetic::EndOfInterrupt) => {
            acted(
                vlapic,
                dispatch::write(vlapic, Register::END_OF_INTERRUPT, 0),
            );
            Ok(())
        }
        (Mode::XApic, Synthetic::Command) => {
            let [low, high] = halves(value);
            // The destination first, as software writing the page writes it:
            // the low half is what sends.
            acted(
                vlapic,
                dispatch::write(vlapic, Register::COMMAND_HIGH, high),
            );
            acted(vlapic, dispatch::write(vlapic, Register::COMMAND_LOW, low));
            Ok(())
        }
        (Mode::XApic, Synthetic::TaskPriority) => {
            let priority = u8::try_from(value).map_err(|_| VlapicError::Fault)?;
            acted(
                vlapic,
                dispatch::write(vlapic, Register::TASK_PRIORITY, u32::from(priority)),
            );
            Ok(())
        }
    }
}

/// A read of `register` through the wide face.
fn msr_read(register: Register) -> Result<u64, VlapicError> {
    // No register of the three reads the timestamp counter's offset.
    msr::read_msr(register.msr(), 0)
}

/// A write of `value` to `register` through the wide face.
fn msr_write(register: Register, value: u64) -> Result<(), VlapicError> {
    msr::write_msr(register.msr(), value, 0)
}

/// A command's low and high halves.
fn halves(value: u64) -> [u32; 2] {
    let [l0, l1, l2, l3, h0, h1, h2, h3] = value.to_le_bytes();
    [
        u32::from_le_bytes([l0, l1, l2, l3]),
        u32::from_le_bytes([h0, h1, h2, h3]),
    ]
}
