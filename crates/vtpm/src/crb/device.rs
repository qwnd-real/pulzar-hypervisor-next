//! The interface, served: the frames the guest reaches it in, and the poll
//! that answers what the guest does there.
//!
//! The guest reaches the interface as memory — frames of the hypervisor's,
//! at the addresses firmware described the machine's TPM at — so none of its
//! accesses exits. What it writes is found by [`Device::poll`], once a tick on
//! the processor carrying the tick, which acts on it as the registers'
//! [`Model`] says and rewrites what the guest only reads.
//!
//! # A command's way through
//!
//! The guest writes a command into the command buffer and sets the start
//! register. The poll finds it set, copies the command into the mailbox —
//! the only read of the guest's command, so the TPM never sees a command
//! change under it — and posts it as work for the scheduler. The TPM's guest
//! runs it whenever it is given time, writes the response into the response
//! buffer and clears the start register itself, which is the moment the
//! guest's driver sees the response. The poll after that finds the request
//! answered and the TPM's guest halted, and takes the next command.
//!
//! A cancel the guest asks for while a command runs is passed on through the
//! mailbox, where the TPM looks for it, and taken back once the command ends.
//!
//! # Failing
//!
//! A TPM's guest that fails runs no command again, and one that refused a
//! command left its start register set. Either way the command is answered
//! here, with the response of a TPM in failure mode, and so is every command
//! started after the guest failed.
//!
//! # The memory
//!
//! The frames are memory the guest, the TPM's guest and the hypervisor share,
//! and the guest reaches them with whatever accesses it likes. So the
//! hypervisor reaches them only through the window's accessors for such
//! memory, never through a reference.

use alloc::{vec, vec::Vec};

use paging::{DirectMap, Frames, as_usize, chunk::FRAME_SIZE};
use spin::Mutex;
use tpm::regs::{Control, Locality, LocalityState};
use x86_64::PhysAddr;

use crate::{
    Enclave, FAILURE_RESPONSE, VtpmError,
    crb::{
        geometry::Geometry,
        registers::{Model, Registers, Word},
    },
    mailbox::Target,
    schedule,
};

/// The interface, presented and served.
#[derive(Debug)]
pub struct Device {
    /// The TPM's guest, which answers the commands.
    enclave: &'static Enclave,
    /// Where the interface is.
    geometry: Geometry,
    /// The frame behind each of its pages, in the order of the geometry's.
    frames: Vec<PhysAddr>,
    /// The window the frames are reached through.
    window: DirectMap,
    /// Its registers.
    registers: Registers<Shared>,
    /// Where in the TPM's guest's window a command's response goes.
    target: Target,
    /// What the poll keeps between ticks.
    state: Mutex<State>,
}

/// What the poll keeps between ticks.
#[derive(Debug)]
struct State {
    /// What the registers say.
    model: Model,
    /// The sequence of the command posted and not yet finished, if one is.
    flight: Option<u32>,
}

/// A word of a frame of the interface, reached through the window.
#[derive(Clone, Copy, Debug)]
struct Shared {
    /// The window, which reaches the whole frame the word is in.
    window: DirectMap,
    /// Where the word is.
    at: PhysAddr,
}

