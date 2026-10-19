//! The machine's own physical memory, with no nested tables in between.
//!
//! Every other view of memory here is a guest's: an address it believes is
//! physical, turned into the machine's by the tables that describe what the
//! guest may reach. This one skips the tables, so an address *is* the physical
//! address it names, and nothing is hidden — the hypervisor's own memory is as
//! readable as the guest's.
//!
//! That is a hole in the isolation the rest of this crate exists to keep, so a
//! view of it can only be made in an image built to trust its guest
//! ([`Host::new`]), and it is the owner of that image who has decided what the
//! guest may do with it. Bytes of the hypervisor's own memory that a guest
//! writes through it are not the hypervisor's to defend.
//!
//! What is still checked is that the bytes are RAM the direct map reaches,
//! because that is what makes a pointer into it a pointer: a hole in the
//! physical address space is not memory at any level of trust.

use npt::{RegionTag, Translation};
use paging::DirectMap;
use x86_64::PhysAddr;

use crate::{GuestPhysical, MemoryError, Written, as_u64, physical::proven_span, reachable};

/// The machine's physical memory.
#[derive(Clone, Copy, Debug)]
pub struct Host {
    window: DirectMap,
}

impl Host {
    /// The machine's memory, reached through `window`, or `None` in an image
    /// that does not trust its guest with it.
    #[must_use]
    pub const fn new(window: DirectMap) -> Option<Self> {
        if config::TRUSTED_GUEST {
            Some(Self { window })
        } else {
            None
        }
    }

    /// How many bytes from `gpa`, at most to the end of its page, are RAM.
    fn span(&self, gpa: PhysAddr) -> Result<u64, MemoryError> {
        proven_span(
            self.window,
            gpa,
            Translation {
                spa: gpa,
                writable: true,
                span: u64::MAX,
            },
        )
    }

    /// A naturally aligned `T` of RAM at `gpa`.
    fn aligned<T>(&self, gpa: PhysAddr) -> Result<(), MemoryError> {
        if self.span(gpa)? < as_u64(size_of::<T>()) {
            return Err(MemoryError::Range {
                gpa: gpa.as_u64(),
                bytes: as_u64(size_of::<T>()),
            });
        }
        self.window.ptr::<T>(gpa)?;
        Ok(())
    }

    /// Calls `piece` with each run of at most a page that lies in RAM, in
    /// order.
    fn each(
        &self,
        gpa: PhysAddr,
        bytes: usize,
        mut piece: impl FnMut(PhysAddr, usize, usize) -> Result<(), MemoryError>,
    ) -> Result<(), MemoryError> {
        let mut done = 0;
        while done < bytes {
            let at = PhysAddr::try_new(gpa.as_u64().wrapping_add(as_u64(done))).map_err(|_| {
                MemoryError::Range {
                    gpa: gpa.as_u64(),
                    bytes: as_u64(bytes),
                }
            })?;
            let length = reachable(self.span(at)?, bytes - done);
            piece(at, done, length)?;
            done += length;
        }
        Ok(())
    }
}

impl GuestPhysical for Host {
    fn read(&self, gpa: PhysAddr, into: &mut [u8]) -> Result<(), MemoryError> {
        self.each(gpa, into.len(), |at, done, length| {
            // SAFETY: a `Host` is made only in an image whose owner trusts the
            // guest with the machine's memory, and `span` proved this piece is
            // RAM the direct map reaches; the destination is a distinct
            // borrow of the caller's buffer.
            Ok(unsafe { self.window.read(at, &mut into[done..done + length]) }?)
        })
    }

    fn write(&self, gpa: PhysAddr, from: &[u8]) -> Result<Written, MemoryError> {
        self.each(gpa, from.len(), |at, done, length| {
            // SAFETY: as in `read`, and writing is what the owner of an image
            // that trusts its guest has allowed it.
            Ok(unsafe { self.window.write(at, &from[done..done + length]) }?)
        })?;
        Ok(Written::Committed)
    }

    fn write_generated<const N: usize>(
        &self,
        addresses: [PhysAddr; N],
        generate: impl FnOnce() -> [u8; N],
    ) -> Result<Written, MemoryError> {
        for address in addresses {
            self.span(address)?;
        }
        let value = generate();
        for (address, byte) in addresses.into_iter().zip(value) {
            // SAFETY: as in `write`, for the byte `span` just proved is RAM.
            unsafe { self.window.write(address, &[byte]) }?;
        }
        Ok(Written::Committed)
    }

    fn writable(&self, gpa: PhysAddr, bytes: usize) -> Result<bool, MemoryError> {
        self.each(gpa, bytes, |_, _, _| Ok(()))?;
        Ok(true)
    }

    fn device(&self, _gpa: PhysAddr) -> Option<(RegionTag, u64)> {
        None
    }

    fn entry32(&self, gpa: PhysAddr) -> Result<u32, MemoryError> {
        self.aligned::<u32>(gpa)?;
        let mut bytes = [0; size_of::<u32>()];
        // SAFETY: as in `read`, for the aligned doubleword just checked.
        unsafe { self.window.read(gpa, &mut bytes) }?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn entry64(&self, gpa: PhysAddr) -> Result<u64, MemoryError> {
        self.aligned::<u64>(gpa)?;
        let mut bytes = [0; size_of::<u64>()];
        // SAFETY: as in `read`, for the aligned quadword just checked.
        unsafe { self.window.read(gpa, &mut bytes) }?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn replace32(&self, gpa: PhysAddr, old: u32, new: u32) -> Result<bool, MemoryError> {
        self.aligned::<u32>(gpa)?;
        // SAFETY: as in `write`, for the aligned doubleword just checked.
        Ok(unsafe { self.window.replace32(gpa, old, new) }?)
    }

    fn replace64(&self, gpa: PhysAddr, old: u64, new: u64) -> Result<bool, MemoryError> {
        self.aligned::<u64>(gpa)?;
        // SAFETY: as in `write`, for the aligned quadword just checked.
        Ok(unsafe { self.window.replace64(gpa, old, new) }?)
    }
}
