//! One controller taken over: where it is in its life, its shadow state
//! behind one lock, and what the guest's accesses to its registers do.
//!
//! The guest sees a controller that behaves as the specification says one
//! does; the machine's controller runs rings, tables and contexts of the
//! layer's own, which the layer keeps consistent with the guest's. The
//! guest's accesses reach [`Controller::read`] and [`Controller::write`]; the
//! controller's interrupts reach [`Controller::arrived`]; time reaches
//! [`Controller::tick`].
//!
//! # Invariants
//!
//! - All mutable shadow state sits behind one [`IrqLock`]; the lock-free tables
//!   beside it (phase, doorbell fast path, census) are published with release
//!   and read with acquire ordering.
//! - Nothing is delivered to the guest while the lock is held: interrupts due
//!   are collected under it and delivered once it is released.
//! - No address of the layer's own memory reaches anything the guest reads.

mod commands;
mod contexts;
pub(crate) mod control;
pub mod describe;
pub(crate) mod events;
pub mod journal;
mod mice;
mod teardown;

use alloc::{boxed::Box, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use spin::Once;
use usb::hid::ReportDescriptor;

use self::{
    commands::CommandShadow,
    events::{Interrupter, MADE},
    journal::{Journal, Kind},
    mice::{Herd, Mice},
};
use crate::{
    DmaSpace,
    backend::{Arena, Registers},
    config::{ConfigAccess, ConfigSnapshot, Signalling},
    device::{MouseCandidate, Slot},
    hc::Geometry,
    interrupt::{Arrival, Candidate, Held, Message, MsixTable, Routes},
    layout::{
        Config, Doorbell, InterrupterTarget, Trb, UsbCommand, UsbStatusClear, UsbStatusImage,
    },
    lock::{Handoff, IrqLock},
    mmio::{Commit, Pair, Register, Width, low, part},
    mouse::registry::Registry,
    tick::{Duties, Outcome, Standing},
};

/// Nanoseconds, on the clock the caller keeps.
pub type Nanos = u64;

/// Where a controller is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Phase {
    /// Taken over: traps installed, the virtual registers what the controller
    /// held, no shadow yet.
    Attached,
    /// Halted and being programmed.
    Configuring,
    /// Running, its rings shadowed.
    Running,
    /// Run/Stop cleared, by the guest or the controller itself, and not
    /// halted yet.
    Halting,
    /// Halted.
    Halted,
    /// Being reset: its shadow state is gone, and comes back as the guest
    /// programs it again.
    Resetting,
    /// Stopped by the layer, which found its state inconsistent: the guest
    /// sees Host Controller Error, and only a reset leaves this.
    FailStopped,
    /// Started by the guest without having been programmed through the layer:
    /// passed through untouched until the guest resets it.
    Legacy,
}

impl Phase {
    /// Every phase, by its discriminant.
    const ALL: [Self; 8] = [
        Self::Attached,
        Self::Configuring,
        Self::Running,
        Self::Halting,
        Self::Halted,
        Self::Resetting,
        Self::FailStopped,
        Self::Legacy,
    ];
}

/// Where the interrupts go that the layer decides the guest is due and the
/// controller did not raise.
pub trait Deliver {
    /// Interrupter `interrupter`'s interrupt is due at `now`: `message` is
    /// what the guest programmed its MSI-X entry with, to be written as the
    /// function would write it.
    fn message(&self, interrupter: InterrupterTarget, message: Message, now: Nanos);
}

/// What happened to a controller, counted.
#[derive(Debug, Default)]
pub struct Census {
    /// Guest commands copied to the controller's ring.
    pub commands: AtomicU64,
    /// Events forwarded to the guest's rings.
    pub forwarded: AtomicU64,
    /// Events the guest is not shown: those of the layer's own commands and
    /// of the shadow rings' own conditions.
    pub hidden: AtomicU64,
    /// Times a guest's Event Ring was full when an event was due on it.
    pub full: AtomicU64,
    /// Guest writes the specification leaves undefined that the layer
    /// ignored.
    pub ignored: AtomicU64,
    /// Slots whose control transfers could not be observed.
    pub unobserved: AtomicU64,
    /// Output contexts whose copy waited for the controller to write EP State.
    pub deferred: AtomicU64,
    /// Commands of the layer's own that did not complete in time and were
    /// aborted.
    pub timeouts: AtomicU64,
    /// Changes found in the controller's configuration space.
    pub config_changes: AtomicU64,
    /// Times the controller was stopped for an inconsistency.
    pub fail_stops: AtomicU64,
    /// Times the function's registers were found somewhere else, and the
    /// controller was let go.
    pub detached: AtomicU64,
    /// Times bus mastering was found off while the controller ran.
    pub lost_mastery: AtomicU64,
    /// Times the function was found out of D0, losing its state.
    pub power_lost: AtomicU64,
    /// Times the guest started the controller without programming it
    /// through the layer.
    pub legacy: AtomicU64,
    /// Interrupts the layer made itself, as messages.
    pub messages: AtomicU64,
    /// Interrupts the layer could not make yet: a mask holds the message back.
    pub held: AtomicU64,
    /// Interrupts the layer could not make because the function does not
    /// signal by MSI-X, which is all it supports.
    pub unsupported: AtomicU64,
}

impl Census {
    /// How many events were moved between the rings, forwarded or hidden.
    fn moved(&self) -> u64 {
        self.forwarded.load(Ordering::Relaxed) + self.hidden.load(Ordering::Relaxed)
    }

