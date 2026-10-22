//! The registers of the interface, as the guest drives them and as the
//! poller answers them.
//!
//! The guest writes the registers whenever it likes and the poller looks at
//! them once a tick, so every register is one of two kinds. One the guest
//! only reads is the poller's: it is rewritten every tick from the model, so a
//! store the guest makes to one is undone within a tick. One the guest writes
//! is the guest's, and the poller touches it only with a read-modify-write
//! that takes exactly the requests it acted on — so a request the guest
//! stores while the poller is looking is never lost, only left for the next
//! tick.
//!
//! [`Model`] is what the registers say, as a value: who holds the TPM,
//! whether it is ready, and what each request and each start does to that.
//! [`Registers`] is the words of the pages, each a [`Word`], and
//! [`Registers::tick`] applies the model to them.
//!
//! # Localities
//!
//! Only locality 0 is served. A TPM laid out with localities has a page for
//! each of five: locality 0's is live, and the others show the same state, a
//! status that grants nothing, and controls that do nothing — whatever the
//! guest writes to them is cleared at the next tick. A TPM without localities
//! is always held.
//!
//! # Ready and idle
//!
//! The TPM is idle until it is asked to become ready, and goes back to idle
//! when asked to. It takes a command in either state — it says so, as a TPM
//! that may skip becoming ready — because a driver of a firmware TPM never
//! asks. Requests observed while an accepted, unanswered command still has
//! START set are ignored without changing state. Once START clears or the
//! command's answer is published, requests wait only for the host to finish
//! reclaiming the mailbox. Giving the locality up waits for that cleanup too.
//!
//! Polling cannot recover writes that begin and end between observations, or
//! distinguish an identical request rewritten after completion. An ignored
//! request is cleared only if its observed word is still there; a changed
//! word is left for the next tick to classify again. A new START between the
//! previous START clearing and observation of its published answer cannot be
//! distinguished from the previous command by these snapshots.
//!
//! This state protocol belongs to CRB start methods 7 and 8, independently of
//! the register geometry. Legacy ACPI start method 2 has no ready/idle
//! requests: its first control word is reserved and its second is an Error
//! field, kept clear because command failures are answered in the buffer.
//! It is always held, even if profile locality pages remain backed; those
//! pages expose no locality protocol.

use acpi::StartMethod;
use tpm::{
    Extent,
    regs::{
        Control, Interface, Invoke, Locality, LocalityRequest, LocalityState, LocalityStatus,
        Request, Status,
    },
};
use x86_64::PhysAddr;

use crate::crb::geometry::Geometry;

/// What the registers say: the state of the TPM as its interface shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    /// Who holds the TPM.
    holder: Holder,
    /// Whether the TPM is ready, rather than idle.
    ready: bool,
    /// Whether a dynamic launch established the TPM, as the machine's TPM
    /// said when it was replaced. Nothing served here can change it.
    established: bool,
}

/// Who holds the TPM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holder {
    /// Locality 0, always: the TPM has no localities.
    Always,
    /// Nobody.
    Nobody,
    /// Locality 0.
    Zero,
    /// Locality 0, until the command running finishes: it asked to give the
    /// TPM up while it ran.
    Leaving,
}

impl Holder {
    /// Whether locality 0 holds the TPM.
    const fn zero(self) -> bool {
        !matches!(self, Self::Nobody)
    }
}

/// What a set start register comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// A command is running, and the register is its own.
    Hold,
    /// The command in the buffer is to run.
    Run,
    /// The locality writing it does not hold the TPM, so the write is
    /// dropped and the register reads clear again.
    Drop,
}

impl Model {
    /// A TPM just presented, idle, with localities or without: held by
    /// locality 0 where `state`, the machine's TPM's locality state, says it
    /// was, and established as it says.
    #[must_use]
    pub const fn new(localities: bool, state: LocalityState) -> Self {
        Self {
            holder: if !localities {
                Holder::Always
            } else if state.held_by_zero() {
                Holder::Zero
            } else {
                Holder::Nobody
            },
            ready: false,
            established: state.established(),
        }
    }

    /// Acts on what locality 0 wrote to its locality control, with a command
    /// running or not.
    ///
    /// A request is granted at once: no other locality is ever granted, so
    /// nothing is ever waited for. Giving the TPM up while a command runs
    /// waits for it to finish. Seizing and clearing the establishment are for
    /// higher localities, which are never served, and do nothing.
    pub const fn locality(&mut self, written: LocalityRequest, busy: bool) {
        if matches!(self.holder, Holder::Always) {
            return;
        }
        if written.contains(LocalityRequest::RELINQUISH) && self.holder.zero() {
            self.holder = if busy {
                Holder::Leaving
            } else {
                Holder::Nobody
            };
        }
        if written.contains(LocalityRequest::REQUEST) {
            self.holder = Holder::Zero;
        }
    }

    /// Records that the command running has finished: a request to give the
    /// TPM up that waited for it is met.
    pub const fn finished(&mut self) {
        if matches!(self.holder, Holder::Leaving) {
            self.holder = Holder::Nobody;
        }
    }

    /// Acts on the requests in the control area's request register, with a
    /// command running or not, and answers which of them it acted on, which
    /// are the ones to clear.
    ///
    /// None while the host is busy. A write setting multiple bits is ignored
    /// as a whole, with its bits returned for clearing but no state change.
    pub const fn request(&mut self, requests: Request, busy: bool) -> Request {
        if busy || !self.holder.zero() {
            return Request::empty();
        }
        if requests.bits().count_ones() > 1 {
            return requests;
        }
        let acted = requests.intersection(Request::READY.union(Request::IDLE));
        if acted.contains(Request::READY) {
            self.ready = true;
        }
        if acted.contains(Request::IDLE) {
            self.ready = false;
        }
        acted
    }

    /// What a set start register comes to, with a command running or not.
    pub const fn start(&mut self, busy: bool) -> Start {
        if busy {
            Start::Hold
        } else if self.holder.zero() {
            self.ready = true;
            Start::Run
        } else {
            Start::Drop
        }
    }

    /// The locality state every locality's page shows.
    #[must_use]
    pub const fn locality_state(&self) -> LocalityState {
        LocalityState::new()
            .with_established(self.established)
            .with_assigned(self.holder.zero())
            .with_active(0)
            .with_valid(true)
    }

    /// The locality status locality 0's page shows.
    #[must_use]
    pub const fn locality_status(&self) -> LocalityStatus {
        if self.holder.zero() {
            LocalityStatus::GRANTED
        } else {
            LocalityStatus::empty()
        }
    }

    /// The profile CRB's status, with a command running or not.
    ///
    /// Never fatal: a TPM that can no longer run commands answers each one in
    /// failure mode, which a driver is better told than a status it gives up
    /// on.
    #[must_use]
    pub const fn status(&self, busy: bool) -> Status {
        if self.ready || busy {
            Status::empty()
        } else {
            Status::IDLE
        }
    }
}

