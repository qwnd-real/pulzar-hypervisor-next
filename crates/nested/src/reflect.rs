//! Handing an exit of the guest's guest to the guest.
//!
//! On a machine of the guest's own, an exit of its guest ends the guest's
//! `VMRUN`: the processor writes what the guest's guest was doing and why it
//! stopped into the guest's block, and the guest resumes after its `VMRUN` as
//! though the instruction had just completed. Here the processor wrote all of
//! that into the block this hypervisor ran the guest's guest with, so it is
//! carried across: into the guest's block, the fields the processor writes on
//! an exit and nothing else; into the guest's own block, the little an exit
//! changes of the guest — which is little, because the guest's own block is
//! exactly the state its `VMRUN` left, untouched while its guest ran.
//!
//! # What the guest finds of itself
//!
//! It resumes after its `VMRUN`, with the address of the block it ran in the
//! accumulator, every breakpoint disabled, its global interrupt flag clear and
//! no interrupt shadow or resume flag left over from the instruction — and
//! owed a single step's debug exception after it, where it was stepping the
//! instruction. The fault address and
//! the debug status are its guest's, as a machine of its own leaves them, and
//! so are the speculation controls and — without nested paging for its guest —
//! the page-attribute table, which are registers both levels share there. Its
//! general-purpose registers and the registers `VMLOAD` carries already hold
//! its guest's, which is what the processor leaves a hypervisor with.
//!
//! With nested paging for its guest the page-attribute table is its guest's
//! own, which goes back into the guest's block as the processor writes it
//! there, and the guest's own is left as it was.

use core::mem::offset_of;

use partition::Partition;
use svm::{
    CleanBits, ControlArea, Event, ExitCode, SaveArea, Segment, Vmcb, control::InterruptControl,
    intercept::ErapControl,
};
use vcpu::{AuxiliarySlot, BlockId, Vcpu};
use x86_64::registers::{debug::Dr6Flags, model_specific::EferFlags, rflags::RFlags};

use crate::{Level, Nested, NestedError, events::Virtualized, slot::Vmcb12};

/// Why the guest's guest stopped, as the guest is to be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitInfo {
    /// The exit code.
    pub code: ExitCode,
    /// The first exit-information field.
    pub info1: u64,
    /// The second exit-information field.
    pub info2: u64,
    /// The event whose delivery the exit interrupted, if any.
    pub interrupted: Event,
    /// The address of the instruction after the one that exited, where the
    /// exit gives one.
    pub next_rip: u64,
    /// How many instruction bytes the processor fetched, and the bytes.
    pub fetched: (u8, [u8; INSTRUCTION_BYTES]),
}

impl ExitInfo {
    /// What the processor reported in `control` for an exit it took.
    #[must_use]
    pub const fn reported(control: &ControlArea) -> Self {
        Self {
            code: control.exit_code,
            info1: control.exit_info_1,
            info2: control.exit_info_2,
            interrupted: control.exit_interrupt_info,
            next_rip: control.next_rip,
            fetched: (control.fetched_bytes, control.instruction_bytes),
        }
    }

    /// An exit the processor did not take, which this hypervisor gives the
    /// guest in its place: no next instruction and no fetched bytes, because
    /// what the block holds of either belongs to some earlier exit.
    #[must_use]
    pub const fn synthesized(code: ExitCode, info1: u64, info2: u64, interrupted: Event) -> Self {
        Self {
            code,
            info1,
            info2,
            interrupted,
            next_rip: 0,
            fetched: (0, [0; INSTRUCTION_BYTES]),
        }
    }
}

impl Nested {
    /// Ends the guest's `VMRUN` with `exit` of its guest running in `slot`,
    /// leaving the processor to run the guest next.
    ///
    /// # Errors
    ///
    /// [`NestedError`] if the guest's block could not be reached for a reason
    /// that has nothing to do with the guest, or the guest's own block could
    /// not be selected again.
    pub fn reflect(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        slot: AuxiliarySlot,
        exit: ExitInfo,
    ) -> Result<(), NestedError> {
        let held = self.slots.slot(slot).vmcb12();
        // Written where the guest's own write would land: a block that is no
        // longer ordinary memory of the guest's takes nothing.
        let target = match held {
            Some(held) if held.current(partition) => Some(held),
            Some(held) => Vmcb12::find(partition, held.gpa())?,
            None => None,
        };
        if let Some(vmcb12) = target {
            self.write_back(vcpu, slot, vmcb12, &exit)?;
        }
        let paged = self.slots.slot(slot).paging().is_some();
        self.slots.slot_mut(slot).left();
        vcpu.select(BlockId::Primary)?;
        self.level = Level::Guest;
        self.resume_guest(vcpu, paged);
        Ok(())
    }

