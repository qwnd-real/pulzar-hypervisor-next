//! What a guest calls physical memory, however this hypervisor reaches it —
//! and the one view of it that is not the guest's own.
//!
//! A guest's physical memory is reached through the nested tables that
//! describe it ([`Physical`]). A guest that runs a guest of its own with nested
//! paging gives that guest physical memory of its own, which the guest
//! translates with tables it keeps for it: an address the guest's guest calls
//! physical means an address the guest calls physical, which means something
//! to the machine only through this hypervisor's tables. [`Composed`] is that
//! memory — the guest's tables for its guest walked first, the guest's own
//! memory after — so that an instruction of the guest's guest can be read and
//! performed through the same linear view any guest's is.
//!
//! [`GuestPhysical`] is what the two have in common, and all the linear view
//! needs of either.

use npt::{RegionTag, nested::Chain};
use x86_64::PhysAddr;

use crate::{
    Access, Host, MemoryError, Physical, Written, as_u64, as_usize, discarded_after, reachable,
    walk::nested::{NestedAccess, NestedTables, Remembered, Walked, walk_nested},
};

/// What a guest calls its physical memory, however this hypervisor reaches
/// it: what the linear view above it needs.
pub trait GuestPhysical: Copy {
    /// Copies `into.len()` bytes of the guest's physical memory from `gpa`.
    ///
    /// # Errors
    ///
    /// Whatever stops the memory being reached.
    fn read(&self, gpa: PhysAddr, into: &mut [u8]) -> Result<(), MemoryError>;

    /// Copies `from` into the guest's physical memory at `gpa`, unless some
    /// of the range is not the guest's to write, which writes none of it.
    ///
    /// # Errors
    ///
    /// As [`GuestPhysical::read`], and [`MemoryError::PartialWrite`] where a
    /// change to the memory's description stopped the write part-way.
    fn write(&self, gpa: PhysAddr, from: &[u8]) -> Result<Written, MemoryError>;

    /// Copies `from` into the guest's physical memory at `gpa` piece by
    /// piece, for a caller content with the pieces before a refusal having
    /// been written.
    ///
    /// Where a view has no cheaper way than checking the whole range first
    /// this is [`GuestPhysical::write`].
    ///
    /// # Errors
    ///
    /// As [`GuestPhysical::write`].
    fn write_piecewise(&self, gpa: PhysAddr, from: &[u8]) -> Result<Written, MemoryError> {
        self.write(gpa, from)
    }

    /// Validates and holds the backing of an operand before generating its
    /// value. The generator runs once only if every byte can be stored.
    ///
    /// `generate` must not mutate the host's nested mappings. Guest page-table
    /// changes may race this access as they race a hardware cached translation.
    ///
    /// # Errors
    ///
    /// As [`Self::write`], before `generate` runs.
    fn write_generated<const N: usize>(
        &self,
        addresses: [PhysAddr; N],
        generate: impl FnOnce() -> [u8; N],
    ) -> Result<Written, MemoryError>;

    /// Whether every byte of `bytes` from `gpa` is the guest's to write.
    ///
    /// # Errors
    ///
    /// As [`GuestPhysical::read`].
    fn writable(&self, gpa: PhysAddr, bytes: usize) -> Result<bool, MemoryError>;

    /// The region something other than the hardware answers for that `gpa`
    /// is in, and how far into it `gpa` is — or `None` where the hardware
    /// answers for it.
    fn device(&self, gpa: PhysAddr) -> Option<(RegionTag, u64)>;

    /// One four-byte entry of the guest's own page tables, read whole.
    ///
    /// # Errors
    ///
    /// As [`GuestPhysical::read`].
    fn entry32(&self, gpa: PhysAddr) -> Result<u32, MemoryError>;

    /// One eight-byte entry of the guest's own page tables, read whole.
    ///
    /// # Errors
    ///
    /// As [`GuestPhysical::read`].
    fn entry64(&self, gpa: PhysAddr) -> Result<u64, MemoryError>;

    /// Makes a four-byte entry of the guest's own page tables say `new`
    /// where it still says `old`, and answers whether it did.
    ///
    /// # Errors
    ///
    /// As [`GuestPhysical::read`], and [`MemoryError::ReadOnlyPageTable`]
    /// where the guest may not write the entry.
    fn replace32(&self, gpa: PhysAddr, old: u32, new: u32) -> Result<bool, MemoryError>;