/// The interface identifier presented, from the machine's TPM's `physical`
/// one: a command response buffer, selected and locked, of locality 0 alone,
/// that takes a command while idle — with the machine's TPM's version and
/// revision.
#[must_use]
pub const fn interface(physical: Interface) -> Interface {
    physical
        .with_kind(Interface::CRB)
        .with_localities(false)
        .with_idle_bypass(true)
        .with_transfer(Interface::TRANSFER_64)
        .with_fifo(false)
        .with_crb(true)
        .with_selector(Interface::CRB)
        .with_selector_locked(true)
}

/// What a tick found for the device to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tick {
    /// The guest started a command, which is in the command buffer.
    pub start: bool,
    /// The guest asks for the command running to be cancelled.
    pub cancel: bool,
    /// A start was dropped, set by a locality not holding the TPM.
    pub dropped: bool,
}

/// The live registers, as they read at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Live {
    /// Locality 0's interface identifier, low half, where the TPM has
    /// localities.
    pub interface: Option<u32>,
    /// Locality 0's state register, where the TPM has localities.
    pub locality_state: Option<u32>,
    /// Locality 0's status register, where the TPM has localities.
    pub locality_status: Option<u32>,
    /// The control area's request register, or the legacy reserved first word.
    pub request: u32,
    /// Its status register, or the legacy Error field.
    pub status: u32,
    /// Its cancel register.
    pub cancel: u32,
    /// Its start register.
    pub start: u32,
}

/// One word of the interface's pages, which the guest reads and writes too,
/// with whatever widths it likes.
///
/// A store or a load is one access of the whole word; a replacement is one
/// locked access, so the guest's own stores to the word land either before it
/// or after it.
pub trait Word: Copy {
    /// The word's value.
    fn load(self) -> u32;

    /// Stores `value` in the word, publishing earlier writes before it.
    fn store(self, value: u32);

    /// Stores `new` in the word if it still holds `old`, answering whether it
    /// did. A successful replacement publishes earlier writes before `new`.
    fn replace(self, old: u32, new: u32) -> bool;

    /// Clears the bits of `bits` the word holds, keeping every other bit as
    /// it is at that moment.
    fn clear(self, bits: u32) {
        let mut seen = self.load();
        while !self.replace(seen, seen & !bits) {
            seen = self.load();
        }
    }

    /// Clears the word, answering what it held.
    fn take(self) -> u32 {
        let mut seen = self.load();
        while !self.replace(seen, 0) {
            seen = self.load();
        }
        seen
    }
}

/// The registers of the interface: the words of the pages, which the guest
/// writes too.
#[derive(Debug)]
pub struct Registers<W> {
    /// Which control-area protocol the guest drives, independent of its place.
    method: StartMethod,
    /// The control area of locality 0, or the control area alone: the TPM's.
    live: Area<W>,
    /// Each locality's registers, locality 0's first, where the TPM has them.
    localities: Option<[Page<W>; LOCALITIES]>,
    /// The values the registers the guest only reads hold that never change.
    fixed: Fixed,
}

/// The registers of a control area.
#[derive(Debug)]
struct Area<W> {
    /// `TPM_CRB_CTRL_REQ`, or the legacy ACPI area's reserved first word.
    request: W,
    /// `TPM_CRB_CTRL_STS`, or the legacy ACPI area's Error field.
    status: W,
    /// `TPM_CRB_CTRL_CANCEL`.
    cancel: W,
    /// `TPM_CRB_CTRL_START`.
    start: W,
    /// `TPM_CRB_INT_ENABLE`, or the legacy area's reserved interrupt low word.
    interrupt_enable: W,
    /// `TPM_CRB_INT_STS`, or the legacy area's reserved interrupt high word.
    interrupt_status: W,
    /// The buffers' sizes and addresses, in the order of [`Fixed::buffers`].
    buffers: [W; 6],
}

/// The registers of one locality's page that precede its control area.
#[derive(Debug)]
struct Page<W> {
    /// `TPM_LOC_STATE_x`.
    state: W,
    /// `TPM_LOC_CTRL_x`.
    control: W,
    /// `TPM_LOC_STS_x`.
    status: W,
    /// `TPM_CRB_INTF_ID_x`, both halves.
    interface: [W; 2],
    /// The page's own control area, which for locality 0 is the live one.
    area: Area<W>,
}

/// The values that never change of the registers the guest only reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fixed {
    /// The interface identifier, both halves.
    interface: [u32; 2],
    /// The command buffer's size and address, then the response buffer's.
    buffers: [u32; 6],
}

/// How many localities the profile gives a TPM.
const LOCALITIES: usize = 5;

/// The registers that hold the buffers' sizes and addresses, in the order of
/// [`Fixed::buffers`].
const BUFFERS: [Control; 6] = [
    Control::CommandSize,
    Control::CommandLow,
    Control::CommandHigh,
    Control::ResponseSize,
    Control::ResponseLow,
    Control::ResponseHigh,
];

impl<W: Word> Registers<W> {
    /// The registers of the interface in `geometry`, each reached through
    /// `word`, which answers the word at a guest physical address of one of
    /// its pages.
    ///
    /// `method` selects the control-area protocol, not its geometry.
    /// `interface` is the machine's TPM's interface identifier, both halves,
    /// for a TPM that has localities.
    ///
    /// `None` if `word` reaches no word at an address of a register, which a
    /// `word` reaching every page of the geometry always does.
    pub fn new(
        geometry: &Geometry,
        method: StartMethod,
        interface: [u32; 2],
        word: impl Fn(PhysAddr) -> Option<W>,
    ) -> Option<Self> {
        let control = geometry.control();
        let area = |base: PhysAddr| -> Option<Area<W>> {
            let at = |register: Control| word(base + register.offset());
            Some(Area {
                request: at(Control::Request)?,
                status: at(Control::Status)?,
                cancel: at(Control::Cancel)?,
                start: at(Control::Start)?,
                interrupt_enable: at(Control::InterruptEnable)?,
                interrupt_status: at(Control::InterruptStatus)?,
                buffers: [
                    at(BUFFERS[0])?,
                    at(BUFFERS[1])?,
                    at(BUFFERS[2])?,
                    at(BUFFERS[3])?,
                    at(BUFFERS[4])?,
                    at(BUFFERS[5])?,
                ],
            })
        };
        let page = |index: u64| -> Option<Page<W>> {
            let first = geometry.localities()? + index * tpm::regs::LOCALITY_PAGE;
            let at = |register: Locality| word(first + register.offset());
            Some(Page {
                state: at(Locality::State)?,
                control: at(Locality::Control)?,
                status: at(Locality::Status)?,
                interface: [at(Locality::Interface)?, at(Locality::InterfaceHigh)?],
                area: area(first + tpm::regs::CONTROL_IN_PAGE)?,
            })
        };
        let localities = match geometry.localities() {
            Some(_) => Some([page(0)?, page(1)?, page(2)?, page(3)?, page(4)?]),
            None => None,
        };
        Some(Self {
            method,
            live: area(control)?,
            localities,
            fixed: Fixed {
                interface: [
                    u32::from(self::interface(Interface::from(interface[0]))),
                    interface[1],
                ],
                buffers: buffers(geometry.command(), geometry.response()),
            },
        })
    }

