//! Finding which process is running, by reading the kernel's structures out of
//! the guest.
//!
//! A `CR3` is a page table's address, and the hypervisor sees it loaded; the
//! process that is meant to own it is written down only in the kernel's own
//! structures. They are found by what is true while the page table is being
//! loaded: the processor that loads it is running the thread whose process
//! it is. Following the layout's pointers from the processor's control region,
//! which its `GS` base names, reaches that thread's process, and the process
//! says who it is and where its image is.
//!
//! The page table is not read here. What the process says of its own page
//! tables is not what the hypervisor records: it records the value it saw
//! loaded.
//!
//! # What is not checked
//!
//! Nothing in what is read ties the process to the page table: they are
//! associated because the load was seen while that thread was current. The
//! kernel makes a thread current before it loads the page table for it, and
//! sets the process a thread is attached to before it loads that, so the
//! thread the control block names at the load is the one the page table is for.
//! Pointers that lead nowhere are the only sign that this is not so.
//!
//! # Nothing read may fault the guest
//!
//! Every read is an introspection read: it walks the guest's own page tables
//! without setting a bit in them and without delivering a fault. A page that is
//! not there — paged out, or not yet described to the hypervisor — is a read
//! that failed, which the caller may try again later.

use hypercall::{NtosLayout, NtosOutcome};
use memory::{GuestPhysical, Linear, MemoryError, Segment};

/// What is read of the running process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Running {
    pub(crate) id: u32,
    pub(crate) base_address: u64,
    /// The kernel's structure for the process, as a linear address.
    pub(crate) object: u64,
}

/// Why the running process was not found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// Some of the memory the answer is in could not be reached.
    Unreachable,
    /// A pointer on the way led nowhere.
    Mismatch,
    /// What was reached is not a process.
    Malformed,
}

impl Failure {
    /// How the look that failed is counted.
    pub(crate) const fn outcome(self) -> NtosOutcome {
        match self {
            Self::Unreachable => NtosOutcome::Unreachable,
            Self::Mismatch => NtosOutcome::Mismatch,
            Self::Malformed => NtosOutcome::Malformed,
        }
    }
}

impl From<MemoryError> for Failure {
    fn from(error: MemoryError) -> Self {
        match error {
            // Nothing a kernel's pointer holds is a non-canonical address, so
            // this is a guest that is not the kernel the layout is for.
            MemoryError::NonCanonical { .. } => Self::Mismatch,
            _ => Self::Unreachable,
        }
    }
}

/// The process the processor running `guest` is running, read out of `guest`.
///
/// `guest` is the memory of that processor, translated by the page tables it is
/// running with: the kernel's half is the same in every address space, so the
/// tables in force before a load reach every structure read here.
///
/// A process structure begins with the kernel's own structure for it, so the
/// pointer a thread holds to the one is a pointer to the other.
pub(crate) fn running<P: GuestPhysical>(
    layout: &NtosLayout,
    guest: &Linear<'_, P>,
) -> Result<Running, Failure> {
    let control_region = guest.addressing().base(Segment::Gs);
    if control_region == 0 {
        return Err(Failure::Mismatch);
    }
    let control_block = control_region
        .checked_add(u64::from(layout.kpcr_prcb))
        .ok_or(Failure::Mismatch)?;
    let thread = pointer(guest, control_block, layout.kprcb_current_thread)?;
    let object = pointer(guest, thread, layout.kthread_process)?;
    let id = u32::try_from(word(guest, object, layout.eprocess_unique_process_id)?)
        .map_err(|_| Failure::Malformed)?;
    let base_address = word(guest, object, layout.eprocess_section_base_address)?;
    Ok(Running {
        id,
        base_address,
        object,
    })
}

/// The pointer at `offset` in the structure at `base`, which must not be null.
fn pointer<P: GuestPhysical>(
    guest: &Linear<'_, P>,
    base: u64,
    offset: u32,
) -> Result<u64, Failure> {
    match word(guest, base, offset)? {
        0 => Err(Failure::Mismatch),
        value => Ok(value),
    }
}

/// The quadword at `offset` in the structure at `base`.
fn word<P: GuestPhysical>(guest: &Linear<'_, P>, base: u64, offset: u32) -> Result<u64, Failure> {
    let at = base
        .checked_add(u64::from(offset))
        .ok_or(Failure::Mismatch)?;
    let mut bytes = [0; size_of::<u64>()];
    guest.inspect(at, &mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}
