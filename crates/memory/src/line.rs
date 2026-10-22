//! A line of the machine's memory a guest's store lands in, held for a monitor
//! to watch.
//!
//! A guest that waits for a store names an address, and the store that ends
//! its wait is any store to the line around it — another processor's, a
//! device's, or the hypervisor's own made on the guest's behalf. The one
//! place all of those meet is the machine's memory, so that is what a line is:
//! where the guest's address really lands, proven to be RAM the window onto
//! physical memory reaches, and nothing about the guest's translation of it.
//! Holding one is what lets the host arm its own monitor on the same memory
//! and read what the line holds without walking anything again.

use x86_64::VirtAddr;

use crate::{as_u64, as_usize};

/// A line of the machine's RAM, reached through the window onto physical
/// memory.
///
/// Only [`Physical::line`](crate::Physical::line) makes one, and it makes one
/// only for memory it proved is RAM the window maps: which is what lets
/// [`Line::read`] reach it with no check of its own, and the host's monitor be
/// armed on [`Line::address`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    at: VirtAddr,
    words: u64,
}

impl Line {
    /// The line at `at` in the window, `bytes` long.
    ///
    /// For [`Physical::line`](crate::Physical::line), once it has proven every
    /// byte of it is RAM the window maps.
    pub(crate) const fn proven(at: VirtAddr, bytes: u64) -> Self {
        Self {
            at,
            words: bytes / WORD,
        }
    }

    /// Where the host reaches the line, for an instruction that names it.
    #[must_use]
    pub const fn address(&self) -> VirtAddr {
        self.at
    }

    /// Copies what the line holds into `into`, a word at a time, as far as
    /// either of them goes.
    ///
    /// Each word is one aligned load, read once and never cached, because
    /// what the copy is for is noticing that some other agent has stored to
    /// the line since the last one — and the only reads that can notice are
    /// the ones the compiler may not fold together.
    pub fn read(&self, into: &mut [u64]) {
        let base = self.at.as_ptr::<u64>();
        for (index, word) in into.iter_mut().take(as_usize(self.words)).enumerate() {
            // SAFETY: the line was made only for memory proven to be RAM the
            // window maps, from an aligned address and a length that is a
            // multiple of the word, and no mapping of the window ever goes
            // away; so every word up to `words` is an aligned, readable u64.
            // Other agents may store to it at any moment, which a volatile load
            // of plain integer memory is sound under: no reference to it is
            // formed.
            *word = unsafe { base.add(index).read_volatile() };
        }
    }
}

/// The width of one load of [`Line::read`].
pub(crate) const WORD: u64 = as_u64(size_of::<u64>());
