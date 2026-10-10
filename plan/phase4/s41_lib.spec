<<<OLD
    /// Where the guest resumes, after its `VMRUN`.
    next_rip: u64,
    /// Whether the guest could be interrupted at its `VMRUN`: its interrupt
    /// flag, which with interrupt masking virtualized for its guest is what
    /// decides whether an interrupt of its own may end its guest's run.
    interruptible: bool,
}
===
    /// Where the guest resumes, after its `VMRUN`.
    next_rip: u64,
}
>>>
<<<OLD
    /// The guest's memory could not be described.
    #[error(transparent)]
    Partition(#[from] PartitionError),
===
    /// The guest's memory could not be described.
    #[error(transparent)]
    Partition(#[from] PartitionError),
    /// The guest's own interrupt controller could not be reached where its
    /// guest's access was answered out of it.
    #[error(transparent)]
    Vlapic(#[from] VlapicError),
>>>
<<<OLD
use vcpu::{AuxiliarySlot, AvicLimits, BlockId, Invalid, Limits, Vcpu, VcpuError};
===
use vcpu::{AuxiliarySlot, AvicLimits, BlockId, Invalid, Limits, Vcpu, VcpuError};
use vlapic::VlapicError;
>>>