    /// The initial model for this protocol, retaining the machine's locality
    /// state only where the guest actually drives localities.
    pub(super) fn model(&self, state: LocalityState) -> Model {
        Model::new(
            self.method != StartMethod::Acpi && self.localities.is_some(),
            state,
        )
    }

    /// Looks at what the guest wrote since the last tick, acts on it in
    /// `model` with a command running or not, and rewrites every register the
    /// guest only reads from it.
    ///
    /// A command the guest started is left for the caller to run, and a
    /// cancel for the caller to pass on: both are only reported here.
    ///
    /// `busy` means the host still owns a command or its cleanup. `executing`
    /// means an accepted command has not yet published its mailbox answer:
    /// an answered command awaiting halt is busy, but no longer executing.
    pub fn tick(&self, model: &mut Model, busy: bool, executing: bool) -> Tick {
        if let Some(pages) = &self.localities {
            for (index, page) in pages.iter().enumerate() {
                let written = page.control.take();
                if index == 0 && self.method != StartMethod::Acpi {
                    model.locality(LocalityRequest::from_bits_retain(written), busy);
                }
            }
        }
        if self.method != StartMethod::Acpi {
            let requests = Request::from_bits_retain(self.live.request.load());
            // Read the request before START so a request written after the
            // response cleared START is not classified by an earlier busy
            // observation. A new START while not busy says nothing about the
            // order of the request's write, so requests are still acted first.
            let executing = busy && executing && started(self.live.start);
            let ignored = executing || requests.bits().count_ones() > 1;
            let acted = if executing {
                requests
            } else {
                model.request(requests, busy)
            };
            if !acted.is_empty() {
                // Clearing a request acknowledges its state, so publish that
                // state before the locked replacement, including its retries.
                // START is acted on only after this acknowledgement: an IDLE
                // request must not be answered with the later command's state.
                self.live.status.store(self.status(*model, busy));
                if ignored {
                    // Do not retry an execution-time discard against a word
                    // changed after completion, nor reinterpret an invalid
                    // multiple-bit write as a later valid request.
                    let _ = self
                        .live
                        .request
                        .replace(requests.bits(), requests.bits() & !acted.bits());
                } else {
                    self.live.request.clear(acted.bits());
                }
            }
        }
        let mut tick = Tick::default();
        if started(self.live.start) {
            match model.start(busy) {
                Start::Hold => {}
                Start::Run => tick.start = true,
                Start::Drop => {
                    self.live.start.store(0);
                    tick.dropped = true;
                }
            }
        }
        tick.cancel = busy && started(self.live.cancel);
        self.canonicalize(*model, busy || tick.start);
        tick
    }

    /// The live registers, as they read now.
    pub fn read(&self) -> Live {
        let zero = self
            .localities
            .as_ref()
            .filter(|_| self.method != StartMethod::Acpi)
            .map(|pages| &pages[0]);
        Live {
            interface: zero.map(|page| page.interface[0].load()),
            locality_state: zero.map(|page| page.state.load()),
            locality_status: zero.map(|page| page.status.load()),
            request: self.live.request.load(),
            status: self.live.status.load(),
            cancel: self.live.cancel.load(),
            start: self.live.start.load(),
        }
    }

    /// Ends the command running with the response already written: clears
    /// the start register, which is how the guest learns the response is
    /// there.
    ///
    /// After the response, in the order the processor makes stores to
    /// cacheable memory visible, so the guest that sees the register clear
    /// sees the response too.
    ///
    /// The legacy Error field is cleared before completion is published. A
    /// profile CRB stays ready until a later idle request is acknowledged.
    pub fn end(&self) {
        if self.method == StartMethod::Acpi {
            self.live.status.store(0);
        }
        self.live.start.store(0);
    }

    /// Rewrites every register the guest only reads, and every register of a
    /// locality that is not served.
    fn canonicalize(&self, model: Model, busy: bool) {
        let legacy = self.method == StartMethod::Acpi;
        let status = self.status(model, busy);
        let live = &self.live;
        if legacy {
            live.request.store(0);
        }
        live.status.store(status);
        live.interrupt_enable.store(0);
        live.interrupt_status.store(0);
        self.buffers(live);
        let Some(pages) = &self.localities else {
            return;
        };
        let state = if legacy {
            0
        } else {
            u32::from(model.locality_state())
        };
        let interface = if legacy { [0; 2] } else { self.fixed.interface };
        for (index, page) in pages.iter().enumerate() {
            page.state.store(state);
            let granted = if index == 0 && !legacy {
                model.locality_status()
            } else {
                LocalityStatus::empty()
            };
            page.status.store(granted.bits());
            for (register, value) in page.interface.into_iter().zip(interface) {
                register.store(value);
            }
            if index == 0 {
                continue;
            }
            let area = &page.area;
            for register in [
                area.request,
                area.cancel,
                area.start,
                area.interrupt_enable,
                area.interrupt_status,
            ] {
                register.store(0);
            }
            area.status.store(status);
            if legacy {
                for register in area.buffers {
                    register.store(0);
                }
            } else {
                self.buffers(area);
            }
        }
    }

    /// The legacy Error field never contains the profile's idle state.
    fn status(&self, model: Model, busy: bool) -> u32 {
        if self.method == StartMethod::Acpi {
            0
        } else {
            model.status(busy).bits()
        }
    }

    /// Rewrites the buffers' sizes and addresses in a control area.
    fn buffers(&self, area: &Area<W>) {
        for (register, value) in area.buffers.into_iter().zip(self.fixed.buffers) {
            register.store(value);
        }
    }
}

/// Whether a start or cancel register is set.
fn started(register: impl Word) -> bool {
    Invoke::from_bits_retain(register.load()).contains(Invoke::INVOKE)
}

/// The buffers' registers' values, in the order of [`BUFFERS`].
const fn buffers(command: Extent, response: Extent) -> [u32; 6] {
    let [command_low, command_high] = halves(command.at);
    let [response_low, response_high] = halves(response.at);
    [
        command.size,
        command_low,
        command_high,
        response.size,
        response_low,
        response_high,
    ]
}

