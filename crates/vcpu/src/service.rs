//! A guest of the hypervisor's own: one control block that belongs to no
//! virtual processor, entered on whichever processor runs it in the guest's
//! place.
//!
//! A virtual processor's blocks stay on the processor that created them, which
//! is what lets the processor's copy of them be trusted from one entry to the
//! next. A guest the hypervisor runs for itself has one block and no processor
//! of its own: it runs wherever there is time for it, so its block moves from
//! processor to processor between entries. Three things follow, and they are
//! what this is.
//!
//! - **Its registers travel with it.** The fourteen the world switch moves are
//!   kept beside the block rather than in a virtual processor, and so is the
//!   state `VMLOAD` and `VMSAVE` carry: both name this block, so the guest's
//!   segments and system-call registers never touch the virtual processor's own
//!   block, which keeps the guest it was running exactly as it left it.
//! - **The host's state comes back from the processor it ran on.** The snapshot
//!   a world switch restores is the entering processor's, taken from the
//!   virtual processor that processor runs, so a processor never comes out of
//!   the guest with another's identity.
//! - **A processor it moved to has nothing of it cached.** The processor knows
//!   its copy of a block by the block's physical address alone, and a processor
//!   this block left may hold a copy older than what another one wrote back
//!   since. So an entry on a processor other than the last one publishes a
//!   clean field of zero.
//!
//! What it does not move is translations. The block names the same nested
//! tables and the same address space identifier wherever it runs, and a guest
//! whose tables never change, which is the only kind of guest this is for,
//! leaves nothing in any processor's buffers that another entry could find
//! stale.

use core::ptr::NonNull;

use paging::{DirectMap, Frames};
use svm::{CleanBits, ControlArea, ExitCode, SaveArea, Vmcb};
use x86_64::PhysAddr;

use crate::{
    Flow, Invalid, RunPhase, Vcpu, VcpuError, invalid,
    invalid::Limits,
    switch::{self, Block},
};

/// A guest of the hypervisor's own, run on any processor in the guest's place.
///
/// Its block is a page of zeroes when created; programming it is the caller's,
/// through [`Service::control_mut`] and [`Service::save_mut`], and
/// [`Service::run`] enters it on the calling processor.
#[derive(Debug)]
pub struct Service {
    /// The registers the switch moves, the snapshot of the processor entering
    /// it and the block to enter.
    block: Block,
    /// The control block, through the window.
    vmcb: NonNull<Vmcb>,
    /// The control block's physical address, which `VMRUN`, `VMLOAD` and
    /// `VMSAVE` all name.
    phys: PhysAddr,
    /// The processor that entered it last, known by its snapshot, which no two
    /// processors share — or `None` before its first entry.
    entered_on: Option<PhysAddr>,
    /// Whether the block was edited since its last entry where the processor
    /// may keep a copy of it.
    soiled: bool,
}

// SAFETY: nothing here belongs to the processor that holds it. The control
// block is memory of its own, reached through the window every processor
// shares; the snapshot is replaced by the entering processor's on every
// `run`; and `run` tells a processor that did not enter the block last that
// nothing of it is cached, which is what makes the processor's copy of it
// safe to have been left behind elsewhere.
unsafe impl Send for Service {}

impl Service {
    /// Allocates a control block, a page of zeroes.
    ///
    /// # Errors
    ///
    /// [`VcpuError::OutOfFrames`] if the chunk cannot spare a page, or
    /// [`VcpuError::Unreachable`] if the window onto physical memory does not
    /// reach it.
    pub fn create(frames: &mut Frames, window: DirectMap) -> Result<Self, VcpuError> {
        let phys = frames
            .allocate(0)
            .map_err(|_| VcpuError::OutOfFrames)?
            .start_address();
        let vmcb = window
            .ptr::<Vmcb>(phys)
            .map_err(|_| VcpuError::Unreachable {
                phys: phys.as_u64(),
            })?;
        Ok(Self {
            block: Block::new(PhysAddr::zero(), phys),
            vmcb,
            phys,
            entered_on: None,
            soiled: true,
        })
    }

    /// The block's control area.
    #[must_use]
    pub fn control(&self) -> &ControlArea {
        &self.vmcb().control
    }

    /// The block's control area, for editing — which makes its next entry
    /// read the whole block again.
    pub fn control_mut(&mut self) -> &mut ControlArea {
        self.soiled = true;
        &mut self.vmcb_mut().control
    }

    /// The block's state-save area.
    #[must_use]
    pub fn save(&self) -> &SaveArea {
        &self.vmcb().save
    }

    /// The block's state-save area, for editing — which makes its next entry
    /// read the whole block again.
    pub fn save_mut(&mut self) -> &mut SaveArea {
        self.soiled = true;
        &mut self.vmcb_mut().save
    }

    /// Moves the guest past the `bytes` long instruction it exited at.
    ///
    /// The instruction pointer is loaded on every entry whatever the clean
    /// field says, so this is the one edit that costs the next entry nothing.
    pub fn skip(&mut self, bytes: u64) {
        let save = &mut self.vmcb_mut().save;
        save.rip = save.rip.wrapping_add(bytes);
    }

