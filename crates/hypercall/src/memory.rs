//! Reading and writing the guest's memory by hypercall.
//!
//! The five commands here move bytes between a buffer of the caller's and
//! memory the caller names, which is the one thing a debugger inside the guest
//! can do nothing about without a driver: it cannot say where a physical
//! address is, and it cannot reach a process that is not its own.
//!
//! # Registers, not blocks
//!
//! These are the interface's hot path, so none of them carries a structure.
//! Everything travels in registers, both ways, and the host never walks a
//! buffer of the caller's to find out whether a header can be written to it:
//!
//! | Register | In | Out |
//! |---|---|---|
//! | `RAX` | the command word | the [`Status`](crate::Status) |
//! | `RDI` | the address to read, write or translate | — |
//! | `RSI` | the caller's own buffer: where a read puts bytes, where a write takes them | — |
//! | `RDX` | how many bytes | how many were moved; or the translation |
//! | `R8` | the [`MemorySpace`] the address is in | — |
//! | `R9` | the page tables a linear address is walked through | — |
//! | `RCX` | — | for a translation, how far it holds |
//!
//! # A transfer that stops short
//!
//! A transfer moves bytes in address order and stops at the first it cannot
//! move. What is reported is how many it moved, and the call is served if that
//! is any: a debugger reading a region that ends in a hole wants the part
//! before the hole, and gets it in one call. Only a transfer that could not
//! move its first byte is refused, with the reason.
//!
//! # Whose memory
//!
//! The address is in the space the caller names. The caller's own is always
//! available. The others reach memory the caller does not run in, and exist
//! only in an image built to trust its guest: see [`MemorySpace`].

use core::arch::asm;

use crate::{Answer, Command};

/// The most bytes one call moves.
///
/// The guest is stopped inside the instruction for as long as the transfer
/// takes, so the bound is what keeps a request from being a stall. A caller
/// with more to move makes more calls.
pub const MAX_TRANSFER: u64 = 1 << 20;

/// Whose physical memory an address is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub enum MemorySpace {
    /// The caller's own: what the guest the caller runs in calls physical. For
    /// a caller that is a guest of the guest's, that is the memory its
    /// hypervisor gave it.
    Own = 0,
    /// The guest's, which is what a guest of the guest's hypervisor addresses
    /// its structures by: its control blocks, its permission maps, its tables.
    /// For a caller that is the guest it is [`MemorySpace::Own`].
    ///
    /// Only in an image built with the guest trusted.
    Guest = 1,
    /// The machine's: an address is the real physical address it names, with
    /// no tables in between. Nothing is hidden, the hypervisor's own memory
    /// included. Also the fastest, for a caller that already knows where it
    /// is going.
    ///
    /// Only in an image built with the guest trusted.
    Host = 2,
}

impl MemorySpace {
    /// The space a word names, or `None` for one this version does not define.
    #[must_use]
    pub const fn from_word(word: u64) -> Option<Self> {
        match word {
            0 => Some(Self::Own),
            1 => Some(Self::Guest),
            2 => Some(Self::Host),
            _ => None,
        }
    }

    /// The word this space travels as.
    #[must_use]
    pub const fn word(self) -> u64 {
        self as u64
    }

    /// What to call it in a report.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Own => "the caller's own physical memory",
            Self::Guest => "the guest's physical memory",
            Self::Host => "the machine's physical memory",
        }
    }
}

/// A validated request to move bytes or translate an address, as the host is
/// to serve it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryRequest {
    /// Which of the five commands.
    pub command: Command,
    /// The address to read, write or translate.
    pub target: u64,
    /// The caller's own buffer, as a linear address of the caller's; zero for
    /// a translation.
    pub buffer: u64,
    /// How many bytes to move, at most [`MAX_TRANSFER`]; zero for a
    /// translation.
    pub length: u64,
    /// The space `target` is in.
    pub space: MemorySpace,
    /// The page tables a linear address is walked through, as `CR3` holds
    /// them, or zero for the caller's own. Zero for a command on a physical
    /// address.
    pub root: u64,
}

/// What a command in registers answered besides its status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reply {
    /// What became of the call.
    pub answer: Answer,
    /// `RDX`: how many bytes were moved, or the physical address a
    /// translation found.
    pub value: u64,
    /// `RCX`: for a translation, how many bytes from that address the same
    /// mapping goes on describing; zero for every other command.
    pub extent: u64,
}

/// What a transfer came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved {
    /// What became of the call.
    pub answer: Answer,
    /// How many bytes were moved. Fewer than were asked for is a transfer
    /// that stopped short, and is served; none with a refusal is one that
    /// could not move its first byte.
    pub bytes: u64,
}

/// What a translation came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Translated {
    /// What became of the call.
    pub answer: Answer,
    /// The physical address, in the space asked for, of the linear address.
    pub address: u64,
    /// How many bytes from it the same mapping goes on describing: the
    /// distance to the end of the page, or of the large page. A caller that
    /// reads more than this at once is reading across two mappings.
    pub contiguous: u64,
}

