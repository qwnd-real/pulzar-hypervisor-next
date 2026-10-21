//! Appointments of the host's own, kept on the timer the guest is given.
//!
//! A processor has one timer and the guest has it. What the host needs of it
//! now and then — to be interrupted at a moment of its own choosing — is had
//! by taking the timer over for as long as the host has such a moment: the
//! guest's timer goes on in [`Software`], the real one counts towards
//! whichever comes first of the host's moment and the guest's next expiry,
//! and an expiry of either arrives on a vector of the host's.
//!
//! While the host has no moment, nothing here runs: the guest's timer is the
//! real timer exactly as this crate has always given it, and the one thing
//! every reach of it asks first is a flag that says so.
//!
//! # Taking and giving back
//!
//! Taking reads what the real timer holds for the guest and gives it the
//! host's vector; giving back programs it again from the guest's registers and
//! restarts what the software timer had left — a deadline as it stands, a
//! one-shot from what is left of it, and a periodic count only at one of its
//! expiries, from a whole period, which is where restarting it keeps its phase.
//! A guest expiry the real timer raised just before it was taken arrives on the
//! guest's own vector, the way all of them do; one of the host's raised just
//! before the timer was given back arrives on the host's vector, and is
//! recognised by having been seen waiting when the timer stopped.
//!
//! # Only this processor, only with its interrupts masked
//!
//! The state is per processor and only that processor reaches it, either from
//! code that has masked its interrupts or from the handler of the host's
//! vector, which runs with them masked. So the lock it is kept behind is never
//! contended; it is there so that the type says what the masking guarantees.
//! The flag read without it is set only by [`set_host_deadline`], which no
//! interrupt handler calls, and an interrupt can only clear it — the handler
//! giving the timer back — so a reach that finds it clear may use the real
//! timer without masking anything.

use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use apic::{ApicError, Divisor, LocalApic, TimerMode as HardwareMode};
use clock::{Frequency, Kind};
use descriptors::{Disposition, Interrupt, Vector};
use log::{trace, warn};
use spin::{Mutex, Once};
use x86_64::instructions::interrupts;

use crate::{
    VlapicError,
    hardware::{
        sources::{self, Refusal},
        timer::{
            appointments::{Appointments, HostSource},
            armed,
            clamp::Physical,
            divisor, hardware_mode, reprogram,
            software::{Captured, Counting, Expiry, Plan, Rates, Restart, Software, plan},
        },
    },
    machine::{current, diagnostics::Report},
    registers::{Accepted, Vlapic, icr::Trigger, lvt::Entry},
};

/// Puts a deadline of `source`'s on this processor's timer, or takes it off
/// again.
///
/// `deadline` is a moment on the physical timestamp counter. Once it has
/// passed, [`host_deadline_due`] says so to `source` — the interrupt that marks
/// it is the host's and reaches no guest — and the deadline is gone; another
/// is set by calling this again. `None` takes an unexpired one off. The
/// deadlines of the other sources are not touched, and the timer counts
/// towards the first of them all. The guest's timer is unaffected either way:
/// while a deadline is set it is counted in software and answered from there,
/// and it is given back to the real timer when the last deadline passes or is
/// taken off.
///
/// Not to be called from an interrupt handler, which may have interrupted a
/// reach of the real timer this would take over.
///
/// # Errors
///
/// [`VlapicError::NotInstalled`] before [`crate::install`],
/// [`VlapicError::NoLapic`] on a processor with no controller,
/// [`VlapicError::NoHostDeadline`] where the image claimed no vector for
/// these deadlines or the rates they are counted at are not known, or
/// [`VlapicError::Apic`] if the real timer could not be taken.
pub fn set_host_deadline(source: HostSource, deadline: Option<u64>) -> Result<(), VlapicError> {
    let vlapic = current()?;
    let local = apic::local()?;
    let host = vlapic.host_timer();
    interrupts::without_interrupts(|| {
        let mut kept = host.kept.lock();
        let now = processor::timestamp();
        match (kept.as_mut(), deadline) {
            (None, None) => return Ok(()),
            (None, Some(_)) => {
                *kept = Some(take(vlapic, local, now)?);
                host.held.store(true, Ordering::Release);
            }
            (Some(_), _) => {}
        }
        if let Some(held) = kept.as_mut() {
            held.deadlines.set(source, deadline);
            held.waiting = false;
        }
        if deadline.is_some() {
            vlapic.diagnostics().host_armed();
        }
        settle(vlapic, local, &mut kept, now, Moved::Changed);
        Ok(())
    })
}

