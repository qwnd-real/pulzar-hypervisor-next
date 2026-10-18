//! The command ring a controller is given in place of the guest's: xHCI
//! §4.6.1, §4.9.3 and §5.4.5.
//!
//! The guest's commands are copied, in the guest's order, into a ring of the
//! hypervisor's own, which the controller executes instead. The copy is
//! compacted: the guest's Link TRBs are not copied, and commands of the
//! layer's own sit between the guest's. Every guest command the controller is
//! to execute has exactly one place in the copy — the command, a rewrite of
//! it, or a No Op holding its place that the layer answers once the No Op
//! completes — so the controller's own sequencing of completions, stops and
//! aborts is a faithful timeline of the guest's commands, with the layer's in
//! between.
//!
//! The layer owns the controller's command ring, and keeps the guest's view of
//! its own: whether it runs (Command Ring Running), and where it is. A guest's
//! stop or abort reaches the controller only while one of the guest's
//! commands is in flight, and the layer's commands run whenever the controller
//! does, whatever the guest did to its own ring.
//!
//! # Invariants
//!
//! - Every guest command copied has exactly one place in the ring, and the
//!   copies are in the guest's order.
//! - The controller's doorbell is never to be rung for the ring while a stop it
//!   was asked for is pending: before the stop completes, that is undefined
//!   (xHCI §5.4.5).
//! - Guest commands are copied only while the guest's ring runs and the
//!   controller's ring is neither stopping nor halted.
//! - Whenever the controller's ring stops, no copy of a guest command it did
//!   not execute survives: each becomes a No Op in place, and the guest's ring
//!   is read again from the oldest of them. While its ring is stopped the guest
//!   owns its commands, and may have changed them (xHCI §4.6.1.1).
//! - The controller's Command Ring Control Register is to be written only to
//!   point it at the start of this ring, while it is halted: the pointer holds
//!   bits 63:6 alone, so it cannot name an arbitrary place to resume at.
//! - The layer's commands are placed whenever the controller runs, whether or
//!   not the guest's ring does.

use alloc::{boxed::Box, vec::Vec};
use core::mem;

use heapless::Deque;
use thiserror::Error;

use super::{Cursor, RingError, RingMemory, TRB_BYTES};
use crate::{
    DmaError, DmaSpace, Iova,
    layout::{
        CommandCompletionEventTrb, CompletionCode, LinkTrb, NoOpCommandTrb, Ptr16, Ptr64, Trb,
        TrbView,
    },
};

/// Commands of the layer's own a ring holds before it places them.
pub const QUEUED_COMMANDS: usize = 16;

/// Guest TRBs one pump reads at most, so that the time it takes is bounded.
const PUMP_BUDGET: usize = 256;

/// What a guest command is copied into the ring as.
#[derive(Debug)]
pub enum Placement<T> {
    /// The controller executes this command: the guest's own, or a rewrite
    /// of it.
    Command(Trb, T),
    /// The layer answers the command itself, once a No Op holding its place
    /// completes.
    Placeholder(T),
    /// The command is not copied yet: the copy stops in front of it, and
    /// reaches it again at the next pump.
    Hold,
}

/// Where commands of the layer's own go that must execute immediately before
/// the guest command being copied.
#[derive(Debug)]
pub struct Before<'a, T> {
    /// The ring's queue, empty when the copy of a guest command begins.
    queued: &'a mut Deque<(Trb, T), QUEUED_COMMANDS>,
    /// How many commands the ring has room for besides the guest command.
    room: usize,
}

impl<T> Before<'_, T> {
    /// Places `command` before the guest command being copied, unless the ring
    /// has no room for it as well, in which case it is handed back. A command
    /// placed here is placed even if the guest command is then held.
    ///
    /// # Errors
    ///
    /// The command and its tag, if there is no room for them.
    pub fn push(&mut self, command: Trb, tag: T) -> Result<(), (Trb, T)> {
        if self.queued.len() >= self.room {
            return Err((command, tag));
        }
        self.queued.push_back((command, tag))
    }
}

/// How a command ring is told to stop (xHCI Table 5-24).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopKind {
    /// Command Stop: once the command executing completes.
    Stop,
    /// Command Abort: terminating the command executing.
    Abort,
}

/// What a guest's stop or abort of its command ring comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum StopAction {
    /// Nothing reaches the controller: the guest's ring does not run, so the
    /// write is ignored (xHCI Table 5-24), or a stop is already on its way and
    /// the guest is told when it completes.
    None,
    /// The controller's Command Ring Control Register is to be written with
    /// this.
    Write(StopKind),
    /// None of the guest's commands is in flight: the guest is to be shown a
    /// Command Ring Stopped event pointing here, at once. The controller's
    /// ring keeps running the layer's commands.
    Report(Iova),
}

/// What a Command Completion Event of the controller's means.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub enum Completion<T> {
    /// A guest command completed: the event is the guest's, with its pointer
    /// `at`, the command's address in the guest's ring.
    Guest {
        /// The command's address in the guest's ring.
        at: Iova,
        /// The tag it was copied with.
        tag: T,
    },
    /// The No Op holding the place of a guest command the layer answers
    /// completed: the layer answers the command now, with its pointer `at` —
    /// or, if the No Op was aborted at the guest's request, tells the guest
    /// its command was.
    Placeholder {
        /// The command's address in the guest's ring.
        at: Iova,
        /// The tag it was copied with.
        tag: T,
    },
    /// A command of the layer's own completed.
    Hidden(T),
    /// A No Op that replaced an abandoned guest copy completed: the copy's
    /// tag is handed back.
    Void(T),
    /// The controller's ring stopped. With `report`, the guest had asked it
    /// to, and is to be shown a Command Ring Stopped event pointing there: at
    /// the oldest of its commands not executed.
    Stopped {
        /// Where the guest's Command Ring Stopped event points, if the guest
        /// is to be shown one.
        report: Option<Iova>,
    },
}