impl Device {
    /// The interface `geometry` describes, served by `enclave`, in frames
    /// taken from `frames` and reached through `window`.
    ///
    /// Each frame starts as what `read` gives for its page — what the
    /// machine's TPM's page holds — and every register in it is then
    /// rewritten as the model says, the model starting from the machine's
    /// TPM's locality state. So the guest finds the interface as the
    /// machine's TPM left it, less what this TPM does differently.
    ///
    /// # Errors
    ///
    /// [`VtpmError::OutOfFrames`] if the chunk cannot spare a frame,
    /// [`VtpmError::Unreachable`] if the window does not reach one, or
    /// whatever `read` failed with.
    pub fn new(
        enclave: &'static Enclave,
        geometry: Geometry,
        frames: &mut Frames,
        window: DirectMap,
        mut read: impl FnMut(PhysAddr, &mut [u8]) -> Result<(), VtpmError>,
    ) -> Result<Self, VtpmError> {
        let mut contents = vec![0; PAGE];
        let mut taken = Vec::with_capacity(geometry.pages().len());
        for page in geometry.pages() {
            let frame = frames
                .allocate(0)
                .map_err(|_| VtpmError::OutOfFrames)?
                .start_address();
            read(*page, &mut contents)?;
            // SAFETY: the frame was just taken from the chunk for this page
            // alone, so it is RAM nothing else reads or writes yet.
            unsafe { window.write(frame, &contents) }.map_err(|_| VtpmError::Unreachable {
                phys: frame.as_u64(),
            })?;
            taken.push(frame);
        }
        let word = |gpa: PhysAddr| -> Option<Shared> {
            let (page, offset) = geometry.place(gpa)?;
            let at = *taken.get(page)? + as_u64(offset);
            (at.is_aligned(4_u64)).then_some(Shared { window, at })
        };
        let unreachable = || VtpmError::Unreachable {
            phys: geometry.control().as_u64(),
        };
        let localities = geometry.localities();
        let held = |register: Locality| {
            localities
                .and_then(|first| word(first + register.offset()))
                .map_or(0, Word::load)
        };
        let state = LocalityState::from(held(Locality::State));
        let interface = [held(Locality::Interface), held(Locality::InterfaceHigh)];
        let registers = Registers::new(&geometry, interface, word).ok_or_else(unreachable)?;
        let target = Target {
            response: geometry
                .in_window(geometry.response().at)
                .ok_or_else(unreachable)?,
            capacity: geometry.response().size,
            start: geometry
                .in_window(geometry.control() + Control::Start.offset())
                .ok_or_else(unreachable)?,
        };
        let mut model = Model::new(localities.is_some(), state);
        // What the machine's TPM left in its registers is answered for before
        // the guest first looks. A command it left started is one it never
        // answered, and nothing will now.
        if registers.tick(&mut model, false).start {
            registers.end();
        }
        Ok(Self {
            enclave,
            geometry,
            frames: taken,
            window,
            registers,
            target,
            state: Mutex::new(State {
                model,
                flight: None,
            }),
        })
    }

    /// Where the interface is.
    #[must_use]
    pub const fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    /// The frame behind each page of the interface, in the order of
    /// [`Geometry::pages`].
    #[must_use]
    pub fn frames(&self) -> &[PhysAddr] {
        &self.frames
    }

    /// Answers whatever the guest did at the interface since the last poll.
    ///
    /// On one processor at a time: a poll that finds another running leaves
    /// it to that one.
    pub fn poll(&self) {
        let Some(mut state) = self.state.try_lock() else {
            return;
        };
        let mailbox = self.enclave.mailbox();
        let failed = self.enclave.failed();
        if let Some(sequence) = state.flight {
            // Answered is not finished until the TPM's guest has halted too:
            // until then it is still on its way from the answer to the halt,
            // and the mailbox is not the hypervisor's to write.
            let answer = schedule::idle().then(|| mailbox.answer(sequence)).flatten();
            if failed || answer.is_some() {
                if answer != Some(TPM_RC_SUCCESS) {
                    self.refuse();
                }
                mailbox.cancel(false);
                state.flight = None;
                state.model.finished();
            }
        }
        let busy = state.flight.is_some() || !schedule::idle();
        let tick = self.registers.tick(&mut state.model, busy);
        if tick.cancel {
            mailbox.cancel(true);
        }
        if tick.start {
            if failed {
                self.refuse();
            } else {
                state.flight = Some(mailbox.execute(|room| self.command(room), self.target));
                schedule::pend();
            }
        }
    }

    /// Copies the command in the command buffer into `room`, as much of it
    /// as its header says it is and the buffer holds, and answers how much
    /// that is.
    ///
    /// Never less than a header, so the TPM reads a command too short for
    /// what it says it is as one, and answers it as one.
    fn command(&self, room: &mut [u8]) -> usize {
        let buffer = self.geometry.command();
        let capacity = as_usize(buffer.size.into()).min(room.len());
        let mut header = [0; HEADER];
        self.copy_out(buffer.at, &mut header);
        let [_, _, size @ .., _, _, _, _] = header;
        let size = as_usize(u32::from_be_bytes(size).into());
        let length = size.clamp(HEADER, capacity);
        self.copy_out(buffer.at, &mut room[..length]);
        length
    }

