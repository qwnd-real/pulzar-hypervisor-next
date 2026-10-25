//! The machine's xHCI host controllers, taken over from the guest.
//!
//! Once the guest has exited boot services, each controller is stopped, handed
//! to rings the hypervisor owns, and restarted, with the guest's own rings kept
//! as a shadow it can be shown. That is what lets the hypervisor put transfers
//! of its own among the guest's, and keep them out of sight, while the guest
//! believes it is driving the controller directly.
//!
//! The layer follows MMIO at the boot-discovered base and intercepts the
//! MSI-X table. It neither probes nor follows runtime PCI configuration:
//! changes to power, decoding, bus mastering, BARs or interrupt mode are not
//! virtualized.
//!
//! # Invariants
//!
//! - Every address a controller is given to read or write is one the hypervisor
//!   has checked to be guest memory it may let a device reach, or memory of its
//!   own. A controller never reaches the hypervisor through a guest's address.
//! - What the guest observes of a controller is what the specification allows
//!   of one: a transfer or event the hypervisor added is never visible to it.

#![no_std]

extern crate alloc;
#[cfg(any(test, feature = "test-support"))]
extern crate std;

pub mod arena;
pub mod backend;
pub mod controller;
pub mod device;
pub mod hc;
pub mod interrupt;
mod iova;
pub mod layout;
pub mod lock;
pub mod machine;
pub mod mmio;
pub mod mouse;
pub mod plan;
pub mod ring;
#[cfg(test)]
mod sim;
pub mod takeover;
pub mod tick;

pub use crate::iova::{DmaError, DmaSpace, Identity, Iova};