/// Whether `source`'s deadline on this processor has passed since this was
/// last asked of it, forgetting that it has.
///
/// The other sources' deadlines are not forgotten.
#[must_use]
pub fn host_deadline_due(source: HostSource) -> bool {
    current().is_ok_and(|vlapic| {
        vlapic
            .host_timer()
            .due
            .fetch_and(!source.bit(), Ordering::AcqRel)
            & source.bit()
            != 0
    })
}

/// Keeps a deadline of [`HostSource::External`]'s on this processor's timer
/// for as long as `waiting` says an interrupt the legacy pin brought in is
/// held back by the guest's interrupt flag, and takes it off once nothing is.
///
/// Such an interrupt is injected, because the hardware delivers only out of
/// the register page and that page has no place for it; but while the hardware
/// drives the controller the processor ignores the interrupt window the
/// software path would arm instead, and the guest sets its flag without an
/// exit. So nothing would make this processor look at the interrupt again
/// until something unrelated made it exit. The deadline does, a short while
/// later, and is renewed for as long as the interrupt waits — which costs an
/// exit per period only while the guest runs with its flag clear and a legacy
/// interrupt pending. Asked again with `waiting` clear once, to take the
/// deadline off, and not at all after that.
///
/// # Errors
///
/// As [`set_host_deadline`]. The caller then has only the exits it would have
/// had anyway.
pub fn retry_external(waiting: bool) -> Result<(), VlapicError> {
    let vlapic = current()?;
    let host = vlapic.host_timer();
    let armed = host.retrying.load(Ordering::Relaxed);
    if !waiting && !armed {
        return Ok(());
    }
    let bit = HostSource::External.bit();
    // A deadline that has passed is gone; one that has not is still counting
    // towards the retry this needs, or is one to take off.
    if armed && host.due.load(Ordering::Acquire) & bit == 0 {
        if !waiting {
            set_host_deadline(HostSource::External, None)?;
            host.retrying.store(false, Ordering::Relaxed);
        }
        return Ok(());
    }
    host.due.fetch_and(!bit, Ordering::AcqRel);
    host.retrying.store(false, Ordering::Relaxed);
    if waiting {
        let rates = rates(vlapic).ok_or(VlapicError::NoHostDeadline)?;
        let deadline =
            processor::timestamp().saturating_add(rates.timestamp.ticks_ceil(EXTERNAL_RETRY_NANOS));
        set_host_deadline(HostSource::External, Some(deadline))?;
        host.retrying.store(true, Ordering::Relaxed);
    }
    Ok(())
}

/// How long after an interrupt the legacy pin brought in was found held back
/// it is looked at again.
///
/// Short against the periods the legacy timer runs at, which is what such an
/// interrupt nearly always is, and long against an exit, so that a guest
/// spending a while with its flag clear pays a few exits for it rather than a
/// storm.
const EXTERNAL_RETRY_NANOS: u64 = 50_000;

/// Claims the vector the host's deadlines arrive on.
///
/// Once, before anything can arm the timer with it. In the top priority
/// class, among the host's own interprocessor interrupts, for the reason they
/// are there: an acknowledgement a guest's interrupt is still owed holds off
/// everything of its own class and below, and the host's deadline must not
/// wait on the guest.
///
/// # Errors
///
/// Whatever claiming refused, which is a vector none of that class is free.
pub(crate) fn claim() -> Result<(), VlapicError> {
    let vector = descriptors::claim(ipi::FIRST, ipi::LAST, expired)?;
    VECTOR.call_once(|| vector);
    Ok(())
}