    /// Counts one more of `counter`.
    fn count(counter: &AtomicU64) {
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// Slots a controller can have, the doorbells of which the fast path knows.
const SLOTS: usize = 256;

/// Bits one packed moment takes: a quarter of a second of nanoseconds, which
/// is further ahead than the layer ever puts off for.
const MOMENT_BITS: u32 = 28;

/// How far ahead a packed moment may lie: [`MOMENT_BITS`] one bits. A moment
/// further off is reported at this distance instead, and reported again by
/// whichever work next looks at the controller, so nothing is lost: the tick
/// only ever wakes early.
const MOMENT_CAP: u64 = 0x0FFF_FFFF;

/// A [`Standing`] packed into one word, so that a reader that must not take
/// the controller's lock reads it whole, whatever a writer is doing.
///
/// The controller's standing is read at every safe point after an interrupt
/// is answered or a write is delivered, to know whether to arm a deadline.
/// Taking the controller's lock there would both block behind whoever holds
/// it and strand the work an interrupt left in the handoff, which is the one
/// thing that must not happen: until that work is drained the controller is
/// told the interrupt was consumed while its EHB stays set, and it raises no
/// more.
///
/// Each moment is packed as its distance from the moment it was published,
/// so the word stays whole and a reader recovers an absolute moment from the
/// time it is asking at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StandingWord(u64);

impl StandingWord {
    /// Bit 0: a sweep is needed. Bit 1: the watchdog has work to look at.
    const SWEEP: u64 = 1;
    const WATCH: u64 = 2;
    /// Bit 2: `timers` holds a moment. Bit 3: `emit` holds one. Each moment
    /// lies above its flag.
    const TIMERS: u64 = 4;
    const EMIT: u64 = 8;
    const TIMERS_AT: u32 = 4;
    const EMIT_AT: u32 = Self::TIMERS_AT + MOMENT_BITS;

    /// `standing`, read at `now`, as a word.
    fn pack(standing: Standing, now: Nanos) -> Self {
        let mut word = Self::default();
        word.0 |= Self::SWEEP * u64::from(standing.sweep);
        word.0 |= Self::WATCH * u64::from(standing.watch);
        word.0 |= Self::place(Self::TIMERS, Self::TIMERS_AT, standing.timers, now);
        word.0 |= Self::place(Self::EMIT, Self::EMIT_AT, standing.emit, now);
        word
    }

    /// The word as a [`Standing`], its moments taken from `now`.
    fn unpack(self, now: Nanos) -> Standing {
        Standing {
            sweep: self.0 & Self::SWEEP != 0,
            watch: self.0 & Self::WATCH != 0,
            timers: self.recover(Self::TIMERS, Self::TIMERS_AT, now),
            emit: self.recover(Self::EMIT, Self::EMIT_AT, now),
        }
    }

    /// `moment` in its place, its flag set if it is one and it fits.
    fn place(flag: u64, at: u32, moment: Option<Nanos>, now: Nanos) -> u64 {
        let Some(moment) = moment else {
            return 0;
        };
        let ahead = moment.saturating_sub(now).min(MOMENT_CAP);
        flag | ahead.checked_shl(at).unwrap_or(0)
    }

    /// The moment `flag` and `at` hold, taken from `now`.
    fn recover(self, flag: u64, at: u32, now: Nanos) -> Option<Nanos> {
        (self.0 & flag != 0)
            .then(|| now.saturating_add(self.0.checked_shr(at).unwrap_or(0) & MOMENT_CAP))
    }
}

/// What every processor reads of a controller without its lock.
#[derive(Debug)]
pub(crate) struct Shared {
    /// The phase.
    phase: AtomicU8,
    /// Whether the controller was let go: its registers are somewhere the
    /// layer no longer reaches, and nothing of it is touched or answered.
    detached: AtomicBool,
    /// For each slot, the Device Context Indices whose doorbell the layer
    /// must see: bit `n` for DCI `n`.
    fast: [AtomicU32; SLOTS],
    /// What happened.
    census: Census,
    /// The guest's MSI-X table.
    table: MsixTable,
    /// The last things that happened.
    journal: Journal,
    /// The interrupters whose message waits for a mask to lift.
    held: Held,
    /// The routes the table's messages are entered in, once there are any.
    routes: Once<Binding>,
    /// When the layer next looks whether a mask holding a message back is
    /// lifted.
    held_check: AtomicU64,
    /// The registry the controller's mice are kept in, once there is one.
    herd: Once<Herd>,
    /// What the controller stands in need of, as of `standing_at`, for
    /// readers that must not take the lock (see [`StandingWord`]).
    standing: AtomicU64,
    /// When the standing above was published.
    standing_at: AtomicU64,
}

/// The routes a controller's messages are entered in, and the number it is
/// known by there. Withdrawn when the controller goes.
#[derive(Debug)]
struct Binding {
    /// The routes.
    routes: Arc<Routes>,
    /// The controller's number.
    controller: u16,
}

impl Drop for Binding {
    fn drop(&mut self) {
        self.routes.withdraw_controller(self.controller);
    }
}

impl Shared {
    /// A controller of `interrupters` interrupters just taken over.
    fn new(interrupters: usize) -> Self {
        Self {
            phase: AtomicU8::new(Phase::Attached as u8),
            detached: AtomicBool::new(false),
            fast: [const { AtomicU32::new(0) }; SLOTS],
            census: Census::default(),
            table: MsixTable::new(interrupters),
            journal: Journal::new(),
            held: Held::default(),
            routes: Once::new(),
            held_check: AtomicU64::new(0),
            herd: Once::new(),
            standing: AtomicU64::new(0),
            standing_at: AtomicU64::new(0),
        }
    }

    /// The phase.
    pub(crate) fn phase(&self) -> Phase {
        let value = usize::from(self.phase.load(Ordering::Acquire));
        Phase::ALL.get(value).copied().unwrap_or(Phase::FailStopped)
    }

    /// Whether the controller was let go.
    pub(crate) fn detached(&self) -> bool {
        self.detached.load(Ordering::Acquire)
    }

    /// Lets the controller go: the guest's accesses and its interrupts are no
    /// longer the layer's, and its routes are withdrawn.
    pub(crate) fn detach(&self) {
        self.detached.store(true, Ordering::Release);
        self.watch_none();
        if let Some(binding) = self.routes.get() {
            binding.routes.withdraw_controller(binding.controller);
        }
    }

    /// Publishes `phase`.
    pub(crate) fn set_phase(&self, phase: Phase) {
        self.phase.store(phase as u8, Ordering::Release);
    }

    /// Whether the layer must see a ring of doorbell `slot` for `target`.
    fn slow(&self, slot: u8, target: u8) -> bool {
        let bit = 1_u32.checked_shl(u32::from(target)).unwrap_or(0);
        self.fast
            .get(usize::from(slot))
            .is_some_and(|dcis| dcis.load(Ordering::Acquire) / bit.max(1) % 2 == 1 && bit != 0)
    }

    /// Makes the layer see, or not, the rings of doorbell `slot` for `dci`.
    pub(crate) fn watch(&self, slot: u8, dci: u8, watched: bool) {
        let bit = 1_u32.checked_shl(u32::from(dci)).unwrap_or(0);
        if let Some(dcis) = self.fast.get(usize::from(slot)) {
            if watched {
                dcis.fetch_or(bit, Ordering::Release);
            } else {
                dcis.fetch_and(!bit, Ordering::Release);
            }
        }
    }

    /// Lets every doorbell through.
    pub(crate) fn watch_none(&self) {
        for dcis in &self.fast {
            dcis.store(0, Ordering::Release);
        }
    }

    /// Whether no doorbell is watched.
    pub(crate) fn watches_none(&self) -> bool {
        self.fast
            .iter()
            .all(|dcis| dcis.load(Ordering::Acquire) == 0)
    }

    /// What happened.
    pub(crate) const fn census(&self) -> &Census {
        &self.census
    }

    /// Publishes what the controller stands in need of, as of `now`.
    fn publish_standing(&self, standing: Standing, now: Nanos) {
        // Writers hold the state lock, but sample their time before taking
        // it. Keep publication stamps monotonic even if those calls acquired
        // the lock in reverse order: an older stamp with a newer word must
        // reconstruct an earlier deadline, never a later one.
        let now = now.max(self.standing_at.load(Ordering::Relaxed));
        self.standing
            .store(StandingWord::pack(standing, now).0, Ordering::Release);
        self.standing_at.store(now, Ordering::Release);
    }

    /// What the controller stood in need of when the standing was last
    /// published.
    ///
    /// Reading the stamp first acquires the word published before it. The
    /// word may be newer, but its publication stamp cannot be earlier: such
    /// a torn read reconstructs deadlines early. The tick then works the
    /// moments out again under the state lock.
    fn published_standing(&self) -> Standing {
        let at = self.standing_at.load(Ordering::Acquire);
        let word = StandingWord(self.standing.load(Ordering::Acquire));
        word.unpack(at)
    }

    /// The first moment the layer owes anything at that no work on the state
    /// publishes: a message a mask holds back, which the layer looks at again
    /// on its own account.
    fn held_moment(&self) -> Option<Nanos> {
        self.held
            .any()
            .then(|| self.held_check.load(Ordering::Acquire))
    }

    /// Notes that, at `at`, `kind` happened to `a`, with `value`.
    pub(crate) fn note(&self, at: Nanos, kind: Kind, a: u32, value: u64) {
        self.journal.note(at, kind, a, value);
    }
}

/// What one entry into the layer works with besides the shadow state.
pub(crate) struct Cx<'a, G> {
    /// The controller's registers.
    pub(crate) hc: &'a dyn Registers,
    /// Its configuration space.
    pub(crate) config: &'a dyn ConfigAccess,
    /// Guest memory, as the controller reaches it.
    pub(crate) guest: &'a G,
    /// The time.
    pub(crate) now: Nanos,
    /// What every processor reads of the controller.
    pub(crate) shared: &'a Shared,
}

/// The interrupters whose interrupt is due once the lock is released.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Owed {
    /// One bit per interrupter, 64 to an element.
    bits: [u64; 16],
}

