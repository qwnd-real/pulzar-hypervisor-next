//! Mice the layer speaks for: the interrupt IN endpoints of mice taken over
//! from the guest, so that what the guest reads from them is movement the
//! device made and movement the hypervisor injected, merged.
//!
//! The device's own reports never reach the guest. They are decoded into a
//! queue of movement and button changes in the device's own counts, into
//! which injected movement goes too; reports built from the queue, laid out
//! as the device lays out its own, complete the guest's transfers as the
//! controller would have completed them.

pub mod api;
pub mod complete;
pub mod emulate;
pub mod physical;
pub mod queue;
pub mod registry;
pub mod takeover;
pub mod target;
