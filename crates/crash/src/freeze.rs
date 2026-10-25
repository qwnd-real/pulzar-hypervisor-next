//! Stopping every other processor where it is.
//!
//! The processor that stops the machine claims it first, so that two failing
//! at once agree on which of them reports. It then sends every other processor
//! a non-maskable interrupt: nothing a processor can be doing masks one — not
//! a cleared interrupt flag, not a halt, not a spin on a lock — and one that
//! arrives while a guest runs ends the guest's run and reaches the host's
//! handler the moment its world switch sets the global interrupt flag again.
//!
//! # Telling a freeze from the guest's own interrupt
//!
//! Non-maskable interrupts normally belong to the guest: one arriving at the
//! host is forwarded to it. The claim is what tells them apart. While nothing
//! has claimed the machine the handler passes every arrival on, exactly as
//! before; once something has, every arrival on any other processor is a
//! freeze. A guest interrupt that happens to arrive then is lost along with the
//! guest, which has stopped anyway. On the claiming processor itself every
//! arrival is dropped, so it cannot freeze itself part-way through the report.
//!
//! # Frozen
//!
//! A frozen processor records where the interrupt found it and halts inside
//! the handler, for good. It never returns from the interrupt, so the
//! processor goes on blocking further non-maskable interrupts, and its
//! interrupt flag is clear because the gate cleared it.

use core::{
    hint,
    sync::atomic::{AtomicUsize, Ordering},
};

use apic::{Command, Delivery, Target};
use descriptors::{Disposition, Interrupt, halt};

use crate::{index, stations};

/// Who has claimed the machine: a processor's index, [`UNKNOWN`] for one
/// that does not know its own, or [`NOBODY`].
static OWNER: AtomicUsize = AtomicUsize::new(NOBODY);

/// Nothing has claimed the machine.
const NOBODY: usize = usize::MAX;

/// A processor that has not attached claimed it, so cannot say which it is.
const UNKNOWN: usize = usize::MAX - 1;

/// How long the stopping processor waits for the others to freeze.
const WAIT_NANOS: u64 = 200_000_000;

/// How many times it looks without a clock to measure the wait by.
const WAIT_SPINS: u64 = 100_000_000;

/// What claiming the machine came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Claim {
    /// This processor stops the machine and reports.
    Owner,
    /// This processor already was, and failed again while doing it.
    Again,
    /// Another processor is stopping the machine.
    Taken,
}

/// Claims the machine for the processor `index` names, if it has one.
pub(crate) fn claim(index: Option<usize>) -> Claim {
    let me = index.unwrap_or(UNKNOWN);
    match OWNER.compare_exchange(NOBODY, me, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => Claim::Owner,
        Err(owner) if owner == me => Claim::Again,
        Err(_) => Claim::Taken,
    }
}

/// How the freeze went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Census {
    /// Processors that were running besides this one.
    pub(crate) others: usize,
    /// Of those, how many froze.
    pub(crate) frozen: usize,
    /// Whether the interrupt could not be sent at all.
    pub(crate) unsent: bool,
}

/// Freezes every processor but `me`, waiting a bounded time for them.
pub(crate) fn others(me: Option<usize>) -> Census {
    // Every processor that has attached, but this one if it is among them.
    let others = cpu::online_count().saturating_sub(usize::from(me.is_some()));
    let unsent = apic::local()
        .and_then(|apic| apic.send(Command::new(Delivery::NonMaskable, Target::Others)))
        .is_err();
    let frozen = || {
        stations().map_or(0, |stations| {
            stations
                .iter()
                .enumerate()
                .filter(|&(index, station)| Some(index) != me && station.frozen())
                .count()
        })
    };
    let start = clock::now();
    let mut spins = 0;
    while frozen() < others && !unsent {
        let waited = match (start, clock::now()) {
            (Some(start), Some(now)) => (now - start).as_nanos() >= u128::from(WAIT_NANOS),
            _ => spins >= WAIT_SPINS,
        };
        if waited {
            break;
        }
        spins += 1;
        hint::spin_loop();
    }
    Census {
        others,
        frozen: frozen(),
        unsent,
    }
}

/// The handler on the non-maskable vector.
pub(crate) fn interrupt(interrupt: &Interrupt) -> Disposition {
    #[cfg(not(feature = "no-crash"))]
    crate::watchdog::interrupt(interrupt);
    let owner = OWNER.load(Ordering::Acquire);
    if owner == NOBODY {
        return Disposition::Passed;
    }
    // A processor still on its way up has loaded its table of gates but not
    // attached, and the freeze reaches it too. It runs no guest and holds
    // nothing a report reads, and it may be the very processor stopping the
    // machine before it could say which it is, so it is left alone.
    let Some(me) = index() else {
        return Disposition::Consumed;
    };
    if owner == me {
        // Nothing holds a non-maskable interrupt in service, so dropping one
        // needs no acknowledgement.
        return Disposition::Consumed;
    }
    let frame = interrupt.frame();
    here(
        Some(me),
        frame.instruction_pointer.as_u64(),
        frame.stack_pointer.as_u64(),
    )
}

/// Records that the processor `me` names froze at `rip` on the stack at
/// `rsp`, and halts it for good.
pub(crate) fn here(me: Option<usize>, rip: u64, rsp: u64) -> ! {
    if let Some(station) = me.and_then(|me| stations()?.get(me)) {
        station.freeze(rip, rsp);
    }
    halt()
}