/// Why a command ring could not do what it was asked to.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum CommandError {
    /// The guest's command ring could not be read.
    #[error("the guest's command ring could not be read: {0}")]
    Guest(#[from] RingError),
    /// The ring's own memory could not be reached.
    #[error("the command ring could not be reached: {0}")]
    Memory(DmaError),
    /// The memory given for the ring is not 64-byte aligned, or holds fewer
    /// than three TRBs.
    #[error("{bytes:#x} bytes at {at:#x} cannot hold a command ring")]
    Unusable {
        /// Where the memory begins.
        at: Iova,
        /// How long it is.
        bytes: u64,
    },
    /// A completion names a command other than the oldest the controller has
    /// not completed: what the layer knows of the controller's ring is lost.
    #[error("a completion names {at:#x}, not the command the controller completes next")]
    Unexpected {
        /// The command the completion names.
        at: Iova,
    },
    /// A guest command was aborted without the guest requesting an abort.
    /// Its effects are unknown, so the controller must be stopped rather
    /// than the command silently copied again.
    #[error("a guest command at {at:#x} was aborted without the guest requesting it")]
    UnrequestedAbort {
        /// The command's address in the controller's ring.
        at: Iova,
    },
}

/// One place in the ring.
#[derive(Debug)]
enum Entry<T> {
    /// Nothing the controller has not completed.
    Free,
    /// A copy of a guest command, from `from` in the guest's ring.
    Guest {
        /// Where the guest's ring was when the command was read.
        from: Cursor,
        /// The command's tag.
        tag: T,
    },
    /// A No Op holding the place of the guest command at `from`.
    Placeholder {
        /// Where the guest's ring was when the command was read.
        from: Cursor,
        /// The command's tag.
        tag: T,
    },
    /// A command of the layer's own.
    Hidden {
        /// The command's tag.
        tag: T,
    },
    /// A No Op that replaced the copy of an abandoned guest command.
    Void {
        /// The copy's tag.
        tag: T,
    },
}

impl<T> Entry<T> {
    /// Whether the entry stands for a guest command.
    const fn is_guests(&self) -> bool {
        matches!(self, Self::Guest { .. } | Self::Placeholder { .. })
    }

    /// The entry once its guest command is abandoned, and where the command
    /// was read from: the copy of a guest command becomes a void keeping its
    /// tag, anything else stays as it is.
    fn abandon(self) -> (Self, Option<Cursor>) {
        match self {
            Self::Guest { from, tag } | Self::Placeholder { from, tag } => {
                (Self::Void { tag }, Some(from))
            }
            other => (other, None),
        }
    }
}

/// The controller's command ring, as the layer drives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Run {
    /// The controller is halted.
    Halted,
    /// The controller runs and its ring is stopped: a doorbell starts it.
    Stopped,
    /// The ring runs (Command Ring Running), busy or waiting.
    Running,
    /// A stop or abort was written; the ring stops when the controller says
    /// so. `guest` is what the guest asked for meanwhile, if anything.
    Stopping {
        /// The strongest stop the guest asked for, if it asked.
        guest: Option<StopKind>,
    },
}

/// The command ring a controller executes in place of the guest's, and the
/// guest's view of its own.
///
/// `M` is the ring's memory and `T` the tag the layer gives each command it
/// places, handed back when the command completes or is abandoned.
#[derive(Debug)]
pub struct CommandRing<M, T> {
    /// The ring: its places, then a Link TRB back to the first.
    memory: M,
    /// Where the ring begins.
    base: Ptr64,
    /// The Link TRB closing the ring, but for its Cycle bit.
    link: LinkTrb,
    /// What each place holds.
    entries: Box<[Entry<T>]>,
    /// The place the next command goes to.
    enqueue: usize,
    /// The oldest place the controller has not completed.
    dequeue: usize,
    /// Places the controller has not completed.
    used: usize,
    /// The Producer Cycle State.
    pcs: bool,
    /// The controller's ring.
    run: Run,
    /// Whether the guest's ring runs, as the guest sees it: Command Ring
    /// Running.
    guest_running: bool,
    /// The next command of the guest's not yet copied.
    cursor: Cursor,
    /// Commands of the layer's own not yet placed.
    queued: Deque<(Trb, T), QUEUED_COMMANDS>,
}

impl<M: RingMemory, T> CommandRing<M, T> {
    /// A ring in `memory`, which is zeroed, for a guest whose command ring
    /// begins at `guest`. The controller is taken to be halted.
    ///
    /// # Errors
    ///
    /// [`CommandError::Unusable`] unless `memory` is 64-byte aligned and holds
    /// at least three TRBs, or [`CommandError::Memory`] if it could not be
    /// written.
    pub fn new(memory: M, guest: Cursor) -> Result<Self, CommandError> {
        let at = memory.iova();
        let bytes = memory.bytes();
        let unusable = CommandError::Unusable { at, bytes };
        if bytes < 3 * TRB_BYTES {
            return Err(unusable);
        }
        let base = Ptr64::new(at).ok_or(unusable)?;
        let first = Ptr16::new(at).ok_or(unusable)?;
        let places = usize::try_from(bytes / TRB_BYTES - 1).map_err(|_| unusable)?;
        let ring = Self {
            memory,
            base,
            link: LinkTrb::typed()
                .with_ring_segment_pointer(first)
                .with_toggle_cycle(true),
            entries: (0..places)
                .map(|_| Entry::Free)
                .collect::<Vec<_>>()
                .into_boxed_slice(),
            enqueue: 0,
            dequeue: 0,
            used: 0,
            pcs: true,
            run: Run::Halted,
            guest_running: false,
            cursor: guest,
            queued: Deque::new(),
        };
        ring.write_link(false)?;
        Ok(ring)
    }

    /// Where the controller's Command Ring Control Register is to point, with
    /// Ring Cycle State 1: the ring's first place.
    #[must_use]
    pub const fn pointer(&self) -> Ptr64 {
        self.base
    }

    /// The ring's memory, to be retired once the controller no longer reads
    /// it.
    pub fn into_memory(self) -> M {
        self.memory
    }

    /// Whether the guest's ring runs, as the guest sees it: Command Ring
    /// Running.
    #[must_use]
    pub const fn guest_running(&self) -> bool {
        self.guest_running
    }

