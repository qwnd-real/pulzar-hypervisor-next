//! Reaching a guest's memory.
//!
//! A guest uses three kinds of address and believes in only one of them. What
//! it calls a virtual address its own page tables turn into what it calls a
//! physical address, and that one means nothing to the machine until the nested
//! tables have said what it really is. This crate is both of those steps and
//! the bytes at the end of them.
//!
//! It exists as its own crate because the need is not instruction emulation's
//! alone. Anything acting on a guest's behalf — emulating a device, reading a
//! structure the guest published, writing one back — asks the same question,
//! and asking it in one place is what keeps three subsystems from each growing
//! a page-table walker with its own bugs.
//!
//! # Two views, one underneath the other
//!
//! [`Physical`] is a guest's physical memory: give it an address the guest
//! believes is physical and it translates through the nested tables and reaches
//! the result through the window onto physical memory.
//!
//! [`Linear`] is the same with the guest's own translation on top, which needs
//! to know how this guest is translating and which accesses it may perform.
//! [`Addressing`] holds its control registers, segment bases, privilege and
//! protection state. Runtime capture also reads live protection-key rights;
//! introspection can instead use a saved control block or firmware snapshot.
//!
//! A guest that runs guests of its own with nested paging keeps their
//! physical memory's translation in tables of its own, which
//! [`walk_nested`] walks the way the processor walks them. [`Composed`] is a
//! guest's guest's physical memory through those tables, and the linear view
//! is the same over either physical one ([`GuestPhysical`]).
//!
//! # Why this is safe to call
//!
//! Reading arbitrary physical memory is not a safe operation and
//! [`DirectMap`](paging::DirectMap) rightly says so. What makes it safe *here*
//! is a property the nested tables already guarantee: every guest physical
//! address that is the hypervisor's own translates to one shared page of
//! zeroes, and that page is written once when it is created and never
//! referenced again. So an address obtained by translating through those tables
//! cannot point at anything the hypervisor holds a reference to, and the
//! unsafety is discharged rather than passed on.
//!
//! The same property is why a write consults
//! [`Translation::writable`](npt::Translation::writable) instead of assuming.
//! The shared page is not writable, and a write that ignored that would not
//! corrupt one guest page but every page that shadows onto it at once.
//!
//! Guest instruction accesses and service buffers enforce page permissions
//! from the supplied guest state. Introspection is explicit and does not claim
//! that the guest could perform the same access. Architectural failures carry
//! the access-specific page-fault code for the caller to inject or reject.

#![no_std]

mod access;
mod addressing;
mod composed;
mod host;
mod line;
mod linear;
mod physical;
mod walk;

use npt::NptError;
use paging::PagingError;
use thiserror::Error;

pub use crate::{
    access::Access,
    addressing::{Addressing, Mode, Segment},
    composed::{Composed, GuestPhysical, Viewed},
    host::Host,
    line::Line,
    linear::Linear,
    physical::{Physical, Written},
    walk::nested::{NestedAccess, NestedLeaf, NestedTables, Remembered, Walked, walk_nested},
};

/// Counts and lengths are `usize` while addresses are `u64`, and the two are
/// converted wherever a slice meets an address. That is lossless exactly while
/// they are the same width, which this crate's only target guarantees.
const _: () = assert!(
    size_of::<usize>() == size_of::<u64>(),
    "this crate assumes 64-bit pointers"
);

/// A length as `u64`.
const fn as_u64(value: usize) -> u64 {
    value as u64
}

/// A length as `usize`.
///
/// Every such conversion goes through here, so the width assumption above is
/// stated once rather than at each call site. `try_from` in its place would be
/// error handling for a state the assertion rules out, on a path that must not
/// fail for reasons that cannot happen.
#[expect(
    clippy::cast_possible_truncation,
    reason = "usize is 64 bits wide on this crate's only target, asserted above"
)]
const fn as_usize(value: u64) -> usize {
    value as usize
}

/// How much of what is left of a copy can be moved before something has to be
/// translated again.
fn reachable(span: u64, left: usize) -> usize {
    as_usize(span.min(as_u64(left)))
}

/// Preserves the zero-byte contract of `Discarded` when a later backing
/// translation refuses a write after an earlier piece has already committed.
fn discarded_after(completed: usize) -> Result<Written, MemoryError> {
    if completed == 0 {
        Ok(Written::Discarded)
    } else {
        Err(MemoryError::PartialWrite { completed })
    }
}

/// Why a guest's memory could not be reached.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum MemoryError {
    /// A changed backing mapping rejected a write after a prefix was stored.
    /// This is a partial software operation, not an architectural guest fault.
    #[error("guest write stopped after {completed} bytes were committed")]
    PartialWrite {
        /// Bytes already stored by the write call that returned this error.
        completed: usize,
    },
    /// The attempted guest access violates its own paging architecture.
    #[error("guest page fault at {linear:#x}, error code {error_code:#x}")]
    PageFault {
        /// The faulting linear address to report in CR2.
        linear: u64,
        /// Architectural P, W/R, U/S, RSVD, I/D and PK bits.
        error_code: u32,
    },
    /// A protection-key access cannot be checked without the guest's live PKRU.
    #[error("guest protection-key rights were not captured")]
    ProtectionKeyState,
    /// The address does not have ordinary RAM backing in the host direct map.
    /// This is an access-policy failure, not an invented guest exception.
    #[error("guest physical {gpa:#x} is not backed by direct-mapped RAM")]
    NonRam {
        /// The guest physical address whose backing could not be validated.
        gpa: u64,
    },
    /// The nested tables a guest keeps for a guest of its own refuse that
    /// guest's access, or do not reach the address — which is the guest's to
    /// be told of, as the processor would tell it.
    #[error("the guest's nested tables refuse its guest's access to {gpa:#x}")]
    NestedRefused {
        /// The guest's guest's physical address.
        gpa: u64,
    },
    /// Nested ownership does not permit the guest page-table update required
    /// for an architectural access.
    #[error("guest page table at {gpa:#x} is not writable through nested paging")]
    ReadOnlyPageTable {
        /// The guest physical address of the entry requiring an update.
        gpa: u64,
    },
    /// Nothing describes this guest physical address yet.
    ///
    /// Not a failure so much as a question this crate cannot answer: a guest's
    /// memory is described as it is touched, and describing more of it needs
    /// the frame allocator, which belongs to whoever owns the chunk. The
    /// address is carried so that the caller can describe it and ask again.
    #[error("guest physical {gpa:#x} is not described by the nested tables")]
    Undescribed {
        /// The address in question.
        gpa: u64,
    },
    /// The guest's own page tables do not describe this address.
    #[error("the guest's tables do not translate {linear:#x}")]
    Untranslated {
        /// The address in question.
        linear: u64,
    },
    /// The address is not canonical, so no walk of it is meaningful.
    #[error("{linear:#x} is not a canonical address")]
    NonCanonical {
        /// The address in question.
        linear: u64,
    },
    /// A range runs off the end of the physical address space.
    #[error("a {bytes:#x}-byte range at {gpa:#x} leaves the physical address space")]
    Range {
        /// Where the range begins.
        gpa: u64,
        /// How long it is.
        bytes: u64,
    },
    /// The nested tables could not be walked.
    #[error(transparent)]
    Npt(#[from] NptError),
    /// The window onto physical memory does not reach an address.
    #[error(transparent)]
    Paging(#[from] PagingError),
}
