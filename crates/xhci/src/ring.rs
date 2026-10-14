//! Rings: the circular queues of TRBs through which software and a controller
//! hand each other work and its results (xHCI §4.9).
//!
//! Each type here is one party to one kind of ring, as the specification
//! describes that party. None of them reaches a register or takes a lock: a
//! ring is memory, reached through a [`DmaSpace`](crate::DmaSpace), and what
//! has to happen next — a doorbell rung, a register written — is returned to
//! the caller to do.
//!
//! # Invariants
//!
//! - A TRB is read in the reverse of the order its producer publishes it in, so
//!   a TRB whose Cycle bit is seen is seen whole (xHCI §4.9.2).
//! - Every walk of a ring a guest built is bounded: a ring that is malformed,
//!   or that changes under the walk, ends it with an error, never a hang.

mod command;
mod cursor;
mod event;
mod expect;
#[cfg(test)]
pub(crate) mod model;
mod private;
mod walk;

use thiserror::Error;

pub use self::{
    command::{
        Before, CommandError, CommandRing, Completion, Placement, QUEUED_COMMANDS, StopAction,
        StopKind,
    },
    cursor::Cursor,
    event::{EventError, GuestEventRing, Pushed, Room, SHADOW_SEGMENTS, ShadowEventRing},
    expect::{EXPECTED, Expect, Expected},
    private::{Delivery, PRIVATE_TDS, PrivateError, PrivateRing},
    walk::{WALK_SEGMENTS, WALK_TRBS, WalkError, predecessor, starts_td},
};
use crate::{DmaError, DmaSpace, Iova, arena::HostDma};

/// Bytes in a TRB (xHCI §4.9).
const TRB_BYTES: u64 = 16;

/// Memory of the hypervisor's own that a ring is in: one run a controller
/// reaches, from [`iova`](Self::iova) on for [`bytes`](Self::bytes) bytes.
pub trait RingMemory: DmaSpace {
    /// Where a controller reaches the run's first byte.
    fn iova(&self) -> Iova;

    /// How long the run is.
    fn bytes(&self) -> u64;
}

impl RingMemory for HostDma {
    fn iova(&self) -> Iova {
        Self::iova(self)
    }

    fn bytes(&self) -> u64 {
        Self::bytes(self)
    }
}

/// Why a ring could not be followed.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum RingError {
    /// The ring's memory could not be reached.
    #[error(transparent)]
    Dma(#[from] DmaError),
    /// More Link TRBs in a row than any ring has: the ring loops through Link
    /// TRBs alone.
    #[error("more than {} Link TRBs in a row before {at:#x}", Cursor::MAX_HOPS)]
    LinkLoop {
        /// The Link TRB the walk stopped at.
        at: Iova,
    },
}

/// The address of the TRB after the one at `at` in memory.
///
/// # Errors
///
/// [`RingError::Dma`] if the TRB at `at` is the last of the address space.
fn following(at: Iova) -> Result<Iova, RingError> {
    at.checked_add(TRB_BYTES)
        .ok_or(RingError::Dma(DmaError::Range {
            iova: at,
            bytes: TRB_BYTES,
        }))
}
