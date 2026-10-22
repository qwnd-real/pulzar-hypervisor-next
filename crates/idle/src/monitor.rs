//! The guest's half of `MONITOR` and `MWAIT`: the line a guest armed, and what
//! a wait on it asks.
//!
//! A guest's `MONITOR` arms nothing in the hardware, because the instruction is
//! intercepted and the processor goes on running the guest unarmed. What it
//! leaves is a record: the line of the machine's memory the guest's address
//! lands in, and what that line held at that moment. The wait that follows is
//! the host's, armed on the same line, and the record is what tells whether
//! the line changed in between — the stretch in which only the guest was
//! watching.
//!
//! # What ends a monitor before its wait
//!
//! The architecture ends the monitor event pending state at any far control
//! transfer between the two instructions, which here is anything that moves
//! the guest from one level to another — an entry of a guest's guest, or an
//! exit handed to the guest — and any event delivered into it. The caller
//! names the transfers it has seen with a count, and an armed record taken
//! under any other count is one a transfer disarmed. A wait that finds the
//! monitor disarmed completes at once, as the architecture has it complete.

use core::{num::NonZeroU32, time::Duration};

use clock::Kind;
use memory::Line;

/// How long a monitored wait goes before the host ends it as a wake nothing
/// caused.
///
/// What bounds the one store the host cannot see: one that writes back what
/// the line already held, in the stretch between the guest's `MONITOR` and its
/// `MWAIT`. A wait that missed it is over within this long, which is a little
/// more than an operating system's longest scheduling tick — and a monitored
/// wait that lasts longer than that is one the guest has rarely asked for.
pub const BAIL: Duration = Duration::from_millis(50);

/// Which of the interrupts a guest is owed end its wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breaks {
    /// Only one its interrupt flag admits: a halt, and an `MWAIT` that did not
    /// ask for interrupts as break events.
    Admitted,
    /// Any, admitted or masked: an `MWAIT` that asked for interrupts as break
    /// events, and a read entering an idle state, which ACPI has the processor
    /// leave at any interrupt whatever its flag says.
    Any,
}

/// What one `MWAIT` or `MWAITX` asks.
///
/// The processor checks the operands before it exits — an extension it does
/// not implement, or a timer `MWAIT` has no field for, faults in the guest
/// without an exit — so an exit carries only what the architecture defines,
/// and this reads that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    /// The hints: which state to wait in, repeated exactly in the host's wait.
    pub hints: u32,
    /// Which interrupts end the wait.
    pub breaks: Breaks,
    /// Ticks of the timestamp counter after which an `MWAITX` gives up, where
    /// it asked for a timer at all.
    pub timer: Option<NonZeroU32>,
}

impl Request {
    /// What a wait with `eax`, `ecx` and `ebx` asks: `MWAITX` where `extended`
    /// says so, `MWAIT` otherwise.
    ///
    /// A timer of zero ticks is no timer, as the architecture defines it.
    #[must_use]
    pub const fn of(extended: bool, eax: u32, ecx: u32, ebx: u32) -> Self {
        Self {
            hints: eax,
            breaks: if ecx & INTERRUPT_BREAK == 0 {
                Breaks::Admitted
            } else {
                Breaks::Any
            },
            timer: if extended && ecx & TIMER != 0 {
                NonZeroU32::new(ebx)
            } else {
                None
            },
        }
    }
}

/// The line a guest's `MONITOR` armed, and what it held then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watch {
    line: Line,
    held: [u64; WORDS],
}

impl Watch {
    /// The line, as it holds now.
    #[must_use]
    pub fn of(line: Line) -> Self {
        let mut held = [0; WORDS];
        line.read(&mut held);
        Self { line, held }
    }

    /// The line.
    #[must_use]
    pub const fn line(&self) -> Line {
        self.line
    }

    /// Whether the line holds something else than it did when it was armed,
    /// which only a store to it can have done.
    #[must_use]
    pub fn fired(&self) -> bool {
        let mut now = [0; WORDS];
        self.line.read(&mut now);
        now != self.held
    }
}

/// One processor's monitor, as its guest armed it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Monitor {
    armed: Option<Armed>,
}

