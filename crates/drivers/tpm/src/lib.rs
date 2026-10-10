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

mod crb;
mod regs;

use acpi::{AcpiError, StartMethod};
use paging::PagingError;
use thiserror::Error;

pub use crate::crb::Crb;

/// Why the machine's TPM could not be read.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum TpmError {
    /// The TPM is started in a way this driver does not drive.
    #[error("the machine's tpm is {method}, which this driver does not drive")]
    Unsupported {
        /// How the TPM2 table says it is started.
        method: StartMethod,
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