    /// The same for an eight-byte entry.
    ///
    /// # Errors
    ///
    /// As [`GuestPhysical::replace32`].
    fn replace64(&self, gpa: PhysAddr, old: u64, new: u64) -> Result<bool, MemoryError>;
}

impl GuestPhysical for Physical<'_> {
    fn write_generated<const N: usize>(
        &self,
        addresses: [PhysAddr; N],
        generate: impl FnOnce() -> [u8; N],
    ) -> Result<Written, MemoryError> {
        Physical::write_generated(self, addresses, generate)
    }

    fn read(&self, gpa: PhysAddr, into: &mut [u8]) -> Result<(), MemoryError> {
        Physical::read(self, gpa, into)
    }

    fn write(&self, gpa: PhysAddr, from: &[u8]) -> Result<Written, MemoryError> {
        Physical::write(self, gpa, from)
    }

    fn write_piecewise(&self, gpa: PhysAddr, from: &[u8]) -> Result<Written, MemoryError> {
        Physical::write_piecewise(self, gpa, from)
    }

    fn writable(&self, gpa: PhysAddr, bytes: usize) -> Result<bool, MemoryError> {
        Physical::writable(self, gpa, bytes)
    }

    fn device(&self, gpa: PhysAddr) -> Option<(RegionTag, u64)> {
        let region = self.region(gpa)?;
        Some((region.tag, gpa.as_u64() - region.range.base().as_u64()))
    }

    fn entry32(&self, gpa: PhysAddr) -> Result<u32, MemoryError> {
        self.table32(gpa)
    }

    fn entry64(&self, gpa: PhysAddr) -> Result<u64, MemoryError> {
        self.table64(gpa)
    }

    fn replace32(&self, gpa: PhysAddr, old: u32, new: u32) -> Result<bool, MemoryError> {
        Physical::replace32(self, gpa, old, new)
    }

    fn replace64(&self, gpa: PhysAddr, old: u64, new: u64) -> Result<bool, MemoryError> {
        Physical::replace64(self, gpa, old, new)
    }
}

/// What a guest's guest calls its physical memory: the guest's nested tables
/// for it, walked as the processor walks them, and then the guest's own
/// memory.
///
/// Every access is checked against the guest's tables and recorded in them as
/// the processor records it — an access to the guest's guest's own page
/// tables being a write at that level, as there. An access the tables refuse
/// is [`MemoryError::NestedRefused`]: the guest's to be told of, which this
/// view cannot do.
#[derive(Clone, Copy, Debug)]
pub struct Composed<'a> {
    /// The guest's own memory.
    guest: Physical<'a>,
    /// The guest's tables for its guest.
    tables: NestedTables,
}

impl<'a> Composed<'a> {
    /// The physical memory of the guest's guest that `tables` translate into
    /// `guest`, the guest's.
    #[must_use]
    pub const fn new(guest: Physical<'a>, tables: NestedTables) -> Self {
        Self { guest, tables }
    }

    /// The guest's own memory underneath.
    #[must_use]
    pub const fn guest(&self) -> Physical<'a> {
        self.guest
    }

    /// Where the guest's guest's physical address `l2` is in the guest's
    /// memory, and how many bytes from there the same leaf of the guest's
    /// tables goes on describing — for `access`, recorded where `update`
    /// says so, and judged as a user's: what this view reads and writes is
    /// the guest's guest's data, whose privilege the guest's tables do not
    /// tell apart even under the guest-mode execute trap.
    ///
    /// # Errors
    ///
    /// [`MemoryError::NestedRefused`] where the guest's tables refuse the
    /// access or do not reach the address, or whatever stops the guest's
    /// memory being asked about.
    pub fn translate(
        &self,
        l2: PhysAddr,
        access: Access,
        update: bool,
    ) -> Result<(PhysAddr, u64), MemoryError> {
        let mut chain = Chain::new();
        let walked = walk_nested(
            self.guest,
            &mut Remembered::new(),
            self.tables,
            l2.as_u64(),
            NestedAccess {
                access,
                supervisor: false,
                shadow_stack: false,
            },
            update,
            &mut chain,
        )?;
        match walked {
            Walked::Leaf(leaf) => {
                let offset = l2.as_u64() & (leaf.size - 1);
                Ok((leaf.base + offset, leaf.size - offset))
            }
            Walked::Refused { .. } | Walked::Beyond => {
                Err(MemoryError::NestedRefused { gpa: l2.as_u64() })
            }
        }
    }
}