    /// Runs the guest on the processor `on` runs on until `callback` says to
    /// stop, as [`Vcpu::run`] does a virtual processor's.
    ///
    /// `callback` is called twice per exit, under the same rules as
    /// [`Vcpu::run`]'s, with one difference: the ordinary interrupt flag is
    /// left as the caller has it rather than set. Set, a physical interrupt
    /// stops the guest, and has been taken by its handler by the time
    /// [`RunPhase::Exit`] is called; clear, physical interrupts wait for the
    /// guest to stop on its own.
    ///
    /// # Errors
    ///
    /// [`VcpuError::Invalid`] if the control block breaks one of the
    /// architecture's rules, either as this found it or as the processor
    /// reported it.
    ///
    /// # Safety
    ///
    /// The guest state in the block must describe a guest this hypervisor is
    /// entitled to run: entering one is handing it the processor.
    pub unsafe fn run(
        &mut self,
        on: &Vcpu,
        mut callback: impl FnMut(&mut Self, RunPhase) -> Flow,
    ) -> Result<(), VcpuError> {
        let host = on.host();
        let limits = Limits::host(host.svm());
        if let Some(invalid) = invalid::check(self.control(), self.save(), limits) {
            return Err(VcpuError::Invalid(invalid));
        }
        let here = host.snapshot();
        self.block.set_snapshot(here);
        #[cfg(not(feature = "no-crash"))]
        let previous = on.watchdog().map(crate::watchdog::Progress::state);

        loop {
            #[cfg(not(feature = "no-crash"))]
            if let Some(watchdog) = on.watchdog() {
                watchdog.set_state(crate::watchdog::State::Preparing);
            }
            // SAFETY: `Host::install` enabled SVM on this processor. VMRUN
            // restores GIF on the successful path; the early return below
            // restores it explicitly.
            unsafe { switch::disable_global_interrupts() };
            if callback(self, RunPhase::Enter) == Flow::Leave {
                // SAFETY: GIF was cleared immediately above and no VMRUN has
                // occurred to restore it.
                unsafe { switch::enable_global_interrupts() };
                #[cfg(not(feature = "no-crash"))]
                if let Some((watchdog, previous)) = on.watchdog().zip(previous) {
                    watchdog.set_state(previous);
                }
                return Ok(());
            }
            let cached = self.entered_on == Some(here) && !self.soiled;
            self.vmcb_mut().control.clean = if cached {
                CleanBits::ALL_CACHED
            } else {
                CleanBits::nothing_cached()
            };
            self.entered_on = Some(here);
            self.soiled = false;

            #[cfg(not(feature = "no-crash"))]
            if let Some(watchdog) = on.watchdog() {
                watchdog.entering(&self.watched(), None);
            }

            // SAFETY: the block was checked above and only `skip` has edited it
            // since without being checked again, which moves nothing but the
            // instruction pointer. `on` is a virtual processor of this
            // processor — one is never sent to or shared with another — so
            // `Host::install` enabled the extension and programmed the host
            // state-save address here, and the snapshot set above is this
            // processor's own. The block entered is the one `VMLOAD` and
            // `VMSAVE` name, a page of the chunk that never moves, and an entry
            // on a processor other than the one that entered it last has just
            // published that nothing of it is cached. GIF is clear across the
            // final preparation and switch; the guest is one the caller
            // guarantees this hypervisor may run.
            unsafe { switch::enter(&mut self.block, self.phys) };

            #[cfg(not(feature = "no-crash"))]
            if let Some(watchdog) = on.watchdog() {
                watchdog.exited(&self.watched(), None);
            }
            // SAFETY: the switch restored the host's registers and left GIF
            // clear; the exit observations are now safe for its NMI to read.
            unsafe { switch::enable_global_interrupts() };
            #[cfg(not(feature = "no-crash"))]
            if let Some(watchdog) = on.watchdog() {
                watchdog.resumed();
            }

            if self.control().exit_code == ExitCode::INVALID {
                // No guest instruction ran, so resuming would produce this exit
                // again forever.
                return Err(VcpuError::Invalid(
                    invalid::check(self.control(), self.save(), limits)
                        .unwrap_or(Invalid::Unexplained),
                ));
            }
            if callback(self, RunPhase::Exit) == Flow::Leave {
                #[cfg(not(feature = "no-crash"))]
                if let Some((watchdog, previous)) = on.watchdog().zip(previous) {
                    watchdog.set_state(previous);
                }
                return Ok(());
            }
        }
    }

    /// The control block.
    fn vmcb(&self) -> &Vmcb {
        // SAFETY: `create` took the pointer from the window over a frame the
        // chunk gave this block alone, which stays allocated for as long as the
        // block exists, and the processor writes it only while `run` holds the
        // block exclusively.
        unsafe { self.vmcb.as_ref() }
    }

    /// The service's block, while only this processor can borrow it.
    #[cfg(not(feature = "no-crash"))]
    fn watched(&self) -> crate::watchdog::Run<'_> {
        crate::watchdog::Run {
            level: crate::watchdog::Level::Service,
            physical: self.phys,
            control: self.control(),
            save: self.save(),
        }
    }

    /// The control block, for editing, leaving it to the caller to say what
    /// the edit means for the processor's copy of it.
    fn vmcb_mut(&mut self) -> &mut Vmcb {
        // SAFETY: as in `vmcb`, and `&mut self` makes this the only reference.
        unsafe { self.vmcb.as_mut() }
    }
}
