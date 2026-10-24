//! What the machine shows when it stops.
//!
//! A machine without a serial port has nowhere to say why it stopped, and one
//! whose guest is a hypervisor of its own stops in ways nothing inside the
//! guest ever sees: a triple fault ends the guest's run, not the guest's
//! logging. So when pulzar cannot go on, it stops the whole machine where it
//! stands and draws what it knows on whatever screen it can take over.
//!
//! # Stopping
//!
//! [`stop`] is the one way to stop. It claims the machine, so that two
//! processors failing at once agree on which reports; freezes every other
//! processor with a non-maskable interrupt, so that nothing moves while the
//! report is written ([`freeze`] says how a freeze is told apart from the
//! guest's own interrupt); writes the report; draws it; and halts.
//!
//! # What is known
//!
//! The cause, as the caller states it. The stopping processor's guest, if the
//! caller had one, and that guest's memory around where it was. And for every
//! processor, the [`Station`] it has kept all along: its last few dozen guest
//! entries and exits, and the reason it last gave for leaving its guest —
//! kept in an image built without logging too, since that is the image this
//! is for.
//!
//! # Where it is drawn
//!
//! On every [`Screen`] handed to [`install`], as text and as QR codes that
//! carry the whole report: a photograph of the screen is the way the report
//! leaves the machine. And line by line through the emergency serial path,
//! for a machine that has one.
//!
//! # An image without it
//!
//! Built with `no-crash` ([`config::CRASH`] off), none of this exists at run
//! time: [`install`] does nothing, so there are no stations and nothing to
//! record into, and [`stop`] writes the cause to the port and halts the
//! processor it is called on, as pulzar did before there was a report.

#![no_std]

extern crate alloc;

mod buffer;
mod flight;
mod freeze;
mod render;
mod report;

use alloc::{boxed::Box, vec::Vec};
use core::fmt::{self, Display, Formatter};

use descriptors::{DescriptorError, Vector, halt};
use display::{Screen, Surfaces};
use spin::{Mutex, Once};
use vcpu::Vcpu;
use x86_64::instructions::interrupts;

pub use crate::flight::{DEPTH, Record, Station};
use crate::{
    buffer::Buffer,
    freeze::Claim,
    render::{Canvas, REPORT_BYTES},
};

/// Every processor's station, one per processor firmware listed.
static STATIONS: Once<Box<[Station]>> = Once::new();

/// What the report is drawn on.
static SCREENS: Once<Vec<Box<dyn Screen>>> = Once::new();

/// The memory a report is written and drawn in.
///
/// Static, because stopping must not allocate, and only ever taken by the one
/// processor that claimed the machine.
static SCRATCH: Mutex<Scratch> = Mutex::new(Scratch {
    report: Buffer::new(),
    canvas: Canvas::new(),
});

/// The report and what drawing it needs.
struct Scratch {
    /// The report's text.
    report: Buffer<REPORT_BYTES>,
    /// The encoder's memory and one code's bytes.
    canvas: Canvas,
}

/// Why the machine is being stopped.
#[derive(Clone, Copy)]
pub enum Cause<'a> {
    /// The guest raised a double fault: an exception while it was delivering
    /// another that the two could not be taken one after the other.
    GuestDoubleFault,
    /// The guest shut down: a fault while it was delivering a double fault,
    /// which on hardware resets the machine.
    GuestShutdown,
    /// A guest's guest shut down, and the guest — its hypervisor — does not
    /// intercept that, so the guest itself shuts down.
    InnerShutdown,
    /// Delivering an event to the guest would have shut it down: the
    /// combination of what it was taking and what it raised allows no other
    /// outcome.
    DeliveryShutdown,
    /// A trusted guest asked for a stop, to see this work.
    Requested,
    /// An exception in pulzar itself.
    Host(&'a dyn Display),
    /// A panic in pulzar.
    Panic(&'a dyn Display),
    /// A processor gave up on its guest and cannot go on.
    Stopped(&'a dyn Display),
}

impl Display for Cause<'_> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::GuestDoubleFault => formatter.write_str("the guest took a double fault"),
            // The control area is still the exit's, but the processor leaves
            // the state-save area undefined after this exit (APM volume 2,
            // 15.14.3), so the registers shown are not to be trusted; the
            // round trips recorded before it are.
            Self::GuestShutdown => formatter
                .write_str("the guest shut down (triple fault); its saved registers are undefined"),
            Self::InnerShutdown => formatter
                .write_str("a nested guest shut down and its hypervisor does not intercept it"),
            Self::DeliveryShutdown => {
                formatter.write_str("delivering an event would shut the guest down")
            }
            Self::Requested => formatter.write_str("a trusted guest asked for a test stop"),
            Self::Host(what) => write!(formatter, "host exception: {what}"),
            Self::Panic(what) => write!(formatter, "panic: {what}"),
            Self::Stopped(what) => write!(formatter, "a processor left its guest: {what}"),
        }
    }
}

/// Reads the running guest's memory at a virtual address, answering whether
/// all of it could be read.
///
/// Called on the stopping processor with every other frozen, so it must not
/// allocate or take a lock another processor could hold.
pub type Inspect<'a> = &'a dyn Fn(u64, &mut [u8]) -> bool;