/// Runs `operation` on whatever is keeping this processor's guest timer: the
/// real timer, or the software one while a deadline of the host's holds the
/// real one.
///
/// In the second case the software timer has its expiries taken up to the
/// moment of the operation first, and the real one is brought into step with
/// whatever the operation changed afterwards.
///
/// # Errors
///
/// Whatever reaching this processor's controller refused.
pub(super) fn keeping<T>(
    vlapic: &Vlapic,
    operation: impl FnOnce(&Keeper<'_>) -> T,
) -> Result<T, ApicError> {
    let local = apic::local()?;
    let host = vlapic.host_timer();
    if !host.held() {
        return Ok(operation(&Keeper::Real(local.timer())));
    }
    Ok(interrupts::without_interrupts(|| {
        let mut kept = host.kept.lock();
        let Some(held) = kept.as_ref() else {
            // Given back between the flag and the masking.
            drop(kept);
            return operation(&Keeper::Real(local.timer()));
        };
        let now = processor::timestamp();
        let expired = take_expiry(vlapic, &held.guest, now, held.rates);
        let answer = operation(&Keeper::Software(Counting {
            timer: &held.guest,
            now,
            rates: held.rates,
        }));
        settle(
            vlapic,
            local,
            &mut kept,
            now,
            if expired {
                Moved::Expired
            } else {
                Moved::Changed
            },
        );
        answer
    }))
}

/// Whatever is keeping the guest's timer, for one operation.
pub(super) enum Keeper<'a> {
    /// The real timer, which is the guest's.
    Real(apic::Timer),
    /// The software timer, while the real one is the host's.
    Software(Counting<'a>),
}

impl Keeper<'_> {
    /// Stops the timer and stops it delivering.
    pub(super) fn disarm(&self) {
        match self {
            Self::Real(timer) => timer.disarm(),
            Self::Software(counting) => counting.timer.disarm(),
        }
    }

    /// The deadline the timer is counting towards, or zero.
    ///
    /// # Errors
    ///
    /// Whatever the real controller refused.
    pub(super) fn deadline(&self) -> Result<u64, ApicError> {
        match self {
            Self::Real(timer) => timer.deadline(),
            Self::Software(counting) => Ok(counting.timer.deadline()),
        }
    }

    /// Arms the deadline.
    ///
    /// # Errors
    ///
    /// Whatever the timer refused, as [`apic::Timer::set_deadline`].
    pub(super) fn set_deadline(&self, deadline: u64) -> Result<(), ApicError> {
        match self {
            Self::Real(timer) => timer.set_deadline(deadline),
            Self::Software(counting) => counting.timer.set_deadline(deadline),
        }
    }
}

impl Physical for Keeper<'_> {
    fn remaining(&self) -> u32 {
        match self {
            Self::Real(timer) => timer.remaining(),
            Self::Software(counting) => counting.remaining(),
        }
    }

    fn initial(&self) -> u32 {
        match self {
            Self::Real(timer) => timer.initial(),
            Self::Software(counting) => counting.initial(),
        }
    }

    fn configure(
        &self,
        delivery: Option<Vector>,
        mode: HardwareMode,
        divisor: Divisor,
    ) -> Result<(), ApicError> {
        match self {
            Self::Real(timer) => timer.configure(delivery, mode, divisor),
            Self::Software(counting) => counting.configure(delivery, mode, divisor),
        }
    }

    fn reload(&self, count: u32) -> Result<(), ApicError> {
        match self {
            Self::Real(timer) => timer.reload(count),
            Self::Software(counting) => counting.reload(count),
        }
    }

    fn exclusively<T>(&self, sequence: impl FnOnce() -> T) -> T {
        match self {
            Self::Real(timer) => Physical::exclusively(timer, sequence),
            Self::Software(counting) => counting.exclusively(sequence),
        }
    }
}

/// One processor's share of the host's deadlines.
#[derive(Debug)]
pub(crate) struct HostTimer {
    /// Whether the real timer is the host's, which is whether `kept` holds
    /// anything; readable without the lock, for the reach that finds it clear.
    held: AtomicBool,
    /// The sources whose deadline has passed and who have not asked about it
    /// yet, a bit each.
    due: AtomicU8,
    /// Whether one more arrival on the host's vector is the host's although
    /// the timer has been given back: it was raised before the real timer
    /// stopped.
    stray: AtomicBool,
    /// Whether [`retry_external`] has a deadline set that has not been taken
    /// off. Only this processor reads or writes it.
    retrying: AtomicBool,
    /// The deadline and the guest's timer, while the real timer is the host's.
    kept: Mutex<Option<Held>>,
}

impl HostTimer {
    /// No deadline, and the real timer the guest's.
    pub(crate) const fn new() -> Self {
        Self {
            held: AtomicBool::new(false),
            due: AtomicU8::new(0),
            stray: AtomicBool::new(false),
            retrying: AtomicBool::new(false),
            kept: Mutex::new(None),
        }
    }