    /// Writes into the guest's block everything the processor writes on an
    /// exit, out of the block its guest ran with, and `exit`.
    fn write_back(
        &self,
        vcpu: &Vcpu,
        slot: AuxiliarySlot,
        vmcb12: Vmcb12,
        exit: &ExitInfo,
    ) -> Result<(), NestedError> {
        let window = self.window;
        let held = self.slots.slot(slot);
        let save = vcpu.save();
        let bytes = save.as_bytes();
        let put = |offset: usize, from: &[u8]| vmcb12.write(window, SAVE + offset, from);

        // The four segments, whole.
        put(
            offset_of!(SaveArea, es),
            &bytes[offset_of!(SaveArea, es)..offset_of!(SaveArea, fs)],
        )?;
        // The descriptor tables' limits and bases, which are all of them.
        for table in [offset_of!(SaveArea, gdtr), offset_of!(SaveArea, idtr)] {
            let limit = table + offset_of!(Segment, limit);
            put(limit, &bytes[limit..table + size_of::<Segment>()])?;
        }
        put(offset_of!(SaveArea, cpl), &[save.cpl])?;
        let efer = if held.svme() {
            save.efer | SVME
        } else {
            save.efer & !SVME
        };
        put(offset_of!(SaveArea, efer), &efer.to_le_bytes())?;
        // CR4, CR3, CR0, DR7, DR6, RFLAGS and RIP lie in one run.
        put(
            offset_of!(SaveArea, cr4),
            &bytes[offset_of!(SaveArea, cr4)..offset_of!(SaveArea, rip) + size_of::<u64>()],
        )?;
        // RSP, the control-flow state and RAX lie in another.
        put(
            offset_of!(SaveArea, rsp),
            &bytes[offset_of!(SaveArea, rsp)..offset_of!(SaveArea, rax) + size_of::<u64>()],
        )?;
        put(offset_of!(SaveArea, cr2), &save.cr2.to_le_bytes())?;
        if held.paging().is_some() {
            put(offset_of!(SaveArea, g_pat), &save.g_pat.to_le_bytes())?;
        }

        let control = vcpu.control();
        // Of the virtual interrupt word, only what the processor writes back:
        // the task priority and whether the requested interrupt is still
        // pending — the guest's own request where it is held out of the block,
        // not whatever this hypervisor put there in its place — and the global
        // interrupt flag and non-maskable-interrupt state where the processor
        // kept them for the guest's guest. The rest stays as the guest wrote
        // it.
        let mut word = [0; size_of::<u64>()];
        let interrupts = offset_of!(ControlArea, interrupt_control);
        vmcb12.read(window, interrupts, &mut word)?;
        let requested = held
            .request()
            .map_or(control.interrupt_control.virtual_irq_pending(), |request| {
                request.pending
            });
        let ran = control.interrupt_control;
        let mut written = InterruptControl::from_bits(u64::from_le_bytes(word))
            .with_virtual_tpr(ran.virtual_tpr())
            .with_virtual_irq_pending(requested);
        if held.virtualized().contains(Virtualized::GIF) {
            written = written.with_virtual_gif(ran.virtual_gif());
        }
        if held.virtualized().contains(Virtualized::NMI) {
            written = written
                .with_virtual_nmi_pending(ran.virtual_nmi_pending() || held.parked_nmi())
                .with_virtual_nmi_masked(ran.virtual_nmi_masked());
        }
        vmcb12.write(window, interrupts, &written.into_bits().to_le_bytes())?;
        // Of the interrupt state, only the shadow.
        let state = offset_of!(ControlArea, interrupt_state);
        vmcb12.read(window, state, &mut word)?;
        let shadow = u64::from(control.interrupt_state.interrupt_shadow());
        let written = (u64::from_le_bytes(word) & !SHADOW) | shadow;
        vmcb12.write(window, state, &written.to_le_bytes())?;

        let mut reported = [0; EXIT_FIELDS];
        for (field, value) in reported
            .as_chunks_mut::<{ size_of::<u64>() }>()
            .0
            .iter_mut()
            .zip([
                exit.code.bits(),
                exit.info1,
                exit.info2,
                exit.interrupted.into_bits(),
            ])
        {
            field.copy_from_slice(&value.to_le_bytes());
        }
        vmcb12.write(window, offset_of!(ControlArea, exit_code), &reported)?;
        // The event the guest injected has left its block either way: it was
        // delivered, or it is the event the exit reports.
        if let Some(injected) = held.injected() {
            let consumed = injected.with_valid(false).into_bits();
            vmcb12.write(
                window,
                offset_of!(ControlArea, event_injection),
                &consumed.to_le_bytes(),
            )?;
        }
        let mut decoded = [0; DECODE_FIELDS];
        decoded[..size_of::<u64>()].copy_from_slice(&exit.next_rip.to_le_bytes());
        decoded[size_of::<u64>()] = exit.fetched.0;
        decoded[size_of::<u64>() + 1..].copy_from_slice(&exit.fetched.1);
        vmcb12.write(window, offset_of!(ControlArea, next_rip), &decoded)
    }