    /// Whether the oldest command the controller has not completed is one of
    /// the layer's own: the one it executes, or executes next.
    #[must_use]
    pub fn executing_hidden(&self) -> bool {
        self.used != 0 && matches!(self.entries[self.dequeue], Entry::Hidden { .. })
    }

    /// Whether a requested stop or abort still awaits Command Ring Stopped.
    #[must_use]
    pub const fn waiting_for_stop(&self) -> bool {
        matches!(self.run, Run::Stopping { .. })
    }

    /// Whether the guest still needs the reply to a stop awaiting hardware.
    #[must_use]
    pub const fn guest_stop_pending(&self) -> bool {
        matches!(self.run, Run::Stopping { guest: Some(_) })
    }

    /// The controller started running (USBSTS.HCH cleared): its ring is
    /// stopped until a doorbell.
    pub fn started(&mut self) {
        if self.run == Run::Halted {
            self.run = Run::Stopped;
        }
    }

    /// The controller halted (USBSTS.HCH): its ring no longer runs, and the
    /// guest's neither, as Command Ring Running clears with Run/Stop (xHCI
    /// Table 5-24). Every copy of a guest command not executed is abandoned.
    ///
    /// Returns where the Command Ring Stopped event the guest asked for
    /// points, if the halt ended a stop it asked for before the controller
    /// reported it.
    ///
    /// # Errors
    ///
    /// [`CommandError::Memory`] if the ring could not be rewritten, or
    /// [`CommandError::Guest`] if the guest's ring could not be read.
    pub fn halted(&mut self, guest: &impl DmaSpace) -> Result<Option<Iova>, CommandError> {
        let asked = self.guest_stop_pending();
        self.run = Run::Halted;
        self.guest_running = false;
        self.abandon()?;
        if asked {
            Ok(Some(self.resting(guest)?))
        } else {
            Ok(None)
        }
    }

    /// The guest rang the doorbell of its command ring: unless the controller
    /// is halted, the guest's ring runs (xHCI Table 5-24). The ring is to be
    /// pumped next.
    pub fn guest_doorbell(&mut self) {
        if self.run != Run::Halted {
            self.guest_running = true;
        }
    }

    /// The guest wrote its Command Ring Control Register's pointer and Ring
    /// Cycle State, which take effect only while its ring is stopped (xHCI
    /// Table 5-24).
    pub fn guest_pointer(&mut self, pointer: Ptr64, rcs: bool) {
        if !self.guest_running {
            self.cursor = Cursor::new(pointer, rcs);
        }
    }

    /// Queues a command of the layer's own, to be placed at the next pump.
    ///
    /// # Errors
    ///
    /// The command and its tag, if [`QUEUED_COMMANDS`] commands are queued
    /// already.
    pub fn queue(&mut self, command: Trb, tag: T) -> Result<(), (Trb, T)> {
        self.queued.push_back((command, tag))
    }

    /// The tags of the commands the controller has not completed, then of the
    /// layer's own queued, oldest first.
    pub fn pending(&self) -> impl Iterator<Item = &T> {
        let placed = self
            .places()
            .filter_map(|index| match &self.entries[index] {
                Entry::Free => None,
                Entry::Guest { tag, .. }
                | Entry::Placeholder { tag, .. }
                | Entry::Hidden { tag }
                | Entry::Void { tag } => Some(tag),
            });
        placed.chain(self.queued.iter().map(|(_, tag)| tag))
    }

