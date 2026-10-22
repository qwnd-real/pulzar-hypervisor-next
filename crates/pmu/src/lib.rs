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
use core::sync::atomic::{AtomicU8, Ordering};

use cpu::CpuError;
use log::error;
use spin::{Mutex, Once};
use vcpu::Vcpu;

use crate::{
    hardware::Register,
    machine::{Machine, machine},
    selector::Selector,
    state::{Pmu, Work},
};
pub use crate::{ledger::Site, selector::Level, state::Fault};

/// Whether this image virtualizes the guest's performance counters.
///
/// False in a pass-through image: no PMU entry point may probe, claim or
/// temporarily silence the machine's counters.
pub const ENABLED: bool = config::PMU;

/// Every processor's counters, by roster position.
static PMUS: Once<Box<[Slot]>> = Once::new();

/// One processor's protected counters and the work they can require.
///
/// Only that processor configures them, before its guest next runs. Publishing
/// under the mutex lets an inactive exit or retirement avoid the lock without
/// bypassing any operation that could enable accounting. Host interrupt
/// handlers raise controller events but do not reconfigure this PMU.
struct Slot {
    state: Mutex<Option<Pmu>>,
    work: AtomicU8,
}

impl Slot {
    /// An unclaimed processor with no accounting to perform.
    const fn new() -> Self {
        Self {
            state: Mutex::new(None),
            work: AtomicU8::new(0),
        }
    }

    /// Whether this operation can change the protected state.
    fn has_work(&self, work: Work) -> bool {
        self.work.load(Ordering::Acquire) & work.bits() != 0
    }

    /// Publishes a conservative work summary before releasing protected state.
    fn publish(&self, pmu: &Pmu) {
        let work = pmu.work().bits();
        if self.work.load(Ordering::Relaxed) != work {
            self.work.store(work, Ordering::Release);
        }
    }

    /// Runs protected work, or returns without touching the mutex where a
    /// published inactive configuration cannot require this accounting.
    #[inline]
    fn with<R>(&self, work: Option<Work>, act: impl FnOnce(&mut Pmu, &Machine) -> R) -> Option<R> {
        if work.is_some_and(|work| !self.has_work(work)) {
            return None;
        }
        self.locked(act)
    }

    /// Keeps the active accounting frame off the inactive exit/retirement path.
    #[inline(never)]
    fn locked<R>(&self, act: impl FnOnce(&mut Pmu, &Machine) -> R) -> Option<R> {
        let mut held = self.state.lock();
        held.as_mut().map(|pmu| {
            let ran = act(pmu, machine());
            self.publish(pmu);
            ran
        })
    }
}

/// Makes room for every processor's counters, and reads what the machine's
/// are.
///
/// # Errors
///
/// [`CpuError`] if the roster of processors has not been read.
pub fn install() -> Result<(), CpuError> {
    if !ENABLED {
        return Ok(());
    }
    let count = cpu::roster()?.count();
    machine();
    PMUS.call_once(|| (0..count).map(|_| Slot::new()).collect());
    Ok(())
}

/// Takes over this processor's counters for its guest.
///
/// Before the processor first enters the guest: from here on the machine
/// counts only what the guest runs.
pub fn claim() {
    if let Some(slot) = slot() {
        let mut held = slot.state.lock();
        let pmu = Pmu::claim(machine());
        slot.publish(&pmu);
        *held = Some(pmu);
    }
}

/// The registers whose every access by the guest is answered here.
pub fn intercepted() -> impl Iterator<Item = u32> {
    ENABLED
        .then(|| state::intercepted(machine()))
        .into_iter()
        .flatten()
}

/// Whether `msr` is one of them.
#[must_use]
pub fn claims(msr: u32) -> bool {
    ENABLED && state::claims(msr, machine)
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
#[inline]
pub fn exited(vcpu: &Vcpu) {
    with_work(Some(Work::EXIT), |pmu, machine| pmu.exited(machine, vcpu));
}

/// Counts an instruction performed for the guest `vcpu` exited from as having
/// retired there.
#[inline]
pub fn retired(vcpu: &mut Vcpu) {
    let interrupt = with_work(Some(Work::RETIREMENT), |pmu, machine| {
        pmu.retired(machine, vcpu)
    });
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
/// nothing of where they are. A pass-through image runs `run` without any
/// access to the counters.
pub fn quiet<R>(run: impl FnOnce() -> R) -> R {
    if !ENABLED {
        return run();
    }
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
    with_work(None, act)
}

/// Skips only accounting whose protected configuration cannot require it.
/// Configuration, entry/level transitions and measurement operations never
/// use this skip and publish the summary before their mutex is released.
fn with_work<R>(work: Option<Work>, act: impl FnOnce(&mut Pmu, &Machine) -> R) -> Option<R> {
    if !ENABLED {
        return None;
    }
    slot()?.with(work, act)
}

/// This processor's counters.
fn slot() -> Option<&'static Slot> {
    if !ENABLED {
        return None;
    }
    let slots = PMUS.get()?;
    // SAFETY: nothing reaches this before the processor has attached — a guest
    // cannot be entered until bring-up is past that point — so this
    // processor's `GS` base points at its own block.
    let index = unsafe { cpu::current() }.index();
    slots.get(index.get())
}

/// Raises the counters' interrupt in the guest's controller, where an overflow
/// counted here owes it.
fn raise(interrupt: bool) {
    if interrupt && let Err(error) = vlapic::performance_overflowed() {
        error!("pmu: the counters' interrupt could not be raised: {error}");
    }
}

#[cfg(test)]
mod tests {
    //! Policy and uninstalled entry points must not reach CPU or counter state.

    use super::{
        ENABLED, Fault, PMUS, Slot, Work, claim, claims, install, intercepted, quiet, read_msr,
        with,
    };

    #[test]
    fn inactive_accounting_returns_without_acquiring_even_a_held_mutex() {
        let slot = Slot::new();
        let _held = slot.state.lock();
        for work in [Work::EXIT, Work::RETIREMENT] {
            assert_eq!(
                slot.with(Some(work), |_, _| panic!("inactive work was called")),
                None::<()>
            );
        }
    }

    #[test]
    fn an_uninstalled_pmu_never_looks_up_a_cpu_slot() {
        assert!(PMUS.get().is_none());
        assert_eq!(
            with(|_, _| panic!("an uninstalled PMU ran accounting")),
            None::<()>
        );
        claim();
        assert_eq!(read_msr(crate::hardware::GLOBAL_CONTROL), Err(Fault));
    }

    #[test]
    fn passthrough_policy_never_initializes_or_quiets_counters() {
        if ENABLED {
            return;
        }
        assert_eq!(install(), Ok(()));
        assert_eq!(intercepted().next(), None);
        for msr in [
            crate::hardware::LEGACY_SELECT,
            crate::hardware::EXTENDED_SELECT,
            crate::hardware::GLOBAL_CONTROL,
            crate::hardware::HARDWARE_CONFIGURATION,
            0xC000_0080,
        ] {
            assert!(!claims(msr));
        }
        let mut ran = 0;
        assert_eq!(
            quiet(|| {
                ran += 1;
                7
            }),
            7
        );
        assert_eq!(ran, 1);
        assert!(PMUS.get().is_none());
    }
}
