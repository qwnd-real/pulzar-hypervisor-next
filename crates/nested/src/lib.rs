//! A guest that runs guests of its own.
//!
//! The guest this hypervisor runs may be a hypervisor itself: it executes
//! `VMRUN` with a control block of its own making, and expects its own guests
//! to run and to come back to it as the architecture describes. The hardware
//! can only run one level of that, so this crate is where the levels meet —
//! what the guest is told the extension can do, the registers it programs the
//! extension through, and for every exit of a guest's guest, whose exit it is.
//!
//! # Shape
//!
//! - [`Nested`] is one processor's share of all of it: the guest's registers
//!   for the extension on that processor, and what it was told.
//! - [`advertise`] is the guest's view of the extension: which features it is
//!   told of, and the `CPUID` answers that tell it.
//! - [`virtual_svm`] is the extension's model-specific registers as the guest
//!   programs them, with the faults the architecture gives a wrong write.
//! - [`route`] decides, for an exit of a guest's guest, whether it goes to the
//!   guest, stays with this hypervisor, or needs a closer look — one bit test,
//!   from a table composed when the guest's guest is entered.
//! - [`asid`] is how the address-space identifiers the guest hands its own
//!   guests become identifiers the processor tags translations with.
//! - [`svm_insn`] performs the extension's instructions the guest executes
//!   where the processor does not, `VMRUN` among them.
//! - [`validate`] is every rule a control block of the guest's has to keep for
//!   its guest to be entered.
//!
//! Every module but [`svm_insn`] is a pure function of its inputs: nothing
//! there reads a register, touches a control block or allocates. Which is what
//! lets every rule be tested on the host where the rest of the hypervisor
//! cannot run.

#![no_std]

pub mod advertise;
pub mod asid;
pub mod route;
pub mod svm_insn;
pub mod validate;
pub mod virtual_svm;
mod vmrun;

use memory::MemoryError;
use partition::{Partition, PartitionError};
use svm::{CleanBits, intercept::Intercepts2Flags};
use thiserror::Error;
use vcpu::{AvicLimits, BlockId, Limits, Vcpu};

use crate::{
    advertise::Advertised,
    asid::AsidMap,
    virtual_svm::{Fault, VirtualSvm},
};

/// One processor's share of a guest that runs guests of its own.
///
/// Per processor because everything it holds is: the extension's registers are
/// per processor on any machine, and this processor's exit loop is the only
/// thing that reads or writes them — so nothing here is shared, and nothing
/// needs a lock.
#[derive(Clone, Copy, Debug)]
pub struct Nested {
    svm: VirtualSvm,
    view: Advertised,
    asids: AsidMap,
    /// What the guest's control blocks are judged against: the machine it is
    /// shown.
    limits: Limits,
}

impl Nested {
    /// This processor's share of `partition`, before the guest has touched any
    /// of it.
    ///
    /// The guest's view of the extension is the same on every processor,
    /// because it is cut down from the machine's own and from the block of
    /// identifiers the partition set aside — so each processor computes the
    /// same one, and none has to be told it by another.
    ///
    /// # Errors
    ///
    /// [`NestedError::NoSvm`] on a processor without the extension,
    /// [`NestedError::NoAsids`] for a partition that set no identifiers aside
    /// for its guest's guests, and [`NestedError::AsidBlock`] for a block that
    /// leaves the guest no identifier to give one.
    pub fn new(partition: &Partition) -> Result<Self, NestedError> {
        let machine = processor::svm().ok_or(NestedError::NoSvm)?;
        let block = partition.l2_asids().ok_or(NestedError::NoAsids)?;
        let asids = AsidMap::new(partition.asid().number(), block.base(), block.count()).ok_or(
            NestedError::AsidBlock {
                base: block.base(),
                count: block.count(),
            },
        )?;
        // This machine, but for what the guest is not told of: no hardware
        // interrupt delivery, the broadcast invalidation's extra operands
        // announced by a register of the extension's leaf the guest reads as
        // zero, and only the identifiers it was given.
        let host = Limits::host(machine);
        let limits = Limits {
            avic: AvicLimits {
                avic: false,
                x2avic: None,
            },
            efer: host.efer & !processor::registers::ENHANCED_TLBI,
            asids: asids.advertised(),
            ..host
        };
        Ok(Self {
            svm: VirtualSvm::new(),
            view: Advertised::new(&machine, asids.advertised()),
            asids,
            limits,
        })
    }

