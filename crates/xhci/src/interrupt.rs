//! Telling the controllers' interrupts from everyone else's, and making the
//! ones the guest is due that the controllers did not raise.
//!
//! The machine's controller raises an interrupt for every event it writes, the
//! layer's own included, and the layer decides which of them the guest is due:
//! an interrupt of the controller is [`classify`]d on arrival, and either lets
//! the guest have it, or is consumed because it was raised for events the guest
//! is not to see. The interrupts the guest is due that the controller did not
//! raise — events the layer moved later, a moderation interval that ran out, a
//! message that was held back by a mask — are written by the layer as the
//! message the guest programmed.
//!
//! # Only MSI-X
//!
//! The controller's message table is the only way of signalling that is
//! supported. A function that signals by the `INTx` pin or by MSI is left to
//! the hardware: the interrupts it raises reach the guest as they are, none is
//! consumed, and none is made. Such a guest sees no interrupt for an event the
//! layer moved without one of the controller's own, and a driver that waits for
//! one waits for the next. This is counted and said once; it is deferred, not
//! solved.
//!
//! # Invariants
//!
//! - An interrupt is consumed only if every interrupter that could have raised
//!   it is confirmed to have raised it and to be the layer's own business: its
//!   handler-busy flag was set, the function is not masked, and its pump found
//!   nothing the guest is owed now. Everything doubtful is forwarded; a
//!   spurious interrupt costs a handler run, a lost one costs the driver.
//! - The route table is read from an interrupt handler and never waits: a
//!   writer publishes a route before the vector names it, and withdraws the
//!   vector before the route.

mod classify;
mod message;
mod route;
mod table;

pub(crate) use self::table::{Held, MsixTable};
pub use self::{
    classify::{Arrival, Candidate, Controllers, Outcome, Verdict, classify, decide},
    message::{Message, Reach, Roster, Target},
    route::{Matches, Route, Routes},
};
