//! When the TPM's guest runs.
//!
//! The TPM's guest runs on a processor of the machine's guest, in that
//! guest's place, and every slice of it is time the guest does not get. So it
//! is given the time the guest does not want first: a processor whose guest
//! halts runs the TPM until the guest has something to be woken for, and one
//! whose guest waits in `MWAIT` runs it for a short quantum before the wait
//! completes. Only work that has waited too long for such time takes time the
//! guest did not offer — a forced slice, bounded, ended early by anything
//! another processor of the guest is waiting on, and passed round the
//! processors so that none of them gives the TPM more than half its time.
//!
//! # Work
//!
//! Work is pending from the moment [`pend`] says a request is in the mailbox
//! until the TPM's guest halts having answered it, and running while a
//! processor runs a slice of it. A guest's waits are intercepted whether there
//! is work or not, for the sleep they ask for; one made while there is work is
//! given to the TPM for a quantum first ([`wait`]).
//!
//! # Where a processor acts
//!
//! Only where its guest has exited and is parked whole — its state saved, its
//! interrupts still the host's to deliver, nothing of it held: at the end of
//! answering an exit that resumes the guest, in its guest's halts ([`halt`])
//! and in its guest's waits ([`wait`]). What reaches a processor from
//! elsewhere is a byte of its own, zero whenever it has nothing to do, so the
//! one cost every exit pays is one load and one branch.
//!
//! # Forced slices
//!
//! The processor that posted the work carries a tick for as long as there is
//! work, a deadline of the host's on its timer every millisecond. The tick
//! finds work that has waited a millisecond since it was posted or last
//! served, and finds a processor for it: a parked one is woken to run it in
//! its idle time, and only if none is parked is a processor running its guest
//! made to give a slice of at most two milliseconds — the next after the last
//! one asked, among those that have run their guest that long since their own
//! last slice. A forced slice that ends with work left
//! hands it to the next such processor itself, so the work does not wait for
//! the tick between slices.
//!
//! A forced slice ends at its deadline, when the work is done, or when a
//! message arrives that asks for the processor back ([`vlapic::summons`]): an
//! interrupt another processor of the guest sent, a non-maskable interrupt, an
//! INIT or a start-up message. A device's or the timer's interrupt waits for
//! the slice, as it would for any other exit the host takes time over.
//!
//! # The interface's poll
//!
//! Once the TPM's interface is presented, the processor it was presented on
//! carries the tick for good, polling the interface on it whether or not
//! there is work: the guest's commands are found by the poll, and nothing
//! else. A processor whose guest sleeps serves the tick from its sleep, or
//! at [`safe_point`] after a monitored wait ends at the tick's interrupt.
//! A monitored poll offers work to peers but leaves a local forced slice for
//! that safe point, never running the TPM inside the monitored sleep.
//!
//! # Deadlines
//!
//! A processor has one deadline of the host's for the TPM, shared with the
//! other users of its timer. A forced slice and a wait's quantum each put
//! theirs on it for the slice, and put the tick back afterwards where the
//! processor carries one, or take the deadline off where it does not.

mod policy;

use alloc::boxed::Box;
use core::{
    cell::Cell,
    num::NonZeroU64,
    sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering},
};

use cpu::Roster;
use hypercall::{SLICE_ENDINGS, SLICE_KINDS, VtpmSchedule};
use idle::Wait;
use ipi::{Ipi, Request};
use log::{trace, warn};
use spin::Once;
use vcpu::Vcpu;
use vlapic::{HostSource, VlapicError};

use self::policy::{Kind, Pick, Signals, Standing, Tick, Times, Work};
use crate::{Enclave, Ended, VtpmError, crb::Device};