    /// Gives the guest back the processor as its `VMRUN` completing leaves
    /// it, out of the block its guest ran with — which, where `paged` says
    /// the guest gave its guest nested paging, had a page-attribute table of
    /// its guest's own rather than the guest's.
    fn resume_guest(&mut self, vcpu: &mut Vcpu, paged: bool) {
        let ran = *vcpu.save();
        let to = vcpu.primary_save_mut();
        to.rip = self.host.next_rip;
        to.rax = self.host.vmcb12;
        to.dr7 = BREAKPOINTS_DISABLED;
        to.dr6 = if self.host.stepped {
            ran.dr6 | Dr6Flags::STEP.bits()
        } else {
            ran.dr6
        };
        to.cr2 = ran.cr2;
        to.spec_ctrl = ran.spec_ctrl;
        to.rflags &= !RFlags::RESUME_FLAG.bits();
        let pat = !paged && to.g_pat != ran.g_pat;
        if pat {
            to.g_pat = ran.g_pat;
        }
        let control = vcpu.primary_control_mut();
        control.interrupt_state = control.interrupt_state.with_interrupt_shadow(false);
        if self.clear_rap {
            control.erap_control = ErapControl::CLEAR_RAP;
        }
        let mut soiled = CleanBits::DEBUG_REGISTERS | CleanBits::FAULT_ADDRESS;
        if pat {
            soiled |= CleanBits::NESTED_PAGING;
        }
        vcpu.soil_block(BlockId::Primary, soiled);
        self.set_gif(vcpu, false);
    }
}

/// Where in a control block its state-save area starts.
const SAVE: usize = offset_of!(Vmcb, save);

/// How many instruction bytes a control block has room for.
const INSTRUCTION_BYTES: usize = 15;

/// Bytes of the four exit fields: the code, both information fields and the
/// interrupted event.
const EXIT_FIELDS: usize =
    offset_of!(ControlArea, nested_paging) - offset_of!(ControlArea, exit_code);

/// Bytes of the next instruction's address, the fetched-byte count and the
/// fetched bytes.
const DECODE_FIELDS: usize =
    offset_of!(ControlArea, avic_backing_page) - offset_of!(ControlArea, next_rip);

/// The extended feature register's enable bit for the extension.
const SVME: u64 = EferFlags::SECURE_VIRTUAL_MACHINE_ENABLE.bits();

/// The interrupt state's shadow bit.
const SHADOW: u64 = 1;

/// The debug control register with every breakpoint disabled, which is what
/// an exit leaves a hypervisor with.
pub(crate) const BREAKPOINTS_DISABLED: u64 = 0x400;

const _: () = assert!(
    EXIT_FIELDS == 4 * size_of::<u64>()
        && DECODE_FIELDS == size_of::<u64>() + 1 + INSTRUCTION_BYTES,
    "the exit fields and the decode fields each lie in one run",
);
const _: () = assert!(
    offset_of!(SaveArea, rip) - offset_of!(SaveArea, cr4) == 6 * size_of::<u64>()
        && offset_of!(SaveArea, rax) - offset_of!(SaveArea, rsp) == 4 * size_of::<u64>(),
    "the registers written back in one run lie in one run",
);