    /// Places the layer's queued commands, then copies the guest's, read from
    /// `guest`, for as long as the ring has room, the guest's ring runs, and a
    /// pump's budget lasts. `copy` is given each guest command and its
    /// address, and where to put commands of the layer's own that must execute
    /// immediately before it.
    ///
    /// Returns whether the controller's doorbell for its command ring is to be
    /// rung.
    ///
    /// A guest command `copy` puts commands before is copied once they fit
    /// with it, which they always do in a ring holding nothing else with one
    /// place to spare: `copy` must not ask for more than that.
    ///
    /// # Errors
    ///
    /// [`CommandError::Guest`] if the guest's ring could not be read, or
    /// [`CommandError::Memory`] if the ring could not be written. Whatever was
    /// placed before the error stays placed.
    pub fn pump(
        &mut self,
        guest: &impl DmaSpace,
        mut copy: impl FnMut(Iova, Trb, &mut Before<'_, T>) -> Placement<T>,
    ) -> Result<bool, CommandError> {
        if !matches!(self.run, Run::Stopped | Run::Running) {
            return Ok(false);
        }
        let mut placed = false;
        let mut advanced = false;
        for _ in 0..PUMP_BUDGET {
            placed |= self.place_queued()?;
            if !self.queued.is_empty() || !self.guest_running || self.free() == 0 {
                break;
            }
            let Some(command) = self.cursor.peek(guest)? else {
                break;
            };
            let from = self.cursor;
            let room = self.free() - 1;
            let placement = copy(
                from.at(),
                command,
                &mut Before {
                    queued: &mut self.queued,
                    room,
                },
            );
            placed |= self.place_queued()?;
            let (command, entry) = match placement {
                Placement::Hold => break,
                Placement::Command(command, tag) => (command, Entry::Guest { from, tag }),
                Placement::Placeholder(tag) => (
                    NoOpCommandTrb::typed().into_trb(),
                    Entry::Placeholder { from, tag },
                ),
            };
            self.place(command, entry)?;
            placed = true;
            self.cursor.advance()?;
            advanced = true;
        }
        if advanced {
            // A consumer's Dequeue Pointer moves past a Link TRB handed over as
            // soon as it advances onto it (xHCI §4.9.2.2), and the guest may
            // rewrite a Link TRB it knows a consumer to be past.
            self.cursor.peek(guest)?;
        }
        let ring = placed || (self.run == Run::Stopped && self.used != 0);
        if ring {
            self.run = Run::Running;
        }
        Ok(ring)
    }

    /// The guest wrote Command Stop or Command Abort to its Command Ring
    /// Control Register, its ring being read from `guest`.
    ///
    /// # Errors
    ///
    /// [`CommandError::Guest`] if the guest's ring could not be read.
    pub fn guest_stop(
        &mut self,
        guest: &impl DmaSpace,
        kind: StopKind,
    ) -> Result<StopAction, CommandError> {
        if !self.guest_running {
            return Ok(StopAction::None);
        }
        let in_flight = self.places().any(|index| self.entries[index].is_guests());
        match self.run {
            Run::Running if in_flight => {
                let executing_guests = matches!(self.entries[self.dequeue], Entry::Guest { .. });
                let write = if kind == StopKind::Abort && executing_guests {
                    StopKind::Abort
                } else {
                    StopKind::Stop
                };
                self.run = Run::Stopping { guest: Some(kind) };
                Ok(StopAction::Write(write))
            }
            Run::Stopping { guest: asked } if in_flight => {
                let strongest = if asked == Some(StopKind::Abort) {
                    StopKind::Abort
                } else {
                    kind
                };
                self.run = Run::Stopping {
                    guest: Some(strongest),
                };
                Ok(StopAction::None)
            }
            // No copy of a guest command is in flight, as none is on a stopped
            // or halted ring: the guest is answered now, so a stop on its way
            // is the layer's alone from here on.
            _ => {
                if let Run::Stopping { .. } = self.run {
                    self.run = Run::Stopping { guest: None };
                }
                self.guest_running = false;
                Ok(StopAction::Report(self.resting(guest)?))
            }
        }
    }

    /// What `event`, a Command Completion Event of the controller's, means,
    /// the guest's ring being read from `guest`.
    ///
    /// # Errors
    ///
    /// [`CommandError::Unexpected`] if the event names a command other than
    /// the oldest the controller has not completed, or reports a stop nobody
    /// asked for; [`CommandError::UnrequestedAbort`] if a guest command was
    /// aborted without the guest requesting it; [`CommandError::Memory`] or
    /// [`CommandError::Guest`] if, at a stop, the ring could not be rewritten
    /// or the guest's ring read.
    pub fn complete(
        &mut self,
        guest: &impl DmaSpace,
        event: CommandCompletionEventTrb,
    ) -> Result<Completion<T>, CommandError> {
        let at = event.command_trb_pointer().iova();
        let code = event.completion_code().known();
        if code == Some(CompletionCode::CommandRingStopped) {
            return self.stopped(guest, at);
        }
        if self.used == 0 || at != self.address(self.dequeue) {
            return Err(CommandError::Unexpected { at });
        }
        let asked_abort = self.run
            == Run::Stopping {
                guest: Some(StopKind::Abort),
            };
        if code == Some(CompletionCode::CommandAborted)
            && !asked_abort
            && self.entries[self.dequeue].is_guests()
        {
            // Aborting need not undo device-side effects, such as the
            // SET_ADDRESS request of Address Device (xHCI §4.6.1.2).
            return Err(CommandError::UnrequestedAbort { at });
        }
        let entry = mem::replace(&mut self.entries[self.dequeue], Entry::Free);
        self.dequeue = (self.dequeue + 1) % self.entries.len();
        self.used -= 1;
        Ok(match entry {
            Entry::Guest { from, tag } => Completion::Guest { at: from.at(), tag },
            Entry::Placeholder { from, tag } => Completion::Placeholder { at: from.at(), tag },
            Entry::Hidden { tag } => Completion::Hidden(tag),
            Entry::Void { tag } => Completion::Void(tag),
            Entry::Free => return Err(CommandError::Unexpected { at }),
        })
    }

    /// The controller reported its ring stopped, its Dequeue Pointer at
    /// `at`.
    fn stopped(&mut self, guest: &impl DmaSpace, at: Iova) -> Result<Completion<T>, CommandError> {
        let Run::Stopping { guest: asked } = self.run else {
            // A halt ends a stop before the controller may report it, and the
            // stop was answered then.
            return if self.run == Run::Halted {
                Ok(Completion::Stopped { report: None })
            } else {
                Err(CommandError::Unexpected { at })
            };
        };
        // A controller that has not followed the Link TRB yet reports the
        // Link TRB's address for the first place.
        let at_link = self.dequeue == 0 && at == self.address(self.entries.len());
        if at != self.address(self.dequeue) && !at_link {
            return Err(CommandError::Unexpected { at });
        }
        self.run = Run::Stopped;
        self.abandon()?;
        let report = match asked {
            Some(_) => {
                self.guest_running = false;
                Some(self.resting(guest)?)
            }
            None => None,
        };
        Ok(Completion::Stopped { report })
    }

    /// Turns every copy of a guest command the controller has not executed
    /// into a No Op in place, and reads the guest's ring again from the oldest
    /// of them.
    fn abandon(&mut self) -> Result<(), CommandError> {
        let mut oldest = None;
        for offset in 0..self.used {
            let index = (self.dequeue + offset) % self.entries.len();
            if !self.entries[index].is_guests() {
                continue;
            }
            let at = self.address(index);
            let cycle = self
                .memory
                .read_trb(at)
                .map_err(CommandError::Memory)?
                .cycle_bit();
            let no_op = NoOpCommandTrb::typed().with_cycle_bit(cycle).into_trb();
            self.memory
                .publish_trb(at, no_op)
                .map_err(CommandError::Memory)?;
            let (entry, from) = mem::replace(&mut self.entries[index], Entry::Free).abandon();
            self.entries[index] = entry;
            if let Some(from) = from {
                oldest.get_or_insert(from);
            }
        }
        if let Some(from) = oldest {
            self.cursor = from;
        }
        Ok(())
    }

    /// Where the guest's ring rests: its next command not copied, past any
    /// Link TRB handed to the consumer, as a controller's Dequeue Pointer is
    /// (xHCI §4.9.2.2).
    fn resting(&mut self, guest: &impl DmaSpace) -> Result<Iova, CommandError> {
        self.cursor.peek(guest)?;
        Ok(self.cursor.at())
    }

    /// Places the layer's queued commands, as many as the ring has room for.
    /// Returns whether it placed any.
    fn place_queued(&mut self) -> Result<bool, CommandError> {
        let mut placed = false;
        while self.free() != 0 {
            let Some((command, tag)) = self.queued.pop_front() else {
                break;
            };
            self.place(command, Entry::Hidden { tag })?;
            placed = true;
        }
        Ok(placed)
    }

    /// Writes `command` at the next place, standing for `entry`, and hands the
    /// Link TRB over when the place is the last.
    fn place(&mut self, command: Trb, entry: Entry<T>) -> Result<(), CommandError> {
        let at = self.address(self.enqueue);
        self.memory
            .publish_trb(at, command.with_cycle_bit(self.pcs))
            .map_err(CommandError::Memory)?;
        self.entries[self.enqueue] = entry;
        self.used += 1;
        self.enqueue += 1;
        if self.enqueue == self.entries.len() {
            self.write_link(self.pcs)?;
            self.pcs = !self.pcs;
            self.enqueue = 0;
        }
        Ok(())
    }

    /// Writes the Link TRB closing the ring with Cycle bit `cycle`.
    fn write_link(&self, cycle: bool) -> Result<(), CommandError> {
        let at = self.address(self.entries.len());
        self.memory
            .publish_trb(at, self.link.with_cycle_bit(cycle).into_trb())
            .map_err(CommandError::Memory)
    }

    /// Places that may be taken, keeping one free so that a full ring is not
    /// an empty one (xHCI §4.9).
    fn free(&self) -> usize {
        self.entries.len() - 1 - self.used
    }

    /// The places the controller has not completed, oldest first.
    fn places(&self) -> impl Iterator<Item = usize> {
        (0..self.used).map(|offset| (self.dequeue + offset) % self.entries.len())
    }

    /// The address of place `index`; the Link TRB's for the number of places.
    fn address(&self, index: usize) -> Iova {
        Iova::new(self.base.iova().as_u64() + TRB_BYTES * index as u64)
    }
}

#[cfg(test)]
mod tests {
    //! The command ring between a reference guest and a reference controller,
    //! against what a guest may see of a controller's command ring: its
    //! commands completed once each and in its order, aborted only when it
    //! asked, and a stop reported once for each it asked for, pointing at its
    //! oldest command not executed.

