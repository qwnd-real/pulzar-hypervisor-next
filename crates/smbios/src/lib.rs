//! The firmware identity tables: where they live, what walks them, and what
//! replaces the identity they carry.
//!
//! Two couplings are kept consciously outside this crate. Where the tables
//! are found — the UEFI configuration table — and where their bytes are
//! reached — a hypervisor's own translation of their physical addresses —
//! belong to whoever hands the entry-point addresses over; reading them
//! precedes any of the work here, and nothing here reaches memory. What the
//! machine's seed is belongs to `config`. The crate itself is pure: it
//! validates, walks and plans, over slices, without any.
//!
//! The walk answers one invariant: which bytes of a table an operating
//! system walks — nothing past its end-of-table marker where the entry
//! carries no structure count, nothing past the claimed count where it does,
//! nothing a short or overrun header cannot blame itself for. Everything a
//! caller plans to read or copy is bounded by that extent; everything past
//! it is bytes no reader reaches, not bytes this crate would edit.

#![no_std]

extern crate alloc;

mod entry;
mod memory;
mod plan;
mod publication;
mod walk;

#[cfg(test)]
mod testdata;

use thiserror::Error;

pub use crate::{
    entry::{ENTRY_BYTES, Layout, SmbiosTable, v2_entry, v3_entry},
    memory::{MemoryDevice, MemorySerial, MemorySize},
    plan::{Edit, EditPlan, MAX_EDITS},
    publication::{Publication, PublicationError, Replacement},
    walk::{PoolString, Structure, Structures},
};

/// A table offset as `u64`, for what errors report.
///
/// Offsets into a slice are counted in `usize`; the errors this crate
/// reports a caller reads as addresses are compared against `u64` of their
/// own. The two are the same width on this crate's targets, so the widening
/// drops nothing.
pub(crate) const fn as_u64(offset: usize) -> u64 {
    offset as u64
}

/// Why an entry point or its table were refused rather than walked and
/// edited.
///
/// Every variant names where the trouble is, and every one of them is a
/// caller's reason to leave the whole table as the firmware wrote it: the
/// edits of one table stand or fall together, being the plan an identity is
/// described by.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum SmbiosError {
    /// The bytes at a configured entry point do not validate as a form the
    /// specification defines, or what they name sits nowhere reachable.
    #[error("the bytes at entry point {entry_point:#x} are not a usable SMBIOS entry")]
    BadEntryPoint {
        /// The entry point the bytes were read from.
        entry_point: u64,
    },
    /// A structure header or its string pool claims bytes the table does not
    /// hold below its end, which is corruption: not only that record but how
    /// far the next one stands is unplaceable from there.
    #[error("the table is corrupt at offset {at:#x}")]
    CorruptTable {
        /// Offset in the table bytes where the corruption stood.
        at: u64,
    },
    /// More fields need replacing than one plan's fixed capacity carries.
    ///
    /// No edit is dropped: preparation refuses the complete plan when an
    /// inventory exceeds the bounded storage.
    #[error("the table wants more than one plan's edits at offset {at:#x}")]
    PlansExhausted {
        /// Offset in the table bytes where the next edit was wanted.
        at: u64,
    },
    /// A memory-device record has an unsupported layout, an invalid size,
    /// or a string index that does not identify a complete string.
    #[error("memory device {handle:#x} has invalid fields")]
    InvalidMemoryDevice {
        /// The handle of the refused memory-device record.
        handle: u16,
    },
    /// Two memory-device records or replacement requests use one handle.
    #[error("memory device {handle:#x} is named more than once")]
    DuplicateMemoryDevice {
        /// The repeated handle.
        handle: u16,
    },
    /// A populated memory device has no replacement request.
    #[error("memory device {handle:#x} has no bound serial replacement")]
    UnboundMemoryDevice {
        /// The populated record that has not been bound.
        handle: u16,
    },
    /// A replacement request does not name a populated memory device.
    #[error("serial replacement names no populated memory device {handle:#x}")]
    UnknownMemoryDevice {
        /// The handle named by the unused request.
        handle: u16,
    },
    /// An explicit replacement disagrees with the original string or cannot
    /// occupy exactly its bytes without changing the string pool.
    #[error("memory device {handle:#x} has an invalid serial replacement")]
    InvalidMemorySerial {
        /// The record whose replacement was refused.
        handle: u16,
    },
    /// Editing the serial string would change another field of the record.
    #[error("memory device {handle:#x} shares its serial string with another field")]
    SharedMemorySerial {
        /// The record whose string cannot be edited independently.
        handle: u16,
    },
}
