//! The hypervisor interface Hyper-V defines — its Top-Level Functional
//! Specification — as much of it as a Hyper-V running as the guest is shown.
//!
//! A Hyper-V that finds itself running under another hypervisor which speaks
//! this interface stops treating the extension's instructions and control
//! blocks as all there is, and cooperates with the hypervisor underneath: it
//! tells it when the register permission map of a guest of its own is
//! unchanged, flushes the nested translations of its guests with a call
//! rather than with every `VMRUN`, and lets the calls its own guests make to
//! flush their translations be answered underneath it, without it. Each of
//! those is an exit, or a world switch, that the guest's guests no longer
//! cost.
//!
//! # Shape
//!
//! - [`cpuid`] is how the interface is discovered: the hypervisor leaves, and
//!   what they say this hypervisor offers.
//! - [`registers`] is the interface's model-specific registers, and the state
//!   behind those every processor shares.
//! - [`hypercall`] is the calling convention: the input value, the statuses and
//!   the result.
//! - [`flush`] is what the calls that flush translations name, and which
//!   processors owe a flush because of one.
//! - [`enlightenments`] is what a Hyper-V writes into the control blocks of its
//!   own guests, and the pages they name.
//!
//! Every module is a pure function of its inputs or a set of atomics, so all
//! of it is tested on the host. What reads a register, reaches memory or
//! makes a processor leave its guest is the exit loop's.

#![no_std]

extern crate alloc;

pub mod cpuid;
pub mod enlightenments;
pub mod flush;
pub mod hypercall;
pub mod registers;

use crate::{flush::Posts, registers::Interface};

/// Whether the image shows the guest this interface.
pub const ENABLED: bool = config::TLFS;

/// What every processor shares of the interface: the registers that are the
/// guest's as a whole rather than one processor's, and each processor's
/// record of the translations of the guest's guests it may still hold.
#[derive(Debug)]
pub struct Shared {
    interface: Interface,
    posts: Posts,
}

impl Shared {
    /// The interface as a guest that has written none of its registers finds
    /// it, on a machine of `processors` processors.
    #[must_use]
    pub fn new(processors: usize) -> Self {
        Self {
            interface: Interface::new(),
            posts: Posts::new(processors),
        }
    }

    /// The registers every processor shares.
    #[must_use]
    pub const fn interface(&self) -> &Interface {
        &self.interface
    }

    /// Each processor's record of the guest's guests' translations it may
    /// hold.
    #[must_use]
    pub const fn posts(&self) -> &Posts {
        &self.posts
    }
}
