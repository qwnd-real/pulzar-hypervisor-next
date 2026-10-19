//! Native register access used only while the DIMM service owns its lock.

use pci::{Function, Offset, PciError};
use svm::permissions::IoWidth;
use x86_64::instructions::port::Port;

use crate::hardware::{HardwareError, Physical};

pub(super) fn input(port: u16, width: IoWidth) -> u32 {
    // SAFETY: the caller handles a guest I/O instruction already checked by
    // SVM and the emulator, or a specified configuration selector. Owned
    // controller bytes are handled before this passthrough operation.
    unsafe {
        match width {
            IoWidth::Byte => u32::from(Port::<u8>::new(port).read()),
            IoWidth::Word => u32::from(Port::<u16>::new(port).read()),
            IoWidth::Dword => Port::<u32>::new(port).read(),
        }
    }
}

pub(super) fn output(port: u16, width: IoWidth, value: u32) {
    let bytes = value.to_le_bytes();
    // SAFETY: only validated guest passthrough or the owner's configuration
    // access reaches this primitive, with the original architectural width.
    unsafe {
        match width {
            IoWidth::Byte => Port::<u8>::new(port).write(bytes[0]),
            IoWidth::Word => Port::<u16>::new(port).write(u16::from_le_bytes([bytes[0], bytes[1]])),
            IoWidth::Dword => Port::<u32>::new(port).write(value),
        }
    }
}

pub(super) fn write_pci(function: &Function, at: u16, value: u8) -> Result<(), PciError> {
    // SAFETY: the service has merged guest data with the original bits which
    // retain physical engine addressing and decode. Other bits carry the
    // guest's own configuration operation under exclusive service ownership.
    unsafe { pci::write_u8(function, Offset::new(at), value) }
}

pub(super) fn write_pm(physical: &mut Physical, at: u8, value: u8) -> Result<(), HardwareError> {
    // SAFETY: the service masks every native engine base, decode, mux, and
    // ACPI-alias bit against its original value before reaching this function.
    unsafe { physical.write_pm(at, value) }
}

pub(super) fn write_alias(
    physical: &mut Physical,
    at: u16,
    value: u8,
) -> Result<(), HardwareError> {
    // SAFETY: all owned engine and configuration offsets are dispatched to
    // their virtual handlers first. This is the remaining native register.
    unsafe { physical.write_alias(at, value) }
}
