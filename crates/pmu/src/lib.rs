//! The guest's performance counters, counting as a machine of its own would.
//!
//! The guest is given the machine's core counters, its global control and
//! status registers and its retired-instructions counter, and counts on them
//! exactly what it would count if it ran on the machine itself and its own
//! guests ran under it: nothing of this hypervisor, everything of the guest,
//! and the guest's host-only and guest-only qualifiers dividing the two levels
//! of guest as the guest means them rather than as the processor would read
//! them — to the processor every level of guest is guest mode. How, and where
//! the counters are kept while it happens, is the `state` module's.
//!
//! # What the rest of the hypervisor calls
//!
//! - [`install`] once and [`claim`] on every processor, before its first entry,
//!   and [`intercepted`] for the registers the guest's accesses must exit on.
//! - [`entering`] as the last thing before every entry, and [`exited`] as the
//!   first thing after every exit.
//! - [`read_msr`] and [`write_msr`] for the registers [`claims`] says are
//!   answered here.
//! - [`retired`] for every instruction performed for a guest, [`cpuid`] for a
//!   `CPUID` besides, and [`replay`], [`open`] and [`close`] for a fast path
//!   that answers the guest's guest without the guest.
//! - [`quiet`] around anything this hypervisor runs as a guest of its own.
//!
//! An overflow counted here raises the counters' interrupt in the guest's
//! controller, as the overflow would have on the machine.

#![no_std]

extern crate alloc;

mod block;
mod hardware;
mod ledger;
mod machine;
mod measure;
mod selector;
mod state;

use alloc::boxed::Box;

use cpu::CpuError;
use log::error;
use spin::{Mutex, Once};
use vcpu::Vcpu;

use crate::{
    hardware::Register,
    machine::{Machine, machine},
    selector::Selector,
    state::Pmu,
};
pub use crate::{ledger::Site, selector::Level, state::Fault};

/// Every processor's counters, by roster position.
static PMUS: Once<Box<[Mutex<Option<Pmu>>]>> = Once::new();

/// Makes room for every processor's counters, and reads what the machine's
/// are.
///
/// # Errors
///
/// [`CpuError`] if the roster of processors has not been read.
pub fn install() -> Result<(), CpuError> {
    let count = cpu::roster()?.count();
    machine();
    PMUS.call_once(|| (0..count).map(|_| Mutex::new(None)).collect());
    Ok(())
}

/// Takes over this processor's counters for its guest.
///
/// Before the processor first enters the guest: from here on the machine
/// counts only what the guest runs.
pub fn claim() {
    if let Some(slot) = slot() {
        *slot.lock() = Some(Pmu::claim(machine()));
    }
}

/// The registers whose every access by the guest is answered here.
pub fn intercepted() -> impl Iterator<Item = u32> {
    state::intercepted(machine())
}

/// Whether `msr` is one of them.
#[must_use]
pub fn claims(msr: u32) -> bool {
    intercepted().any(|claimed| claimed == msr)
}

/// What the guest reads from `msr`.
///
/// # Errors
///
/// [`Fault`] where the machine refuses the read.
pub fn read_msr(msr: u32) -> Result<u64, Fault> {
    with(|pmu, machine| pmu.read(machine, msr)).unwrap_or(Err(Fault))
}

/// What the guest `vcpu` exited from writing `value` to `msr` does, the write
/// counted as the instruction it is.
///
/// # Errors
///
/// [`Fault`] where the machine refuses the value.
pub fn write_msr(vcpu: &mut Vcpu, msr: u32, value: u64) -> Result<(), Fault> {
    let interrupt =
        with(|pmu, machine| pmu.write(machine, vcpu, msr, value)).unwrap_or(Err(Fault))?;
    raise(interrupt);
    Ok(())
}

/// Prepares the entry `vcpu` is about to make, for a guest whose own
/// virtualization extension is enabled where `svme` says and whose block the
/// interrupt acceleration drives where `accelerated` says.
pub fn entering(vcpu: &mut Vcpu, svme: bool, accelerated: bool) {
    let interrupt = with(|pmu, machine| pmu.entering(machine, vcpu, svme, accelerated));
    raise(interrupt.unwrap_or(false));
}

