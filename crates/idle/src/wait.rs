//! The host's half of a sleep: the guest's request, made again in its place.
//!
//! One [`Wait`] is one request of the guest's — a halt, a monitored wait, a
//! read entering an idle state — and [`Wait::until`] is one attempt at it,
//! made the way a waiting loop has to make it: with interrupts masked, the
//! last look at whether to wait taken, and the wait entered by the instruction
//! that unmasks them. Anything arriving after the look is held by the mask and
//! ends the wait the moment it begins.
//!
//! What ends the guest's request is partly the caller's to judge and partly
//! the request's own. A halt ends at an interrupt the guest would take, and the
//! host's own interrupts are only reasons to look again. A monitored wait and a
//! read entering an idle state end at the processor's first wake as well,
//! whatever caused it, because the architecture lets both end at a wake
//! nothing announced and only the processor knew whether a store ended the
//! wait — [`Wait::over`] is what says the request ended of itself.

use core::cell::Cell;

use svm::permissions::IoWidth;
use x86_64::instructions::interrupts;

use crate::{monitor::Watch, native};

/// One of the guest's requests to sleep, made in its place, watching a line
/// that lives for `'watch` where it is a monitored wait.
#[derive(Debug)]
pub struct Wait<'watch> {
    how: How<'watch>,
    woke: Cell<bool>,
    read: Cell<Option<u32>>,
}

impl<'watch> Wait<'watch> {
    /// A halt.
    #[must_use]
    pub const fn halt() -> Self {
        Self::of(How::Halt)
    }

    /// A wait with `hints` on the line `watch` holds, until the timestamp
    /// counter reaches `until`.
    ///
    /// On a processor with `MWAITX` the processor keeps the bound itself, and
    /// waits with the same hints as the guest asked for whichever of the two
    /// instructions it used: both name the state they wait in the same way.
    /// On one without it, [`Wait::bounded`] says so and the caller keeps the
    /// bound instead.
    #[must_use]
    pub fn monitor(watch: &'watch Watch, hints: u32, until: u64) -> Self {
        Self::of(How::Monitor {
            watch,
            hints,
            until,
            extended: processor::features().contains(processor::Features::MONITORX),
        })
    }

    /// A read of `port`, `width` wide, which enters one of the machine's idle
    /// states.
    #[must_use]
    pub const fn port(port: u16, width: IoWidth) -> Self {
        Self::of(How::Port { port, width })
    }

    /// The request `how`, not yet made.
    const fn of(how: How<'watch>) -> Self {
        Self {
            how,
            woke: Cell::new(false),
            read: Cell::new(None),
        }
    }

    /// Makes the request once, unless `ready` says there is already something
    /// to do — asked with interrupts masked, after the line a monitored wait
    /// watches is armed, so that a store to it or an interrupt after the look
    /// ends the wait at once. Returns with interrupts unmasked, after whatever
    /// woke the processor has been taken.
    pub fn until(&self, ready: impl FnOnce() -> bool) {
        interrupts::disable();
        match &self.how {
            How::Halt => {
                if ready() {
                    interrupts::enable();
                    return;
                }
                interrupts::enable_and_hlt();
            }
            How::Monitor {
                watch,
                hints,
                until,
                extended,
            } => {
                let line = watch.line().address();
                if *extended {
                    // SAFETY: the line was proven to be RAM the window maps,
                    // and the processor reports the instruction.
                    unsafe { native::monitorx(line) };
                } else {
                    // SAFETY: as above. The guest's own `MWAIT` exited, which a
                    // processor without the instruction would have refused.
                    unsafe { native::monitor(line) };
                }
                if ready() {
                    interrupts::enable();
                    return;
                }
                if *extended {
                    // A bound already past ends the wait unwaited, as the
                    // timer would have at once; one beyond what the timer
                    // holds is waited in its largest piece, which ends early
                    // as a wake nothing caused may.
                    match until.saturating_sub(processor::timestamp()) {
                        0 => interrupts::enable(),
                        left => {
                            let ticks = u32::try_from(left).unwrap_or(u32::MAX);
                            // SAFETY: interrupts are masked and every source
                            // has a handler, which is the state an exit
                            // handler runs in; the processor reports the
                            // instruction, and the timer is not zero.
                            unsafe { native::sti_mwaitx(*hints, ticks) };
                        }
                    }
                } else {
                    // SAFETY: as above, the guest's `MWAIT` having established
                    // that the processor implements it.
                    unsafe { native::sti_mwait(*hints) };
                }
            }
            How::Port { port, width } => {
                if ready() {
                    interrupts::enable();
                    return;
                }
                // SAFETY: interrupts are masked, as `read_and_unmask` needs,
                // and every source has a handler. The port is one the
                // machine's firmware names as entering an idle state, read at
                // the width the guest read it, which is the guest's own
                // request.
                self.read
                    .set(Some(unsafe { native::read_and_unmask(*port, *width) }));
            }
        }
        self.woke.set(true);
    }

    /// Whether the request is over whatever the guest is owed: a monitored
    /// wait the processor slept in and woke from, at whatever woke it, whose
    /// line was stored to, or whose bound has passed; a read that entered an
    /// idle state and left it. A halt never is: it ends only at what the guest
    /// would take.
    #[must_use]
    pub fn over(&self) -> bool {
        match &self.how {
            How::Halt => false,
            How::Monitor { watch, until, .. } => {
                self.woke.get() || processor::timestamp() >= *until || watch.fired()
            }
            How::Port { .. } => self.woke.get(),
        }
    }

    /// What the last read of a port the request entered an idle state with
    /// returned, or `None` where none was read — the request was answered
    /// before the processor slept, or it was not a read.
    #[must_use]
    pub fn read(&self) -> Option<u32> {
        self.read.get()
    }

    /// The moment of the timestamp counter a monitored wait ends at, if it is
    /// one.
    #[must_use]
    pub const fn deadline(&self) -> Option<u64> {
        match self.how {
            How::Monitor { until, .. } => Some(until),
            How::Halt | How::Port { .. } => None,
        }
    }

    /// Whether the processor bounds the request itself. A monitored wait on a
    /// processor without `MWAITX` is the one that it does not, whose bound the
    /// caller keeps with a deadline of its own.
    #[must_use]
    pub const fn bounded(&self) -> bool {
        match self.how {
            How::Monitor { extended, .. } => extended,
            How::Halt | How::Port { .. } => true,
        }
    }

    /// Whether the guest gave its time away with the request, for as long as
    /// it has nothing to be woken for: a halt and a read entering an idle state
    /// did, so work of the host's own may run in it. A monitored wait did not —
    /// a store to memory ends it, which nothing the host runs meanwhile would
    /// notice.
    #[must_use]
    pub const fn lends(&self) -> bool {
        !matches!(self.how, How::Monitor { .. })
    }
}

/// What a [`Wait`] is.
#[derive(Debug)]
enum How<'watch> {
    /// `HLT`.
    Halt,
    /// `MWAIT` or `MWAITX`.
    Monitor {
        /// The line, and what it held when the guest armed it.
        watch: &'watch Watch,
        /// The guest's hints.
        hints: u32,
        /// The moment of the timestamp counter the wait ends at.
        until: u64,
        /// Whether the processor has `MONITORX` and `MWAITX`, and so keeps the
        /// bound itself.
        extended: bool,
    },
    /// A read of a port entering an idle state.
    Port {
        /// The port.
        port: u16,
        /// How wide the read is.
        width: IoWidth,
    },
}
