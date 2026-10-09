//! The TPM 2.0 the guest is given: running the TPM's own guest, and the
//! interface the guest drives it through.
//!
//! The TPM is code that runs as a guest of its own, built by `tpm-guest`.
//! This crate is the hypervisor's side of it: loading that guest, deciding
//! when each processor runs it, presenting the command response buffer
//! interface the machine's firmware described, and handing the PCR values the
//! firmware measured into it.
//!
//! # Shape
//!
//! - [`Memory`] is the TPM's guest in memory: its image, its stack, its mailbox
//!   and its paging in frames of the chunk, and the nested tables that are the
//!   whole of what it can reach.
//! - [`block::create`] builds its control block: the state it starts in, and
//!   everything it is not allowed to do.
//! - [`Enclave`] is the guest ready to run, and [`Enclave::run_slice`] runs it
//!   on the calling processor in the place of the guest that processor was
//!   running, for as long as the caller lets it and it has something to do. A
//!   guest that faults is never run again, and [`FAILURE_RESPONSE`] is what the
//!   machine's guest is answered in its place.

#![no_std]

pub mod block;
mod enclave;
mod failure;
mod mailbox;
mod memory;

use npt::NptError;
use partition::PartitionError;
use thiserror::Error;
use vcpu::VcpuError;

pub use crate::{
    enclave::{Enclave, Ended},
    failure::FAILURE_RESPONSE,
    memory::Memory,
};

/// Why the TPM's guest could not be set up.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum VtpmError {
    /// The processor has no pages of a gigabyte, which the guest's own paging
    /// maps its memory with.
    #[error("this processor has no 1 GiB pages, which the TPM's guest is built to map with")]
    NoGibPages,
    /// The chunk has no frame left for the guest's memory.
    #[error("the reserved chunk has no frame left for the TPM's guest")]
    OutOfFrames,
    /// The window onto physical memory does not reach a frame of the guest's.
    #[error("physical {phys:#x} is outside the window onto physical memory")]
    Unreachable {
        /// The frame that could not be reached.
        phys: u64,
    },
    /// The nested tables describing the guest's memory could not be built.
    #[error(transparent)]
    Npt(#[from] NptError),
    /// The guest's control block could not be made, or the processor cannot
    /// set extended state aside for it.
    #[error(transparent)]
    Vcpu(#[from] VcpuError),
    /// No address space identifier is left for the guest.
    #[error(transparent)]
    Partition(#[from] PartitionError),
}