impl Owed {
    /// Interrupter `index`'s interrupt is due.
    pub(crate) fn set(&mut self, index: u16) {
        let (word, bit) = (usize::from(index / 64), u32::from(index % 64));
        if let Some(word) = self.bits.get_mut(word) {
            *word |= 1_u64.checked_shl(bit).unwrap_or(0);
        }
    }

    /// What the interrupters owe whose bits `words` hold.
    pub(crate) const fn from_words(bits: [u64; 16]) -> Self {
        Self { bits }
    }

    /// Whether nothing is owed.
    fn is_empty(&self) -> bool {
        self.bits.iter().all(|word| *word == 0)
    }

    /// Whether interrupter `index`'s interrupt is due.
    fn contains(&self, index: u16) -> bool {
        let (word, bit) = (usize::from(index / 64), u32::from(index % 64));
        self.bits
            .get(word)
            .is_some_and(|word| word / 1_u64.checked_shl(bit).unwrap_or(1) % 2 == 1)
    }

    /// Interrupter `index`'s interrupt is no longer due.
    fn clear(&mut self, index: u16) {
        if self.contains(index) {
            let (word, bit) = (usize::from(index / 64), u32::from(index % 64));
            if let Some(word) = self.bits.get_mut(word) {
                *word -= 1_u64.checked_shl(bit).unwrap_or(0);
            }
        }
    }

    /// Adds what `other` owes.
    fn merge(&mut self, other: Self) {
        for (mine, theirs) in self.bits.iter_mut().zip(other.bits) {
            *mine |= theirs;
        }
    }

    /// Every interrupter owed, in order.
    fn each(self) -> impl Iterator<Item = u16> {
        (0..1024_u16).filter(move |index| {
            let (word, bit) = (usize::from(index / 64), u32::from(index % 64));
            self.bits[word] / 1_u64.checked_shl(bit).unwrap_or(1) % 2 == 1
        })
    }
}

/// The registers the guest has written that the controller does not hold as
/// the guest wrote them, or that the layer must remember.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Virtual {
    /// USBCMD as the guest last wrote it.
    pub(crate) usbcmd: UsbCommand,
    /// The guest's EINT and the SRE latched when a restore is refused.
    pub(crate) status: UsbStatusImage,
    /// Whether the guest sees Host Controller Error, the layer having stopped
    /// the controller.
    pub(crate) failed: bool,
    /// CRCR as the guest last wrote it.
    pub(crate) crcr: u64,
    /// CRCR's halves.
    pub(crate) crcr_pair: Pair,
    /// Whether the guest wrote CRCR's pointer since the controller was taken
    /// over or reset.
    pub(crate) crcr_written: bool,
    /// DCBAAP as the guest last wrote it.
    pub(crate) dcbaap: u64,
    /// DCBAAP's halves.
    pub(crate) dcbaap_pair: Pair,
    /// CONFIG's Max Device Slots Enabled.
    pub(crate) slots_enabled: u8,
}

/// The shadow state of one controller, behind its lock.
pub(crate) struct State<A: Arena> {
    /// The phase, as published in [`Shared`].
    pub(crate) phase: Phase,
    /// Where the register sets lie and how many there are.
    pub(crate) geometry: Geometry,
    /// The log base 2 of the largest Event Ring Segment Table the controller
    /// takes (HCSPARAMS2 ERST Max).
    pub(crate) erst_max: u8,
    /// Memory of the layer's own.
    pub(crate) arena: A,
    /// The virtual registers.
    pub(crate) virt: Virtual,
    /// The command ring the controller runs, once the guest gave one.
    pub(crate) commands: Option<CommandShadow<A::Memory>>,
    /// The Device Context Base Address Array the controller reads, once the
    /// guest gave one.
    pub(crate) dcbaa: Option<A::Memory>,
    /// The device slots, slot `n` at index `n - 1`.
    pub(crate) slots: Box<[Slot<A::Memory>]>,
    /// Control-transfer snapshots shared by all slots.
    pub(crate) controls: Box<control::Transfers>,
    /// The interrupters.
    pub(crate) interrupters: Box<[Interrupter<A::Memory>]>,
    /// How the controller signals its interrupts.
    pub(crate) signalling: Signalling,
    /// The configuration space as last read.
    pub(crate) baseline: ConfigSnapshot,
    /// Interrupts due once the lock is released.
    pub(crate) owed: Owed,
    /// Where report descriptors are parsed.
    pub(crate) scratch: Box<ReportDescriptor>,
    /// Where the data of control transfers is read to.
    pub(crate) data: Box<[u8]>,
    /// Commands placed, by number, for the memory their completion frees.
    pub(crate) next_command: u64,
    /// The mice whose endpoints the layer takes over.
    pub(crate) mice: Box<Mice<A::Memory>>,
    /// Events the layer made, by interrupter, that wait for room in the
    /// guest's rings.
    pub(crate) made: heapless::Vec<(u16, Trb), MADE>,
}

/// Bytes of the data of a control transfer the layer reads at most.
pub(crate) const CONTROL_DATA: usize = 4096;

impl<A: Arena> State<A> {
    /// The shadow state of a controller of `geometry` just taken over, whose
    /// halted registers read as `snapshot`.
    pub(crate) fn new(
        geometry: Geometry,
        erst_max: u8,
        arena: A,
        snapshot: &Snapshot,
        baseline: ConfigSnapshot,
    ) -> Self {
        let interrupters = (0..geometry.max_interrupters)
            .map(|index| {
                Interrupter::new(
                    snapshot
                        .interrupters
                        .get(usize::from(index))
                        .copied()
                        .unwrap_or_default(),
                )
            })
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let slots = (0..geometry.max_slots)
            .map(|_| Slot::new())
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Self {
            phase: Phase::Attached,
            geometry,
            erst_max,
            arena,
            virt: Virtual {
                usbcmd: snapshot.usbcmd,
                dcbaap: snapshot.dcbaap,
                slots_enabled: snapshot.config.max_device_slots_enabled(),
                ..Virtual::default()
            },
            commands: None,
            dcbaa: None,
            slots,
            controls: control::Transfers::new(),
            interrupters,
            signalling: baseline.signalling,
            baseline,
            owed: Owed::default(),
            scratch: Box::default(),
            data: alloc::vec![0; CONTROL_DATA].into_boxed_slice(),
            next_command: 0,
            mice: Box::new(Mice::new()),
            made: heapless::Vec::new(),
        }
    }