/// Says that a request has been put in the TPM's guest's mailbox, which is
/// work for the scheduler until the guest halts having answered it.
///
/// A processor whose guest is halted is woken to run the TPM in its guest's
/// idle time, and the calling processor carries the tick that finds the work
/// a processor of its own if it waits too long.
///
/// For a request made while there is no work: the mailbox holds one request at
/// a time, and the guest is not running while it is written. A call while
/// there is work, or before the TPM was started, does nothing.
pub fn pend() {
    let Some(scheduler) = SCHEDULER.get() else {
        return;
    };
    let now = processor::timestamp();
    if scheduler
        .work
        .compare_exchange(IDLE, waiting(now), Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let here = here();
    scheduler.duty.store(here + 1, Ordering::Release);
    scheduler.arm_tick(here, now);
    scheduler.offer(here, Some(here), false);
}

/// Whether there is no work: no request in the mailbox that the TPM's guest
/// has not halted after answering. True before the TPM was started.
///
/// What says the mailbox is the hypervisor's to write again: a guest that has
/// answered a request may still be on its way from the answer to its halt.
pub(crate) fn idle() -> bool {
    SCHEDULER
        .get()
        .is_none_or(|scheduler| scheduler.work.load(Ordering::Acquire) == IDLE)
}

/// Acts on whatever there is for the TPM on the calling processor, at the end
/// of answering an exit of its guest that resumes it: the tick it carries, and
/// a forced slice it was asked for. One load and one branch when there is
/// nothing, which is nearly always.
///
/// `on` is the virtual processor of the guest that exited, which runs the
/// TPM's guest in its place.
#[inline]
pub fn safe_point(on: &Vcpu) {
    let Some(scheduler) = SCHEDULER.get() else {
        return;
    };
    let here = here();
    if scheduler.seats[here].flags.load(Ordering::Relaxed) == 0 {
        return;
    }
    scheduler.serve(on, here);
}

/// Sleeps as `wait` asks, until `wakeable` says the guest that asked on the
/// calling processor has something to be woken for — running the TPM in the
/// meantime whenever there is work for it and the guest's request lent its
/// time.
///
/// The TPM runs until the guest is wakeable, however long that is: the guest
/// asked to sleep. A monitored wait is the exception, lending nothing, because
/// a store to memory ends it and nothing would notice one during a slice —
/// such a wait lends only a bounded quantum through [`wait`]. The caller has
/// said it is away from its controller, which is what makes anything that would
/// wake the guest interrupt the TPM too.
///
/// A processor carrying the tick serves it here as well, as it falls due, so
/// a sleeping guest does not stop the tick. Only one whose guest lent its time
/// stands parked, and is offered work as one: a monitored wait is still its
/// guest's time, never an unbounded idle slice. Its poll offers work to peers,
/// leaving a local forced slice for [`safe_point`] after the wait ends.
pub fn halt(on: &Vcpu, wait: &Wait<'_>, wakeable: &impl Fn() -> bool) {
    let scheduler = SCHEDULER.get();
    let lends = wait.lends();
    let here = here();
    if let Some(scheduler) = scheduler.filter(|_| lends) {
        scheduler.stand(here, PARKED);
    }
    // Whether the tick fell due, as the last look at it found: a look takes
    // it, so what it found is kept until it is served.
    let due = Cell::new(false);
    let ticked = || {
        due.set(due.get() || scheduler.is_some_and(|scheduler| scheduler.due(here)));
        due.get()
    };
    loop {
        if let Some(scheduler) = scheduler
            && due.take()
            && scheduler.tick(here)
        {
            if lends {
                scheduler.forced(on, here);
            } else {
                // No IPI to ourselves and no work-based sleep readiness:
                // the next tick wakes the wait, whose safe point takes this.
                scheduler.seats[here].call();
            }
        }
        if wakeable() {
            break;
        }
        if let Some(scheduler) = scheduler
            && idle_work(lends, || scheduler.available())
        {
            scheduler.seats[here]
                .flags
                .fetch_and(!CALLED, Ordering::Relaxed);
            // The tick ends a halt's slice too, a halt being the one slice that
            // leaves it on the timer.
            let ended = scheduler.slice(on, here, Kind::Halt, || {
                policy::go_on(
                    Kind::Halt,
                    false,
                    Signals {
                        wakeable: wakeable(),
                        ..Signals::default()
                    },
                ) && !ticked()
            });
            // A slice the tick stopped goes on once the tick is served.
            if ended == Some(Ended::Stopped) && !due.get() {
                scheduler.offer(here, Some(here), false);
            }
            continue;
        }
        // Work alone must not keep a monitored wait awake: it cannot run a
        // halt's slice. A tick consumed here is served on the next turn; one
        // that wakes and ends the wait is left for the exit's safe point.
        wait.until(|| {
            ticked()
                || wakeable()
                || idle_work(lends, || scheduler.is_some_and(Scheduler::available))
        });
    }
    if let Some(scheduler) = scheduler.filter(|_| lends) {
        scheduler.stand(here, GUEST);
    }
}

/// Spends a wait of the guest's on the calling processor running the TPM, if
/// there is work for it: for a hundred microseconds at most, and no longer
/// than until anything arrives for the guest. Answers whether it did.
///
/// A wait the TPM was given ends with the quantum, as a wake no store to the
/// monitored line caused, which the architecture allows and every waiting loop
/// is written for; the quantum is what bounds how late a store that would have
/// ended the wait is noticed. One it was not given is the caller's to wait.
pub fn wait(on: &Vcpu) -> bool {
    let Some(scheduler) = SCHEDULER.get() else {
        return false;
    };
    if !scheduler.available() {
        return false;
    }
    let here = here();
    let end = processor::timestamp().saturating_add(scheduler.times.wait);
    if !scheduler.deadline(Some(end)) {
        return false;
    }
    let news = vlapic::news().ok();
    let summons = vlapic::summons().ok();
    let ended = away(|| {
        scheduler.slice(on, here, Kind::Wait, || {
            policy::go_on(
                Kind::Wait,
                processor::timestamp() >= end,
                Signals {
                    summoned: changed(summons, vlapic::summons()),
                    arrived: changed(news, vlapic::news()),
                    ..Signals::default()
                },
            )
        })
    });
    scheduler.restore(here);
    if ended == Some(Ended::Stopped) {
        scheduler.offer(here, Some(here), false);
    }
    true
}

/// Says whether the calling processor is running its guest, which is what
/// makes it one that may be asked to give the TPM a slice of its time — or
/// is held, waiting for its guest to start it, and may not.
///
/// A request for its time made before is dropped either way: it was made of
/// a processor in another state, and the tick asks again if the work still
/// needs it.
pub fn present(running: bool) {
    if let Some(scheduler) = SCHEDULER.get() {
        let here = here();
        scheduler.stand(here, if running { GUEST } else { ABSENT });
        scheduler.seats[here]
            .flags
            .fetch_and(!CALLED, Ordering::Relaxed);
    }
}

/// Makes the calling processor the one carrying the tick, and puts the tick
/// on its timer.
///
/// For the interface's poll, which runs on the tick from [`watch`] on: the
/// tick is armed first, so that an interface is presented only where its poll
/// will run. Until something is served, the tick lapses as it would without
/// work.
///
/// # Errors
///
/// [`VtpmError::NotStarted`] before the TPM was started, or
/// [`VtpmError::Deadline`] if the timer would not keep the tick's deadline.
pub fn duty() -> Result<(), VtpmError> {
    let scheduler = SCHEDULER.get().ok_or(VtpmError::NotStarted)?;
    let here = here();
    let next = processor::timestamp().saturating_add(scheduler.times.poll);
    vlapic::set_host_deadline(HostSource::Vtpm, Some(next)).map_err(VtpmError::Deadline)?;
    scheduler.tick.store(next, Ordering::Relaxed);
    scheduler.duty.store(here + 1, Ordering::Release);
    scheduler.seats[here]
        .flags
        .fetch_or(TICKING, Ordering::Relaxed);
    Ok(())
}

/// Polls `device` on every tick of the processor carrying it, from now on and
/// for good. Once: a later call leaves the first device watched.
pub fn watch(device: &'static Device) {
    if let Some(scheduler) = SCHEDULER.get() {
        scheduler.device.call_once(|| device);
    }
}

/// Starts scheduling `enclave`, whose time is kept by a counter of `hz`.
///
/// Once: a later call leaves the scheduler as the first made it.
///
/// # Errors
///
/// [`VtpmError::Cpu`] before the processors were surveyed, or
/// [`VtpmError::Ipi`] if no interprocessor interrupt is left to ask a
/// processor for its time with.
pub(crate) fn install(enclave: &'static Enclave, hz: u64) -> Result<(), VtpmError> {
    SCHEDULER.try_call_once(|| {
        let roster = cpu::roster()?;
        Ok::<_, VtpmError>(Scheduler {
            enclave,
            roster,
            ipi: ipi::register(called, keep)?,
            hz,
            times: Times::at(hz),
            work: AtomicU64::new(IDLE),
            slice: AtomicUsize::new(0),
            duty: AtomicUsize::new(0),
            tick: AtomicU64::new(0),
            cursor: AtomicUsize::new(0),
            seats: (0..roster.count()).map(|_| Seat::new()).collect(),
            unbounded: AtomicBool::new(false),
            counts: Counts::default(),
            device: Once::new(),
        })
    })?;
    Ok(())
}

/// The scheduler, once the TPM has started.
static SCHEDULER: Once<Scheduler> = Once::new();

/// Everything the scheduler keeps.
#[derive(Debug)]
struct Scheduler {
    /// The TPM's guest.
    enclave: &'static Enclave,
    /// The processors, whose positions are the seats'.
    roster: &'static Roster,
    /// What asks a processor for its time.
    ipi: Ipi,
    /// How long its stretches last.
    times: Times,
    /// [`IDLE`] while there is no work, and otherwise the moment the work was
    /// last left waiting: posted, or the end of the last slice that served
    /// it.
    work: AtomicU64,
    /// One past the position of the processor running a slice, or zero while
    /// none is. Taking it is how a processor claims the TPM's guest.
    slice: AtomicUsize,
    /// One past the position of the processor carrying the tick for the work,
    /// or zero before any work was posted.
    duty: AtomicUsize,
    /// When the tick is next due, on the processor carrying it.
    tick: AtomicU64,
    /// The position of the processor last made to give a forced slice.
    cursor: AtomicUsize,
    /// One per processor, at its position.
    seats: Box<[Seat]>,
    /// Whether it has been said that the timer would not keep a deadline, so
    /// that nothing is forced.
    unbounded: AtomicBool,
    /// The interface the processor carrying the tick polls on it, once one
    /// is presented.
    device: Once<&'static Device>,
    /// Ticks of the counter its times are kept by in a second.
    hz: u64,
    /// What it did, for a dump.
    counts: Counts,
}

/// What the scheduler did.
///
/// Relaxed counts, each its own: a dump reads them one at a time on any
/// processor, and none is read against another.
#[derive(Debug, Default)]
struct Counts {
    /// Ticks run.
    ticks: AtomicU64,
    /// Ticks that found work waiting too long.
    starving: AtomicU64,
    /// Processors asked for their time.
    calls: AtomicU64,
    /// Slices run, by kind, in the order of [`kind_index`].
    slices: [AtomicU64; SLICE_KINDS],
    /// Slices ended, by how, in the order of [`ending_index`].
    endings: [AtomicU64; SLICE_ENDINGS],
    /// Ticks spent running the TPM's guest.
    running: AtomicU64,
}

/// What a dump reports of the scheduler, or `None` before the TPM was
/// started.
pub(crate) fn report() -> Option<VtpmSchedule> {
    let scheduler = SCHEDULER.get()?;
    let counts = &scheduler.counts;
    let read = |count: &AtomicU64| count.load(Ordering::Relaxed);
    let position = |at: &AtomicUsize| as_u64(at.load(Ordering::Relaxed));
    Some(VtpmSchedule {
        hz: scheduler.hz,
        ticks: read(&counts.ticks),
        starving: read(&counts.starving),
        calls: read(&counts.calls),
        slices: counts.slices.each_ref().map(read),
        endings: counts.endings.each_ref().map(read),
        running: read(&counts.running),
        work: read(&scheduler.work),
        slice: position(&scheduler.slice),
        duty: position(&scheduler.duty),
    })
}

/// Where a slice of `kind` is counted.
const fn kind_index(kind: Kind) -> usize {
    match kind {
        Kind::Halt => 0,
        Kind::Wait => 1,
        Kind::Forced => 2,
    }
}

/// Where a slice that ended as `ended` is counted.
const fn ending_index(ended: Ended) -> usize {
    match ended {
        Ended::Idle => 0,
        Ended::Stopped => 1,
        Ended::Busy => 2,
        Ended::Failed => 3,
    }
}

/// A position or a count as a report carries it.
const fn as_u64(value: usize) -> u64 {
    value as u64
}

/// What the scheduler keeps of one processor.
///
/// A line of its own, because each processor reads its own flags on every
/// exit and others write them.
#[derive(Debug)]
#[repr(align(64))]
struct Seat {
    /// What there is for the processor to act on: [`CALLED`] and
    /// [`TICKING`].
    flags: AtomicU8,
    /// Where it stands: [`ABSENT`], [`GUEST`] or [`PARKED`].
    standing: AtomicU8,
    /// When its last forced slice ended, or zero if it never gave one.
    rested: AtomicU64,
}

impl Seat {
    /// A processor not yet running its guest.
    const fn new() -> Self {
        Self {
            flags: AtomicU8::new(0),
            standing: AtomicU8::new(ABSENT),
            rested: AtomicU64::new(0),
        }
    }

    /// Where it stands, for choosing who takes the work.
    fn standing(&self) -> Standing {
        match self.standing.load(Ordering::Relaxed) {
            GUEST => Standing::Guest {
                rested: self.rested.load(Ordering::Relaxed),
            },
            PARKED => Standing::Parked,
            _ => Standing::Absent,
        }
    }

    /// Records a request for this processor's time, without interrupting it.
    fn call(&self) {
        self.flags.fetch_or(CALLED, Ordering::Release);
    }

    /// Takes a pending call and the tick's local choice as one forced slice.
    /// The tick is consulted even when a call is already pending, and calls
    /// arriving during it remain for the next safe point.
    fn take_forced(&self, tick: impl FnOnce() -> bool) -> bool {
        let flags = self.flags.fetch_and(TICKING, Ordering::AcqRel);
        let picked = flags & TICKING != 0 && tick();
        flags & CALLED != 0 || picked
    }
}

impl Scheduler {
    /// Everything [`safe_point`] found the calling processor's flags asking
    /// for, at position `here`.
    #[cold]
    fn serve(&self, on: &Vcpu, here: usize) {
        if self.seats[here]
            .take_forced(|| vlapic::host_deadline_due(HostSource::Vtpm) && self.tick(here))
        {
            self.forced(on, here);
        }
    }

    /// The tick, on the processor at `here`: the interface polled where this
    /// processor carries it, armed again while there is work or an interface,
    /// and a processor found for work that has waited too long. Answers
    /// whether this processor was chosen for a forced slice, which the caller
    /// runs or leaves for a safe point.
    fn tick(&self, here: usize) -> bool {
        self.counts.ticks.fetch_add(1, Ordering::Relaxed);
        // A processor that carried the tick for earlier work lets it lapse.
        let duty = self.duty.load(Ordering::Acquire) == here + 1;
        let device = self.device.get().filter(|_| duty);
        if let Some(device) = device {
            device.poll();
        }
        let now = processor::timestamp();
        let work = if duty { self.work() } else { Work::Idle };
        match policy::tick(work, now, self.times.starve, device.is_some()) {
            Tick::Lapse => {
                self.seats[here]
                    .flags
                    .fetch_and(!TICKING, Ordering::Relaxed);
                false
            }
            Tick::Again { starving } => {
                self.arm_tick(here, now);
                if starving {
                    self.counts.starving.fetch_add(1, Ordering::Relaxed);
                }
                starving && self.offer(here, None, true)
            }
        }
    }

    /// Puts the tick on the timer of the processor at `here`, due a period
    /// after `now`.
    ///
    /// A timer that will not keep the deadline carries no tick, and the work
    /// then runs only where a processor of the guest offers it time.
    fn arm_tick(&self, here: usize, now: u64) {
        let next = now.saturating_add(self.times.poll);
        self.tick.store(next, Ordering::Relaxed);
        let flags = &self.seats[here].flags;
        if self.deadline(Some(next)) {
            flags.fetch_or(TICKING, Ordering::Relaxed);
        } else {
            flags.fetch_and(!TICKING, Ordering::Relaxed);
        }
    }

    /// A forced slice on the processor at `here`, if there is still work no
    /// processor is running.
    fn forced(&self, on: &Vcpu, here: usize) {
        if !self.available() {
            return;
        }
        let end = processor::timestamp().saturating_add(self.times.forced);
        // A slice that nothing would end is not one to take from a guest.
        if !self.deadline(Some(end)) {
            return;
        }
        let summons = vlapic::summons().ok();
        let ended = away(|| {
            self.slice(on, here, Kind::Forced, || {
                policy::go_on(
                    Kind::Forced,
                    processor::timestamp() >= end,
                    Signals {
                        summoned: changed(summons, vlapic::summons()),
                        ..Signals::default()
                    },
                )
            })
        });
        if ended.is_some() {
            self.seats[here]
                .rested
                .store(processor::timestamp(), Ordering::Relaxed);
        }
        self.restore(here);
        if ended == Some(Ended::Stopped) {
            self.offer(here, Some(here), true);
        }
    }

    /// Runs a slice of `kind` on the processor at `here` for as long as
    /// `go_on` says, if no other processor is running one and there is work —
    /// answering how it ended, or `None` if it did not run.
    ///
    /// The work's state follows how it ended: gone where the TPM's guest
    /// halted, or failed and is not run again; left waiting from now where the
    /// slice was stopped.
    fn slice(
        &self,
        on: &Vcpu,
        here: usize,
        kind: Kind,
        go_on: impl FnMut() -> bool,
    ) -> Option<Ended> {
        if self
            .slice
            .compare_exchange(0, here + 1, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return None;
        }
        // The work may have gone between the look that sent this processor
        // here and the claim.
        if self.work.load(Ordering::Acquire) == IDLE {
            self.slice.store(0, Ordering::Release);
            return None;
        }
        trace!("vtpm: a {kind:?} slice on cpu {here}");
        let began = processor::timestamp();
        // SAFETY: every processor of the image built with the TPM enabled
        // extended state before it first entered its guest, and only such a
        // processor reaches the scheduler, which exists only in that image.
        let ended = unsafe { self.enclave.run_slice(on, go_on) };
        let counts = &self.counts;
        counts.slices[kind_index(kind)].fetch_add(1, Ordering::Relaxed);
        counts.endings[ending_index(ended)].fetch_add(1, Ordering::Relaxed);
        counts.running.fetch_add(
            processor::timestamp().saturating_sub(began),
            Ordering::Relaxed,
        );
        match ended {
            Ended::Idle | Ended::Failed => self.work.store(IDLE, Ordering::Release),
            Ended::Stopped => self
                .work
                .store(waiting(processor::timestamp()), Ordering::Release),
            Ended::Busy => {}
        }
        self.slice.store(0, Ordering::Release);
        Some(ended)
    }

    /// Asks a processor other than `skip` to take the work, from the
    /// processor at `here`: a parked one is woken, and where none is parked
    /// and `force` allows it, one running its guest is made to give a forced
    /// slice. Answers whether that one is the processor at `here`, which then
    /// gives the slice itself rather than be interrupted for it.
    fn offer(&self, here: usize, skip: Option<usize>, force: bool) -> bool {
        let picked = policy::pick(
            self.seats.len(),
            |position| self.seats[position].standing(),
            self.cursor.load(Ordering::Relaxed),
            skip,
            processor::timestamp(),
            self.times.forced,
        );
        match picked {
            Some(Pick::Wake(position)) => {
                self.call(position);
                false
            }
            Some(Pick::Force(position)) if force => {
                self.cursor.store(position, Ordering::Relaxed);
                if position == here {
                    true
                } else {
                    self.call(position);
                    false
                }
            }
            Some(Pick::Force(_)) | None => false,
        }
    }

    /// Asks the processor at `position` for its time: its flag first, so that
    /// whatever the interrupt takes it out of finds it.
    fn call(&self, position: usize) {
        self.counts.calls.fetch_add(1, Ordering::Relaxed);
        self.seats[position].call();
        if let Some(target) = self.roster.entries().get(position).map(cpu::Entry::index) {
            // A processor that is not online has no guest to give time from,
            // and the tick asks another.
            let _ = self.ipi.send(target, NonZeroU64::MIN);
        }
    }

    /// Puts back the deadline a slice on the processor at `here` replaced: the
    /// tick where it carries one, and none otherwise.
    ///
    /// What the slice's own deadline left behind is forgotten first. A tick
    /// that fell due meanwhile is not lost by that: put back in the past, it
    /// falls due again at once.
    fn restore(&self, here: usize) {
        let _ = vlapic::host_deadline_due(HostSource::Vtpm);
        let ticking = self.seats[here].flags.load(Ordering::Relaxed) & TICKING != 0;
        self.deadline(ticking.then(|| self.tick.load(Ordering::Relaxed)));
    }

    /// Puts `at` on the calling processor's timer as its deadline of the
    /// host's, or takes the deadline off. Answers whether it could, saying
    /// once if it could not.
    fn deadline(&self, at: Option<u64>) -> bool {
        match vlapic::set_host_deadline(HostSource::Vtpm, at) {
            Ok(()) => true,
            Err(error) => {
                self.unbounded(error);
                false
            }
        }
    }

    /// Says, once, that the timer would not keep a deadline.
    #[cold]
    fn unbounded(&self, error: VlapicError) {
        if !self.unbounded.swap(true, Ordering::Relaxed) {
            warn!(
                "vtpm: the timer keeps no deadline of the host's, so the TPM runs only in the \
                 guest's idle time: {error}"
            );
        }
    }

    /// Whether the tick the processor at `here` carries fell due since this
    /// was last asked, forgetting that it did. Only ever asked on that
    /// processor.
    fn due(&self, here: usize) -> bool {
        self.seats[here].flags.load(Ordering::Relaxed) & TICKING != 0
            && vlapic::host_deadline_due(HostSource::Vtpm)
    }

    /// Records where the processor at `position` stands.
    fn stand(&self, position: usize, standing: u8) {
        self.seats[position]
            .standing
            .store(standing, Ordering::Relaxed);
    }

    /// The work, as the tick sees it.
    fn work(&self) -> Work {
        if self.slice.load(Ordering::Acquire) != 0 {
            return Work::Running;
        }
        match self.work.load(Ordering::Acquire) {
            IDLE => Work::Idle,
            since => Work::Pending { since },
        }
    }

    /// Whether there is work and no processor is running it.
    fn available(&self) -> bool {
        self.slice.load(Ordering::Acquire) == 0 && self.work.load(Ordering::Acquire) != IDLE
    }
}

/// The interprocessor interrupt that asks a processor for its time.
///
/// Its whole work is having arrived: it takes the processor out of its guest,
/// or out of a halt, and the flag the sender set before sending it is what the
/// processor then acts on.
fn called(_: Request) {}

/// Folds two sends of [`called`] into one, which carry nothing.
const fn keep(first: NonZeroU64, _: NonZeroU64) -> NonZeroU64 {
    first
}

/// Runs `slice` with the calling processor away from its controller, so that
/// anything sent to its guest meanwhile interrupts the slice — including an
/// interrupt a peer's hardware delivers, which exits and wakes this processor
/// only once it no longer says it is running its guest.
fn away<T>(slice: impl FnOnce() -> T) -> T {
    let _ = vlapic::avic_absent();
    let _ = vlapic::set_away(true);
    let result = slice();
    let _ = vlapic::set_away(false);
    result
}

/// The position of the calling processor.
fn here() -> usize {
    // SAFETY: the scheduler is reached only from a processor running its
    // guest, or bringing the TPM up on the way to doing so, and every
    // processor attaches before either — so its `GS` base points at its own
    // block.
    unsafe { cpu::current() }.index().get()
}

/// The value [`Scheduler::work`] holds for work left waiting at `now`, which
/// is never [`IDLE`].
const fn waiting(now: u64) -> u64 {
    if now == IDLE { 1 } else { now }
}

/// Whether a count read as `before` has moved by `now`. A count that could not
/// be read either time has not.
fn changed(before: Option<u32>, now: Result<u32, VlapicError>) -> bool {
    matches!((before, now), (Some(before), Ok(now)) if before != now)
}

/// Whether available work may use this sleep's idle time, both to run a
/// halt's slice and to keep the processor from sleeping for work it can run.
fn idle_work(lends: bool, available: impl FnOnce() -> bool) -> bool {
    lends && available()
}

/// [`Scheduler::work`] while there is no work.
const IDLE: u64 = 0;

/// A flag: the processor is asked for its time.
const CALLED: u8 = 1 << 0;

/// A flag, kept while it holds: the processor carries the tick, and its
/// deadline is the tick's to look at.
const TICKING: u8 = 1 << 2;

/// A processor not running its guest.
const ABSENT: u8 = 0;

/// A processor running its guest.
const GUEST: u8 = 1;

/// A processor halted, because its guest is.
const PARKED: u8 = 2;

#[cfg(test)]
mod tests {
    //! Deferred calls and tick choices share one safe-point slice without
    //! borrowing a monitored sleep or suppressing peer offers.

    use core::cell::Cell;

    use super::{CALLED, GUEST, Ordering, Pick, Seat, Standing, TICKING, idle_work, policy};

    #[test]
    fn halt_work_requires_both_lent_time_and_available_work() {
        for (lends, available, expected) in [
            (false, false, false),
            (false, true, false),
            (true, false, false),
            (true, true, true),
        ] {
            assert_eq!(idle_work(lends, || available), expected);
        }
    }

    #[test]
    fn a_monitored_self_choice_waits_for_one_safe_point_slice() {
        let seat = Seat::new();
        seat.standing.store(GUEST, Ordering::Relaxed);
        seat.flags.store(TICKING, Ordering::Relaxed);
        assert_eq!(
            policy::pick(1, |_| seat.standing(), 0, None, 10, 10),
            Some(Pick::Force(0))
        );
        seat.call();
        assert_eq!(seat.flags.load(Ordering::Relaxed), TICKING | CALLED);
        assert_eq!(seat.standing(), Standing::Guest { rested: 0 });
        assert!(!idle_work(false, || {
            panic!("deferred work must not keep a monitored wait awake")
        }));
        assert!(seat.take_forced(|| {
            matches!(
                policy::pick(1, |_| seat.standing(), 0, None, 10, 10),
                Some(Pick::Force(0))
            )
        }));
        seat.rested.store(10, Ordering::Relaxed);
        assert!(
            !seat.take_forced(|| {
                policy::pick(1, |_| seat.standing(), 0, None, 11, 10).is_some()
            })
        );
        assert_eq!(seat.flags.load(Ordering::Relaxed), TICKING);
    }

    #[test]
    fn called_and_tick_self_choice_coalesce_without_skipping_the_poll() {
        let seat = Seat::new();
        seat.flags.store(TICKING, Ordering::Relaxed);
        seat.call();
        seat.call();
        let polls = Cell::new(0);
        assert!(seat.take_forced(|| {
            polls.set(polls.get() + 1);
            true
        }));
        assert_eq!(polls.get(), 1);
        assert_eq!(seat.flags.load(Ordering::Relaxed), TICKING);
        assert!(!seat.take_forced(|| {
            polls.set(polls.get() + 1);
            false
        }));
        assert_eq!(polls.get(), 2);
    }

    #[test]
    fn a_call_without_a_tick_is_taken_without_polling() {
        let seat = Seat::new();
        seat.call();
        assert!(seat.take_forced(|| panic!("this processor carries no tick")));
        assert!(!seat.take_forced(|| panic!("there is still no tick")));
        assert_eq!(seat.flags.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn peer_choices_are_not_mistaken_for_local_forced_work() {
        let seat = Seat::new();
        seat.flags.store(TICKING, Ordering::Relaxed);
        for peer in [Standing::Parked, Standing::Guest { rested: 0 }] {
            for called in [false, true] {
                if called {
                    seat.call();
                }
                assert_eq!(
                    seat.take_forced(|| {
                        let picked = policy::pick(
                            2,
                            |position| {
                                if position == 0 {
                                    Standing::Guest { rested: 0 }
                                } else {
                                    peer
                                }
                            },
                            0,
                            None,
                            10,
                            10,
                        );
                        let expected = if peer == Standing::Parked {
                            Pick::Wake(1)
                        } else {
                            Pick::Force(1)
                        };
                        assert_eq!(picked, Some(expected));
                        picked == Some(Pick::Force(0))
                    }),
                    called
                );
                assert_eq!(seat.flags.load(Ordering::Relaxed), TICKING);
            }
        }
    }

    #[test]
    fn a_call_arriving_during_the_tick_is_not_lost() {
        let seat = Seat::new();
        seat.flags.store(TICKING, Ordering::Relaxed);
        assert!(!seat.take_forced(|| {
            seat.call();
            false
        }));
        assert_eq!(seat.flags.load(Ordering::Relaxed), TICKING | CALLED);
        assert!(seat.take_forced(|| false));
        assert!(!seat.take_forced(|| false));
        assert_eq!(seat.flags.load(Ordering::Relaxed), TICKING);
    }

    #[test]
    fn a_lapsed_tick_does_not_drop_an_existing_call() {
        let seat = Seat::new();
        seat.flags.store(TICKING, Ordering::Relaxed);
        seat.call();
        assert!(seat.take_forced(|| {
            seat.flags.fetch_and(!TICKING, Ordering::Relaxed);
            false
        }));
        assert_eq!(seat.flags.load(Ordering::Relaxed), 0);
        assert!(!seat.take_forced(|| panic!("the tick lapsed")));
    }
}