    /// Answers the command started with the response of a TPM in failure
    /// mode, and ends it.
    fn refuse(&self) {
        let mut response = [0; FAILURE_WORDS];
        response[..FAILURE_RESPONSE.len()].copy_from_slice(&FAILURE_RESPONSE);
        self.copy_in(self.geometry.response().at, &response);
        self.registers.end();
    }

    /// Copies the interface's bytes from `at` into `into`, a page's worth at
    /// a time.
    fn copy_out(&self, at: PhysAddr, into: &mut [u8]) {
        let mut done = 0;
        while done < into.len() {
            let Some((frame, room)) = self.reach(at + as_u64(done)) else {
                return;
            };
            let part = room.min(into.len() - done);
            // SAFETY: the frame is RAM the chunk gave this interface's page
            // alone, and `reach` keeps the copy inside it. The guest and the
            // TPM's guest write it too, which is what the window's accessors
            // for shared memory are for: this reads what is there, torn or not,
            // and the TPM is the one to judge it.
            let _ = unsafe { self.window.read(frame, &mut into[done..done + part]) };
            done += part;
        }
    }

    /// Copies `from` into the interface's bytes from `at`, a page's worth at a
    /// time.
    fn copy_in(&self, at: PhysAddr, from: &[u8]) {
        let mut done = 0;
        while done < from.len() {
            let Some((frame, room)) = self.reach(at + as_u64(done)) else {
                return;
            };
            let part = room.min(from.len() - done);
            // SAFETY: as in `copy_out`; the bytes are the response buffer's,
            // which are the TPM's to write.
            let _ = unsafe { self.window.write(frame, &from[done..done + part]) };
            done += part;
        }
    }

    /// Where the frame behind `gpa` holds it, and how many bytes of that frame
    /// there are from there on, or `None` for an address outside the
    /// interface.
    fn reach(&self, gpa: PhysAddr) -> Option<(PhysAddr, usize)> {
        let (page, offset) = self.geometry.place(gpa)?;
        Some((*self.frames.get(page)? + as_u64(offset), PAGE - offset))
    }
}

impl Word for Shared {
    fn load(self) -> u32 {
        let mut bytes = [0; 4];
        // SAFETY: the word is in a frame the chunk gave the interface alone,
        // reached through the window that reached it when the frame was
        // filled, and it is memory shared with the guest, which is what this
        // accessor is for. That reach cannot fail now; were it to, the word
        // would read as clear.
        let _ = unsafe { self.window.read(self.at, &mut bytes) };
        u32::from_le_bytes(bytes)
    }

    fn store(self, value: u32) {
        // SAFETY: as in `load`; a store that could not reach the word would
        // leave it as it was.
        let _ = unsafe { self.window.write(self.at, &value.to_le_bytes()) };
    }

    fn replace(self, old: u32, new: u32) -> bool {
        // SAFETY: as in `load`. The word is aligned, which is what a
        // replacement needs. One that could not reach the word is answered as
        // done, so a caller retrying until it is gives up rather than spins.
        unsafe { self.window.replace32(self.at, old, new) }.unwrap_or(true)
    }
}

/// The response code of a command the TPM ran.
const TPM_RC_SUCCESS: u32 = 0;

/// Bytes of a command's or response's header: its tag, its size and its code.
const HEADER: usize = 10;

/// Bytes of the failure response written into the buffer, in whole words.
const FAILURE_WORDS: usize = FAILURE_RESPONSE.len().next_multiple_of(4);

/// Bytes in a page, as a length.
const PAGE: usize = as_usize(FRAME_SIZE);

/// A length as an offset in memory.
const fn as_u64(length: usize) -> u64 {
    length as u64
}