    /// Moves the controller to `phase`.
    pub(crate) fn set_phase<G>(&mut self, cx: &Cx<'_, G>, phase: Phase) {
        self.phase = phase;
        self.time_command_head(cx.now);
        cx.shared.set_phase(phase);
    }

    /// Whether the controller's rings are the layer's: what it does is
    /// shadowed.
    pub(crate) const fn shadowing(&self) -> bool {
        !matches!(self.phase, Phase::Legacy | Phase::FailStopped)
    }

    /// The guest reads `register`; `None` if the read is the controller's.
    fn read<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, register: Register) -> Option<u64> {
        if self.phase == Phase::Legacy {
            return None;
        }
        match register {
            Register::UsbStatus => Some(u64::from(self.read_usbsts(cx))),
            Register::CommandRing(half) => Some(part(self.read_crcr(), half)),
            Register::DeviceContextBase(half) => Some(part(self.virt.dcbaap, half)),
            Register::Interrupter(index, register) => {
                Some(self.read_interrupter(cx, index, register))
            }
            Register::Doorbell(_) => Some(0),
            Register::UsbCommand | Register::Config | Register::Forwarded => None,
        }
    }

    /// The guest writes `value` to `register`.
    fn write<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, register: Register, value: u64) -> Commit {
        cx.shared.note(cx.now, Kind::Write, register.code(), value);
        if let Register::UsbCommand = register {
            return self.write_usbcmd(cx, UsbCommand::from_bits(low(value)));
        }
        match self.phase {
            Phase::Legacy => return Commit::Hardware,
            // The controller is stopped, and the guest is to reset it.
            Phase::FailStopped => return Commit::Done,
            Phase::Attached => self.set_phase(cx, Phase::Configuring),
            _ => {}
        }
        match register {
            Register::UsbStatus => {
                let written = UsbStatusClear::from_bits(low(value));
                if written.event_interrupt() {
                    self.virt.status.set_event_interrupt(false);
                }
                if written.save_restore_error() {
                    self.virt.status.set_save_restore_error(false);
                }
                // The controller's EINT is the layer's business alone.
                cx.hc.clear_usbsts(written.with_event_interrupt(false));
                Commit::Done
            }
            Register::CommandRing(half) => {
                self.write_crcr(cx, half, value);
                Commit::Done
            }
            Register::DeviceContextBase(half) => {
                self.write_dcbaap(cx, half, value);
                Commit::Done
            }
            Register::Config => {
                self.virt.slots_enabled = Config::from_bits(low(value)).max_device_slots_enabled();
                Commit::Hardware
            }
            Register::Interrupter(index, register) => {
                self.write_interrupter(cx, index, register, value);
                Commit::Done
            }
            Register::Doorbell(0) => {
                // Targets other than the command ring are reserved (xHCI
                // §5.6) and reach the controller as they are.
                if Doorbell::from_bits(low(value)).db_target() == 0 {
                    self.ring_commands(cx);
                    Commit::Done
                } else {
                    Commit::Hardware
                }
            }
            Register::Doorbell(slot) => {
                self.ring_endpoint(cx, slot, Doorbell::from_bits(low(value)))
            }
            Register::UsbCommand | Register::Forwarded => Commit::Hardware,
        }
    }

    /// USBSTS as the guest reads it: the controller's, but for EINT, which is
    /// the guest's own, SRE, which a refused restore sets, and HCE and HCH,
    /// which a fail-stop sets. Events the shadow rings hold are taken first,
    /// so that EINT is current.
    fn read_usbsts<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) -> u32 {
        self.pump_all(cx);
        self.observe_halt(cx);
        let mut image = UsbStatusImage::from_bits(cx.hc.usbsts().into_bits())
            .with_event_interrupt(self.virt.status.event_interrupt());
        image = image.with_save_restore_error(
            image.save_restore_error() || self.virt.status.save_restore_error(),
        );
        if self.virt.failed {
            image = image.with_halted(true).with_host_controller_error(true);
        }
        image.into_bits()
    }

    /// The guest writes USBCMD.
    fn write_usbcmd<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, written: UsbCommand) -> Commit {
        let before = self.virt.usbcmd;
        self.virt.usbcmd = written;
        self.check_config(cx);
        if written.host_controller_reset() || written.light_host_controller_reset() {
            cx.hc
                .set_usbcmd(written.with_controller_restore_state(false));
            self.reset(cx);
            return Commit::Done;
        }
        match self.phase {
            Phase::Legacy => return Commit::Hardware,
            Phase::FailStopped => return Commit::Done,
            _ => {}
        }
        let restore = written.controller_restore_state();
        if (written.controller_save_state() || restore) && cx.hc.usbsts().hc_halted() {
            if written.controller_save_state() && !written.run_stop() {
                self.virt.status.set_save_restore_error(false);
            }
            if restore && !written.run_stop() {
                // Rewriting guest ring registers can replace the private
                // rings. Hardware must not restore their saved cursors into
                // that new state; SRE directs the driver to reset instead.
                self.virt.status.set_save_restore_error(true);
            }
        }
        if written.run_stop() && !before.run_stop() {
            return self.start(cx, written.with_controller_restore_state(false));
        }
        if !written.run_stop() && before.run_stop() && self.phase == Phase::Running {
            self.set_phase(cx, Phase::Halting);
            // The devices of emulated endpoints are stopped before the
            // controller is: the guest's halt finds nothing of the layer's
            // busy.
            self.drive_mice(cx);
        }
        if written.interrupter_enable() && !before.interrupter_enable() {
            for index in 0..self.interrupters.len() {
                self.maybe_interrupt(cx, index);
            }
        }
        if restore {
            cx.hc
                .set_usbcmd(written.with_controller_restore_state(false));
            return Commit::Done;
        }
        Commit::Hardware
    }

    /// The guest sets Run/Stop: the shadow is made complete and the
    /// controller started, or, if the guest never gave the layer its command
    /// ring, the controller is handed back to it as it is.
    fn start<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, written: UsbCommand) -> Commit {
        if !self.virt.crcr_written {
            self.enter_legacy(cx);
            cx.hc.set_usbcmd(written);
            return Commit::Done;
        }
        self.reconcile(cx);
        if self.phase == Phase::FailStopped {
            return Commit::Done;
        }
        if let Some(commands) = &mut self.commands {
            commands.ring.started();
        }
        cx.hc.set_usbcmd(written);
        self.set_phase(cx, Phase::Running);
        self.mice.look();
        self.drive_mice(cx);
        // Stops of the layer's own the halt came before wait in its ring.
        let hidden = self.commands.as_ref().is_some_and(|commands| {
            commands
                .ring
                .pending()
                .any(|tag| matches!(tag, commands::Tag::Mouse(_)))
        });
        if hidden {
            self.pump_commands(cx);
        }

        // Commands the guest queued before it started the controller wait for
        // its doorbell, as the controller's own would.
        Commit::Done
    }

    /// Notices that a halting controller halted, from its registers.
    pub(crate) fn observe_halt<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) {
        match self.phase {
            Phase::Running if !cx.hc.usbcmd().run_stop() => {
                // The controller cleared Run/Stop itself: a Host System Error
                // (xHCI §5.4.2).
                self.set_phase(cx, Phase::Halting);
                self.observe_halt(cx);
            }
            Phase::Halting if cx.hc.usbsts().hc_halted() => self.halted(cx),
            Phase::Resetting if !cx.hc.usbsts().controller_not_ready() => {
                let command = cx.hc.usbcmd();
                if !command.host_controller_reset() && !command.light_host_controller_reset() {
                    self.reset_done(cx);
                }
            }
            _ => {}
        }
    }

    /// Lets the time pass as `duties` say: the configuration space looked at
    /// again and a controller that halted noticed, events the shadow rings
    /// hold taken, and what falls due at a moment done — interrupts whose
    /// moderation expired delivered, copies waiting for the controller made,
    /// and hidden command work that takes too long recovered.
    fn tick<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, duties: Duties) {
        if self.phase == Phase::FailStopped {
            return;
        }
        if duties.contains(Duties::WATCHDOG) {
            self.check_config(cx);
            self.observe_halt(cx);
        }
        if duties.contains(Duties::SWEEP) {
            self.pump_all(cx);
        }
        if self.phase == Phase::FailStopped {
            return;
        }
        if duties.contains(Duties::EMIT) {
            self.serve_mice(cx);
        }
        self.look_for_mice(cx);
        if !duties.contains(Duties::TIMERS) {
            return;
        }
        self.copy_deferred(cx, true);
        self.time_commands(cx);
        self.time_mice(cx);
        if self.phase == Phase::FailStopped {
            return;
        }
        for index in 0..self.interrupters.len() {
            self.maybe_interrupt(cx, index);
        }
        // Messages a mask held back are made once nothing masks the function:
        // that mask is in configuration space, where nothing tells the layer
        // when it lifts.
        if cx.shared.held.any() && cx.now >= cx.shared.held_check.load(Ordering::Acquire) {
            if cx.config.snapshot().message_open() {
                self.owed.merge(Owed::from_words(cx.shared.held.take_all()));
            } else {
                cx.shared
                    .held_check
                    .store(cx.now + HELD_POLL, Ordering::Release);
            }
        }
    }

    /// What the controller stands in need of from the passing of time at
    /// `now`, published as it is worked out so that a reader that must not
    /// take the lock has it.
    fn standing(&self, shared: &Shared, registers: &impl Registers, now: Nanos) -> Standing {
        if self.phase == Phase::FailStopped {
            let standing = Standing::default();
            shared.publish_standing(standing, now);
            return standing;
        }
        // A shadow ring holding events while the controller's EHB is set has
        // no interrupt of the guest's coming to fetch them: the controller
        // raises no more for that interrupter until EHB is cleared. Its
        // interrupt may have been raised for events the layer had already
        // moved, or consumed at an arrival that found nothing to move, and
        // time then has to look: a driver with nothing to do never touches
        // the controller again.
        let asserted = |index: usize| {
            u16::try_from(index)
                .ok()
                .and_then(InterrupterTarget::new)
                .and_then(|index| registers.erdp(index).ok())
                .is_some_and(|erdp| erdp.event_handler_busy())
        };
        let standing = Standing {
            sweep: matches!(self.phase, Phase::Running | Phase::Halting)
                && (0..self.interrupters.len())
                    .any(|index| self.unserved(shared, index) || asserted(index)),
            watch: matches!(
                self.phase,
                Phase::Configuring | Phase::Running | Phase::Halting | Phase::Resetting
            ),
            timers: self
                .interrupters
                .iter()
                .filter_map(|interrupter| interrupter.deadline(&self.virt))
                .chain(self.command_deadline())
                .chain(self.deferred_deadline())
                .chain(self.mice.deadline())
                .chain(shared.held_moment())
                .min(),
            emit: self.mice_moment(shared.herd.get()),
        };
        shared.publish_standing(standing, now);
        standing
    }

    /// Whether interrupter `index` has a ring of events that no interrupt of
    /// the guest's will fetch: it is not enabled, the function does not signal
    /// by MSI-X, or its message is masked.
    fn unserved(&self, shared: &Shared, index: usize) -> bool {
        let Some(interrupter) = self.interrupters.get(index) else {
            return false;
        };
        let message = u16::try_from(index)
            .ok()
            .and_then(|index| shared.table.message(index));
        interrupter.has_shadow()
            && !(interrupter.interrupts_enabled()
                && self.virt.usbcmd.interrupter_enable()
                && self.signalling == Signalling::MsiX
                && message.is_some_and(|(_, masked)| !masked))
    }

    /// Stops the controller because what the layer knows of it is lost: the
    /// guest sees Host Controller Error and is to reset it (xHCI §4.24.1).
    #[track_caller]
    pub(crate) fn fail_stop<G>(&mut self, cx: &Cx<'_, G>) {
        if self.phase == Phase::FailStopped {
            return;
        }
        cx.shared.note(
            cx.now,
            Kind::FailStop,
            core::panic::Location::caller().line(),
            0,
        );
        Census::count(&cx.shared.census.fail_stops);
        log::warn!("xhci: the controller is stopped, its state being inconsistent");
        cx.hc.set_usbcmd(cx.hc.usbcmd().with_run_stop(false));
        self.virt.failed = true;
        self.owed = Owed::default();
        cx.shared.held.clear();
        cx.shared.watch_none();
        self.set_phase(cx, Phase::FailStopped);
    }

    /// Reads the configuration space again and acts on what changed.
    fn check_config<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) {
        use crate::config::Change;
        let now = cx.config.snapshot();
        let change = self.baseline.change(&now);
        if change == Change::Unchanged {
            return;
        }
        Census::count(&cx.shared.census.config_changes);
        cx.shared.note(cx.now, Kind::Config, change as u32, now.bar);
        self.baseline = now;
        self.signalling = now.signalling;
        match change {
            // The registers moved: accesses no longer reach the layer, and the
            // address they were at may be another device's now. The guest
            // drives the controller where it put it, and resets it before it
            // starts it again, as it must after moving it.
            Change::Moved => {
                Census::count(&cx.shared.census.detached);
                log::warn!("xhci: a controller's registers moved; the layer lets it go");
                cx.shared.detach();
                self.set_phase(cx, Phase::Legacy);
            }
            // The controller can no longer reach memory while it runs. One
            // that is halted reaches none, and a driver that switches bus
            // mastering off has halted it.
            Change::Unreachable if matches!(self.phase, Phase::Running | Phase::Halting) => {
                Census::count(&cx.shared.census.lost_mastery);
                self.fail_stop(cx);
            }
            // The function lost its state: everything the layer held of it is
            // gone with it.
            Change::PowerLost => {
                Census::count(&cx.shared.census.power_lost);
                self.reset(cx);
            }
            Change::Signalling if now.signalling != Signalling::MsiX => log::warn!(
                "xhci: the controller signals by {:?}, which is not supported: the guest is \
                 given the interrupts the controller raises, and no others",
                now.signalling
            ),
            Change::Unchanged | Change::Signalling | Change::Unreachable => {}
        }
    }
}

