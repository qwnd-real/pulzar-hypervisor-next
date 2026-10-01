//! A guest that runs guests of its own.
//!
//! The guest this hypervisor runs may be a hypervisor itself: it executes
//! `VMRUN` with a control block of its own making, and expects its own guests
//! to run and to come back to it as the architecture describes. The hardware
//! can only run one level of that, so this crate is where the levels meet —
//! what the guest is told the extension can do, the registers it programs the
//! extension through, and for every exit of a guest's guest, whose exit it is.
//!
//! # Shape
//!
//! - [`Nested`] is one processor's share of all of it: the guest's registers
//!   for the extension on that processor, and what it was told.
//! - [`advertise`] is the guest's view of the extension: which features it is
//!   told of, and the `CPUID` answers that tell it.
//! - [`virtual_svm`] is the extension's model-specific registers as the guest
//!   programs them, with the faults the architecture gives a wrong write.
//! - [`route`] decides, for an exit of a guest's guest, whether it goes to the
//!   guest, stays with this hypervisor, or needs a closer look — one bit test,
//!   from a table composed when the guest's guest is entered.
//! - [`asid`] is how the address-space identifiers the guest hands its own
//!   guests become identifiers the processor tags translations with.
//!
//! Every module is a pure function of its inputs: nothing there reads a
//! register, touches a control block or allocates. Which is what lets every
//! rule be tested on the host where the rest of the hypervisor cannot run.

#![no_std]

pub mod advertise;
pub mod asid;
pub mod route;
pub mod virtual_svm;

use partition::Partition;
use thiserror::Error;

use crate::{advertise::Advertised, asid::AsidMap, virtual_svm::VirtualSvm};

/// One processor's share of a guest that runs guests of its own.
///
/// Per processor because everything it holds is: the extension's registers are
/// per processor on any machine, and this processor's exit loop is the only
/// thing that reads or writes them — so nothing here is shared, and nothing
/// needs a lock.
#[derive(Clone, Copy, Debug)]
pub struct Nested {
    svm: VirtualSvm,
    view: Advertised,
    asids: AsidMap,
}

impl Nested {
    /// This processor's share of `partition`, before the guest has touched any
    /// of it.
    ///
    /// The guest's view of the extension is the same on every processor,
    /// because it is cut down from the machine's own and from the block of
    /// identifiers the partition set aside — so each processor computes the
    /// same one, and none has to be told it by another.
    ///
    /// # Errors
    ///
    /// [`NestedError::NoSvm`] on a processor without the extension,
    /// [`NestedError::NoAsids`] for a partition that set no identifiers aside
    /// for its guest's guests, and [`NestedError::AsidBlock`] for a block that
    /// leaves the guest no identifier to give one.
    pub fn new(partition: &Partition) -> Result<Self, NestedError> {
        let machine = processor::svm().ok_or(NestedError::NoSvm)?;
        let block = partition.l2_asids().ok_or(NestedError::NoAsids)?;
        let asids = AsidMap::new(partition.asid().number(), block.base(), block.count()).ok_or(
            NestedError::AsidBlock {
                base: block.base(),
                count: block.count(),
            },
        )?;
        Ok(Self {
            svm: VirtualSvm::new(),
            view: Advertised::new(&machine, asids.advertised()),
            asids,
        })
    }

    /// The guest's copies of the extension's registers on this processor, for
    /// an access that may write one of them.
    pub const fn svm_mut(&mut self) -> &mut VirtualSvm {
        &mut self.svm
    }

    /// What the guest is told the extension can do.
    #[must_use]
    pub const fn view(&self) -> &Advertised {
        &self.view
    }

    /// How the identifiers the guest hands its guests map onto the processor's.
    #[must_use]
    pub const fn asids(&self) -> AsidMap {
        self.asids
    }

    /// Puts this processor's share back the way a processor coming out of reset
    /// has it, which is what `INIT` and a startup message leave.
    pub const fn reset(&mut self) {
        self.svm.reset();
    }
}

/// Why a processor's share of a guest running guests of its own could not be
/// set up.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum NestedError {
    /// The processor has no virtualization extension to show the guest.
    #[error("this processor has no virtualization extension to show the guest")]
    NoSvm,
    /// The partition set no identifiers aside for the guest's guests.
    #[error("the partition set no address space identifiers aside for the guest's guests")]
    NoAsids,
    /// The identifiers set aside leave the guest none to give a guest.
    #[error("{count} address space identifiers from {base} leave the guest none to give a guest")]
    AsidBlock {
        /// The first identifier of the block.
        base: u32,
        /// How many it holds.
        count: u32,
    },
}
