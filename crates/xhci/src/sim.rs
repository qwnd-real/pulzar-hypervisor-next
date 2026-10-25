//! A software xHCI host controller, for host tests.
//!
//! The simulator stands in for the physical controller, so that the layer can
//! be driven through the same registers, rings and contexts it would meet on a
//! machine, and so that "indistinguishable" has an executable meaning: one
//! driver script runs against the simulator alone, and again against the
//! simulator behind the layer, and what the driver observed is compared.
//!
//! It is written from the behavioural sections of the xHCI specification
//! (chapter 4 and the register chapter 5), each rule commented with the
//! section it comes from. It shares the layer's types for the structures a
//! driver builds in memory, TRBs and contexts, so that a layout error cannot
//! hide in both. It does not share the layer's idea of a register: the bits a
//! controller sets in a status register are not the bits software may write,
//! so the controller's side of each register is declared here, from the
//! specification's tables, on its own.
//!
//! Time is virtual. Nothing happens between calls: a driver advances the clock
//! with [`SimHc::advance`], and the controller does whatever falls due, in a
//! fixed order, so that a run is a function of its inputs.
//!
//! # Invariants
//!
//! - A rule software must keep and the simulator cannot enforce is recorded as
//!   a [`Violation`] rather than being obeyed or refused, so that a driver, and
//!   the layer acting as one, can be shown to keep it.
//! - Registers are reached only through [`Mmio`], by offset and width, exactly
//!   as a driver reaches them.

#[cfg(test)]
mod bench;
mod command_control;
mod config;
mod context;
mod device;
mod devices;
mod driver;
mod drivers;
mod events;
mod guest;
mod hc;
mod identity;
mod image;
mod interrupter;
mod interrupts;
mod map;
mod mice;
mod mmio;
mod port;
mod producer;
mod reader;
mod recorder;
mod scheduled;
mod shadowed;
mod signal;
mod slot;
mod smoke;
mod td;
mod transparency;

pub(crate) use self::{
    config::{SimConfig, SimKnobs},
    device::Device,
    driver::DriverApi,
    mmio::{Mmio, Width},
    reader::EventReader,
    shadowed::Shadowed,
    signal::Signal,
};

/// Nanoseconds of virtual time.
pub(crate) type Nanos = u64;

/// Nanoseconds in a microframe: MFINDEX counts these (xHCI §5.5.1).
pub(crate) const MICROFRAME: Nanos = 125_000;