/// What a halted controller's registers hold when it is taken over: what a
/// guest reading them before it programs anything would see.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Snapshot {
    /// USBCMD.
    pub(crate) usbcmd: UsbCommand,
    /// DCBAAP.
    pub(crate) dcbaap: u64,
    /// CONFIG.
    pub(crate) config: Config,
    /// Each interrupter's registers, as far as the controller has them.
    pub(crate) interrupters: [events::Registers; SNAPSHOT_INTERRUPTERS],
}

/// Interrupters whose registers a snapshot holds; any further ones read as
/// they do after a reset.
pub(crate) const SNAPSHOT_INTERRUPTERS: usize = 32;

/// How long a message that a mask holds back waits before the layer looks
/// again whether the mask is lifted.
const HELD_POLL: Nanos = 1_000_000;

/// A controller taken over, as an interrupt that arrived asks about it.
pub struct Bound<'a, R, A: Arena, C, D, G> {
    /// The controller.
    controller: &'a Controller<R, A, C, D>,
    /// The guest's memory.
    guest: &'a G,
}

impl<R: Registers, A: Arena, C: ConfigAccess, D: Deliver, G: DmaSpace> Candidate
    for Bound<'_, R, A, C, D, G>
{
    fn asserted(&self, interrupter: u16) -> bool {
        InterrupterTarget::new(interrupter)
            .and_then(|index| self.controller.registers.erdp(index).ok())
            .is_some_and(|erdp| erdp.event_handler_busy())
    }

    fn arrive(&self, interrupter: u16, now: Nanos) -> Arrival {
        InterrupterTarget::new(interrupter).map_or_else(Arrival::default, |index| {
            self.controller.arrived(self.guest, index, now)
        })
    }

    fn gate_open(&self) -> bool {
        self.controller.config.snapshot().message_open()
    }
}

