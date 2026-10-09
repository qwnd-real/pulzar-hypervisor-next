//! The hypervisor's side of the mailbox the TPM's guest is talked to through.
//!
//! The mailbox is memory of the guest's own, which the hypervisor reaches
//! through the window over its frames. Its fields are where the layout the
//! image was built with puts them, and every one the guest writes is read as
//! the guest left it and trusted no further than that: the guest's input comes
//! from the guest the hypervisor runs for the machine, so what the TPM writes
//! back is bounded before it is used.

use core::{
    slice,
    sync::atomic::{AtomicU32, Ordering},
};

use log::info;
use paging::{DirectMap, as_usize};
use tpm_guest::layout::{self, mailbox};
use x86_64::{PhysAddr, VirtAddr};

use crate::VtpmError;

/// The mailbox, where the window reaches it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mailbox {
    /// Where its first byte is in the window.
    base: VirtAddr,
}

impl Mailbox {
    /// The mailbox whose frames begin at `phys`.
    ///
    /// # Errors
    ///
    /// [`VtpmError::Unreachable`] if the window does not reach all of it.
    pub(crate) fn at(window: DirectMap, phys: PhysAddr) -> Result<Self, VtpmError> {
        let base = window
            .ptr::<[u8; SIZE]>(phys)
            .map_err(|_| VtpmError::Unreachable {
                phys: phys.as_u64(),
            })?;
        Ok(Self {
            base: VirtAddr::from_ptr(base.as_ptr()),
        })
    }

    /// Logs the line the guest handed over with its `LOG` call.
    pub(crate) fn log(&self) {
        let size = self.word::<{ mailbox::LOG_SIZE }>().load(Ordering::Relaxed);
        let size = as_usize(size.into()).min(mailbox::LOG_CAPACITY);
        // SAFETY: `at` checked that the window reaches the whole mailbox, which
        // the log lies inside with room for its capacity, and the guest that
        // writes it is stopped on this processor for as long as this runs, so
        // the bytes are not written while they are read.
        let line =
            unsafe { slice::from_raw_parts(self.base.as_ptr::<u8>().add(mailbox::LOG), size) };
        info!("vtpm: {}", line.escape_ascii());
    }

    /// The field of four bytes at `OFFSET`.
    fn word<const OFFSET: usize>(&self) -> &AtomicU32 {
        const {
            assert!(
                OFFSET.is_multiple_of(size_of::<u32>()) && OFFSET + size_of::<u32>() <= SIZE,
                "a field of four bytes, aligned, inside the mailbox"
            );
        }
        // SAFETY: `at` checked that the window reaches the whole mailbox, and
        // the field is inside it and aligned for its size, as asserted above.
        // The guest writes the same memory, which is why the field is reached
        // as an atomic rather than as a plain integer.
        unsafe { &*self.base.as_ptr::<AtomicU32>().byte_add(OFFSET) }
    }
}

/// Bytes in the mailbox.
const SIZE: usize = as_usize(layout::MAILBOX.size);
