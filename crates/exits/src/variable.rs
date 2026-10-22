//! A one-shot firmware variable copy into a temporarily absent guest page.
//!
//! Only the bootstrap portal can arm this operation, before any other
//! processor or operating-system code runs. The faulting byte copy identifies
//! its immediate source; that source is assumed to be firmware's runtime cache.
//! Unsupported instructions leave the cache untouched. The output page is
//! restored before either the copy resumes or the portal receives a result.
//! The source page is copied to persistent private backing, not changed in
//! place: writes to its original machine frame no longer reach the guest's
//! snapshot. This neither changes NVRAM nor synchronizes later cache updates.

use log::warn;
use memory::{Access, MemoryError};
use paging::chunk;
use partition::{Addressing, Partition, PartitionError, TrappedPage};
use svm::exit::NestedPageFault;
use thiserror::Error;
use vcpu::{Flow, Vcpu};
use x86_64::PhysAddr;

mod page;

use page::Shadow;

/// The binary value installed in the one-byte cache entry.
const REPLACEMENT: u8 = 1;

/// The bootstrap portal's single variable-copy attempt.
#[derive(Debug)]
pub(crate) struct Variable {
    phase: Phase,
    buffer: Option<PhysAddr>,
    trap: Option<TrappedPage>,
    shadow: Option<Shadow>,
}

/// Whether the portal may start or finish its one attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Ready,
    Running,
    Finished,
}

impl Variable {
    /// An attempt that has not yet been made.
    pub(crate) const fn new() -> Self {
        Self {
            phase: Phase::Ready,
            buffer: None,
            trap: None,
            shadow: None,
        }
    }

    /// Whether this is the first arm notification.
    pub(crate) const fn ready(&self) -> bool {
        matches!(self.phase, Phase::Ready)
    }

    /// Whether the portal still owes the result of `GetVariable`.
    pub(crate) const fn running(&self) -> bool {
        matches!(self.phase, Phase::Running)
    }

    /// Protects the dedicated, identity-mapped output page.
    ///
    /// A rejected arm is still an attempt: the portal frees the allocation and
    /// continues without calling `GetVariable`, rather than retrying.
    pub(crate) fn arm(
        &mut self,
        vcpu: &Vcpu,
        partition: &Partition,
    ) -> Result<bool, PartitionError> {
        self.phase = Phase::Finished;
        match self.protect(vcpu, partition) {
            Ok(()) => {
                self.phase = Phase::Running;
                Ok(true)
            }
            Err(error) => {
                warn!("exits: EFI variable cache modification could not be armed: {error}");
                self.restore(partition)?;
                Ok(false)
            }
        }
    }

    /// Answers only faults belonging to the protected output page.
    ///
    /// RIP and string registers are deliberately unchanged: once the source
    /// page has been remapped and its translation barrier paid, hardware
    /// retries the original copy with its original architectural state.
    pub(crate) fn fault(&mut self, vcpu: &Vcpu, partition: &Partition) -> Option<Flow> {
        let page = self.trap.as_ref()?.page();
        let reported = vcpu.primary_control().exit_info_2;
        if reported < page.as_u64() || reported - page.as_u64() >= chunk::FRAME_SIZE {
            return None;
        }
        let source = Self::source(vcpu, partition, page);
        if let Err(error) = self.restore(partition) {
            // Continuing with a trap whose restoration failed could discard the
            // firmware store through the ordinary MMIO fallback.
            warn!("exits: EFI variable output page could not be restored: {error}");
            return Some(Flow::Leave);
        }
        match source.and_then(|source| page::replace(partition, source)) {
            Ok(shadow) => self.shadow = Some(shadow),
            Err(error) => {
                warn!("exits: EFI variable cache source could not be modified: {error}");
                if matches!(error, VariableError::Published(_)) {
                    // A recorded backing or an unpaid translation barrier
                    // cannot be rolled back by freeing the destination page.
                    return Some(Flow::Leave);
                }
            }
        }
        Some(Flow::Resume)
    }

    /// Restores the page and validates firmware's completed one-byte read.
    ///
    /// The portal reports failure through its console and stall path. A failed
    /// restoration instead stops execution: firmware must not free a page
    /// whose nested translation still belongs to this operation.
    pub(crate) fn complete(
        &mut self,
        partition: &Partition,
        status: u64,
        size: u64,
    ) -> Result<bool, PartitionError> {
        self.restore(partition)?;
        self.phase = Phase::Finished;
        let valid = completed(self.shadow.is_some(), status, size);
        let value = if valid {
            self.buffer
                .zip(self.shadow.as_ref())
                .map(|(buffer, shadow)| shadow.verify(partition, buffer))
                .transpose()
        } else {
            Ok(None)
        };
        match value {
            Ok(Some(true)) => Ok(true),
            Ok(value) => {
                warn!(
                    "exits: EFI variable cache modification failed (status {status:#x}, size \
                     {size}, source remapped {}, readback {value:?})",
                    self.shadow.is_some()
                );
                Ok(false)
            }
            Err(error) => {
                warn!("exits: EFI variable result could not be verified: {error}");
                Ok(false)
            }
        }
    }