/// A controller taken over.
///
/// `R` reaches its registers, `A` is memory of the layer's own it reaches, `C`
/// its configuration space, and `D` where the guest's interrupts go.
pub struct Controller<R, A: Arena, C, D> {
    /// The controller's registers.
    registers: R,
    /// Its configuration space.
    config: C,
    /// Where the guest's interrupts go.
    deliver: D,
    /// What every processor reads of it without its lock.
    shared: Shared,
    /// Work an interrupt left for the holder of the lock: interrupters whose
    /// shadow ring to take events from, bit 63 standing for all from 63 on.
    handoff: Handoff,
    /// The shadow state.
    state: IrqLock<State<A>>,
}

impl<R: Registers, A: Arena, C: ConfigAccess, D: Deliver> Controller<R, A, C, D> {
    /// A controller of `registers` with the shadow state `state`.
    pub(crate) fn assemble(registers: R, config: C, deliver: D, state: State<A>) -> Self {
        Self {
            registers,
            config,
            deliver,
            shared: Shared::new(usize::from(state.geometry.max_interrupters)),
            handoff: Handoff::new(),
            state: IrqLock::new(state),
        }
    }

    /// The controller's registers.
    pub const fn registers(&self) -> &R {
        &self.registers
    }

    /// Where the controller is in its life.
    pub fn phase(&self) -> Phase {
        self.shared.phase()
    }

    /// What happened to it.
    pub const fn census(&self) -> &Census {
        &self.shared.census
    }

    /// Whether the controller was let go: its registers moved.
    pub fn detached(&self) -> bool {
        self.shared.detached()
    }

    /// The guest reads `width` bytes at `offset` into the BAR, its memory
    /// being `guest`, at `now`. Returns what it reads, or `None` if the read
    /// is the controller's own.
    pub fn read(
        &self,
        guest: &impl DmaSpace,
        offset: u64,
        width: Width,
        now: Nanos,
    ) -> Option<u64> {
        let register = Register::decode(self.registers.geometry(), offset, width);
        if register == Register::Forwarded || self.phase() == Phase::Legacy {
            return None;
        }
        self.locked(guest, now, |state, cx| state.read(cx, register))
    }

    /// The guest writes the low `width` bytes of `value` at `offset` into the
    /// BAR, its memory being `guest`, at `now`. Returns whether the write is
    /// then made to the controller as it is.
    pub fn write(
        &self,
        guest: &impl DmaSpace,
        offset: u64,
        width: Width,
        value: u64,
        now: Nanos,
    ) -> Commit {
        let register = Register::decode(self.registers.geometry(), offset, width);
        match register {
            Register::Forwarded => return Commit::Hardware,
            // A doorbell the layer need not see goes straight through.
            Register::Doorbell(slot)
                if slot != 0
                    && !self
                        .shared
                        .slow(slot, Doorbell::from_bits(low(value)).db_target()) =>
            {
                return Commit::Hardware;
            }
            Register::UsbCommand => {}
            _ if self.phase() == Phase::Legacy => return Commit::Hardware,
            _ => {}
        }
        self.locked(guest, now, |state, cx| state.write(cx, register, value))
    }

    /// The controller raised interrupter `interrupter`'s interrupt: its
    /// shadow ring is to be read, from a context that must not wait.
    pub fn arrived(
        &self,
        guest: &impl DmaSpace,
        interrupter: InterrupterTarget,
        now: Nanos,
    ) -> Arrival {
        if self.shared.detached() {
            return Arrival::default();
        }
        let bit = 1_u64
            .checked_shl(u32::from(interrupter.get().min(63)))
            .unwrap_or(0);
        let cx = self.cx(guest, now);
        let mut owed = Owed::default();
        let mut ran = false;
        self.state.signal(&self.handoff, bit, |state, bits| {
            ran = true;
            state.pump_signalled(&cx, bits);
            owed.merge(core::mem::take(&mut state.owed));
            // The events this moved, and the work it left for a holder of the
            // lock, may be all that says a sweep is wanted: nothing else looks
            // at the state between this and the next safe point, so the
            // standing is published here too.
            state.standing(&self.shared, &self.registers, now);
        });
        // The arrival is the interrupt the interrupter's events are due, if
        // they are: the guest is given it, and no other is made.
        let carried = ran && owed.contains(interrupter.get());
        self.shared.note(
            now,
            Kind::Arrival,
            u32::from(interrupter.get()),
            u64::from(carried) + 2 * u64::from(!ran) + 4 * u64::from(self.shadowed()),
        );
        owed.clear(interrupter.get());
        self.deliver_owed(owed, now);
        Arrival {
            carried,
            contended: !ran,
            shadowed: self.shadowed(),
        }
    }

    /// Whether the controller's events are shadowed.
    fn shadowed(&self) -> bool {
        matches!(self.phase(), Phase::Running | Phase::Halting)
    }

    /// The last things that happened to the controller, the oldest first.
    pub fn journal(&self) -> heapless::Vec<journal::Entry, { journal::JOURNAL }> {
        self.shared.journal.entries()
    }

    /// The guest writes the `width` bytes of `value` at `offset` into the
    /// MSI-X table. The write reaches the function as it is.
    pub fn msix_write(&self, offset: u64, width: Width, value: u64, now: Nanos) -> Commit {
        let Some(written) = self.shared.table.write(offset, width, value) else {
            return Commit::Hardware;
        };
        self.program_route(written.interrupter);
        if written.unmasked && self.shared.held.take(written.interrupter) {
            let mut owed = Owed::default();
            owed.set(written.interrupter);
            self.deliver_owed(owed, now);
        }
        // The sweep the standing reports is worked out from the mask this
        // wrote: the standing is published again, so that a reader that must
        // not take the lock arms for the sweep the mask now calls for.
        self.republish_standing(now);
        Commit::Hardware
    }

