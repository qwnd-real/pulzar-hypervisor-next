//! The three priority registers, of which the guest writes one.
//!
//! The task priority is the only one software sets, and it lives in the
//! register page, where the hardware writes it without an exit while it drives
//! the controller. The processor and arbitration priorities are computed from
//! it and from the banks on every read the model answers, because the
//! architecture defines them as functions of that state; the processor priority
//! is also kept current in the page, which is where the hardware answers a read
//! of it from. The arithmetic itself is [`crate::priority`]'s; what is here is
//! only which state each rule is applied to.

use core::sync::atomic::Ordering;

use avic::Register;

use crate::{
    priority::{self, Priority},
    registers::{Vlapic, bitmap::Vectors},
};

impl Vlapic {
    /// The task priority the guest has set.
    pub(crate) fn task_priority(&self) -> Priority {
        let word = self
            .page()
            .register(Register::TASK_PRIORITY)
            .load(Ordering::Acquire);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "only the low byte of the task priority register holds anything; the rest is reserved"
        )]
        Priority::new(word as u8)
    }

    /// Sets the task priority.
    pub(crate) fn set_task_priority(&self, value: u32) {
        self.page()
            .register(Register::TASK_PRIORITY)
            .store(value & TASK_PRIORITY_MASK, Ordering::Release);
        self.refresh_priority();
    }

    /// Writes the processor priority into the register page, after the task
    /// priority or the in-service bank has changed.
    ///
    /// The hardware keeps it there while it drives the controller and answers a
    /// read of it from there without an exit, so a change the model makes has
    /// to reach it as well.
    pub(crate) fn refresh_priority(&self) {
        self.page().register(Register::PROCESSOR_PRIORITY).store(
            u32::from(self.processor_priority().get()),
            Ordering::Release,
        );
    }

    /// The priority this controller is actually servicing at.
    ///
    /// Both halves of it: what the guest has asked for through its task
    /// priority and what it is already handling. The delivery path does not
    /// go through this — it takes one look at the register file and
    /// computes both halves from it — so what is left here is the guest's
    /// own read of the register.
    pub(crate) fn processor_priority(&self) -> Priority {
        priority::processor_priority(self.task_priority(), self.in_service().highest())
    }

    /// The arbitration priority, which exists only in the older face.
    ///
    /// Vestigial on every processor this hypervisor can run on — nothing
    /// arbitrates over a bus and [`crate::delivery`] chooses a redirectable
    /// interrupt's target without asking — and computed anyway, because the
    /// register is readable and a guest that reads it is owed the number its
    /// own processor would have produced.
    pub(crate) fn arbitration_priority(&self) -> Priority {
        priority::arbitration_priority(
            self.task_priority(),
            self.in_service().highest(),
            self.requested(),
        )
    }
}

/// The task priority register's reserved bits are everything above the low
/// byte.
///
/// Reached by the model-specific-register face as well as by the store here,
/// because that face has to fault on exactly the bits this drops: a bit a guest
/// may not set has to be refused there and discarded here, and two spellings of
/// one mask would eventually disagree about which.
pub(crate) const TASK_PRIORITY_MASK: u32 = 0xFF;
