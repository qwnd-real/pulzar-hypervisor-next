//! The driver for the machine's own TPM, used to read what the firmware
//! measured into it.
//!
//! Firmware extends the boot's measurements into the platform configuration
//! registers of the TPM the machine has, and an operating system trusts those
//! values to agree with the event log it is handed. When the hypervisor's TPM
//! replaces the machine's, it has to start from the same values, so this
//! driver speaks the command response buffer protocol to the physical TPM
//! once, before the replacement takes over, to read them.
//!
//! # Shape
//!
//! - [`read`] is the whole of what the driver is for: it opens the TPM, reads
//!   its banks, its hierarchies' enables and every register of every bank, and
//!   returns them as [`Measurements`] in the form the TPM replacing it takes
//!   them in, together with the [`Layout`] that says where the TPM is, leaving
//!   the TPM idle with a command that changes nothing in its buffer.
//! - [`Crb`] is the protocol: the TPM the TPM2 table describes, opened, and one
//!   command at a time run on it and answered.
//!
//! # Which TPMs
//!
//! Those built on a command response buffer and started through its register,
//! through ACPI, or through both — the start methods of the profile's own TPMs
//! and of firmware TPMs. Every other start method is refused by name, and what
//! refusing means is the caller's: the machine keeps its own TPM.

#![no_std]

extern crate alloc;

mod command;
mod crb;
mod measurements;
pub mod regs;
mod selection;

use acpi::{AcpiError, StartMethod, Tpm2};
use log::info;
use paging::PagingError;
use thiserror::Error;

use crate::command::{Capability, STARTUP_CLEAR};
pub use crate::{
    crb::{Crb, Extent, Layout},
    measurements::{Measurements, StartupClear},
};

/// Reads what the machine's TPM, as the TPM2 table describes it, holds that a
/// TPM replacing it has to start from, and where it is.
///
/// For the moment firmware's boot services end, with every other processor
/// stopped: a TPM's commands are run one at a time, and nothing else may be
/// talking to it. Not under the address-space lock, which starting a command
/// through ACPI takes.
///
/// # Errors
///
/// Whatever opening the TPM or reading it reported.
pub fn read(tpm2: &Tpm2) -> Result<(Layout, Measurements), TpmError> {
    let mut crb = Crb::open(tpm2)?;
    let measurements = measurements::measure(&mut crb)?;
    // Once this TPM is replaced, the guest's driver for it still runs the
    // device's start method for each command, if the TPM is started through
    // ACPI, and so starts this TPM on whatever its buffer holds. A command
    // that changes nothing is what is left there; its response, where the
    // buffers are one, is no command, and is refused as one.
    crb.park(&command::get_capability(
        Capability::Properties,
        STARTUP_CLEAR,
        1,
    ))?;
    info!(
        "tpm: every register read in {} reads, hierarchies enabled {:?}",
        measurements.reads().len(),
        measurements.startup(),
    );
    Ok((crb.layout(), measurements))
}

/// Why the machine's TPM could not be read.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum TpmError {
    /// The TPM is started in a way this driver does not drive.
    #[error("the machine's tpm is {method}, which this driver does not drive")]
    Unsupported {
        /// How the TPM2 table says it is started.
        method: StartMethod,
    },
    /// The ACPI start function ran but did not accept the command.
    #[error("the TPM's ACPI start function refused the command with {value:#x}")]
    StartFailed {
        /// The integer returned by the start function.
        value: u64,
    },
    /// The TPM2 table gives no control area.
    #[error("the tpm2 table gives no control area")]
    NoControlArea,
    /// The control area is not where registers can be.
    #[error("the tpm's control area at {at:#x} is not four-byte aligned")]
    Misaligned {
        /// Where the TPM2 table says it is.
        at: u64,
    },
    /// The TPM is started through ACPI and the namespace has no TPM device to
    /// start it through.
    #[error("the namespace has no tpm device to run the start method of")]
    NoDevice,
    /// The control area gives a buffer that cannot hold a command.
    #[error("the tpm gives a buffer of {size} bytes at {at:#x}, which cannot hold a command")]
    Buffer {
        /// Where the control area says it is.
        at: u64,
        /// How many bytes the control area says it holds.
        size: u32,
    },
    /// A command is larger than the command buffer.
    #[error("a command of {bytes} bytes does not fit the tpm's buffer of {size}")]
    TooLarge {
        /// Bytes of the command.
        bytes: usize,
        /// Bytes of the buffer.
        size: u32,
    },
    /// The TPM says it has failed.
    #[error("the tpm reports a fatal error")]
    Fatal,
    /// The TPM did not do something in the time it is given for it.
    #[error("the tpm did not {what} in time")]
    Timeout {
        /// What it did not do.
        what: &'static str,
    },
    /// A response gives a size that does not fit its buffer.
    #[error("the tpm answered with a response of {size} bytes, outside its buffer of {limit}")]
    Response {
        /// The size the response gives.
        size: u32,
        /// Bytes of the response buffer.
        limit: u32,
    },
    /// The TPM refused a command.
    #[error("the tpm refused a command with response code {code:#x}")]
    Refused {
        /// The response code it refused it with.
        code: u32,
    },
    /// A response does not have its command's shape.
    #[error("the tpm answered a command with a response that is not one of it")]
    Malformed,
    /// A read of the registers answered none of those asked for.
    #[error("the tpm read none of the registers it was asked for")]
    Stalled,
    /// A bank has registers whose digests this driver cannot size.
    #[error(
        "the tpm has registers of hash algorithm {algorithm:#06x}, whose digests are of no known size"
    )]
    UnknownAlgorithm {
        /// The bank's algorithm.
        algorithm: u16,
    },
    /// There is no clock to time the TPM by.
    #[error("there is no clock to time the tpm by")]
    NoClock,
    /// The TPM's registers or buffers could not be mapped, or unmapped.
    #[error(transparent)]
    Paging(#[from] PagingError),
    /// The namespace could not be searched, or the start method run.
    #[error(transparent)]
    Acpi(#[from] AcpiError),
}