    /// Enters the controller's messages in `routes` as controller `controller`,
    /// and keeps them there as the guest changes its table.
    pub fn bind_routes(&self, routes: Arc<Routes>, controller: u16) {
        self.shared
            .routes
            .call_once(|| Binding { routes, controller });
        for index in 0..self.shared.table.len() {
            self.program_route(index);
        }
    }

    /// Makes interrupter `index`'s route what its table entry says.
    fn program_route(&self, index: u16) {
        if self.shared.detached() {
            return;
        }
        if let Some(binding) = self.shared.routes.get() {
            let message = self
                .shared
                .table
                .message(index)
                .and_then(|(message, masked)| (!masked).then_some(message));
            binding.routes.program(binding.controller, index, message);
        }
    }

    /// Keeps the controller's mice in `registry`, as controller `controller`:
    /// from now on the layer takes the endpoints of mice over.
    pub fn bind_mice(&self, registry: Arc<Registry>, controller: u16) {
        self.shared.herd.call_once(|| Herd {
            registry,
            controller,
        });
    }

    /// This controller as an interrupt that arrived asks about it, its events
    /// being in `guest`'s memory.
    pub const fn bound<'a, G: DmaSpace>(&'a self, guest: &'a G) -> Bound<'a, R, A, C, D, G> {
        Bound {
            controller: self,
            guest,
        }
    }

    /// Time passes: what `duties` say is due at `now` is done. Answers
    /// whether events moved between the rings, and what the controller stands
    /// in need of now.
    pub fn tick(&self, guest: &impl DmaSpace, now: Nanos, duties: Duties) -> Outcome {
        if self.shared.detached() {
            return Outcome::default();
        }
        let before = self.shared.census.moved();
        self.locked(guest, now, |state, cx| state.tick(cx, duties));
        Outcome {
            moved: self.shared.census.moved() != before,
            standing: self.standing(now),
        }
    }

    /// Stops owned hardware when required deferred service cannot be
    /// scheduled. Does not reset or reclaim DMA memory, touch guest EOI
    /// state, or withdraw interrupts already delivered.
    pub(crate) fn fail_stop(&self, guest: &impl DmaSpace, now: Nanos) {
        if self.shared.detached() || self.phase() == Phase::Legacy {
            return;
        }
        self.locked(guest, now, |state, cx| {
            if state.shadowing() {
                state.fail_stop(cx);
            }
        });
    }

    /// What the controller stands in need of from the passing of time.
    ///
    /// Read without the controller's lock: this is asked at every safe point
    /// after an interrupt is answered or a write is delivered, to know
    /// whether to arm a deadline, and a holder of the lock may be unable to
    /// drain the work an interrupt left in the handoff while this waits. What
    /// the standing is worked out from changes only where it is published
    /// again: every path that works on the state, and
    /// [`Self::republish_standing`] where the interrupt table's masks or the
    /// mice's reports change. What is read here is at worst one work behind,
    /// and a read that tears across a publish wakes the tick early rather
    /// than late, each moment being kept as its distance from when the
    /// standing was published.
    pub fn standing(&self, now: Nanos) -> Standing {
        if self.shared.detached() || self.phase() == Phase::FailStopped {
            return Standing::default();
        }
        let mut standing = self.shared.published_standing();
        // A message a mask holds back is held outside the lock and may have
        // been held since the standing was published: fold its moment in
        // again here.
        standing.timers = standing
            .timers
            .into_iter()
            .chain(self.shared.held_moment())
            // Plain diagnostic guards cannot drain arrivals. Schedule an
            // entry through `locked` even if the guest treats the forwarded
            // arrival as spurious and never accesses a register.
            .chain(self.handoff.is_pending().then_some(now))
            .min();
        standing
    }

    /// Publishes the standing again at `now`: something it is worked out from
    /// changed where no work on the state was done — the masks of the
    /// interrupt table, or the reports a mouse was given in the registry.
    pub fn republish_standing(&self, now: Nanos) {
        self.state
            .lock()
            .standing(&self.shared, &self.registers, now);
    }

    /// When [`Self::tick`] next has something to do by itself, after `now`.
    pub fn next_deadline(&self, now: Nanos) -> Option<Nanos> {
        let standing = self.standing(now);
        standing.timers.into_iter().chain(standing.emit).min()
    }

    /// Whether every run of the layer's memory is free: once the controller
    /// was reset, nothing of it is still held.
    pub fn arena_idle(&self) -> bool {
        self.state.lock().arena.is_idle()
    }

    /// The interfaces of the device in slot `slot` that could be mice the
    /// layer takes over, from what the device said about itself.
    pub fn mouse_candidates(&self, slot: u8) -> heapless::Vec<MouseCandidate, 8> {
        self.state.lock().candidates(slot)
    }

    /// Whether no doorbell is watched.
    pub fn watches_no_doorbell(&self) -> bool {
        self.shared.watches_none()
    }

    /// Runs `work` on the shadow state, then the work interrupts left
    /// meanwhile, and delivers what is due.
    fn locked<T, G: DmaSpace>(
        &self,
        guest: &G,
        now: Nanos,
        work: impl FnOnce(&mut State<A>, &Cx<'_, G>) -> T,
    ) -> T {
        let cx = self.cx(guest, now);
        let mut first = Owed::default();
        let mut later = Owed::default();
        let result = self.state.run(
            &self.handoff,
            |state| {
                let result = work(state, &cx);
                first = core::mem::take(&mut state.owed);
                // What the work left the controller standing in need of is
                // published here, under the lock, so that a reader that must
                // not take it has the standing as it is rather than as it was.
                state.standing(&self.shared, &self.registers, now);
                result
            },
            |state, bits| {
                state.pump_signalled(&cx, bits);
                later.merge(core::mem::take(&mut state.owed));
                state.standing(&self.shared, &self.registers, now);
            },
        );
        first.merge(later);
        self.deliver_owed(first, now);
        result
    }

    /// What an entry into the layer works with.
    fn cx<'a, G>(&'a self, guest: &'a G, now: Nanos) -> Cx<'a, G> {
        Cx {
            hc: &self.registers,
            config: &self.config,
            guest,
            now,
            shared: &self.shared,
        }
    }

    /// Makes the interrupts `owed` says are due: the guest's message for each,
    /// unless the function is not signalling by MSI-X, which is not supported,
    /// or a mask holds the message back, in which case it waits for the mask
    /// to lift.
    fn deliver_owed(&self, owed: Owed, now: Nanos) {
        if owed.is_empty() {
            return;
        }
        // Read fresh: nothing tells the layer when the guest changes it.
        let function = self.config.snapshot();
        for index in owed.each() {
            let Some(target) = InterrupterTarget::new(index) else {
                continue;
            };
            if function.signalling != Signalling::MsiX {
                Census::count(&self.shared.census.unsupported);
                self.shared.note(now, Kind::Message, u32::from(index), 3);
                continue;
            }
            match self.shared.table.message(index) {
                Some((message, false)) if function.message_open() => {
                    Census::count(&self.shared.census.messages);
                    self.shared.note(now, Kind::Message, u32::from(index), 1);
                    self.deliver.message(target, message, now);
                }
                Some(_) => {
                    Census::count(&self.shared.census.held);
                    self.shared.note(now, Kind::Message, u32::from(index), 2);
                    self.shared
                        .held_check
                        .store(now + HELD_POLL, Ordering::Release);
                    self.shared.held.hold(index);
                }
                None => Census::count(&self.shared.census.unsupported),
            }
        }
    }

    /// Test hook: interrupter `interrupter`'s interrupt is due.
    #[cfg(test)]
    pub(crate) fn owe(&self, interrupter: u16, now: Nanos) {
        let mut owed = Owed::default();
        owed.set(interrupter);
        self.deliver_owed(owed, now);
    }

    /// Test hook: what `look` sees of the layer's memory.
    #[cfg(test)]
    pub(crate) fn with_arena<T>(&self, look: impl FnOnce(&A) -> T) -> T {
        look(&self.state.lock().arena)
    }

    /// Test hook: places `probes` commands of the layer's own, No Ops the
    /// guest never sees, among the guest's.
    #[cfg(test)]
    pub(crate) fn inject(&self, guest: &impl DmaSpace, now: Nanos, probes: usize) {
        self.locked(guest, now, |state, cx| state.inject(cx, probes));
    }
}

#[cfg(test)]
mod tests {
    //! Published deadlines, retained handoff, and controller fail-stop.

