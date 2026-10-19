//! A guest's memory at the addresses the guest itself uses.
//!
//! The upper of the two views, and the one almost everything wants: an address
//! out of a guest's register is a linear address, and turning it into something
//! reachable takes the guest's own translation before the hypervisor's.
//!
//! A linear address is a `u64` here and not a
//! [`VirtAddr`](x86_64::VirtAddr), for the same reason the nested walker keeps
//! guest physical addresses in one: constructing a `VirtAddr` panics on a value
//! that is not canonical, a guest is perfectly capable of computing one, and a
//! panic is not an acceptable answer to a guest doing arithmetic. An address
//! that cannot be walked is reported as an address that cannot be walked.

use core::marker::PhantomData;

use x86_64::PhysAddr;

use crate::{
    Access, Addressing, GuestPhysical, MemoryError, Physical, Written, as_u64, as_usize, reachable,
    walk,
};

#[cfg(test)]
mod tests;

/// A guest's memory, at the addresses the guest uses for it, over `P`, what it
/// calls physical: its own memory, or a guest's guest's through the guest's
/// tables for it.
#[derive(Clone, Copy, Debug)]
pub struct Linear<'a, P = Physical<'a>> {
    physical: P,
    addressing: Addressing,
    /// The memory the physical view reaches, borrowed for as long as this is.
    memory: PhantomData<&'a ()>,
}