    /// Whether the real timer is the host's.
    fn held(&self) -> bool {
        self.held.load(Ordering::Acquire)
    }
}

/// What is kept while the real timer is the host's.
#[derive(Debug)]
struct Held {
    /// The host's deadlines, each until it passes or is taken off.
    deadlines: Appointments,
    /// The guest's timer.
    guest: Software,
    /// The rates the guest's timer is counted at, known when it was taken.
    rates: Rates,
    /// The moment the real timer was last armed for.
    armed: Option<u64>,
    /// Whether it was armed for a periodic expiry of the guest's, to give the
    /// timer back there.
    waiting: bool,
}

/// What has happened since the real timer was last armed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Moved {
    /// Something changed what it should be armed for.
    Changed,
    /// As that, and the guest's timer expired.
    Expired,
    /// It ran out.
    Fired,
}

/// The vector the host's deadlines arrive on, in an image that claimed one.
static VECTOR: Once<Vector> = Once::new();

/// Takes the real timer over from the guest at `now`.
///
/// Read, then given the host's vector, with nothing between: an expiry that
/// hardware raises in the gap is delivered on the guest's vector and is also
/// found due by the software timer, which is one interrupt twice — where the
/// other order, a timer stopped before it is read, would lose one the guest
/// could be waiting on. Once the vector is the host's, an expiry of the
/// guest's count arrives on it, and the software timer delivers it.
///
/// Configuring is checked before anything is written, so a refusal leaves the
/// guest's timer exactly as it was. Nothing is started: whoever took the
/// timer arms it next.
///
/// # Errors
///
/// [`VlapicError::NoHostDeadline`] without a vector or without the rates, or
/// [`VlapicError::Apic`] if the real timer refused its new configuration.
fn take(vlapic: &Vlapic, local: LocalApic, now: u64) -> Result<Held, VlapicError> {
    let vector = *VECTOR.get().ok_or(VlapicError::NoHostDeadline)?;
    let rates = rates(vlapic).ok_or(VlapicError::NoHostDeadline)?;
    let timer = local.timer();
    let guest = hardware_mode(vlapic).map_or_else(Software::stopped, |mode| {
        Software::captured(
            Captured {
                mode,
                delivery: armed(vlapic),
                divisor: divisor(vlapic),
                initial: timer.initial(),
                remaining: timer.remaining(),
                deadline: if mode == HardwareMode::Deadline {
                    timer.deadline().unwrap_or(0)
                } else {
                    0
                },
            },
            now,
            rates,
        )
    });
    timer.configure(Some(vector), HardwareMode::OneShot, Divisor::By1)?;
    trace!(
        "vlapic: {} took its timer for a deadline of the host's",
        vlapic.index()
    );
    Ok(Held {
        deadlines: Appointments::default(),
        guest,
        rates,
        armed: None,
        waiting: false,
    })
}

/// Brings the real timer into step with what is kept, at `now`.
///
/// Takes the guest's expiries, notes the host's deadline if it has passed,
/// and then either arms the real timer for the next moment either of them
/// needs or gives the guest's timer back.
fn settle(vlapic: &Vlapic, local: LocalApic, kept: &mut Option<Held>, now: u64, moved: Moved) {
    let Some(held) = kept.as_mut() else {
        return;
    };
    let expired = take_expiry(vlapic, &held.guest, now, held.rates) || moved == Moved::Expired;
    let passed = held.deadlines.pass(now);
    if passed != 0 {
        vlapic.host_timer().due.fetch_or(passed, Ordering::Release);
        vlapic.diagnostics().host_passed();
    }
    let deadline = held.deadlines.earliest();
    match plan(
        deadline,
        &held.guest,
        now,
        held.rates,
        held.waiting && expired,
    ) {
        Plan::Arm(at) => {
            held.waiting = deadline.is_none();
            // Once armed for a moment, the real timer is left counting towards
            // it until it runs out: re-arming for the same moment would be an
            // uncached write for nothing.
            if moved == Moved::Fired || held.armed != Some(at) {
                held.armed = Some(at);
                arm(vlapic, local, held.rates.countdown(at.saturating_sub(now)));
            }
        }
        Plan::Release(restart) => {
            vlapic.host_timer().held.store(false, Ordering::Release);
            *kept = None;
            restore(vlapic, local, restart);
        }
    }
}