/// Reads `into.len()` bytes of physical memory at `address` in `space`.
///
/// Safe for the reasons the dumps are: the host writes `into`, which is
/// borrowed mutably for the whole call, and every byte is a valid `u8`. A
/// slice longer than [`MAX_TRANSFER`] is refused.
pub fn read_gpa(space: MemorySpace, address: u64, into: &mut [u8]) -> Moved {
    let length = into.len() as u64;
    // SAFETY: the buffer is the borrowed slice itself, owned by the caller for
    // exactly `length` bytes and borrowed mutably for the call; the host only
    // writes it, and any bytes are valid `u8`s.
    unsafe {
        moved(
            Command::READ_GPA,
            address,
            into.as_mut_ptr() as u64,
            length,
            space,
            0,
        )
    }
}

/// Writes `from` into physical memory at `address` in `space`.
///
/// Refused, with nothing written, where the range is not memory the space lets
/// the caller write; see [`Status::Unwritable`](crate::Status::Unwritable).
#[must_use]
pub fn write_gpa(space: MemorySpace, address: u64, from: &[u8]) -> Moved {
    let length = from.len() as u64;
    // SAFETY: the buffer is the borrowed slice itself, owned by the caller for
    // exactly `length` bytes; the host only reads it.
    unsafe {
        moved(
            Command::WRITE_GPA,
            address,
            from.as_ptr() as u64,
            length,
            space,
            0,
        )
    }
}

/// Reads `into.len()` bytes at the linear address `address`, walked through the
/// page tables `root` names, or the caller's own where `root` is zero.
///
/// Page permissions are not consulted: this reads what the tables map, whoever
/// maps it.
pub fn read_gva(space: MemorySpace, root: u64, address: u64, into: &mut [u8]) -> Moved {
    let length = into.len() as u64;
    // SAFETY: as for `read_gpa`.
    unsafe {
        moved(
            Command::READ_GVA,
            address,
            into.as_mut_ptr() as u64,
            length,
            space,
            root,
        )
    }
}

/// Writes `from` at the linear address `address`, walked through the page
/// tables `root` names, or the caller's own where `root` is zero.
///
/// Page permissions are not consulted: a page the tables map read-only is
/// written like any other. A page the space itself will not let the caller
/// write is refused.
#[must_use]
pub fn write_gva(space: MemorySpace, root: u64, address: u64, from: &[u8]) -> Moved {
    let length = from.len() as u64;
    // SAFETY: as for `write_gpa`.
    unsafe {
        moved(
            Command::WRITE_GVA,
            address,
            from.as_ptr() as u64,
            length,
            space,
            root,
        )
    }
}

/// Finds the physical address of the linear address `address`, walked through
/// the page tables `root` names, or the caller's own where `root` is zero.
#[must_use]
pub fn translate_gva(space: MemorySpace, root: u64, address: u64) -> Translated {
    // SAFETY: a translation names no buffer at all.
    let reply = unsafe { exchange(Command::TRANSLATE_GVA, address, 0, 0, space, root) };
    Translated {
        answer: reply.answer,
        address: reply.value,
        contiguous: reply.extent,
    }
}

/// Issues a transfer and reads how much of it was done.
///
/// # Safety
///
/// As [`exchange`]: `buffer` is memory of the caller's for `length` bytes,
/// which the host reads or writes according to `command`.
unsafe fn moved(
    command: Command,
    target: u64,
    buffer: u64,
    length: u64,
    space: MemorySpace,
    root: u64,
) -> Moved {
    // SAFETY: the caller guarantees the buffer.
    let reply = unsafe { exchange(command, target, buffer, length, space, root) };
    Moved {
        answer: reply.answer,
        bytes: reply.value,
    }
}

/// Issues one of the commands that travel in registers.
///
/// Nothing but the five registers of the table above is read, and only `RAX`,
/// `RDX` and `RCX` are written; the host leaves every other register as the
/// guest had it.
///
/// # Safety
///
/// For a transfer, `buffer` names memory of the caller's, in the caller's own
/// linear addresses, for `length` bytes: the host writes it for a read and
/// reads it for a write, while the caller is stopped inside the instruction,
/// so nothing else may be using it. For a translation both are zero.
#[inline]
unsafe fn exchange(
    command: Command,
    target: u64,
    buffer: u64,
    length: u64,
    space: MemorySpace,
    root: u64,
) -> Reply {
    let (answered, value, extent): (u64, u64, u64);
    // SAFETY: the caller guarantees the buffer. The block reads and writes
    // memory as far as the compiler is concerned, which keeps the buffer from
    // being cached across it, and clobbers nothing beyond its outputs.
    unsafe {
        asm!(
            "vmmcall",
            inlateout("rax") command.word() => answered,
            in("rdi") target,
            in("rsi") buffer,
            inlateout("rdx") length => value,
            in("r8") space.word(),
            in("r9") root,
            lateout("rcx") extent,
        );
    }
    Reply {
        answer: Answer::of(answered),
        value,
        extent,
    }
}

#[cfg(test)]
mod tests {
    //! The words a space travels as.

    use super::MemorySpace;

    #[test]
    fn every_space_round_trips() {
        for space in [MemorySpace::Own, MemorySpace::Guest, MemorySpace::Host] {
            assert_eq!(MemorySpace::from_word(space.word()), Some(space));
            assert!(!space.name().is_empty());
        }
        assert_eq!(MemorySpace::from_word(3), None);
        assert_eq!(MemorySpace::from_word(u64::MAX), None);
    }
}
