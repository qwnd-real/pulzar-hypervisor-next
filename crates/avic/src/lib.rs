//! Hardware delivery of a guest's interrupts: the register pages, the tables
//! the processor delivers through, and when a processor may drive them.
//!
//! # One register file
//!
//! Each processor's controller registers live in its [`RegisterPage`], and that
//! page is the storage of the emulated controller as much as it is the
//! hardware's. The request, in-service and trigger-mode banks, the task
//! priority and the interrupt command are kept there and nowhere else, so the
//! model and the hardware never hold two copies of anything the hardware moves.
//! The registers the hardware only serves are the model's to keep — it needs a
//! register's previous value to tell a transition from a store — and the model
//! writes each of them into the page after every change.
//!
//! What that buys is that arming decides only *who delivers*. Nothing crosses
//! between two authorities when a processor is armed or disarmed, a peer's
//! hardware setting a request bit is setting it in the model, and every path
//! that reaches a register — a nested fault, an intercepted register, an exit
//! the hardware raised — reaches the same word.
//!
//! # Three machine states
//!
//! The [`Policy`] decides at boot whether the hardware may drive at all. Where
//! it may, every running processor is armed in the face its controller is in
//! until something says the hardware cannot be trusted, and then the machine
//! is demoted for good: see [`Machine`].
//!
//! # What this crate does not know
//!
//! What any register means. The controller model is `vlapic`'s, and this crate
//! is below it: it is told which face a controller is in and what logical
//! identities the processors hold, and answers which bits to set, which entries
//! to publish, and what an exit is owed.

#![no_std]

extern crate alloc;

mod block;
mod doorbell;
mod exit;
mod logical;
mod machine;
mod page;
mod physical;
mod policy;

use paging::PagingError;
use thiserror::Error;
use vcpu::Vcpu;

pub use crate::{
    block::{Block, Driver, Face, passthrough},
    exit::{Access, Completion, Demotion, Unaccelerated, access, incomplete, unaccelerated},
    logical::{ENTRIES as LOGICAL_ENTRIES, Identity},
    machine::{GuestMemory, Machine, Mode, Processor, Summary, Unenterable, machine, provision},
    page::{Bank, MASKED_ENTRY, PAGE_BYTES, Register, RegisterPage, Slot, X2APIC_LAST_MSR},
    policy::{Delivery, Policy},
};

/// The face `vcpu`'s primary control block drives its controller in, or
/// nothing where the hardware is not driving it.
///
/// What the processor is entered with, and so the only question every decision
/// about the run that is happening may be made from.
#[must_use]
pub fn face(vcpu: &Vcpu) -> Option<Face> {
    block::face(vcpu.primary_control().interrupt_control)
}

/// Who delivers `vcpu`'s interrupts on the run its primary block describes.
#[must_use]
pub fn driver(vcpu: &Vcpu) -> Driver {
    Driver::of(face(vcpu))
}

/// Why hardware delivery could not be provisioned.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum AvicError {
    /// The structures were built twice; there is one set for the machine.
    #[error("hardware delivery has already been provisioned")]
    AlreadyProvisioned,
    /// The physical table would hold more entries than a control block can
    /// name.
    #[error("a physical table of {entries} entries is more than a control block can name")]
    TableTooLarge {
        /// How many entries were asked for.
        entries: usize,
    },
    /// The physical table would reach an index the widest face cannot name.
    #[error("a physical table indexed to {max_index:#x} is beyond the face's limit {limit:#x}")]
    IndexBeyondMode {
        /// The largest index asked for.
        max_index: u16,
        /// The largest the face can name.
        limit: u16,
    },
    /// A processor's identifier is past the largest index the table holds.
    #[error("apic id {id:#x} is beyond the physical table's largest index {max_index:#x}")]
    IdBeyondTable {
        /// The identifier.
        id: u32,
        /// The largest index the table holds.
        max_index: u16,
    },
    /// Two processors answer to one identifier.
    #[error("apic id {id:#x} was described twice")]
    IdDescribedTwice {
        /// The identifier.
        id: u32,
    },
    /// The reserved chunk had no frame left, or the window did not reach one.
    #[error(transparent)]
    Paging(#[from] PagingError),
}