/// An address as the two registers that hold it, low half first.
const fn halves(at: PhysAddr) -> [u32; 2] {
    let at = at.as_u64().to_le_bytes();
    [
        u32::from_le_bytes([at[0], at[1], at[2], at[3]]),
        u32::from_le_bytes([at[4], at[5], at[6], at[7]]),
    ]
}

#[cfg(test)]
mod tests {
    //! The model against the profile's state diagrams, and the registers
    //! against what the guest may write and when.

    extern crate std;

    use core::sync::atomic::{AtomicU32, Ordering};
    use std::{boxed::Box, vec::Vec};

    use tpm::{Layout, regs::LOCALITY_PAGE};

    use super::*;

    impl Word for &AtomicU32 {
        fn load(self) -> u32 {
            AtomicU32::load(self, Ordering::Acquire)
        }

        fn store(self, value: u32) {
            AtomicU32::store(self, value, Ordering::Release);
        }

        fn replace(self, old: u32, new: u32) -> bool {
            self.compare_exchange(old, new, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        }
    }

    /// A word the guest stores `racing` into, setting bits, between the
    /// poller's first look at it and its first replacement of it.
    #[derive(Clone, Copy)]
    struct Raced<'a> {
        word: &'a AtomicU32,
        racing: &'a AtomicU32,
    }

    impl Word for Raced<'_> {
        fn load(self) -> u32 {
            Word::load(self.word)
        }

        fn store(self, value: u32) {
            Word::store(self.word, value);
        }