    use core::sync::atomic::Ordering;

    use super::{MOMENT_BITS, MOMENT_CAP, Shared, StandingWord};
    use crate::{
        iova::TestMemory,
        layout::InterrupterTarget,
        sim::{Shadowed, SimConfig},
        tick::{Cadence, Duties, Standing},
    };

    #[test]
    fn an_arrival_behind_a_plain_guard_is_scheduled_until_drained() {
        let host = Shadowed::new(&SimConfig::default());
        let controller = host.layer();
        let memory = TestMemory::new();
        let now = 1_000_000;
        let guard = controller.state.lock();
        let arrival = controller.arrived(&memory, InterrupterTarget::default(), now);
        assert!(arrival.contended);
        assert_eq!(controller.standing(now).timers, Some(now));
        drop(guard);
        let standing = controller.standing(now);
        let duties = Cadence::default().due(now, standing);
        assert!(duties.contains(Duties::TIMERS));
        controller.tick(&memory, now, duties);
        assert!(!controller.handoff.is_pending());
        assert_eq!(controller.standing(now).timers, None);
    }

    #[test]
    fn a_replenished_batch_is_scheduled_without_another_arrival_or_mmio_access() {
        let host = Shadowed::scheduled(&SimConfig::default());
        let controller = host.layer();
        let clock = host.clock().expect("a scheduled controller");
        let memory = TestMemory::new();
        let now = host.hc().now();
        let target = InterrupterTarget::default();
        let cx = controller.cx(&memory, now);
        assert_eq!(clock.deadline(), None);
        let mut batches = 0;
        controller.state.run(
            &controller.handoff,
            |_| {
                assert!(controller.arrived(&memory, target, now).contended);
            },
            |state, bits| {
                batches += 1;
                state.pump_signalled(&cx, bits);
                if batches <= 2 {
                    assert!(controller.arrived(&memory, target, now).contended);
                }
                state.standing(&controller.shared, &controller.registers, now);
            },
        );
        assert_eq!(batches, 1);
        assert!(controller.handoff.is_pending());
        assert_eq!(controller.standing(now).timers, Some(now));
        assert!(clock.take_ticks().is_empty());

        // The same activity notification and safe point as the machine uses
        // must start an idle scheduler and drain the retained handoff.
        host.keep_time(now);
        assert_eq!(clock.take_ticks(), [(now, Duties::TIMERS)]);
        assert!(!controller.handoff.is_pending());
        assert_eq!(controller.standing(now).timers, None);
        assert_eq!(clock.deadline(), None);
    }

    #[test]
    fn an_unarmable_retained_handoff_fail_stops_and_stops_demanding_ticks() {
        let host = Shadowed::scheduled(&SimConfig::default());
        let controller = host.layer();
        let clock = host.clock().expect("a scheduled controller");
        let memory = TestMemory::new();
        let now = host.hc().now();
        {
            let guard = controller.state.lock();
            assert!(
                controller
                    .arrived(&memory, InterrupterTarget::default(), now)
                    .contended
            );
            drop(guard);
        }
        assert!(controller.handoff.is_pending());
        clock.accept_deadlines(false);
        host.keep_time(now);
        assert_eq!(controller.phase(), super::Phase::FailStopped);
        assert_eq!(controller.standing(now), Standing::default());
        assert_eq!(clock.deadline(), None);
        assert!(clock.take_ticks().is_empty());
    }

    #[test]
    fn a_delayed_caller_cannot_make_a_torn_deadline_late() {
        let shared = Shared::new(0);
        let standing = Standing {
            timers: Some(1_000_000),
            ..Standing::default()
        };
        shared.publish_standing(standing, 200_000);
        // The reader acquires the stamp before an earlier caller finally
        // obtains the writer lock and publishes the same absolute deadline.
        let at = shared.standing_at.load(Ordering::Acquire);
        shared.publish_standing(standing, 100_000);
        let word = StandingWord(shared.standing.load(Ordering::Acquire));
        assert_eq!(word.unpack(at).timers, standing.timers);
        assert_eq!(shared.published_standing().timers, standing.timers);
    }

    /// What one packed moment takes is the width of the place it lies in.
    #[test]
    fn a_place_holds_one_moment() {
        assert_eq!(MOMENT_CAP.count_ones(), MOMENT_BITS);
    }

    /// A standing packed at a moment and unpacked at it is itself.
    #[test]
    fn a_packed_standing_comes_back_whole() {
        let now = 5_000;
        let whole = Standing {
            sweep: true,
            watch: true,
            timers: Some(now + 100),
            emit: Some(now + MOMENT_CAP),
        };
        assert_eq!(StandingWord::pack(whole, now).unpack(now), whole);
        let bare = Standing::default();
        assert_eq!(StandingWord::pack(bare, now).unpack(now), bare);
    }

    /// A moment further off than the cap is reported at the cap, and one
    /// already past at the moment it is read at: neither is lost, each with
    /// its flag set, and the tick works it out when it wakes.
    #[test]
    fn a_moment_out_of_range_is_reported_at_its_edge() {
        let now = 5_000;
        let standing = Standing {
            timers: Some(now + MOMENT_CAP + 1),
            emit: Some(1),
            ..Standing::default()
        };
        let unpacked = StandingWord::pack(standing, now).unpack(now);
        assert_eq!(unpacked.timers, Some(now + MOMENT_CAP));
        assert_eq!(unpacked.emit, Some(now));
    }

    /// The one tear a reader can find — a new word under the stamp it
    /// overwrote — puts its moments behind the ones they stand for: the tick
    /// wakes early and works them out again, never after their moment.
    #[test]
    fn a_torn_read_puts_moments_behind() {
        let standing = Standing {
            timers: Some(900),
            emit: Some(800),
            ..Standing::default()
        };
        let word = StandingWord::pack(standing, 100);
        let torn = word.unpack(50);
        assert_eq!(torn.timers, Some(850));
        assert_eq!(torn.emit, Some(750));
    }
}