impl Monitor {
    /// Nothing armed, as a processor comes out of reset.
    #[must_use]
    pub const fn new() -> Self {
        Self { armed: None }
    }

    /// Arms the monitor on `line`, `transfers` far control transfers in — or
    /// leaves it disarmed where the guest's address is no line a monitor can
    /// watch, as the architecture leaves it on memory that is not write-back.
    pub fn arm(&mut self, line: Option<Line>, transfers: u64) {
        self.armed = line.map(|line| Armed {
            watch: Watch::of(line),
            transfers,
        });
    }

    /// Disarms the monitor.
    pub const fn disarm(&mut self) {
        self.armed = None;
    }

    /// What a wait `transfers` far control transfers in finds armed, which it
    /// consumes: a wait leaves the monitor disarmed whether it waited or not.
    pub const fn take(&mut self, transfers: u64) -> Option<Watch> {
        match self.armed.take() {
            Some(armed) if armed.transfers == transfers => Some(armed.watch),
            Some(_) | None => None,
        }
    }

    /// Whether a wait `transfers` far control transfers in would wait at all:
    /// the monitor is armed and its line still holds what it held.
    #[must_use]
    pub fn pending(&self, transfers: u64) -> bool {
        self.armed
            .is_some_and(|armed| armed.transfers == transfers && !armed.watch.fired())
    }
}

/// How wide a line is watched: the processor's monitor line, as a power of
/// two from a word to [`LARGEST`] — or `None` on a processor with no monitor.
///
/// A processor whose monitor watches more than [`LARGEST`] is watched over
/// the aligned [`LARGEST`] bytes around the address; a store to the rest of
/// its line is one only the host's own monitor sees, and the wait's bound
/// covers the stretch in which it is not armed.
#[must_use]
pub fn line_bytes() -> Option<u64> {
    processor::monitor_line().map(|bytes| {
        u64::from(bytes.get())
            .next_power_of_two()
            .clamp(WORD_BYTES, LARGEST)
    })
}

/// [`BAIL`], in ticks of the timestamp counter — or `None` where the clock
/// does not keep time on it, so that its rate is not known.
#[must_use]
pub fn bail_ticks() -> Option<u64> {
    let source = clock::source().filter(|source| source.kind() == Kind::Tsc)?;
    let nanos = u64::try_from(BAIL.as_nanos()).unwrap_or(u64::MAX);
    Some(source.frequency().ticks(nanos))
}

/// A monitor armed under some count of far control transfers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Armed {
    watch: Watch,
    transfers: u64,
}

/// `ECX[0]`: interrupts end the wait even where the guest's flag masks them.
const INTERRUPT_BREAK: u32 = 1 << 0;

/// `ECX[1]` of `MWAITX`: `EBX` bounds the wait in timestamp ticks.
const TIMER: u32 = 1 << 1;

/// The widest line watched whole: the line every processor of the
/// architecture's two vendors reports.
const LARGEST: u64 = 64;

/// Bytes of one word of a line.
const WORD_BYTES: u64 = 8;

/// Words of the widest line watched whole.
const WORDS: usize = 8;

const _: () = assert!(WORDS as u64 * WORD_BYTES == LARGEST);

#[cfg(test)]
mod tests {
    //! What an `MWAIT`'s operands ask.

    use core::num::NonZeroU32;

    use super::{Breaks, Request};

    #[test]
    fn the_first_extension_lets_masked_interrupts_end_a_wait() {
        assert_eq!(Request::of(false, 0x10, 0, 0).breaks, Breaks::Admitted);
        assert_eq!(Request::of(false, 0x10, 1, 0).breaks, Breaks::Any);
        assert_eq!(Request::of(true, 0xF0, 3, 7).breaks, Breaks::Any);
        assert_eq!(Request::of(false, 0x21, 1, 0).hints, 0x21);
    }

    #[test]
    fn only_mwaitx_has_a_timer_and_zero_ticks_is_none() {
        assert_eq!(Request::of(false, 0, 2, 100).timer, None);
        assert_eq!(Request::of(true, 0, 0, 100).timer, None);
        assert_eq!(Request::of(true, 0, 2, 0).timer, None);
        assert_eq!(Request::of(true, 0, 2, 100).timer, NonZeroU32::new(100));
    }
}