impl<P: GuestPhysical> Linear<'_, P> {
    /// That guest's memory, translated the way that guest translates.
    #[must_use]
    pub const fn new(physical: P, addressing: Addressing) -> Self {
        Self {
            physical,
            addressing,
            memory: PhantomData,
        }
    }

    /// The same memory at the addresses the guest believes are physical.
    #[must_use]
    pub const fn physical(&self) -> P {
        self.physical
    }

    /// How this guest translates.
    #[must_use]
    pub const fn addressing(&self) -> &Addressing {
        &self.addressing
    }

    /// Where a linear address lands, for introspection without access checks.
    ///
    /// # Errors
    ///
    /// Whatever walking the guest's own tables reports: an address they do not
    /// describe, an address no walk is defined for, or a failure to read the
    /// tables themselves.
    pub fn translate(&self, linear: u64) -> Result<PhysAddr, MemoryError> {
        Ok(self.locate(linear)?.0)
    }

    /// Where a linear address lands, and how many bytes from there the same
    /// mapping goes on describing, for introspection without access checks.
    ///
    /// # Errors
    ///
    /// As [`Linear::translate`].
    pub fn locate(&self, linear: u64) -> Result<(PhysAddr, u64), MemoryError> {
        let mapped = walk::walk(&self.physical, &self.addressing, linear, None, false)?;
        Ok((mapped.gpa, mapped.span))
    }

    /// Translates an instruction access after checking guest page permissions.
    ///
    /// # Errors
    ///
    /// As [`Linear::translate`], or [`MemoryError::PageFault`] for an
    /// architectural permission or reserved-bit violation.
    pub fn translate_access(&self, linear: u64, access: Access) -> Result<PhysAddr, MemoryError> {
        Ok(walk::walk(
            &self.physical,
            &self.addressing,
            linear,
            Some(access),
            false,
        )?
        .gpa)
    }

    /// Records guest paging effects immediately before an emulated access.
    /// Call this only after operand preflight, when the access will occur;
    /// ordinary RAM reads and writes already perform these updates internally.
    ///
    /// # Errors
    ///
    /// As [`Linear::translate_access`], or failure to update a guest page
    /// table.
    pub fn touch(&self, linear: u64, bytes: usize, access: Access) -> Result<(), MemoryError> {
        let mut left = as_u64(bytes);
        let mut at = linear;
        while left != 0 {
            let there = walk::walk(&self.physical, &self.addressing, at, Some(access), true)?;
            let step = there.span.min(left);
            at = at.wrapping_add(step);
            left -= step;
        }
        Ok(())
    }

    /// Reads instruction bytes using execute permissions at the guest's CPL.
    ///
    /// # Errors
    ///
    /// As [`Linear::read`].
    pub fn fetch(&self, linear: u64, into: &mut [u8]) -> Result<(), MemoryError> {
        self.read_access(linear, into, Some(Access::Execute))
    }

    /// Reads guest bytes for introspection without checking page permissions.
    ///
    /// # Errors
    ///
    /// As [`Linear::translate`], or failures reaching the physical bytes.
    pub fn inspect(&self, linear: u64, into: &mut [u8]) -> Result<(), MemoryError> {
        self.read_access(linear, into, None)
    }

    /// Copies `into.len()` bytes of the guest's memory.
    ///
    /// The range may cross as many of the guest's pages as it likes, and pages
    /// next to each other in the guest need not be anywhere near each other
    /// underneath — which is the whole reason this is a loop and not an address
    /// calculation.
    ///
    /// # Errors
    ///
    /// As [`Linear::translate`], and as [`Physical::read`] for the memory the
    /// walk arrives at.
    pub fn read(&self, linear: u64, into: &mut [u8]) -> Result<(), MemoryError> {
        self.read_access(linear, into, Some(Access::Read))
    }

    /// Copies `from.len()` bytes into the guest's memory, reporting a rejected
    /// backing write instead of claiming the complete range was committed.
    ///
    /// Preflight rejects an unwritable range before copying. If the guest's
    /// mappings change during the copy, a later error can leave an already-
    /// written prefix. [`Written::Discarded`] always means no bytes were
    /// stored.
    ///
    /// # Errors
    ///
    /// As [`Linear::read`].
    pub fn write(&self, linear: u64, from: &[u8]) -> Result<Written, MemoryError> {
        if !self.writable(linear, from.len())? {
            return Ok(Written::Discarded);
        }
        self.store(linear, from)
    }

    /// Copies `from.len()` bytes into the guest's memory, as a write of the
    /// guest's would be checked and recorded, page by page and without first
    /// checking that all of them can be written.
    ///
    /// What [`Linear::write`] does after its check, for a caller that can do
    /// with the bytes before a refusal having been written: the range is
    /// walked once rather than twice. [`Written::Discarded`] still means that
    /// no byte was stored.
    ///
    /// # Errors
    ///
    /// As [`Linear::read`].
    pub fn store(&self, linear: u64, from: &[u8]) -> Result<Written, MemoryError> {
        self.deposit(linear, from, Some(Access::Write))
    }

    /// Copies `from.len()` bytes into the guest's memory for introspection:
    /// wherever the guest's tables map the range, whatever they let the guest
    /// do with it, and recording nothing in them.
    ///
    /// The memory itself must still be the guest's to write, as for
    /// [`Linear::write`].
    ///
    /// # Errors
    ///
    /// As [`Linear::translate`], and as
    /// [`Physical::write`](crate::Physical::write) for the memory the walk
    /// arrives at.
    pub fn patch(&self, linear: u64, from: &[u8]) -> Result<Written, MemoryError> {
        self.deposit(linear, from, None)
    }

    fn deposit(
        &self,
        linear: u64,
        from: &[u8],
        access: Option<Access>,
    ) -> Result<Written, MemoryError> {
        let mut rest = from;
        let mut at = linear;
        while !rest.is_empty() {
            let there = walk::walk(
                &self.physical,
                &self.addressing,
                at,
                access,
                access.is_some(),
            )?;
            let (piece, tail) = rest.split_at(reachable(there.span, rest.len()));
            match self.physical.write_piecewise(there.gpa, piece) {
                Ok(Written::Committed) => {}
                Ok(Written::Discarded) => return crate::discarded_after(from.len() - rest.len()),
                Err(MemoryError::PartialWrite { completed }) => {
                    return Err(MemoryError::PartialWrite {
                        completed: from.len() - rest.len() + completed,
                    });
                }
                Err(error) => return Err(error),
            }
            at = at.wrapping_add(as_u64(piece.len()));
            rest = tail;
        }
        Ok(Written::Committed)
    }

    /// Resolves and holds a small write before generating its value once.
    ///
    /// Intended for irreversible device input: every guest paging fault and
    /// RAM-backing check precedes `generate`. The generator must not acquire
    /// or mutate the host's nested mappings. No allocation occurs.
    ///
    /// # Errors
    ///
    /// As [`Self::write`], before calling `generate`.
    pub fn write_generated<const N: usize>(
        &self,
        linear: u64,
        generate: impl FnOnce() -> [u8; N],
    ) -> Result<Written, MemoryError> {
        let mut addresses = [PhysAddr::zero(); N];
        let mut offset = 0;
        while offset < N {
            let there = walk::walk(
                &self.physical,
                &self.addressing,
                linear.wrapping_add(as_u64(offset)),
                Some(Access::Write),
                true,
            )?;
            let count = reachable(there.span, N - offset);
            for (index, address) in addresses[offset..offset + count].iter_mut().enumerate() {
                *address = there.gpa + as_u64(index);
            }
            offset += count;
        }
        self.physical.write_generated(addresses, generate)
    }

    /// Whether every byte of a range is the guest's to write.
    ///
    /// What [`Linear::write`] asks itself before writing anything, and what
    /// anything acting on a guest's behalf asks before doing something it
    /// cannot undo. An emulated instruction that reads a device register
    /// and then finds its destination unwritable has consumed a read it
    /// cannot give back, so the question is worth asking while the answer
    /// is still free.
    ///
    /// # Errors
    ///
    /// As [`Linear::translate`].
    pub fn writable(&self, linear: u64, bytes: usize) -> Result<bool, MemoryError> {
        let mut left = as_u64(bytes);
        let mut at = linear;
        while left != 0 {
            let there = walk::walk(
                &self.physical,
                &self.addressing,
                at,
                Some(Access::Write),
                false,
            )?;
            let step = there.span.min(left);
            if !self.physical.writable(there.gpa, as_usize(step))? {
                return Ok(false);
            }
            at = at.wrapping_add(step);
            left -= step;
        }
        Ok(true)
    }
    fn read_access(
        &self,
        linear: u64,
        into: &mut [u8],
        access: Option<Access>,
    ) -> Result<(), MemoryError> {
        let mut rest = into;
        let mut at = linear;
        while !rest.is_empty() {
            let there = walk::walk(
                &self.physical,
                &self.addressing,
                at,
                access,
                access.is_some(),
            )?;
            let (piece, tail) = rest.split_at_mut(reachable(there.span, rest.len()));
            self.physical.read(there.gpa, piece)?;
            at = at.wrapping_add(as_u64(piece.len()));
            rest = tail;
        }
        Ok(())
    }
}
