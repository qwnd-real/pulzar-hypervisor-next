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

use avic::{Driver, Register};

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

    /// Takes up the class the guest's write of CR8 left in the control block's
    /// four-bit copy without exiting, answering whether it moved the task
    /// priority — see [`left_in_copy`].
    pub(crate) fn observe_task_priority_class(&self, class: u8) -> bool {
        let Some(task) = left_in_copy(self.task_priority(), class) else {
            return false;
        };
        self.set_task_priority(u32::from(task.get()));
        true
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
    ///
    /// The request half is the request bank's alone. An interrupt the pin that
    /// bypasses the controller brought in is answered by an acknowledge cycle
    /// to a legacy controller and never sits in the interrupt-request register,
    /// which is the register the architecture takes this priority from
    /// (volume 2, section 16.6.2).
    pub(crate) fn arbitration_priority(&self) -> Priority {
        priority::arbitration_priority(
            self.task_priority(),
            self.in_service().highest(),
            self.highest_request(),
        )
    }
}

/// Whether a guest's write of CR8 has to exit for its controller to stay exact,
/// on a run `driver` delivers and that is entered with the task priority
/// `task`.
///
/// Never where the hardware delivers: it performs the write into the register
/// page itself and refuses to be armed with the write intercepted (AMD64
/// Architecture Programmer's Manual, volume 2, section 15.29.4.1).
///
/// Where software delivers, only while the task priority has a subclass. A
/// write of CR8 sets the class and clears the subclass (section 16.6.4), and
/// the control block keeps the class alone — so the one write whose effect
/// the copy cannot show is one that keeps the class of a priority whose
/// subclass is not zero. With the subclass zero, the copy's class says all of
/// the byte, and whatever the guest wrote through CR8 is read back from it at
/// the next exit by [`left_in_copy`]. That is what lets the commonest write a
/// guest makes — an operating system raising and lowering its interrupt
/// priority level — run without an exit at all.
///
/// Nothing that decides a delivery is lost while a write waits in the copy.
/// The processor compares an armed interrupt window against the copy itself,
/// so a guest lowering its priority under an interrupt that priority held back
/// exits through the window; every other question about the task priority is
/// asked on the host side of an exit, after the copy has been taken up.
pub(crate) const fn cr8_intercepted(driver: Driver, task: Priority) -> bool {
    matches!(driver, Driver::Software) && task.subclass() != 0
}

/// What the task priority `task` becomes, at an exit, given that the control
/// block's four-bit copy of it reads `class` — or `None` where the copy says
/// nothing the priority does not already.
///
/// A copy whose class differs is a write of CR8 the guest made without
/// exiting, which leaves the class in the copy and a zero subclass (section
/// 16.6.4). A copy that agrees is either no write at all or a write of the
/// class already held; and the second is only ever made without an exit while
/// the subclass is already zero, so it changes nothing.
pub(crate) const fn left_in_copy(task: Priority, class: u8) -> Option<Priority> {
    let written = Priority::of_class(class);
    if written.class() == task.class() {
        None
    } else {
        Some(written)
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

#[cfg(test)]
mod tests {
    //! The control block's copy of the task priority against the
    //! architecture's own register, over every sequence of writes a guest can
    //! make: whatever is intercepted and whatever is taken up afterwards, the
    //! byte the controller holds at every exit is the byte a real controller
    //! would hold, and every read of CR8 answers its class.

    use avic::Driver;
    use proptest::prelude::*;

    use super::{cr8_intercepted, left_in_copy};
    use crate::priority::Priority;

    /// One thing a guest does to its task priority, or to the run it is in.
    #[derive(Clone, Copy, Debug)]
    enum Step {
        /// A write of CR8, of a class.
        Cr8(u8),
        /// A write of the whole register, through the page or its
        /// model-specific register — which software delivery always exits for.
        Register(u8),
        /// A read of CR8, which never exits.
        Read,
        /// An exit for anything else.
        Exit,
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            (0_u8..=0xF).prop_map(Step::Cr8),
            any::<u8>().prop_map(Step::Register),
            Just(Step::Read),
            Just(Step::Exit),
        ]
    }

    /// One processor under software delivery: the controller's byte, the
    /// control block's copy, and whether a write of CR8 exits.
    struct Run {
        controller: Priority,
        copy: u8,
        intercepted: bool,
    }

    impl Run {
        /// The processor entered with the controller holding `task`.
        fn entered(task: Priority) -> Self {
            let mut run = Self {
                controller: task,
                copy: 0,
                intercepted: false,
            };
            run.enter();
            run
        }

        /// An entry: the intercept as the rule wants it, and the copy mirrored
        /// from the controller.
        fn enter(&mut self) {
            self.intercepted = cr8_intercepted(Driver::Software, self.controller);
            self.copy = self.controller.class();
        }

        /// An exit's first act: the copy taken up.
        fn exit(&mut self) {
            if let Some(task) = left_in_copy(self.controller, self.copy) {
                self.controller = task;
            }
        }
    }

    proptest! {
        #[test]
        fn the_controller_holds_the_architectural_byte_at_every_exit(
            start in any::<u8>(),
            steps in proptest::collection::vec(step(), 0..96),
        ) {
            let mut architectural = start;
            let mut run = Run::entered(Priority::new(start));
            for step in steps {
                match step {
                    Step::Cr8(class) => {
                        architectural = class << 4;
                        if run.intercepted {
                            run.exit();
                            // The handler: the whole byte, subclass cleared.
                            run.controller = Priority::of_class(class);
                            run.copy = class;
                            prop_assert_eq!(run.controller.get(), architectural);
                            run.enter();
                        } else {
                            run.copy = class;
                        }
                    }
                    Step::Register(value) => {
                        architectural = value;
                        run.exit();
                        run.controller = Priority::new(value);
                        run.enter();
                    }
                    Step::Read => prop_assert_eq!(run.copy, architectural >> 4),
                    Step::Exit => {
                        run.exit();
                        prop_assert_eq!(run.controller.get(), architectural);
                        run.enter();
                    }
                }
            }
            run.exit();
            prop_assert_eq!(run.controller.get(), architectural);
        }
    }

    #[test]
    fn a_priority_with_a_subclass_is_the_one_whose_writes_must_exit() {
        // The register written through the page with a subclass, then CR8 with
        // the same class: the architecture clears the subclass, and nothing in
        // the copy shows that the write happened. With the write left to the
        // copy, the controller would keep the stale subclass.
        let held = Priority::new(0x45);
        assert!(cr8_intercepted(Driver::Software, held));
        assert_eq!(
            left_in_copy(held, 4),
            None,
            "a copy that agrees cannot say the subclass went"
        );
        // Every whole class runs without an exit, because the copy says all of
        // it.
        for class in 0..=0xF {
            assert!(!cr8_intercepted(
                Driver::Software,
                Priority::of_class(class)
            ));
        }
    }

    #[test]
    fn hardware_delivery_never_intercepts_a_write_of_cr8() {
        for value in 0..=u8::MAX {
            assert!(!cr8_intercepted(Driver::Hardware, Priority::new(value)));
        }
    }

    #[test]
    fn a_copy_that_moved_is_a_write_of_its_class_and_nothing_else() {
        for value in 0..=u8::MAX {
            let task = Priority::new(value);
            for class in 0..=0xF_u8 {
                let expected = (class != task.class()).then(|| Priority::of_class(class));
                assert_eq!(left_in_copy(task, class), expected, "{task} {class}");
            }
        }
    }
}