    /// Releases the temporary output trap when the guest is stopped or reset.
    ///
    /// Source backing belongs to the partition for the guest's whole lifetime.
    pub(crate) fn cancel(&mut self, partition: &Partition) -> Result<(), PartitionError> {
        self.restore(partition)?;
        self.phase = Phase::Finished;
        Ok(())
    }

    /// Installs the trap only after validating the portal's page argument.
    fn protect(&mut self, vcpu: &Vcpu, partition: &Partition) -> Result<(), VariableError> {
        let address = vcpu.registers().rcx;
        let page = PhysAddr::try_new(address).map_err(|_| VariableError::Buffer { address })?;
        if cpu::online_count() != 1
            || address == 0
            || !address.is_multiple_of(chunk::FRAME_SIZE)
            || vcpu.primary_save().cpl != 0
        {
            return Err(VariableError::Buffer { address });
        }
        let addressing = Addressing::from_vcpu(vcpu);
        let translated = partition.with_memory(addressing, |guest| {
            guest.translate_access(address, Access::Write)
        })?;
        if translated != page {
            return Err(VariableError::Buffer { address });
        }
        let (trap, owed) = paging::with(|space| partition.trap_page(space, page))??;
        self.buffer = Some(page);
        self.trap = Some(trap);
        if let Err(error) = partition.barrier(owed) {
            self.restore(partition)?;
            return Err(error.into());
        }
        Ok(())
    }

    /// Recovers a direct source for precisely the requested output byte.
    fn source(
        vcpu: &Vcpu,
        partition: &Partition,
        page: PhysAddr,
    ) -> Result<PhysAddr, VariableError> {
        if vcpu.primary_control().exit_info_2 != page.as_u64() {
            return Err(VariableError::Buffer {
                address: vcpu.primary_control().exit_info_2,
            });
        }
        let cause = NestedPageFault::from_bits(vcpu.primary_control().exit_info_1);
        let addressing = Addressing::from_vcpu(vcpu);
        let source = partition.with_memory(addressing, |guest| {
            emulate::copy_source(vcpu, guest, page, cause)
        })?;
        if source.align_down(chunk::FRAME_SIZE) == page {
            return Err(VariableError::Source { address: source });
        }
        Ok(source)
    }

    /// Keeps the ownership token until release and its barrier both succeed.
    fn restore(&mut self, partition: &Partition) -> Result<(), PartitionError> {
        let Some(trap) = &self.trap else {
            return Ok(());
        };
        let owed = partition.release_page(trap)?;
        partition.barrier(owed)?;
        self.trap = None;
        Ok(())
    }
}

/// A successful cache write is not enough without a successful one-byte read.
const fn completed(modified: bool, status: u64, size: u64) -> bool {
    modified && status == 0 && size == 1
}

/// Why the one-shot copy could not safely replace a byte.
#[derive(Debug, Error)]
enum VariableError {
    /// The portal did not supply a dedicated identity-mapped page.
    #[error("invalid EFI variable output buffer {address:#x}")]
    Buffer { address: u64 },
    /// The recovered source is not ordinary writable guest RAM.
    #[error("EFI variable source {address:#x} is not a distinct writable RAM byte")]
    Source { address: PhysAddr },
    /// The instruction does not identify a direct byte-copy source.
    #[error(transparent)]
    Instruction(#[from] emulate::EmulateError),
    /// The source or output page cannot be reached.
    #[error(transparent)]
    Memory(#[from] MemoryError),
    /// The host cannot access its frame allocator.
    #[error(transparent)]
    Paging(#[from] paging::PagingError),
    /// The output page could not be trapped or restored.
    #[error(transparent)]
    Partition(#[from] PartitionError),
    /// NPT may already name the new frame, so execution must not continue.
    #[error("EFI variable source remap could not be completed safely: {0}")]
    Published(PartitionError),
}

#[cfg(test)]
mod tests {
    //! Firmware completion must not turn a failed or partial read into success.

    use super::{Variable, completed};

    #[test]
    fn only_a_modified_successful_one_byte_read_succeeds() {
        for modified in [false, true] {
            for status in [0, 1, 1_u64 << 63, (1_u64 << 63) | 0x0e] {
                for size in [0, 1, 2, 4096, u64::MAX] {
                    assert_eq!(
                        completed(modified, status, size),
                        modified && status == 0 && size == 1
                    );
                }
            }
        }
    }

    #[test]
    fn a_new_attempt_is_neither_running_nor_modified() {
        let variable = Variable::new();
        assert!(variable.ready());
        assert!(!variable.running());
        assert!(variable.shadow.is_none());
        assert!(variable.buffer.is_none());
        assert!(variable.trap.is_none());
    }
}