    use alloc::{collections::BTreeSet, vec::Vec};

    use proptest::prelude::*;

    use super::{CommandError, CommandRing, Completion, Placement, StopAction, StopKind};
    use crate::{
        DmaSpace, Iova,
        iova::TestMemory,
        layout::{CommandCompletionEventTrb, CompletionCode, Ptr16, Ptr64, Trb, TrbType, TrbView},
        ring::{
            Cursor,
            model::{self, CommandController, Producer, TestRun},
        },
    };

    /// Where the ring the controller executes is.
    const SHADOW: u64 = 0x80_0000;

    /// The number of the first command of the layer's own.
    const HIDDEN: u64 = 1_000_000;

    /// What a command was copied as.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Tag {
        /// The guest command of this number.
        Guest(u64),
        /// The command of the layer's own of this number.
        Hidden(u64),
    }

    /// A command numbered `number`: its parameter, which a No Op Command
    /// leaves reserved, tells it apart.
    fn command(number: u64) -> Trb {
        Trb::new()
            .with_parameter(number)
            .with_trb_type(TrbType::NoOpCommand.into())
    }

    /// What the guest, the layer and the controller do.
    #[derive(Clone, Debug)]
    enum Action {
        /// The guest publishes this many commands.
        Publish(u64),
        /// The guest rings its command ring's doorbell.
        Doorbell,
        /// The guest stops or aborts its command ring.
        Stop(StopKind),
        /// The guest writes its ring's pointer: a wild one while its ring
        /// runs, which must be ignored, else where it resumes anyway.
        Point,
        /// The controller does this many steps of work.
        Step(u8),
        /// This many of the controller's events reach the layer.
        Deliver(u8),
        /// The layer queues this many commands of its own.
        Hidden(u8),
        /// The guest sets or clears Run/Stop.
        RunStop(bool),
        /// The guest grows its ring.
        Grow {
            /// The new segment's TRBs, its Link TRB included.
            trbs: u64,
            /// Where in its page it begins, in 64-byte units.
            offset: u64,
            /// How it is initialized.
            cycle_of_producer: bool,
        },
    }

    /// Any action.
    fn action() -> impl Strategy<Value = Action> {
        prop_oneof![
            4 => (1..=3_u64).prop_map(Action::Publish),
            3 => Just(Action::Doorbell),
            1 => Just(Action::Stop(StopKind::Stop)),
            1 => Just(Action::Stop(StopKind::Abort)),
            1 => Just(Action::Point),
            5 => (1..=4_u8).prop_map(Action::Step),
            4 => (1..=4_u8).prop_map(Action::Deliver),
            2 => (1..=3_u8).prop_map(Action::Hidden),
            1 => any::<bool>().prop_map(Action::RunStop),
            1 => (2..=12_u64, 0..=50_u64, any::<bool>()).prop_map(|(trbs, offset, cycle_of_producer)| {
                Action::Grow { trbs, offset, cycle_of_producer }
            }),
        ]
    }