/// Takes in the exit `vcpu` has just made.
pub fn exited(vcpu: &Vcpu) {
    with(|pmu, machine| pmu.exited(machine, vcpu));
}

/// Counts an instruction performed for the guest `vcpu` exited from as having
/// retired there.
pub fn retired(vcpu: &mut Vcpu) {
    let interrupt = with(|pmu, machine| pmu.retired(machine, vcpu));
    raise(interrupt.unwrap_or(false));
}

/// Counts what a `CPUID` of `leaf` and `subleaf` performed for the guest
/// `vcpu` exited from costs beyond retiring.
pub fn cpuid(vcpu: &mut Vcpu, leaf: u32, subleaf: u32) {
    let interrupt = with(|pmu, machine| pmu.cpuid(machine, vcpu, leaf, subleaf));
    raise(interrupt.unwrap_or(false));
}

/// Counts what the guest's handler cost at `site`, for an exit of its guest
/// answered without it — answering `false`, and counting nothing, where the
/// handler has to run instead.
#[must_use]
pub fn replay(vcpu: &mut Vcpu, site: Site) -> bool {
    match with(|pmu, machine| pmu.replay(machine, vcpu, site)) {
        Some(Some(interrupt)) => {
            raise(interrupt);
            true
        }
        Some(None) => false,
        // Nothing here counts for the guest, so nothing is owed for sparing it.
        None => true,
    }
}

/// Starts measuring the guest's handler for the exit of its guest at `site`,
/// which has just been given to it.
pub fn open(vcpu: &mut Vcpu, site: Site) {
    with(|pmu, machine| pmu.open(machine, vcpu, site));
}

/// Ends the measurement under way at the guest's `VMRUN`, learning from it
/// where `completed` says the `VMRUN` completed the exit it was opened for.
pub fn close(vcpu: &mut Vcpu, completed: bool) {
    with(|pmu, machine| pmu.close(machine, vcpu, completed));
}

/// Forgets what is under way for the guest `vcpu` runs, which is being reset.
pub fn reset(vcpu: &mut Vcpu) {
    with(|pmu, machine| pmu.reset(machine, vcpu));
}

/// Runs `run` with nothing counting, for something this hypervisor runs as a
/// guest of its own: to the counters that is guest mode, and none of it is the
/// guest's.
///
/// Whatever the counters are armed with is put back as it was, so this asks
/// nothing of where they are.
pub fn quiet<R>(run: impl FnOnce() -> R) -> R {
    let machine = machine();
    if machine.global() {
        let kept = hardware::read(machine, Register::GlobalControl);
        if kept == 0 {
            return run();
        }
        hardware::write(machine, Register::GlobalControl, 0);
        let ran = run();
        hardware::write(machine, Register::GlobalControl, kept);
        return ran;
    }
    let kept: [Selector; machine::COUNTERS] = core::array::from_fn(|index| {
        Selector::from_bits(if index < machine.counters {
            hardware::read(machine, Register::Select(index))
        } else {
            0
        })
    });
    let counting = || {
        kept.into_iter()
            .enumerate()
            .filter(|(_, select)| select.enabled())
    };
    for (index, select) in counting() {
        hardware::write(
            machine,
            Register::Select(index),
            select.with_enabled(false).into_bits(),
        );
    }
    let ran = run();
    for (index, select) in counting() {
        hardware::write(machine, Register::Select(index), select.into_bits());
    }
    ran
}

/// Runs `act` on this processor's counters, or answers `None` where they have
/// not been claimed.
fn with<R>(act: impl FnOnce(&mut Pmu, &Machine) -> R) -> Option<R> {
    let mut held = slot()?.lock();
    held.as_mut().map(|pmu| act(pmu, machine()))
}

/// This processor's counters.
fn slot() -> Option<&'static Mutex<Option<Pmu>>> {
    // SAFETY: nothing reaches this before the processor has attached — a guest
    // cannot be entered until bring-up is past that point — so this
    // processor's `GS` base points at its own block.
    let index = unsafe { cpu::current() }.index();
    PMUS.get()?.get(index.get())
}

/// Raises the counters' interrupt in the guest's controller, where an overflow
/// counted here owes it.
fn raise(interrupt: bool) {
    if interrupt && let Err(error) = vlapic::performance_overflowed() {
        error!("pmu: the counters' interrupt could not be raised: {error}");
    }
}