impl GuestPhysical for Composed<'_> {
    fn write_generated<const N: usize>(
        &self,
        addresses: [PhysAddr; N],
        generate: impl FnOnce() -> [u8; N],
    ) -> Result<Written, MemoryError> {
        let mut outer = addresses;
        for address in &mut outer {
            *address = self.translate(*address, Access::Write, true)?.0;
        }
        self.guest.write_generated(outer, generate)
    }

    fn read(&self, gpa: PhysAddr, into: &mut [u8]) -> Result<(), MemoryError> {
        let mut rest = into;
        let mut at = gpa.as_u64();
        while !rest.is_empty() {
            let (there, span) =
                self.translate(address(gpa, at, rest.len())?, Access::Read, true)?;
            let (piece, tail) = rest.split_at_mut(reachable(span, rest.len()));
            self.guest.read(there, piece)?;
            at += as_u64(piece.len());
            rest = tail;
        }
        Ok(())
    }

    fn write(&self, gpa: PhysAddr, from: &[u8]) -> Result<Written, MemoryError> {
        if !self.writable(gpa, from.len())? {
            return Ok(Written::Discarded);
        }
        let mut rest = from;
        let mut at = gpa.as_u64();
        while !rest.is_empty() {
            let (there, span) =
                self.translate(address(gpa, at, rest.len())?, Access::Write, true)?;
            let (piece, tail) = rest.split_at(reachable(span, rest.len()));
            match self.guest.write(there, piece) {
                Ok(Written::Committed) => {}
                Ok(Written::Discarded) => return discarded_after(from.len() - rest.len()),
                Err(MemoryError::PartialWrite { completed }) => {
                    return Err(MemoryError::PartialWrite {
                        completed: from.len() - rest.len() + completed,
                    });
                }
                Err(error) => return Err(error),
            }
            at += as_u64(piece.len());
            rest = tail;
        }
        Ok(Written::Committed)
    }

    fn writable(&self, gpa: PhysAddr, bytes: usize) -> Result<bool, MemoryError> {
        let mut left = as_u64(bytes);
        let mut at = gpa.as_u64();
        while left != 0 {
            let (there, span) = self.translate(address(gpa, at, bytes)?, Access::Write, false)?;
            let step = span.min(left);
            if !self.guest.writable(there, as_usize(step))? {
                return Ok(false);
            }
            at += step;
            left -= step;
        }
        Ok(true)
    }

    fn device(&self, gpa: PhysAddr) -> Option<(RegionTag, u64)> {
        let (there, _) = self.translate(gpa, Access::Read, false).ok()?;
        self.guest.device(there)
    }

    fn entry32(&self, gpa: PhysAddr) -> Result<u32, MemoryError> {
        let (there, _) = self.translate(gpa, Access::Write, true)?;
        self.guest.table32(there)
    }

    fn entry64(&self, gpa: PhysAddr) -> Result<u64, MemoryError> {
        let (there, _) = self.translate(gpa, Access::Write, true)?;
        self.guest.table64(there)
    }

    fn replace32(&self, gpa: PhysAddr, old: u32, new: u32) -> Result<bool, MemoryError> {
        let (there, _) = self.translate(gpa, Access::Write, true)?;
        Physical::replace32(&self.guest, there, old, new)
    }

    fn replace64(&self, gpa: PhysAddr, old: u64, new: u64) -> Result<bool, MemoryError> {
        let (there, _) = self.translate(gpa, Access::Write, true)?;
        Physical::replace64(&self.guest, there, old, new)
    }
}

/// One address of a range of the guest's guest's, as a [`PhysAddr`].
fn address(start: PhysAddr, at: u64, bytes: usize) -> Result<PhysAddr, MemoryError> {
    PhysAddr::try_new(at).map_err(|_| MemoryError::Range {
        gpa: start.as_u64(),
        bytes: as_u64(bytes),
    })
}