        fn replace(self, old: u32, new: u32) -> bool {
            let racing = self.racing.swap(0, Ordering::Relaxed);
            self.word.fetch_or(racing, Ordering::Relaxed);
            Word::replace(self.word, old, new)
        }
    }

    #[test]
    fn a_request_the_guest_stores_while_the_poller_looks_is_kept() {
        let word = AtomicU32::new(Request::READY.bits());
        let racing = AtomicU32::new(Request::IDLE.bits());
        let raced = Raced {
            word: &word,
            racing: &racing,
        };
        raced.clear(Request::READY.bits());
        assert_eq!(
            word.load(Ordering::Relaxed),
            Request::IDLE.bits(),
            "only what was acted on is cleared, and the guest's store is left"
        );

        let word = AtomicU32::new(LocalityRequest::REQUEST.bits());
        let racing = AtomicU32::new(LocalityRequest::RELINQUISH.bits());
        let raced = Raced {
            word: &word,
            racing: &racing,
        };
        assert_eq!(
            raced.take(),
            (LocalityRequest::REQUEST | LocalityRequest::RELINQUISH).bits(),
            "a request taken is every request written up to the moment it is"
        );
        assert_eq!(word.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn locality_zero_is_granted_at_once_and_given_up_after_a_command() {
        let mut model = Model::new(true, LocalityState::new());
        assert_eq!(model.locality_status(), LocalityStatus::empty());
        model.locality(LocalityRequest::REQUEST, false);
        assert_eq!(model.locality_status(), LocalityStatus::GRANTED);
        assert!(model.locality_state().held_by_zero());

        model.locality(LocalityRequest::RELINQUISH, true);
        assert!(model.locality_state().held_by_zero(), "not while it runs");
        model.finished();
        assert!(!model.locality_state().held_by_zero(), "but once it ends");
        model.finished();
        assert!(!model.locality_state().assigned());

        model.locality(LocalityRequest::REQUEST, false);
        model.locality(LocalityRequest::RELINQUISH, true);
        model.locality(LocalityRequest::REQUEST, true);
        model.finished();
        assert!(
            model.locality_state().held_by_zero(),
            "asked for again before the command ended"
        );

        let held = Model::new(true, LocalityState::from(0x82));
        assert!(held.locality_state().held_by_zero(), "as firmware left it");

        for ignored in [LocalityRequest::SEIZE, LocalityRequest::RESET_ESTABLISHMENT] {
            let before = model;
            model.locality(ignored, false);
            assert_eq!(model, before, "{ignored:?} is not locality 0's");
        }
    }

    #[test]
    fn a_tpm_without_localities_is_always_held() {
        let mut model = Model::new(false, LocalityState::new().with_established(true));
        assert!(model.locality_state().held_by_zero());
        assert!(model.locality_state().established());
        model.locality(LocalityRequest::RELINQUISH, false);
        assert!(model.locality_state().held_by_zero());
        assert_eq!(model.start(false), Start::Run);
    }

    #[test]
    fn ready_and_idle_move_only_between_commands_of_the_locality_holding_it() {
        let mut model = Model::new(true, LocalityState::new());
        assert_eq!(model.status(false), Status::IDLE);
        assert_eq!(
            model.request(Request::READY, false),
            Request::empty(),
            "nobody holds the TPM"
        );
        model.locality(LocalityRequest::REQUEST, false);
        assert_eq!(model.request(Request::READY, false), Request::READY);
        assert_eq!(model.status(false), Status::empty());
        assert_eq!(
            model.request(Request::IDLE, true),
            Request::empty(),
            "left for after the command"
        );
        assert_eq!(model.status(true), Status::empty());
        assert_eq!(model.request(Request::IDLE, false), Request::IDLE);
        assert_eq!(model.status(false), Status::IDLE);
        assert_eq!(
            model.request(Request::READY | Request::IDLE, false),
            Request::READY | Request::IDLE
        );
        assert_eq!(
            model.status(false),
            Status::IDLE,
            "both at once leave idle unchanged"
        );
        model.request(Request::READY, false);
        assert_eq!(
            model.request(Request::READY | Request::IDLE, false),
            Request::READY | Request::IDLE
        );
        assert_eq!(
            model.status(false),
            Status::empty(),
            "both at once leave ready unchanged"
        );
        assert_eq!(
            model.request(Request::from_bits_retain(0x8000_0000), false),
            Request::empty(),
            "reserved bits are not the TPM's to clear"
        );
    }

    #[test]
    fn a_start_runs_only_when_held_and_nothing_runs() {
        let mut model = Model::new(true, LocalityState::new());
        assert_eq!(model.start(false), Start::Drop);
        model.locality(LocalityRequest::REQUEST, false);
        assert_eq!(model.start(true), Start::Hold);
        assert_eq!(model.start(false), Start::Run);
        assert_eq!(
            model.status(false),
            Status::empty(),
            "a command taken while idle leaves the TPM ready"
        );
    }

    #[test]
    fn the_interface_presented_is_a_locked_buffer_of_locality_zero() {
        let physical = Interface::from(0xFFFF_FFF0);
        let presented = interface(physical);
        assert!(presented.is_crb() && presented.crb() && !presented.fifo());
        assert!(presented.idle_bypass() && !presented.localities());
        assert_eq!(presented.selector(), Interface::CRB);
        assert!(presented.selector_locked());
        assert_eq!(presented.version(), 0xF, "the machine's version");
        assert_eq!(presented.revision(), 0xFF, "and its revision");
    }

    /// Pages of words standing in for the backed frames of `geometry`.
    struct Frames {
        geometry: Geometry,
        words: Box<[AtomicU32]>,
    }

    impl Frames {
        fn new(layout: &Layout) -> Self {
            let geometry = Geometry::of(layout).expect("presentable");
            let words = (0..geometry.pages().len() * 1024)
                .map(|_| AtomicU32::new(0))
                .collect::<Vec<_>>()
                .into_boxed_slice();
            Self { geometry, words }
        }

        fn word(&self, gpa: u64) -> Option<&AtomicU32> {
            let (page, offset) = self.geometry.place(PhysAddr::new(gpa))?;
            self.words.get(page * 1024 + offset / 4)
        }

        fn read(&self, gpa: u64) -> u32 {
            self.word(gpa)
                .expect("a word of a page")
                .load(Ordering::Relaxed)
        }

        fn write(&self, gpa: u64, value: u32) {
            self.word(gpa)
                .expect("a word of a page")
                .store(value, Ordering::Relaxed);
        }

        fn registers(&self, method: StartMethod) -> Registers<&AtomicU32> {
            Registers::new(&self.geometry, method, [0x0000_4011, 0x1234_1AF4], |gpa| {
                self.word(gpa.as_u64())
            })
            .expect("every register is on a page")
        }
    }

    /// Observes acknowledgements at the successful CAS, before the poller can
    /// publish any later state, and completions at the store clearing START.
    struct Observation<'a> {
        frames: &'a Frames,
        racing: AtomicU32,
        start_on_ack: AtomicU32,
        acknowledgements: AtomicU32,
        status_at_ack: AtomicU32,
        status_at_end: AtomicU32,
        response_at_end: AtomicU32,
        completion_request: AtomicU32,
    }

    impl<'a> Observation<'a> {
        fn new(frames: &'a Frames) -> Self {
            Self {
                frames,
                racing: AtomicU32::new(0),
                start_on_ack: AtomicU32::new(0),
                acknowledgements: AtomicU32::new(0),
                status_at_ack: AtomicU32::new(u32::MAX),
                status_at_end: AtomicU32::new(u32::MAX),
                response_at_end: AtomicU32::new(u32::MAX),
                completion_request: AtomicU32::new(0),
            }
        }

        fn registers(&self, method: StartMethod) -> Registers<Observed<'_>> {
            Registers::new(
                &self.frames.geometry,
                method,
                [0x0000_4011, 0x1234_1AF4],
                |gpa| {
                    Some(Observed {
                        word: self.frames.word(gpa.as_u64())?,
                        observation: self,
                    })
                },
            )
            .expect("every register is on a page")
        }

        fn is(&self, word: &AtomicU32, register: Control) -> bool {
            let at = self.frames.geometry.control() + register.offset();
            self.frames
                .word(at.as_u64())
                .is_some_and(|candidate| core::ptr::eq(word, candidate))
        }

        fn read(&self, register: Control) -> u32 {
            let at = self.frames.geometry.control() + register.offset();
            self.frames.read(at.as_u64())
        }
    }

    /// A backed word with deterministic guest actions at acknowledgement.
    #[derive(Clone, Copy)]
    struct Observed<'a> {
        word: &'a AtomicU32,
        observation: &'a Observation<'a>,
    }

    impl Word for Observed<'_> {
        fn load(self) -> u32 {
            Word::load(self.word)
        }

        fn store(self, value: u32) {
            Word::store(self.word, value);
            let observation = self.observation;
            if value == 0 && observation.is(self.word, Control::Start) {
                observation
                    .status_at_end
                    .store(observation.read(Control::Status), Ordering::Relaxed);
                let response = observation.frames.geometry.response().at;
                observation.response_at_end.store(
                    observation.frames.read(response.as_u64()),
                    Ordering::Relaxed,
                );
            }
        }

        fn replace(self, old: u32, new: u32) -> bool {
            let observation = self.observation;
            let request = observation.is(self.word, Control::Request);
            if request {
                let completion = observation.completion_request.swap(0, Ordering::Relaxed);
                if completion != 0 {
                    let start = observation.frames.geometry.control() + Control::Start.offset();
                    observation.frames.write(start.as_u64(), 0);
                    self.word.store(completion, Ordering::Release);
                }
                let racing = observation.racing.swap(0, Ordering::Relaxed);
                self.word.fetch_or(racing, Ordering::Relaxed);
            }
            let replaced = Word::replace(self.word, old, new);
            if replaced && request {
                observation
                    .status_at_ack
                    .store(observation.read(Control::Status), Ordering::Relaxed);
                observation.acknowledgements.fetch_add(1, Ordering::Relaxed);
                let start = observation.start_on_ack.swap(0, Ordering::Relaxed);
                if start != 0 {
                    let at = observation.frames.geometry.control() + Control::Start.offset();
                    observation.frames.write(at.as_u64(), start);
                }
            }
            replaced
        }
    }

    /// QEMU's layout.
    fn profile() -> Layout {
        Layout {
            control: PhysAddr::new(0xFED4_0040),
            localities: true,
            command: Extent {
                at: PhysAddr::new(0xFED4_0080),
                size: 0xF80,
            },
            response: Extent {
                at: PhysAddr::new(0xFED4_0080),
                size: 0xF80,
            },
        }
    }

    /// A firmware control area without locality pages.
    fn firmware() -> Layout {
        Layout {
            control: PhysAddr::new(0x7EF3_D000),
            localities: false,
            command: Extent {
                at: PhysAddr::new(0x7EF3_E000),
                size: 0x1000,
            },
            response: Extent {
                at: PhysAddr::new(0x1_7EF3_F000),
                size: 0x1000,
            },
        }
    }

    /// Locality 0's page.
    const ZERO: u64 = 0xFED4_0000;

    #[test]
    fn a_command_goes_through_every_register_as_a_driver_drives_it() {
        let frames = Frames::new(&profile());
        let registers = frames.registers(StartMethod::Crb);
        let mut model = Model::new(true, LocalityState::new());

        registers.tick(&mut model, false, false);
        assert_eq!(frames.read(ZERO), 0x80, "valid, held by nobody");
        assert_eq!(frames.read(ZERO + 0x44), Status::IDLE.bits());
        assert_eq!(frames.read(ZERO + 0x58), 0xF80);
        assert_eq!(frames.read(ZERO + 0x5C), 0xFED4_0080);
        assert_eq!(frames.read(ZERO + 0x6C), 0, "the response's high half");

        frames.write(ZERO + 0x08, LocalityRequest::REQUEST.bits());
        registers.tick(&mut model, false, false);
        assert_eq!(frames.read(ZERO + 0x08), 0, "the request is taken");
        assert_eq!(frames.read(ZERO), 0x82, "valid, held by locality 0");
        assert_eq!(frames.read(ZERO + 0x0C), LocalityStatus::GRANTED.bits());

        frames.write(ZERO + 0x40, Request::READY.bits());
        registers.tick(&mut model, false, false);
        assert_eq!(frames.read(ZERO + 0x40), 0, "met, and cleared");
        assert_eq!(frames.read(ZERO + 0x44), 0, "ready");

        frames.write(ZERO + 0x4C, 1);
        assert_eq!(
            registers.tick(&mut model, false, false),
            Tick {
                start: true,
                ..Tick::default()
            }
        );
        assert_eq!(frames.read(ZERO + 0x4C), 1, "left set while it runs");
        frames.write(ZERO + 0x48, 1);
        frames.write(ZERO + 0x40, Request::IDLE.bits());
        assert_eq!(
            registers.tick(&mut model, true, true),
            Tick {
                cancel: true,
                ..Tick::default()
            }
        );
        assert_eq!(frames.read(ZERO + 0x40), 0, "ignored during execution");

        registers.end();
        assert_eq!(frames.read(ZERO + 0x4C), 0);
        frames.write(ZERO + 0x40, Request::IDLE.bits());
        registers.tick(&mut model, false, false);
        assert_eq!(frames.read(ZERO + 0x40), 0);
        assert_eq!(frames.read(ZERO + 0x44), Status::IDLE.bits());
    }

    #[test]
    fn a_store_to_a_register_the_guest_only_reads_is_undone_and_others_are_kept() {
        let frames = Frames::new(&profile());
        let registers = frames.registers(StartMethod::Crb);
        let mut model = Model::new(true, LocalityState::new());
        for offset in [0x00, 0x0C, 0x30, 0x34, 0x44, 0x50, 0x54, 0x58, 0x5C, 0x60] {
            frames.write(ZERO + offset, 0xDEAD_BEEF);
        }
        frames.write(ZERO + 0x40, 0x8000_0000);
        registers.tick(&mut model, false, false);
        assert_eq!(frames.read(ZERO + 0x30), 0x000A_5A11);
        assert_eq!(frames.read(ZERO + 0x34), 0x1234_1AF4);
        assert_eq!(frames.read(ZERO + 0x50), 0);
        assert_eq!(frames.read(ZERO + 0x58), 0xF80);
        assert_eq!(frames.read(ZERO + 0x60), 0);
        assert_eq!(
            frames.read(ZERO + 0x40),
            0x8000_0000,
            "a bit the TPM did not act on is the guest's"
        );
    }

    #[test]
    fn the_other_localities_show_the_tpm_and_do_nothing() {
        let frames = Frames::new(&profile());
        let registers = frames.registers(StartMethod::Crb);
        let mut model = Model::new(true, LocalityState::new());
        let two = ZERO + 2 * LOCALITY_PAGE;
        frames.write(two + 0x08, LocalityRequest::REQUEST.bits());
        frames.write(two + 0x4C, 1);
        frames.write(two + 0x40, Request::READY.bits());
        assert_eq!(registers.tick(&mut model, false, false), Tick::default());
        assert_eq!(frames.read(two), 0x80, "nobody holds it");
        assert_eq!(frames.read(two + 0x08), 0);
        assert_eq!(frames.read(two + 0x4C), 0);
        assert_eq!(frames.read(two + 0x40), 0);
        assert_eq!(frames.read(two + 0x0C), 0);
        assert_eq!(frames.read(two + 0x30), 0x000A_5A11);

        frames.write(ZERO + 0x08, LocalityRequest::REQUEST.bits());
        registers.tick(&mut model, false, false);
        assert_eq!(frames.read(two), 0x82, "locality 0 holds it, seen from 2");
        assert_eq!(frames.read(two + 0x0C), 0, "and 2 was granted nothing");
    }

    #[test]
    fn a_start_from_a_locality_that_does_not_hold_the_tpm_is_dropped() {
        let frames = Frames::new(&profile());
        let registers = frames.registers(StartMethod::Crb);
        let mut model = Model::new(true, LocalityState::new());
        frames.write(ZERO + 0x4C, 1);
        assert_eq!(
            registers.tick(&mut model, false, false),
            Tick {
                dropped: true,
                ..Tick::default()
            }
        );
        assert_eq!(frames.read(ZERO + 0x4C), 0);
        assert_eq!(registers.read().start, 0);
        assert_eq!(registers.read().locality_state, Some(0x80));
    }

    #[test]
    fn a_firmware_tpm_is_its_control_area_alone() {
        let control = 0x7EF3_D000;
        let frames = Frames::new(&firmware());
        let registers = frames.registers(StartMethod::Acpi);
        let mut model = Model::new(false, LocalityState::new());
        frames.write(control + 0x0C, 1);
        assert!(registers.tick(&mut model, false, false).start);
        assert_eq!(frames.read(control + 0x18), 0xF80);
        assert_eq!(frames.read(control + 0x1C), 0x7EF3_E000);
        assert_eq!(frames.read(control + 0x24), 0xF80);
        assert_eq!(frames.read(control + 0x28), 0x7EF3_F000);
        assert_eq!(frames.read(control + 0x2C), 1);
    }

    #[test]
    fn crb_requests_acknowledge_the_published_state_with_either_geometry() {
        for layout in [profile(), firmware()] {
            for method in [StartMethod::Crb, StartMethod::CrbAcpi] {
                let frames = Frames::new(&layout);
                let observation = Observation::new(&frames);
                let registers = observation.registers(method);
                let mut model = Model::new(layout.localities, LocalityState::from(0x82));
                let request = layout.control + Control::Request.offset();
                registers.tick(&mut model, false, false);
                assert_eq!(registers.read().status, Status::IDLE.bits());

                for (written, status) in [
                    (Request::READY, Status::empty()),
                    (Request::IDLE, Status::IDLE),
                ] {
                    frames.write(request.as_u64(), written.bits());
                    assert_eq!(registers.tick(&mut model, false, false), Tick::default());
                    assert_eq!(
                        observation.status_at_ack.load(Ordering::Relaxed),
                        status.bits()
                    );
                    assert_eq!(registers.read().request, 0);
                    assert_eq!(registers.read().status, status.bits());
                }
                assert_eq!(observation.acknowledgements.load(Ordering::Relaxed), 2);
            }
        }
    }

    #[test]
    fn a_different_request_racing_the_acknowledgement_is_left_for_the_next_tick() {
        for method in [StartMethod::Crb, StartMethod::CrbAcpi] {
            let frames = Frames::new(&profile());
            let observation = Observation::new(&frames);
            let registers = observation.registers(method);
            let mut model = Model::new(true, LocalityState::from(0x82));
            registers.tick(&mut model, false, false);
            frames.write(ZERO + 0x40, Request::READY.bits());
            observation
                .racing
                .store(Request::IDLE.bits(), Ordering::Relaxed);
            registers.tick(&mut model, false, false);
            assert_eq!(observation.status_at_ack.load(Ordering::Relaxed), 0);
            assert_eq!(observation.acknowledgements.load(Ordering::Relaxed), 1);
            assert_eq!(registers.read().request, Request::IDLE.bits());

            registers.tick(&mut model, false, false);
            assert_eq!(
                observation.status_at_ack.load(Ordering::Relaxed),
                Status::IDLE.bits()
            );
            assert_eq!(observation.acknowledgements.load(Ordering::Relaxed), 2);
            assert_eq!(registers.read().request, 0);
        }
    }

    #[test]
    fn a_multiple_bit_request_is_ignored_as_a_whole_without_changing_state() {
        for layout in [profile(), firmware()] {
            for method in [StartMethod::Crb, StartMethod::CrbAcpi] {
                for ready in [false, true] {
                    for written in [
                        Request::READY | Request::IDLE,
                        Request::from_bits_retain(Request::READY.bits() | 0x8000_0000),
                        Request::from_bits_retain(Request::IDLE.bits() | 0x8000_0000),
                    ] {
                        let frames = Frames::new(&layout);
                        let observation = Observation::new(&frames);
                        let registers = observation.registers(method);
                        let mut model = registers.model(LocalityState::from(0x82));
                        if ready {
                            model.request(Request::READY, false);
                        }
                        registers.tick(&mut model, false, false);
                        let before = model;
                        let status = model.status(false).bits();
                        let request = layout.control + Control::Request.offset();
                        frames.write(request.as_u64(), written.bits());
                        assert_eq!(registers.tick(&mut model, false, false), Tick::default());
                        assert_eq!(model, before, "the whole multiple-bit write is ignored");
                        assert_eq!(observation.status_at_ack.load(Ordering::Relaxed), status);
                        assert_eq!(observation.acknowledgements.load(Ordering::Relaxed), 1);
                        assert_eq!(registers.read().request, 0);
                        assert_eq!(registers.read().status, status);
                    }
                }
            }
        }
    }

    #[test]
    fn a_request_observed_during_execution_is_discarded_without_changing_state() {
        for layout in [profile(), firmware()] {
            for method in [StartMethod::Crb, StartMethod::CrbAcpi] {
                for written in [
                    Request::READY,
                    Request::IDLE,
                    Request::from_bits_retain(u32::MAX),
                ] {
                    let frames = Frames::new(&layout);
                    let observation = Observation::new(&frames);
                    let registers = observation.registers(method);
                    let mut model = registers.model(LocalityState::from(0x82));
                    let start = layout.control + Control::Start.offset();
                    let request = layout.control + Control::Request.offset();
                    frames.write(start.as_u64(), Invoke::INVOKE.bits());
                    assert!(registers.tick(&mut model, false, false).start);
                    let before = model;
                    frames.write(request.as_u64(), written.bits());
                    assert_eq!(registers.tick(&mut model, true, true), Tick::default());
                    assert_eq!(model, before);
                    assert_eq!(observation.status_at_ack.load(Ordering::Relaxed), 0);
                    assert_eq!(observation.acknowledgements.load(Ordering::Relaxed), 1);
                    assert_eq!(registers.read().request, 0);
                    assert_eq!(registers.read().start, Invoke::INVOKE.bits());
                    registers.end();
                    model.finished();
                    registers.tick(&mut model, false, false);
                    assert_eq!(
                        registers.read().status,
                        0,
                        "discarded requests are not replayed"
                    );
                }
            }
        }
    }

    #[test]
    fn a_postcompletion_request_waits_for_host_cleanup_not_a_new_execution() {
        for method in [StartMethod::Crb, StartMethod::CrbAcpi] {
            let frames = Frames::new(&profile());
            let observation = Observation::new(&frames);
            let registers = observation.registers(method);
            let mut model = Model::new(true, LocalityState::from(0x82));
            frames.write(ZERO + 0x4C, Invoke::INVOKE.bits());
            assert!(registers.tick(&mut model, false, false).start);
            frames.write(ZERO + 0x80, u32::from_le_bytes([0x80, 0x01, 0, 0]));
            registers.end();
            assert_eq!(
                observation.response_at_end.load(Ordering::Relaxed),
                frames.read(ZERO + 0x80)
            );
            assert_eq!(observation.status_at_end.load(Ordering::Relaxed), 0);
            frames.write(ZERO + 0x40, Request::IDLE.bits());
            assert!(!registers.tick(&mut model, true, true).start);
            assert_eq!(observation.acknowledgements.load(Ordering::Relaxed), 0);
            assert_eq!(registers.read().request, Request::IDLE.bits());
            assert_eq!(registers.read().status, 0);
            model.finished();
            registers.tick(&mut model, false, false);
            assert_eq!(observation.acknowledgements.load(Ordering::Relaxed), 1);
            assert_eq!(
                observation.status_at_ack.load(Ordering::Relaxed),
                Status::IDLE.bits()
            );
            assert_eq!(registers.read().request, 0);
        }
    }

    #[test]
    fn an_answered_old_flight_does_not_discard_the_next_commands_request() {
        for layout in [profile(), firmware()] {
            for method in [StartMethod::Crb, StartMethod::CrbAcpi] {
                for written in [Request::READY, Request::IDLE] {
                    let frames = Frames::new(&layout);
                    let observation = Observation::new(&frames);
                    let registers = observation.registers(method);
                    let mut model = registers.model(LocalityState::from(0x82));
                    let start = layout.control + Control::Start.offset();
                    let request = layout.control + Control::Request.offset();
                    frames.write(start.as_u64(), Invoke::INVOKE.bits());
                    assert!(registers.tick(&mut model, false, false).start);
                    registers.end();
                    frames.write(request.as_u64(), written.bits());
                    frames.write(start.as_u64(), Invoke::INVOKE.bits());
                    let before = model;
                    assert_eq!(registers.tick(&mut model, true, false), Tick::default());
                    assert_eq!(model, before);
                    assert_eq!(registers.read().request, written.bits());
                    assert_eq!(observation.acknowledgements.load(Ordering::Relaxed), 0);
                    model.finished();
                    assert!(registers.tick(&mut model, false, false).start);
                    let status = if written == Request::IDLE {
                        Status::IDLE.bits()
                    } else {
                        0
                    };
                    assert_eq!(observation.status_at_ack.load(Ordering::Relaxed), status);
                    assert_eq!(registers.read().request, 0);
                    assert_eq!(
                        registers.read().status,
                        0,
                        "the next START leaves the TPM ready"
                    );
                }
            }
        }
    }

    #[test]
    fn a_changed_postcompletion_request_is_not_lost_by_an_execution_discard() {
        for method in [StartMethod::Crb, StartMethod::CrbAcpi] {
            let frames = Frames::new(&profile());
            let observation = Observation::new(&frames);
            let registers = observation.registers(method);
            let mut model = registers.model(LocalityState::from(0x82));
            frames.write(ZERO + 0x4C, Invoke::INVOKE.bits());
            assert!(registers.tick(&mut model, false, false).start);
            frames.write(ZERO + 0x40, Request::READY.bits());
            observation
                .completion_request
                .store(Request::IDLE.bits(), Ordering::Relaxed);
            let before = model;
            registers.tick(&mut model, true, true);
            assert_eq!(model, before);
            assert_eq!(registers.read().start, 0);
            assert_eq!(registers.read().request, Request::IDLE.bits());
            assert_eq!(observation.acknowledgements.load(Ordering::Relaxed), 0);
            registers.tick(&mut model, true, false);
            assert_eq!(
                registers.read().request,
                Request::IDLE.bits(),
                "cleanup still owns the mailbox"
            );
            model.finished();
            registers.tick(&mut model, false, false);
            assert_eq!(registers.read().request, 0);
            assert_eq!(
                observation.status_at_ack.load(Ordering::Relaxed),
                Status::IDLE.bits()
            );
        }
    }

    #[test]
    fn a_simultaneous_start_does_not_replace_the_state_acknowledged() {
        for method in [StartMethod::Crb, StartMethod::CrbAcpi] {
            for written in [
                Request::READY,
                Request::IDLE,
                Request::READY | Request::IDLE,
            ] {
                for start_on_ack in [false, true] {
                    let frames = Frames::new(&profile());
                    let observation = Observation::new(&frames);
                    let registers = observation.registers(method);
                    let mut model = Model::new(true, LocalityState::from(0x82));
                    let status = if written == Request::IDLE {
                        model.request(Request::READY, false);
                        Status::IDLE
                    } else if written == Request::READY {
                        Status::empty()
                    } else {
                        model.status(false)
                    };
                    registers.tick(&mut model, false, false);
                    frames.write(ZERO + 0x40, written.bits());
                    if start_on_ack {
                        observation
                            .start_on_ack
                            .store(Invoke::INVOKE.bits(), Ordering::Relaxed);
                    } else {
                        frames.write(ZERO + 0x4C, Invoke::INVOKE.bits());
                    }
                    assert!(registers.tick(&mut model, false, false).start);
                    assert_eq!(
                        observation.status_at_ack.load(Ordering::Relaxed),
                        status.bits()
                    );
                    assert_eq!(observation.acknowledgements.load(Ordering::Relaxed), 1);
                    assert_eq!(registers.read().request, 0);
                    assert_eq!(registers.read().status, 0, "START leaves the TPM ready");
                }
            }
        }
    }

    #[test]
    fn legacy_acpi_has_no_idle_status_or_ready_protocol_even_at_completion() {
        for layout in [firmware(), profile()] {
            let frames = Frames::new(&layout);
            let observation = Observation::new(&frames);
            let registers = observation.registers(StartMethod::Acpi);
            let mut model = registers.model(LocalityState::new());
            let control = layout.control.as_u64();
            assert!(
                model.locality_state().held_by_zero(),
                "method 2 is always held, even if firmware left locality 0 unassigned"
            );
            if let Some(first) = frames.geometry.localities() {
                for index in 0..tpm::regs::LOCALITIES {
                    for register in [
                        Locality::State,
                        Locality::Status,
                        Locality::Interface,
                        Locality::InterfaceHigh,
                    ] {
                        let at = first + index * LOCALITY_PAGE + register.offset();
                        frames.write(at.as_u64(), u32::MAX);
                    }
                }
            }
            for register in [
                Control::Request,
                Control::Status,
                Control::InterruptEnable,
                Control::InterruptStatus,
            ] {
                frames.write(control + register.offset(), u32::MAX);
            }
            registers.tick(&mut model, false, false);
            assert_eq!(registers.read().status, 0, "idle is not a legacy Error");
            assert_eq!(registers.read().request, 0, "reserved, not cmdReady/goIdle");
            assert_eq!(
                model.status(false),
                Status::IDLE,
                "reserved bits do not request ready"
            );
            assert_eq!(observation.read(Control::InterruptEnable), 0);
            assert_eq!(observation.read(Control::InterruptStatus), 0);
            assert_eq!(registers.read().interface, None);
            assert_eq!(registers.read().locality_state, None);
            assert_eq!(registers.read().locality_status, None);
            if let Some(first) = frames.geometry.localities() {
                for index in 0..tpm::regs::LOCALITIES {
                    for register in [
                        Locality::State,
                        Locality::Control,
                        Locality::Status,
                        Locality::Interface,
                        Locality::InterfaceHigh,
                    ] {
                        let at = first + index * LOCALITY_PAGE + register.offset();
                        assert_eq!(frames.read(at.as_u64()), 0, "no locality interface");
                    }
                }
            }

            frames.write(control + Control::Start.offset(), Invoke::INVOKE.bits());
            let tick = registers.tick(&mut model, false, false);
            assert!(
                tick.start && !tick.dropped,
                "no READY or locality request is needed"
            );
            assert_eq!(registers.read().status, 0);
            if let Some(first) = frames.geometry.localities() {
                let at = first + Locality::Control.offset();
                frames.write(at.as_u64(), LocalityRequest::RELINQUISH.bits());
            }
            registers.tick(&mut model, true, true);
            assert_eq!(registers.read().status, 0);
            frames.write(control + Control::Status.offset(), Status::IDLE.bits());
            let response = u32::from_le_bytes([0x80, 0x01, 0, 0]);
            frames.write(layout.response.at.as_u64(), response);
            registers.end();
            assert_eq!(
                observation.response_at_end.load(Ordering::Relaxed),
                response
            );
            assert_eq!(observation.status_at_end.load(Ordering::Relaxed), 0);
            assert_eq!(registers.read().start, 0);
            model.finished();
            registers.tick(&mut model, false, false);
            assert!(
                model.locality_state().held_by_zero(),
                "locality controls are ignored"
            );
            assert_eq!(
                registers.read().status,
                0,
                "completion is not an Error either"
            );
            assert_eq!(observation.acknowledgements.load(Ordering::Relaxed), 0);
            frames.write(control + Control::Start.offset(), Invoke::INVOKE.bits());
            assert!(
                registers.tick(&mut model, false, false).start,
                "the next command is always held too"
            );
        }
    }
}