    /// The guest's copies of the extension's registers on this processor.
    #[must_use]
    pub const fn svm(&self) -> &VirtualSvm {
        &self.svm
    }

    /// The same, for an access that writes one of them.
    ///
    /// Not the extended feature register's enable bit, whose write moves more
    /// than the register: that is [`Nested::write_efer`].
    pub const fn svm_mut(&mut self) -> &mut VirtualSvm {
        &mut self.svm
    }

    /// Records the enable bit of a write of the extended feature register, and
    /// moves the intercepts that follow it.
    ///
    /// # Errors
    ///
    /// [`Fault`] where the processor faults the write, which leaves both the
    /// bit and the intercepts as they were.
    pub fn write_efer(&mut self, vcpu: &mut Vcpu, value: u64) -> Result<(), Fault> {
        self.svm.write_efer(value)?;
        self.intercept(vcpu);
        Ok(())
    }

    /// What the guest is told the extension can do.
    #[must_use]
    pub const fn view(&self) -> &Advertised {
        &self.view
    }

    /// How the identifiers the guest hands its guests map onto the processor's.
    #[must_use]
    pub const fn asids(&self) -> AsidMap {
        self.asids
    }

    /// Puts this processor's share back the way a processor coming out of reset
    /// has it, which is what `INIT` and a startup message leave — the global
    /// interrupt flag set wherever it is kept, and the guest's own block
    /// intercepting what an extension that is not enabled has to.
    pub fn reset(&mut self, vcpu: &mut Vcpu) {
        self.svm.reset();
        self.set_gif(vcpu, true);
        self.intercept(vcpu);
    }

    /// Brings the guest's own block's intercepts of the extension's
    /// instructions into line with whether the guest has enabled it.
    ///
    /// Where the processor runs an instruction for the guest without an exit,
    /// it runs it whatever the guest's enable bit says — the bit the processor
    /// sees is the one it insists on, not the guest's. So the instruction is
    /// intercepted exactly while the guest's own bit is clear, where it is an
    /// invalid opcode only this hypervisor can raise, and runs without an exit
    /// once the guest has enabled the extension. An instruction the processor
    /// cannot run for the guest stays intercepted whatever the bit says.
    ///
    /// Two pairs are run for the guest that way: `VMLOAD` and `VMSAVE` where
    /// the guest's block has their virtualization on, and `STGI` and `CLGI`
    /// where it has its own global interrupt flag.
    fn intercept(&self, vcpu: &mut Vcpu) {
        let control = vcpu.primary_control();
        let mut run = Intercepts2Flags::empty();
        if control.virtualization_control.vmsave_vmload() {
            run |= Intercepts2Flags::VMLOAD | Intercepts2Flags::VMSAVE;
        }
        if control.interrupt_control.virtual_gif_enable() {
            run |= Intercepts2Flags::STGI | Intercepts2Flags::CLGI;
        }
        if run.is_empty() {
            return;
        }
        let intercepts = if self.svm.enabled() {
            control.intercept_2.without_flags(run)
        } else {
            control.intercept_2.with_flags(run)
        };
        if intercepts == control.intercept_2 {
            return;
        }
        vcpu.primary_control_mut().intercept_2 = intercepts;
        vcpu.soil_block(BlockId::Primary, CleanBits::INTERCEPTS);
    }
}

/// Why a processor's share of a guest running guests of its own could not be
/// set up.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum NestedError {
    /// The processor has no virtualization extension to show the guest.
    #[error("this processor has no virtualization extension to show the guest")]
    NoSvm,
    /// The partition set no identifiers aside for the guest's guests.
    #[error("the partition set no address space identifiers aside for the guest's guests")]
    NoAsids,
    /// The identifiers set aside leave the guest none to give a guest.
    #[error("{count} address space identifiers from {base} leave the guest none to give a guest")]
    AsidBlock {
        /// The first identifier of the block.
        base: u32,
        /// How many it holds.
        count: u32,
    },
    /// The guest's memory could not be reached for a reason that has nothing to
    /// do with what the guest named.
    #[error(transparent)]
    Memory(#[from] MemoryError),
    /// The guest's memory could not be described.
    #[error(transparent)]
    Partition(#[from] PartitionError),
}