    /// The guest, the layer's ring and the controller, and what the guest
    /// was shown so far.
    struct Bench<'m> {
        /// All memory: the guest's and the ring's.
        memory: &'m TestMemory,
        /// The guest producing its command ring.
        guest: Producer<'m>,
        /// The layer's ring.
        ring: CommandRing<TestRun<'m>, Tag>,
        /// The controller executing it.
        controller: CommandController,
        /// The layer's commands queued and not completed.
        hidden: BTreeSet<u64>,
        /// Commands of the layer's own made so far.
        made: u64,
        /// Guest commands the layer held once already.
        held: BTreeSet<u64>,
        /// Whether the guest's ring runs, as the guest sees it.
        running: bool,
        /// Run/Stop.
        run_stop: bool,
        /// The strongest stop the guest asked for that it was not answered.
        asked: Option<StopKind>,
        /// Where the guest's ring was last seen to be by the guest: past its
        /// last command completed.
        dequeue: Iova,
        /// Guest commands completed.
        completed: u64,
    }

    impl<'m> Bench<'m> {
        /// A guest ring of `shape` and a ring of `places` places for the
        /// controller, started.
        fn new(memory: &'m TestMemory, shape: &model::Shape, trbs: u64, eager_links: bool) -> Self {
            let guest = Producer::new(memory, shape);
            let (start, cycle) = guest.start();
            let pointer = Ptr64::new(start).expect("a 64-byte aligned ring");
            let run = TestRun::new(memory, Iova::new(SHADOW), trbs * 16);
            let ring = CommandRing::new(run, Cursor::new(pointer, cycle)).expect("a ring");
            let mut controller = CommandController::new(eager_links);
            controller.point(ring.pointer().iova(), true);
            let mut bench = Self {
                memory,
                guest,
                ring,
                controller,
                hidden: BTreeSet::new(),
                made: 0,
                held: BTreeSet::new(),
                running: false,
                run_stop: false,
                asked: None,
                dequeue: start,
                completed: 0,
            };
            bench.act(&Action::RunStop(true));
            bench
        }

        /// Does `action`.
        fn act(&mut self, action: &Action) {
            match *action {
                Action::Publish(count) => {
                    let first = self.guest_commands() + 1;
                    let commands: Vec<Trb> = (first..first + count).map(command).collect();
                    self.guest.publish(&commands, false);
                }
                Action::Doorbell => {
                    self.ring.guest_doorbell();
                    self.running |= self.run_stop;
                    self.pump();
                }
                Action::Stop(kind) => self.stop(kind),
                Action::Point => {
                    if self.running {
                        let wild = Ptr64::new(Iova::new(0x7FFF_0000)).expect("aligned");
                        self.ring.guest_pointer(wild, true);
                    } else {
                        let (at, cycle) = self.guest.resume();
                        if let Some(pointer) = Ptr64::new(at) {
                            self.ring.guest_pointer(pointer, cycle);
                        }
                    }
                }
                Action::Step(steps) => {
                    for _ in 0..steps {
                        self.controller.step(self.memory);
                    }
                }
                Action::Deliver(events) => {
                    for _ in 0..events {
                        self.deliver();
                    }
                }
                Action::Hidden(count) => {
                    for _ in 0..count {
                        self.made += 1;
                        let number = self.made;
                        if self
                            .ring
                            .queue(command(HIDDEN + number), Tag::Hidden(number))
                            .is_ok()
                        {
                            self.hidden.insert(number);
                        }
                    }
                    self.pump();
                }
                Action::RunStop(true) if !self.run_stop => {
                    self.controller.run();
                    self.ring.started();
                    self.run_stop = true;
                    self.pump();
                }
                Action::RunStop(false) if self.run_stop => {
                    self.controller.halt(self.memory);
                    while self.deliver() {}
                    if let Some(at) = self.ring.halted(self.memory).expect("a halt") {
                        self.stopped(at);
                    }
                    self.run_stop = false;
                    self.running = false;
                    assert_eq!(self.asked, None, "a stop asked for went unanswered");
                }
                Action::RunStop(_) => {}
                Action::Grow {
                    trbs,
                    offset,
                    cycle_of_producer,
                } => {
                    let dequeue = self.guest.oldest().unwrap_or(self.dequeue);
                    self.guest
                        .grow(trbs, offset * 4, cycle_of_producer, dequeue);
                }
            }
            assert_eq!(self.ring.guest_running(), self.running);
        }

        /// Guest commands published so far.
        fn guest_commands(&self) -> u64 {
            self.completed + self.guest.pending() as u64
        }

        /// The guest wrote Command Stop or Command Abort.
        fn stop(&mut self, kind: StopKind) {
            let was_running = self.running;
            if was_running {
                self.asked = Some(match (self.asked, kind) {
                    (Some(StopKind::Abort), _) | (_, StopKind::Abort) => StopKind::Abort,
                    _ => StopKind::Stop,
                });
            }
            match self.ring.guest_stop(self.memory, kind).expect("a stop") {
                StopAction::None => {}
                StopAction::Write(written) => {
                    assert!(was_running);
                    assert!(
                        written == StopKind::Stop || kind == StopKind::Abort,
                        "a stop the guest asked for became an abort"
                    );
                    self.controller.stop(written);
                }
                StopAction::Report(at) => self.stopped(at),
            }
        }

        /// Pumps the ring, as the layer does after anything that may give it
        /// work, and rings the controller's doorbell if asked to. Returns
        /// whether it was asked to.
        fn pump(&mut self) -> bool {
            let Self {
                ring,
                memory,
                held,
                hidden,
                made,
                ..
            } = self;
            let ring_doorbell = ring
                .pump(*memory, |_, trb, before| {
                    let number = trb.parameter();
                    if number % 5 == 0 && held.insert(number) {
                        return Placement::Hold;
                    }
                    if number % 7 == 0 {
                        let mine = *made + 1;
                        if before
                            .push(command(HIDDEN + mine), Tag::Hidden(mine))
                            .is_err()
                        {
                            return Placement::Hold;
                        }
                        *made = mine;
                        hidden.insert(mine);
                    }
                    if number % 3 == 0 {
                        Placement::Placeholder(Tag::Guest(number))
                    } else {
                        Placement::Command(trb, Tag::Guest(number))
                    }
                })
                .expect("a pump");
            if ring_doorbell {
                self.controller.doorbell();
            }
            ring_doorbell
        }

        /// Hands the controller's oldest event to the layer, and returns
        /// whether there was one.
        fn deliver(&mut self) -> bool {
            let Some(event) = self.controller.event() else {
                return false;
            };
            let code = event.completion_code().known();
            match self
                .ring
                .complete(self.memory, event)
                .expect("a completion")
            {
                Completion::Guest {
                    at,
                    tag: Tag::Guest(number),
                } => {
                    let code = code.expect("a defined code");
                    self.completed(at, number, code);
                }
                Completion::Placeholder {
                    at,
                    tag: Tag::Guest(number),
                } => {
                    let code = if code == Some(CompletionCode::CommandAborted) {
                        CompletionCode::CommandAborted
                    } else {
                        CompletionCode::Success
                    };
                    self.completed(at, number, code);
                }
                Completion::Hidden(Tag::Hidden(number)) => {
                    assert!(self.hidden.remove(&number), "{number} completed twice");
                }
                Completion::Void(_) => {}
                Completion::Stopped { report } => {
                    if let Some(at) = report {
                        self.stopped(at);
                    }
                }
                other => panic!("a completion of the wrong kind: {other:?}"),
            }
            self.pump();
            true
        }

        /// The guest is shown its command `number` at `at` completed with
        /// `code`.
        fn completed(&mut self, at: Iova, number: u64, code: CompletionCode) {
            assert!(self.running, "a command completed on a stopped ring");
            let (expected, trb) = self.guest.retire().expect("a command in flight");
            assert_eq!(at, expected, "commands complete in the guest's order");
            assert_eq!(trb.parameter(), number);
            assert!(
                code != CompletionCode::CommandAborted || self.asked == Some(StopKind::Abort),
                "a command aborted the guest did not abort"
            );
            self.completed += 1;
            self.dequeue = Iova::new(at.as_u64() + 16);
        }

        /// The guest is shown a Command Ring Stopped event pointing at `at`.
        fn stopped(&mut self, at: Iova) {
            assert!(self.asked.is_some(), "a stop the guest did not ask for");
            assert_eq!(
                at,
                self.guest.resume().0,
                "a stop points at the next command"
            );
            self.asked = None;
            self.running = false;
        }

        /// Runs everything to completion: the controller started, the guest's
        /// ring rung whenever it was seen to stop, and the controller worked
        /// until it has nothing left.
        fn finish(&mut self) {
            self.act(&Action::RunStop(true));
            for _ in 0..100_000 {
                if !self.running {
                    self.act(&Action::Doorbell);
                }
                self.controller.step(self.memory);
                while self.deliver() {}
                let done = self.guest.pending() == 0 && self.hidden.is_empty();
                if self.controller.idle(self.memory) && !self.pump() && done {
                    break;
                }
            }
            assert_eq!(self.guest.pending(), 0, "every guest command completes");
            assert!(
                self.hidden.is_empty(),
                "every command of the layer's completes"
            );
        }
    }

    proptest! {
        #[test]
        fn a_guest_sees_its_commands_as_a_controller_of_its_own_would_run_them(
            shape in model::shape(4),
            trbs in 4..=24_u64,
            eager_links in any::<bool>(),
            actions in prop::collection::vec(action(), 1..150),
        ) {
            let memory = TestMemory::new();
            let mut bench = Bench::new(&memory, &shape, trbs, eager_links);
            for action in &actions {
                bench.act(action);
            }
            bench.finish();
        }
    }

    /// A bench with a single-segment guest ring of 16 TRBs and a ring of
    /// `trbs` TRBs, controllers following Link TRBs eagerly.
    fn bench(memory: &TestMemory, trbs: u64) -> Bench<'_> {
        Bench::new(memory, &model::Shape::single(16), trbs, true)
    }

    #[test]
    fn memory_that_cannot_hold_a_ring_is_refused() {
        let memory = TestMemory::new();
        let cursor = Cursor::new(Ptr64::new(Iova::new(0x1000)).expect("aligned"), true);
        for (at, bytes) in [(0x4_0000, 32), (0x5_0010, 64)] {
            let run = TestRun::new(&memory, Iova::new(at), bytes);
            assert_eq!(
                CommandRing::<_, Tag>::new(run, cursor).map(|_| ()),
                Err(CommandError::Unusable {
                    at: Iova::new(at),
                    bytes
                })
            );
        }
    }

    #[test]
    fn the_layers_commands_run_while_the_guests_ring_is_stopped() {
        let memory = TestMemory::new();
        let mut bench = bench(&memory, 8);
        bench.act(&Action::Hidden(3));
        for _ in 0..10 {
            bench.act(&Action::Step(1));
            bench.act(&Action::Deliver(1));
        }
        assert!(bench.hidden.is_empty());
        assert!(!bench.ring.guest_running());
    }

    #[test]
    fn a_stop_with_no_guest_command_in_flight_is_answered_at_once() {
        let memory = TestMemory::new();
        let mut bench = bench(&memory, 8);
        bench.act(&Action::Publish(2));
        bench.act(&Action::Doorbell);
        bench.act(&Action::Step(4));
        bench.act(&Action::Deliver(4));
        assert_eq!(bench.completed, 2);
        bench.act(&Action::Hidden(1));
        let at = bench.guest.resume().0;
        assert_eq!(
            bench.ring.guest_stop(&memory, StopKind::Abort),
            Ok(StopAction::Report(at))
        );
        assert!(!bench.ring.guest_running());
    }

    #[test]
    fn an_abort_while_the_layers_command_executes_is_a_stop() {
        let memory = TestMemory::new();
        let mut bench = bench(&memory, 8);
        bench.act(&Action::Hidden(1));
        bench.act(&Action::Publish(1));
        bench.act(&Action::Doorbell);
        // The layer's command is first: an abort is a stop.
        assert_eq!(
            bench.ring.guest_stop(&memory, StopKind::Abort),
            Ok(StopAction::Write(StopKind::Stop))
        );
    }

    #[test]
    fn an_abort_of_the_guests_executing_command_aborts_it() {
        let memory = TestMemory::new();
        let mut bench = bench(&memory, 8);
        bench.act(&Action::Publish(1));
        bench.act(&Action::Doorbell);
        bench.act(&Action::Step(1));
        bench.asked = Some(StopKind::Abort);
        let action = bench.ring.guest_stop(&memory, StopKind::Abort);
        assert_eq!(action, Ok(StopAction::Write(StopKind::Abort)));
        assert!(bench.ring.waiting_for_stop());
        bench.controller.stop(StopKind::Abort);
        bench.act(&Action::Step(1));
        bench.act(&Action::Deliver(2));
        // Aborted, then stopped at the next command.
        assert_eq!(bench.completed, 1);
        assert!(!bench.ring.guest_running());
        assert!(!bench.ring.waiting_for_stop());
    }

    #[test]
    fn an_unrequested_abort_keeps_the_guest_entry_for_controller_recovery() {
        for placeholder in [false, true] {
            for stop_requested in [false, true] {
                let memory = TestMemory::new();
                let mut bench = bench(&memory, 8);
                bench.act(&Action::Publish(1));
                bench.ring.guest_doorbell();
                assert!(
                    bench
                        .ring
                        .pump(&memory, |_, trb, _| {
                            let tag = Tag::Guest(trb.parameter());
                            if placeholder {
                                Placement::Placeholder(tag)
                            } else {
                                Placement::Command(trb, tag)
                            }
                        })
                        .expect("a command placed")
                );
                bench.controller.doorbell();
                bench.controller.step(&memory);
                if stop_requested {
                    assert_eq!(
                        bench.ring.guest_stop(&memory, StopKind::Stop),
                        Ok(StopAction::Write(StopKind::Stop))
                    );
                }
                // Hardware aborted a command the guest never asked to abort.
                bench.controller.stop(StopKind::Abort);
                bench.controller.step(&memory);
                let event = bench.controller.event().expect("an aborted command");
                assert_eq!(
                    event.completion_code().known(),
                    Some(CompletionCode::CommandAborted)
                );
                let before = memory.read_trb(Iova::new(SHADOW)).expect("ring memory");
                for _ in 0..2 {
                    assert_eq!(
                        bench.ring.complete(&memory, event),
                        Err(CommandError::UnrequestedAbort {
                            at: Iova::new(SHADOW)
                        })
                    );
                    assert_eq!(
                        bench.ring.pending().copied().collect::<Vec<_>>(),
                        [Tag::Guest(1)]
                    );
                    assert_eq!(
                        memory.read_trb(Iova::new(SHADOW)).expect("ring memory"),
                        before
                    );
                }
            }
        }
    }

    #[test]
    fn copies_not_executed_at_a_stop_become_no_ops_and_are_read_again() {
        let memory = TestMemory::new();
        let mut bench = bench(&memory, 8);
        bench.act(&Action::Publish(4));
        bench.act(&Action::Doorbell);
        bench.act(&Action::Step(3));
        bench.act(&Action::Stop(StopKind::Stop));
        bench.act(&Action::Step(1));
        bench.act(&Action::Deliver(3));
        // The first two commands completed before the stop. The fourth's
        // copy is a No Op now; the third, which the layer answers, already
        // was one.
        assert_eq!(bench.completed, 2);
        let fourth = memory
            .read_trb(Iova::new(SHADOW + 3 * 16))
            .expect("ring memory");
        assert_eq!(
            fourth,
            Trb::new()
                .with_trb_type(TrbType::NoOpCommand.into())
                .with_cycle_bit(true)
        );
        bench.finish();
        assert_eq!(bench.completed, 4);
    }

    #[test]
    fn a_ring_closes_with_a_link_that_toggles_the_cycle() {
        let memory = TestMemory::new();
        let mut bench = bench(&memory, 4);
        for _ in 0..4 {
            bench.act(&Action::Publish(1));
            bench.act(&Action::Doorbell);
            bench.act(&Action::Step(2));
            bench.act(&Action::Deliver(1));
        }
        // Three places, so the fourth command went to the first place again.
        assert_eq!(bench.completed, 4);
        let link = memory
            .read_trb(Iova::new(SHADOW + 3 * 16))
            .expect("ring memory")
            .view::<crate::layout::LinkTrb>()
            .expect("a Link TRB");
        assert!(link.toggle_cycle());
        assert_eq!(link.ring_segment_pointer().iova(), Iova::new(SHADOW));
    }

    #[test]
    fn a_stop_reported_at_the_link_is_a_stop_at_the_first_place() {
        let memory = TestMemory::new();
        // The controller leaves its Dequeue Pointer on the Link TRB after the
        // last place until it fetches again.
        let mut bench = Bench::new(&memory, &model::Shape::single(16), 4, false);
        for _ in 0..3 {
            bench.act(&Action::Publish(1));
            bench.act(&Action::Doorbell);
            bench.act(&Action::Step(2));
            bench.act(&Action::Deliver(1));
        }
        bench.act(&Action::Hidden(1));
        bench.act(&Action::Publish(1));
        bench.act(&Action::Doorbell);
        bench.act(&Action::Stop(StopKind::Stop));
        // Command Ring Stopped, pointing at the Link TRB.
        bench.act(&Action::Step(1));
        bench.act(&Action::Deliver(1));
        bench.finish();
        assert_eq!(bench.completed, 4);
    }

    #[test]
    fn a_completion_out_of_order_or_a_stop_nobody_asked_for_is_lost_state() {
        let memory = TestMemory::new();
        let mut bench = bench(&memory, 8);
        let event = |at: u64, code: CompletionCode| {
            CommandCompletionEventTrb::typed()
                .with_command_trb_pointer(Ptr16::new(Iova::new(at)).expect("aligned"))
                .with_completion_code(code.into())
        };
        assert_eq!(
            bench
                .ring
                .complete(&memory, event(SHADOW, CompletionCode::Success)),
            Err(CommandError::Unexpected {
                at: Iova::new(SHADOW)
            })
        );
        bench.act(&Action::Hidden(2));
        assert_eq!(
            bench
                .ring
                .complete(&memory, event(SHADOW + 16, CompletionCode::Success)),
            Err(CommandError::Unexpected {
                at: Iova::new(SHADOW + 16)
            })
        );
        assert_eq!(
            bench
                .ring
                .complete(&memory, event(SHADOW, CompletionCode::CommandRingStopped)),
            Err(CommandError::Unexpected {
                at: Iova::new(SHADOW)
            })
        );
    }

    #[test]
    fn nothing_is_copied_or_rung_while_a_stop_is_pending() {
        let memory = TestMemory::new();
        let mut bench = bench(&memory, 8);
        bench.act(&Action::Publish(1));
        bench.act(&Action::Doorbell);
        bench.act(&Action::Stop(StopKind::Stop));
        bench.act(&Action::Publish(1));
        bench.act(&Action::Hidden(1));
        assert!(!bench.pump());
    }
}
