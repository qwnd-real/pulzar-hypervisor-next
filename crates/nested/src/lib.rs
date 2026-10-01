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
//! Everything here is a pure function of its inputs: nothing reads a register,
//! touches a control block or allocates. Which is what lets every rule be
//! tested on the host where the rest of the hypervisor cannot run.

#![no_std]

pub mod advertise;
pub mod asid;
pub mod route;
pub mod virtual_svm;