/// The physical memory of whichever guest is running, decided at run time: a
/// guest's own, or its guest's through the guest's tables for it — or, for a
/// guest the image trusts, the machine's.
///
/// What everything decoding or performing an instruction on behalf of the
/// guest that exited works through, because which of the two that is depends
/// on the level the processor was running and on whether the guest gave its
/// guest nested paging.
#[derive(Clone, Copy, Debug)]
pub enum Viewed<'a> {
    /// The guest's own memory.
    Own(Physical<'a>),
    /// A guest's guest's, through the guest's tables.
    Nested(Composed<'a>),
    /// The machine's own, with no tables in between.
    Host(Host),
}

impl GuestPhysical for Viewed<'_> {
    fn write_generated<const N: usize>(
        &self,
        addresses: [PhysAddr; N],
        generate: impl FnOnce() -> [u8; N],
    ) -> Result<Written, MemoryError> {
        match self {
            Self::Own(physical) => physical.write_generated(addresses, generate),
            Self::Nested(composed) => composed.write_generated(addresses, generate),
            Self::Host(memory) => memory.write_generated(addresses, generate),
        }
    }

    fn read(&self, gpa: PhysAddr, into: &mut [u8]) -> Result<(), MemoryError> {
        match self {
            Self::Own(memory) => GuestPhysical::read(memory, gpa, into),
            Self::Nested(memory) => memory.read(gpa, into),
            Self::Host(memory) => memory.read(gpa, into),
        }
    }

    fn write(&self, gpa: PhysAddr, from: &[u8]) -> Result<Written, MemoryError> {
        match self {
            Self::Own(memory) => GuestPhysical::write(memory, gpa, from),
            Self::Nested(memory) => memory.write(gpa, from),
            Self::Host(memory) => memory.write(gpa, from),
        }
    }

    fn write_piecewise(&self, gpa: PhysAddr, from: &[u8]) -> Result<Written, MemoryError> {
        match self {
            Self::Own(memory) => GuestPhysical::write_piecewise(memory, gpa, from),
            Self::Nested(memory) => memory.write_piecewise(gpa, from),
            Self::Host(memory) => memory.write_piecewise(gpa, from),
        }
    }

    fn writable(&self, gpa: PhysAddr, bytes: usize) -> Result<bool, MemoryError> {
        match self {
            Self::Own(memory) => GuestPhysical::writable(memory, gpa, bytes),
            Self::Nested(memory) => memory.writable(gpa, bytes),
            Self::Host(memory) => memory.writable(gpa, bytes),
        }
    }

    fn device(&self, gpa: PhysAddr) -> Option<(RegionTag, u64)> {
        match self {
            Self::Own(memory) => memory.device(gpa),
            Self::Nested(memory) => memory.device(gpa),
            Self::Host(memory) => memory.device(gpa),
        }
    }

    fn entry32(&self, gpa: PhysAddr) -> Result<u32, MemoryError> {
        match self {
            Self::Own(memory) => memory.entry32(gpa),
            Self::Nested(memory) => memory.entry32(gpa),
            Self::Host(memory) => memory.entry32(gpa),
        }
    }

    fn entry64(&self, gpa: PhysAddr) -> Result<u64, MemoryError> {
        match self {
            Self::Own(memory) => memory.entry64(gpa),
            Self::Nested(memory) => memory.entry64(gpa),
            Self::Host(memory) => memory.entry64(gpa),
        }
    }

    fn replace32(&self, gpa: PhysAddr, old: u32, new: u32) -> Result<bool, MemoryError> {
        match self {
            Self::Own(memory) => GuestPhysical::replace32(memory, gpa, old, new),
            Self::Nested(memory) => GuestPhysical::replace32(memory, gpa, old, new),
            Self::Host(memory) => memory.replace32(gpa, old, new),
        }
    }

    fn replace64(&self, gpa: PhysAddr, old: u64, new: u64) -> Result<bool, MemoryError> {
        match self {
            Self::Own(memory) => GuestPhysical::replace64(memory, gpa, old, new),
            Self::Nested(memory) => GuestPhysical::replace64(memory, gpa, old, new),
            Self::Host(memory) => memory.replace64(gpa, old, new),
        }
    }
}