/// What the caller of [`stop`] can add about where it stopped.
#[derive(Clone, Copy, Default)]
pub struct Context<'a> {
    /// The virtual processor that was running, as it stands.
    pub vcpu: Option<&'a Vcpu>,
    /// Reads the running guest's memory.
    pub inspect: Option<Inspect<'a>>,
}

impl Context<'_> {
    /// Nothing more than the cause.
    pub const NONE: Self = Self {
        vcpu: None,
        inspect: None,
    };
}

/// Why [`install`] failed.
#[derive(Clone, Copy, Debug, thiserror::Error, PartialEq, Eq)]
pub enum CrashError {
    /// Firmware's list of processors is not known yet.
    #[error("the processors are not surveyed yet")]
    NotSurveyed,
    /// The non-maskable vector could not be claimed.
    #[error("the non-maskable vector could not be claimed: {0}")]
    Vector(DescriptorError),
}

/// Gives every processor its station, claims the non-maskable vector for the
/// freeze, and keeps `screens` to draw on.
///
/// Once, before any processor but the first runs a guest: a processor that
/// enters a guest before its station exists records nothing. Nothing at all
/// in an image built with `no-crash`.
///
/// # Errors
///
/// [`CrashError::NotSurveyed`] before the processors are surveyed, or
/// [`CrashError::Vector`] if something else claimed the non-maskable vector.
pub fn install(screens: Vec<Box<dyn Screen>>) -> Result<(), CrashError> {
    if !config::CRASH {
        return Ok(());
    }
    let count = cpu::roster().map_err(|_| CrashError::NotSurveyed)?.count();
    STATIONS.call_once(|| (0..count).map(|_| Station::new()).collect());
    SCREENS.call_once(|| screens);
    descriptors::register(Vector::NON_MASKABLE, freeze::interrupt).map_err(CrashError::Vector)
}

/// Every processor's station, once [`install`] has run.
pub(crate) fn stations() -> Option<&'static [Station]> {
    STATIONS.get().map(AsRef::as_ref)
}

/// The calling processor's station, once it has attached and [`install`] has
/// run.
#[must_use]
pub fn station() -> Option<&'static Station> {
    stations()?.get(index()?)
}

/// Replaces the calling processor's note with `reason`: why it is leaving its
/// guest, kept for a report.
pub fn note(reason: fmt::Arguments<'_>) {
    if config::CRASH
        && let Some(station) = station()
    {
        station.note(reason);
    }
}

/// The calling processor's index, once it has attached.
pub(crate) fn index() -> Option<usize> {
    // SAFETY: only once the processor has attached, which is the one
    // requirement.
    cpu::attached().then(|| unsafe { cpu::current() }.index().get())
}

/// Stops the machine for `cause`: freezes every other processor, writes the
/// report, draws it, and halts.
///
/// From anywhere, including a handler that interrupted anything at all: it
/// allocates nothing, waits only a bounded time for the other processors, and
/// takes no lock but its own scratch, and that only once.
///
/// In an image built with `no-crash`, writes the cause to the port and halts
/// this processor alone.
pub fn stop(cause: Cause<'_>, context: Context<'_>) -> ! {
    interrupts::disable();
    if !config::CRASH {
        serial::emergency(format_args!("crash: {cause}"));
        halt()
    }
    let me = index();
    match freeze::claim(me) {
        Claim::Owner => {}
        // Failing again while reporting: the report would only fail again.
        Claim::Again => halt(),
        // Another processor is stopping the machine. Keep this one's own cause
        // for its report, and freeze as if its interrupt had arrived.
        Claim::Taken => {
            if let Some(station) = me.and_then(|me| stations()?.get(me)) {
                station.note(format_args!("{cause}"));
            }
            let marker = 0_u8;
            freeze::here(
                me,
                x86_64::instructions::read_rip().as_u64(),
                core::ptr::from_ref(&marker).addr() as u64,
            )
        }
    }
    let census = freeze::others(me);
    let Some(mut scratch) = SCRATCH.try_lock() else {
        halt()
    };
    let Scratch { report, canvas } = &mut *scratch;
    report.clear();
    // A buffer never fails a write; a report cut short is still worth drawing.
    let _ = report::compose(report, &cause, &context, me, census);
    for line in report.text().lines() {
        serial::emergency(format_args!("crash: {line}"));
    }
    draw(report.text(), canvas);
    halt()
}

/// Draws `report` on every screen, as best each allows.
fn draw(report: &str, canvas: &mut Canvas) {
    for screen in SCREENS.get().into_iter().flatten() {
        let mut surfaces = Surfaces::new();
        if let Err(refusal) = screen.prepare(&mut surfaces) {
            serial::emergency(format_args!("crash: {}: {refusal}", screen.name()));
            continue;
        }
        for surface in surfaces.iter_mut() {
            canvas.draw(surface, report);
        }
        if let Err(refusal) = screen.show() {
            serial::emergency(format_args!("crash: {}: {refusal}", screen.name()));
        }
    }
}
