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
//! asks. Requests made while a command runs are left in their register until
//! it has finished, and so is giving the locality up.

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
    /// None while a command runs. Becoming ready and then idle, both asked
    /// at once, ends idle.
    pub const fn request(&mut self, requests: Request, busy: bool) -> Request {
        if busy || !self.holder.zero() {
            return Request::empty();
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

    /// The control area's status, with a command running or not.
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
    /// The control area's request register.
    pub request: u32,
    /// Its status register.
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

    /// Stores `value` in the word.
    fn store(self, value: u32);

    /// Stores `new` in the word if it still holds `old`, answering whether it
    /// did.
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
    /// `TPM_CRB_CTRL_REQ`.
    request: W,
    /// `TPM_CRB_CTRL_STS`.
    status: W,
    /// `TPM_CRB_CTRL_CANCEL`.
    cancel: W,
    /// `TPM_CRB_CTRL_START`.
    start: W,
    /// `TPM_CRB_INT_ENABLE`.
    interrupt_enable: W,
    /// `TPM_CRB_INT_STS`.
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
    /// `interface` is the machine's TPM's interface identifier, both halves,
    /// for a TPM that has localities.
    ///
    /// `None` if `word` reaches no word at an address of a register, which a
    /// `word` reaching every page of the geometry always does.
    pub fn new(
        geometry: &Geometry,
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

    /// Looks at what the guest wrote since the last tick, acts on it in
    /// `model` with a command running or not, and rewrites every register the
    /// guest only reads from it.
    ///
    /// A command the guest started is left for the caller to run, and a
    /// cancel for the caller to pass on: both are only reported here.
    pub fn tick(&self, model: &mut Model, busy: bool) -> Tick {
        if let Some(pages) = &self.localities {
            for (index, page) in pages.iter().enumerate() {
                let written = page.control.take();
                if index == 0 {
                    model.locality(LocalityRequest::from_bits_retain(written), busy);
                }
            }
        }
        let requests = Request::from_bits_retain(self.live.request.load());
        let acted = model.request(requests, busy);
        if !acted.is_empty() {
            self.live.request.clear(acted.bits());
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
        let zero = self.localities.as_ref().map(|pages| &pages[0]);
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
    pub fn end(&self) {
        self.live.start.store(0);
    }

    /// Rewrites every register the guest only reads, and every register of a
    /// locality that is not served.
    fn canonicalize(&self, model: Model, busy: bool) {
        let status = model.status(busy).bits();
        let live = &self.live;
        live.status.store(status);
        live.interrupt_enable.store(0);
        live.interrupt_status.store(0);
        self.buffers(live);
        let Some(pages) = &self.localities else {
            return;
        };
        let state = u32::from(model.locality_state());
        for (index, page) in pages.iter().enumerate() {
            page.state.store(state);
            let granted = if index == 0 {
                model.locality_status()
            } else {
                LocalityStatus::empty()
            };
            page.status.store(granted.bits());
            for (register, value) in page.interface.into_iter().zip(self.fixed.interface) {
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
            self.buffers(area);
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
        assert_eq!(model.status(false), Status::IDLE, "both at once ends idle");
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

        fn registers(&self) -> Registers<&AtomicU32> {
            Registers::new(&self.geometry, [0x0000_4011, 0x1234_1AF4], |gpa| {
                self.word(gpa.as_u64())
            })
            .expect("every register is on a page")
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

    /// Locality 0's page.
    const ZERO: u64 = 0xFED4_0000;

    #[test]
    fn a_command_goes_through_every_register_as_a_driver_drives_it() {
        let frames = Frames::new(&profile());
        let registers = frames.registers();
        let mut model = Model::new(true, LocalityState::new());

        registers.tick(&mut model, false);
        assert_eq!(frames.read(ZERO), 0x80, "valid, held by nobody");
        assert_eq!(frames.read(ZERO + 0x44), Status::IDLE.bits());
        assert_eq!(frames.read(ZERO + 0x58), 0xF80);
        assert_eq!(frames.read(ZERO + 0x5C), 0xFED4_0080);
        assert_eq!(frames.read(ZERO + 0x6C), 0, "the response's high half");

        frames.write(ZERO + 0x08, LocalityRequest::REQUEST.bits());
        registers.tick(&mut model, false);
        assert_eq!(frames.read(ZERO + 0x08), 0, "the request is taken");
        assert_eq!(frames.read(ZERO), 0x82, "valid, held by locality 0");
        assert_eq!(frames.read(ZERO + 0x0C), LocalityStatus::GRANTED.bits());

        frames.write(ZERO + 0x40, Request::READY.bits());
        registers.tick(&mut model, false);
        assert_eq!(frames.read(ZERO + 0x40), 0, "met, and cleared");
        assert_eq!(frames.read(ZERO + 0x44), 0, "ready");

        frames.write(ZERO + 0x4C, 1);
        assert_eq!(
            registers.tick(&mut model, false),
            Tick {
                start: true,
                ..Tick::default()
            }
        );
        assert_eq!(frames.read(ZERO + 0x4C), 1, "left set while it runs");
        frames.write(ZERO + 0x48, 1);
        frames.write(ZERO + 0x40, Request::IDLE.bits());
        assert_eq!(
            registers.tick(&mut model, true),
            Tick {
                cancel: true,
                ..Tick::default()
            }
        );
        assert_eq!(frames.read(ZERO + 0x40), Request::IDLE.bits(), "waits");

        registers.end();
        assert_eq!(frames.read(ZERO + 0x4C), 0);
        registers.tick(&mut model, false);
        assert_eq!(frames.read(ZERO + 0x40), 0);
        assert_eq!(frames.read(ZERO + 0x44), Status::IDLE.bits());
    }

    #[test]
    fn a_store_to_a_register_the_guest_only_reads_is_undone_and_others_are_kept() {
        let frames = Frames::new(&profile());
        let registers = frames.registers();
        let mut model = Model::new(true, LocalityState::new());
        for offset in [0x00, 0x0C, 0x30, 0x34, 0x44, 0x50, 0x54, 0x58, 0x5C, 0x60] {
            frames.write(ZERO + offset, 0xDEAD_BEEF);
        }
        frames.write(ZERO + 0x40, 0x8000_0000);
        registers.tick(&mut model, false);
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
        let registers = frames.registers();
        let mut model = Model::new(true, LocalityState::new());
        let two = ZERO + 2 * LOCALITY_PAGE;
        frames.write(two + 0x08, LocalityRequest::REQUEST.bits());
        frames.write(two + 0x4C, 1);
        frames.write(two + 0x40, Request::READY.bits());
        assert_eq!(registers.tick(&mut model, false), Tick::default());
        assert_eq!(frames.read(two), 0x80, "nobody holds it");
        assert_eq!(frames.read(two + 0x08), 0);
        assert_eq!(frames.read(two + 0x4C), 0);
        assert_eq!(frames.read(two + 0x40), 0);
        assert_eq!(frames.read(two + 0x0C), 0);
        assert_eq!(frames.read(two + 0x30), 0x000A_5A11);

        frames.write(ZERO + 0x08, LocalityRequest::REQUEST.bits());
        registers.tick(&mut model, false);
        assert_eq!(frames.read(two), 0x82, "locality 0 holds it, seen from 2");
        assert_eq!(frames.read(two + 0x0C), 0, "and 2 was granted nothing");
    }

    #[test]
    fn a_start_from_a_locality_that_does_not_hold_the_tpm_is_dropped() {
        let frames = Frames::new(&profile());
        let registers = frames.registers();
        let mut model = Model::new(true, LocalityState::new());
        frames.write(ZERO + 0x4C, 1);
        assert_eq!(
            registers.tick(&mut model, false),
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
        let frames = Frames::new(&Layout {
            control: PhysAddr::new(control),
            localities: false,
            command: Extent {
                at: PhysAddr::new(0x7EF3_E000),
                size: 0x1000,
            },
            response: Extent {
                at: PhysAddr::new(0x1_7EF3_F000),
                size: 0x1000,
            },
        });
        let registers = frames.registers();
        let mut model = Model::new(false, LocalityState::new());
        frames.write(control + 0x0C, 1);
        assert!(registers.tick(&mut model, false).start);
        assert_eq!(frames.read(control + 0x18), 0xF80);
        assert_eq!(frames.read(control + 0x1C), 0x7EF3_E000);
        assert_eq!(frames.read(control + 0x24), 0xF80);
        assert_eq!(frames.read(control + 0x28), 0x7EF3_F000);
        assert_eq!(frames.read(control + 0x2C), 1);
    }
}
