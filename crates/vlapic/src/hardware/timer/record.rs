//! Bounded timer-write observations, independent of logging and guest state.

use crate::{
    face::table::Register,
    registers::{Vlapic, lvt::Entry},
    trace::{Event, Kind, Outcome, Sticky},
};

/// Guest register values before one timer-register write.
#[derive(Clone, Copy)]
pub(crate) struct Write {
    register: Register,
    input: u32,
    lvt: u32,
    initial: u32,
    divide: u32,
    retained: Sticky,
}

/// Copies only timer-register state, leaving unrelated accesses uninstrumented.
pub(crate) fn writing(vlapic: &Vlapic, register: Register, input: u32) -> Option<Write> {
    let retained = match register {
        Register::TIMER_INITIAL_COUNT => Sticky::TimerInitial,
        Register::TIMER_DIVIDE => Sticky::TimerDivide,
        _ if Entry::of(register) == Some(Entry::Timer) => Sticky::TimerLvt,
        _ => return None,
    };
    Some(Write {
        register,
        input,
        lvt: vlapic.lvt(Entry::Timer).into_bits(),
        initial: vlapic.timer_initial(),
        divide: vlapic.timer_divide(),
        retained,
    })
}

/// Records virtual mutation before its backend action; it does not certify an
/// arm.
pub(crate) fn written(vlapic: &Vlapic, before: Write) {
    let initial = vlapic.timer_initial();
    let event = Event::new(
        Kind::TimerWrite,
        [
            Some(u64::from(before.register.offset())),
            Some(u64::from(before.input)),
            Some(u64::from(before.lvt)),
            Some(u64::from(vlapic.lvt(Entry::Timer).into_bits())),
            Some(u64::from(before.initial)),
            Some(u64::from(initial)),
            Some(u64::from(before.divide)),
            Some(u64::from(vlapic.timer_divide())),
        ],
    );
    vlapic.record(event.retain(before.retained));
    if initial == 0 && (before.initial != 0 || before.register == Register::TIMER_INITIAL_COUNT) {
        vlapic.record(event.retain(Sticky::TimerStop));
    }
}

/// A backend action whose success is recorded separately from virtual mutation.
#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum Operation {
    /// LVT or divider reconfiguration.
    Configure,
    /// Initial-count programming.
    Reload,
    /// Delivery masking without stopping the timer.
    Mask,
    /// Timer disarm.
    Disarm,
}

/// How an ownership handback restarts physical hardware.
#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum Restoration {
    /// No remaining countdown.
    Stopped,
    /// Counting-mode reload.
    Count,
    /// Absolute physical-TSC deadline.
    Deadline,
}

/// Whether a deadline observation is an input or an actual backend write.
#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum DeadlineStage {
    /// Original guest-domain input before backend programming.
    Input,
    /// Physical-domain deadline write.
    Program,
    /// Rebase of an armed deadline across a guest offset change.
    Rebase,
}

/// Records the original guest deadline before translation can obscure it.
pub(crate) fn deadline_input(vlapic: &Vlapic, input: u64, offset: u64, physical: Option<u64>) {
    vlapic.record(
        Event::new(
            Kind::DeadlineWrite,
            [
                Some(input),
                Some(offset),
                physical,
                None,
                None,
                None,
                Some(u64::from(vlapic.lvt(Entry::Timer).into_bits())),
                Some(DeadlineStage::Input as u64),
            ],
        )
        .retain(Sticky::TimerDeadline),
    );
}

/// Keeps a backend's actual error class after logging has been compiled out.
pub(super) fn failure(vlapic: &Vlapic, error: apic::ApicError) {
    use crate::trace::TimerError;
    vlapic.record(
        Event::new(
            Kind::TimerFailure,
            [
                Some(TimerError::of(error) as u64),
                Some(u64::from(vlapic.lvt(Entry::Timer).into_bits())),
                Some(u64::from(vlapic.timer_divide())),
                Some(u64::from(vlapic.timer_initial())),
                Some(u64::from(vlapic.host_timer().owned())),
                None,
                None,
                None,
            ],
        )
        .retain(Sticky::TimerFailure),
    );
}

/// Captures the requested virtual configuration and the backend's result.
///
/// Hardware readbacks are deliberately not fabricated from these values.
pub(super) fn backend(vlapic: &Vlapic, operation: Operation, succeeded: bool) {
    let event = Event::new(
        Kind::TimerConfiguration,
        [
            Some(operation as u64),
            Some(if succeeded {
                Outcome::Success
            } else {
                Outcome::Failed
            } as u64),
            Some(u64::from(vlapic.lvt(Entry::Timer).into_bits())),
            Some(u64::from(vlapic.timer_divide())),
            Some(u64::from(vlapic.timer_initial())),
            None,
            None,
            Some(u64::from(vlapic.host_timer().owned())),
        ],
    );
    // Detailed arm/failure records retain the actual count or error class.
    // A later generic configuration result must not overwrite that evidence.
    vlapic.record(event);
}
