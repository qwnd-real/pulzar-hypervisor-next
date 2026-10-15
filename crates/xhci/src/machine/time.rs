//! The controllers' time: the clock they keep it by, the processors' timers
//! that carry their tick, and the controllers as the tick asks them.

use alloc::boxed::Box;
use core::{
    num::NonZeroU64,
    sync::atomic::{AtomicBool, Ordering},
};

use clock::{Frequency, Kind};
use cpu::Roster;
use ipi::{Ipi, Request};
use log::warn;
use vlapic::HostSource;

use super::{Adopted, here};
use crate::{
    Identity,
    controller::Nanos,
    tick::{Duties, Host, Outcome, Standing, Ticked},
};

/// The clock the controllers keep their time by: the processors' timestamp
/// counter, which the timers' deadlines are set in, or the machine's clock
/// where that counter's rate is not known.
#[derive(Clone, Copy, Debug)]
pub(super) struct Time {
    /// The timestamp counter's rate, if the clock runs on it.
    rate: Option<Frequency>,
}

impl Time {
    /// The clock of this machine.
    pub(super) fn new() -> Self {
        Self {
            rate: clock::source()
                .filter(|source| source.kind() == Kind::Tsc)
                .map(|source| source.frequency()),
        }
    }

    /// The time.
    pub(super) fn now(self) -> Nanos {
        self.rate.map_or_else(
            || clock::now().map_or(0, clock::Instant::nanos),
            |rate| rate.nanos(processor::timestamp()),
        )
    }

    /// The reading of the timestamp counter at `at`, if the clock runs on it.
    fn timestamp(self, at: Nanos) -> Option<u64> {
        self.rate.map(|rate| rate.ticks_ceil(at))
    }
}

/// The processors that carry the controllers' tick, as the scheduler sees
/// them.
pub(super) struct Processors {
    /// The clock.
    time: Time,
    /// The machine's processors.
    roster: &'static Roster,
    /// Whether each is running its guest.
    present: Box<[AtomicBool]>,
    /// What makes a processor leave its guest.
    nudge: Ipi,
}

impl Processors {
    /// The processors of `roster`, the calling one running its guest, keeping
    /// time by `time`.
    ///
    /// # Errors
    ///
    /// What registering the interprocessor interrupt that nudges a processor
    /// reported.
    pub(super) fn new(time: Time, roster: &'static Roster) -> Result<Self, ipi::IpiError> {
        let here = here();
        Ok(Self {
            time,
            roster,
            present: (0..roster.count())
                .map(|cpu| AtomicBool::new(cpu == here))
                .collect(),
            nudge: ipi::register(nudged, keep)?,
        })
    }

    /// Says whether the calling processor is running its guest.
    pub(super) fn set_present(&self, running: bool) {
        if let Some(present) = self.present.get(here()) {
            present.store(running, Ordering::Release);
        }
    }
}

impl Host for Processors {
    fn cpu(&self) -> usize {
        here()
    }

    fn now(&self) -> Nanos {
        self.time.now()
    }

    fn arm(&self, at: Option<Nanos>) -> bool {
        let deadline = match at {
            None => None,
            Some(at) => match self.time.timestamp(at) {
                Some(deadline) => Some(deadline),
                None => return false,
            },
        };
        match vlapic::set_host_deadline(HostSource::Xhci, deadline) {
            Ok(()) => true,
            Err(error) => {
                warn!("xhci: the timer keeps no deadline of the controllers': {error}");
                false
            }
        }
    }

    fn fell_due(&self) -> bool {
        vlapic::host_deadline_due(HostSource::Xhci)
    }

    fn available(&self, cpu: usize) -> bool {
        self.present
            .get(cpu)
            .is_some_and(|present| present.load(Ordering::Acquire))
    }

    fn nudge(&self, cpu: usize) {
        let Some(entry) = self.roster.entries().get(cpu) else {
            return;
        };
        if let Err(error) = self.nudge.send(entry.index(), NUDGE) {
            warn!("xhci: processor {cpu} could not be handed the controllers' tick: {error}");
        }
    }
}

/// What a nudge carries: nothing but its arrival, which makes the processor
/// leave its guest.
const NUDGE: NonZeroU64 = NonZeroU64::MIN;

/// A nudge arrived: the exit it caused is all it was for.
fn nudged(_: Request) {}

/// Folds two nudges into one, which carry nothing.
const fn keep(first: NonZeroU64, _: NonZeroU64) -> NonZeroU64 {
    first
}

/// A controller as the tick asks it.
pub(super) struct Ticker(pub(super) &'static Adopted);

impl Ticked for Ticker {
    fn standing(&self, now: Nanos) -> Standing {
        self.0.controller.standing(now)
    }

    fn tick(&self, now: Nanos, duties: Duties) -> Outcome {
        let adopted = self.0;
        adopted.partition.with_physical(|physical| {
            adopted
                .controller
                .tick(&Identity::new(physical), now, duties)
        })
    }
}