/// Takes whatever expiry of the guest's has fallen due by `now`, requests its
/// vector if it delivers one, and answers whether there was one.
fn take_expiry(vlapic: &Vlapic, guest: &Software, now: u64, rates: Rates) -> bool {
    match guest.catch_up(now, rates) {
        None => false,
        Some(Expiry::Masked) => true,
        Some(Expiry::Delivers(vector)) => {
            deliver(vlapic, vector);
            true
        }
    }
}

/// Gives the guest the interrupt its timer delivers, as an arrival from the
/// real timer would have been given: requested, edge triggered, and owing
/// real hardware nothing.
fn deliver(vlapic: &Vlapic, vector: Vector) {
    match vlapic.accept(vector, Trigger::Edge) {
        Accepted::Requested | Accepted::Coalesced => {}
        Accepted::Resetting => vlapic.diagnostics().dropped(),
        declined @ (Accepted::Illegal | Accepted::Refused) => {
            vlapic.diagnostics().declined();
            trace!(
                "vlapic: {}'s timer expired on {vector}, which its controller did not take: \
                 {declined:?}",
                vlapic.index()
            );
        }
    }
}

/// Starts the real timer counting `count` undivided ticks towards the host's
/// vector.
///
/// It was configured for that when it was taken and nothing has configured it
/// since, so this is the one write that starts it.
fn arm(vlapic: &Vlapic, local: LocalApic, count: u32) {
    if let Err(error) = local.timer().reload(count)
        && vlapic.diagnostics().say(Report::HostDeadline)
    {
        warn!(
            "vlapic: {} could not arm its timer for a deadline of the host's, so the host's \
             deadline and its guest's timer wait on another interrupt: {error}",
            vlapic.index()
        );
    }
}

/// Gives the real timer back to the guest, restarted as `restart` says.
///
/// The real timer is stopped first, and whether an expiry of the host's was
/// raised before it stopped is read before anything else is put on it: that
/// arrival is still on its way, and is the host's.
fn restore(vlapic: &Vlapic, local: LocalApic, restart: Restart) {
    let timer = local.timer();
    timer.disarm();
    if let Some(vector) = VECTOR.get()
        && local.requested(*vector)
    {
        vlapic.host_timer().stray.store(true, Ordering::Release);
    }
    // Configured from the guest's registers, which is everything but the
    // count or the deadline; whatever does not reach hardware there has been
    // said there.
    if !reprogram(vlapic) {
        return;
    }
    let restarted = match restart {
        Restart::Stopped => Ok(()),
        Restart::Count(count) => timer.reload(count),
        Restart::Deadline(deadline) => timer.set_deadline(deadline),
    };
    match restarted {
        Ok(()) => trace!(
            "vlapic: {} gave its timer back to its guest, {restart:?}",
            vlapic.index()
        ),
        Err(error) => sources::refused(vlapic, Entry::Timer, Refusal::Hardware(error)),
    }
}

/// The rates a guest's timer is counted at in software, where both are known:
/// the timer's own, measured when the processor's controller was set up, and
/// the timestamp counter's, which is the timebase's where the timebase is that
/// counter.
fn rates(vlapic: &Vlapic) -> Option<Rates> {
    let source = clock::source().filter(|source| source.kind() == Kind::Tsc)?;
    Some(Rates {
        timestamp: source.frequency(),
        timer: Frequency::from_hz(vlapic.timer_frequency())?,
    })
}

/// The handler of the host's vector.
///
/// An arrival is the host's while the real timer is, or once more after it
/// was given back with an expiry still on its way; anything else on the vector
/// is passed on to whichever guest it was meant for.
fn expired(_: &Interrupt) -> Disposition {
    let (Ok(vlapic), Ok(local)) = (current(), apic::local()) else {
        return Disposition::Passed;
    };
    let host = vlapic.host_timer();
    if !host.held() && !host.stray.swap(false, Ordering::AcqRel) {
        return Disposition::Passed;
    }
    local.end_of_interrupt();
    settle(
        vlapic,
        local,
        &mut host.kept.lock(),
        processor::timestamp(),
        Moved::Fired,
    );
    Disposition::Consumed
}
