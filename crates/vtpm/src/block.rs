//! The TPM's guest's control block: the processor state the guest starts in,
//! and everything it is not allowed to do.
//!
//! The guest starts at its image's entry point in 64-bit mode, with its own
//! paging on, flat segments and nothing else: no descriptor tables, because
//! no interrupt or exception is ever delivered inside it, and no task. Its
//! extended state is enabled in `CR4` so the cryptography can use the vector
//! registers, which the hypervisor swaps for the guest's around every run.
//!
//! What it may do without an exit is compute: read its time-stamp counter,
//! ask the processor what it can do with `CPUID`, read `XCR0` and draw random
//! numbers. Everything else exits — every exception, every instruction that
//! reaches beyond the guest's own memory or changes how the processor runs,
//! every port and every model-specific register through permission maps that
//! permit nothing — and an exit the hypervisor did not ask the guest to make
//! is the guest failing. `HLT` and `VMMCALL` are the two it is asked to make:
//! having nothing to do, and handing the hypervisor a line of its log.
//! Physical interrupts stop it too, which is what lets the processor it runs
//! on go back to the guest it was running.

use paging::{DirectMap, Frames, as_usize, chunk::FRAME_SIZE, cpu::PAT_AT_RESET};
use partition::Asid;
use svm::{
    ControlArea, SaveArea, Segment, SegmentAttributes,
    control::{InterruptControl, NestedPagingControl},
    intercept::{
        ControlRegisterIntercepts, DebugRegisterIntercepts, ExceptionIntercepts, Intercepts1,
        Intercepts2, Intercepts2Flags,
    },
    permissions::{IOPM_BYTES, MSRPM_BYTES},
};
use tpm_guest::image;
use vcpu::Service;
use x86_64::{
    PhysAddr,
    registers::control::{Cr0Flags, Cr4Flags, EferFlags},
};

use crate::{Memory, VtpmError};

/// Builds the TPM's guest's control block over its memory, tagged with
/// `asid`, and the permission maps it names.
///
/// # Errors
///
/// [`VtpmError::Vcpu`] if the chunk cannot spare the control block,
/// [`VtpmError::OutOfFrames`] if it cannot spare the permission maps, or
/// [`VtpmError::Unreachable`] if the window does not reach them.
pub fn create(
    frames: &mut Frames,
    window: DirectMap,
    memory: &Memory,
    asid: Asid,
) -> Result<Service, VtpmError> {
    let mut service = Service::create(frames, window)?;
    let setup = Setup {
        nested_cr3: memory.nested_cr3(),
        asid: asid.number(),
        msr_permissions: forbidding::<MSRPM_BYTES>(frames, window)?,
        io_permissions: forbidding::<IOPM_BYTES>(frames, window)?,
    };
    program(service.control_mut(), &setup);
    start(service.save_mut());
    Ok(service)
}

/// What the control block names besides the guest's state.
#[derive(Clone, Copy, Debug)]
struct Setup {
    /// The root of the nested tables describing the guest's memory.
    nested_cr3: PhysAddr,
    /// The address space identifier the guest's translations are tagged with.
    asid: u32,
    /// The map of the model-specific registers it may reach, which is none.
    msr_permissions: PhysAddr,
    /// The map of the ports it may reach, which is none.
    io_permissions: PhysAddr,
}

/// Writes the guest's intercepts, memory and interrupt handling into its
/// control area.
fn program(control: &mut ControlArea, setup: &Setup) {
    control.intercept_control_registers = CONTROL_REGISTER_WRITES;
    control.intercept_debug_registers = DEBUG_REGISTER_WRITES;
    control.intercept_exceptions = EVERY_EXCEPTION;
    control.intercept_1 = Intercepts1::INTR
        | Intercepts1::NMI
        | Intercepts1::SMI
        | Intercepts1::INIT
        | Intercepts1::INVD
        | Intercepts1::HLT
        | Intercepts1::INVLPGA
        | Intercepts1::IOIO_PROT
        | Intercepts1::MSR_PROT
        | Intercepts1::TASK_SWITCH
        | Intercepts1::SHUTDOWN;
    // `MONITORX` and `MWAITX` exit through the same two intercepts as the
    // instructions they extend.
    control.intercept_2 = Intercepts2::from_flags(
        Intercepts2Flags::VMRUN
            | Intercepts2Flags::VMMCALL
            | Intercepts2Flags::VMLOAD
            | Intercepts2Flags::VMSAVE
            | Intercepts2Flags::STGI
            | Intercepts2Flags::CLGI
            | Intercepts2Flags::SKINIT
            | Intercepts2Flags::WBINVD
            | Intercepts2Flags::MONITOR
            | Intercepts2Flags::MWAIT
            | Intercepts2Flags::MWAIT_ARMED
            | Intercepts2Flags::XSETBV
            | Intercepts2Flags::RDPRU,
    );
    control.msr_permissions = setup.msr_permissions.as_u64();
    control.io_permissions = setup.io_permissions.as_u64();
    control.asid = setup.asid;
    // Physical interrupts are masked by the host's interrupt flag rather than
    // the guest's, so one stops the guest whatever the guest's flag says.
    control.interrupt_control = InterruptControl::new().with_intercept_interrupt_masking(true);
    control.nested_paging = NestedPagingControl::new().with_enabled(true);
    control.nested_cr3 = setup.nested_cr3.as_u64();
}

/// Writes the state the guest starts in into its state-save area: at its
/// entry point, in 64-bit mode on its own paging.
fn start(save: &mut SaveArea) {
    let flat = |selector, attributes| Segment {
        selector,
        attributes,
        limit: u32::MAX,
        base: 0,
    };
    save.cs = flat(CODE_SELECTOR, CODE);
    save.ss = flat(DATA_SELECTOR, DATA);
    save.ds = save.ss;
    save.es = save.ss;
    save.cpl = 0;
    save.efer = (EferFlags::LONG_MODE_ENABLE
        | EferFlags::LONG_MODE_ACTIVE
        | EferFlags::NO_EXECUTE_ENABLE
        | EferFlags::SECURE_VIRTUAL_MACHINE_ENABLE)
        .bits();
    save.cr0 = (Cr0Flags::PROTECTED_MODE_ENABLE
        | Cr0Flags::MONITOR_COPROCESSOR
        | Cr0Flags::EXTENSION_TYPE
        | Cr0Flags::NUMERIC_ERROR
        | Cr0Flags::WRITE_PROTECT
        | Cr0Flags::PAGING)
        .bits();
    save.cr3 = Memory::cr3();
    save.cr4 = (Cr4Flags::PHYSICAL_ADDRESS_EXTENSION
        | Cr4Flags::OSFXSR
        | Cr4Flags::OSXMMEXCPT_ENABLE
        | Cr4Flags::OSXSAVE)
        .bits();
    save.dr6 = DR6_AT_RESET;
    save.dr7 = DR7_AT_RESET;
    save.rflags = RFLAGS_AT_RESET;
    save.rip = image::ENTRY;
    save.g_pat = PAT_AT_RESET;
}

/// A permission map of `BYTES`, every bit of it set: one that permits nothing.
fn forbidding<const BYTES: usize>(
    frames: &mut Frames,
    window: DirectMap,
) -> Result<PhysAddr, VtpmError> {
    let pages = BYTES.div_ceil(as_usize(FRAME_SIZE)).next_power_of_two();
    let map = frames
        .allocate(as_usize(pages.trailing_zeros().into()))
        .map_err(|_| VtpmError::OutOfFrames)?
        .start_address();
    let bits = window
        .ptr::<[u8; BYTES]>(map)
        .map_err(|_| VtpmError::Unreachable { phys: map.as_u64() })?;
    // SAFETY: the window reaches the whole map, as `ptr` checked, and the run
    // was just taken from the chunk for this map alone, so nothing else reads
    // or writes it while this reference lives.
    unsafe { (*bits.as_ptr()).fill(u8::MAX) };
    Ok(map)
}

/// The writes of every control register.
const CONTROL_REGISTER_WRITES: ControlRegisterIntercepts = {
    let mut set = ControlRegisterIntercepts::EMPTY;
    let mut register = 0;
    while register < REGISTERS {
        set = set.with_write(register);
        register += 1;
    }
    set
};

/// The writes of every debug register.
const DEBUG_REGISTER_WRITES: DebugRegisterIntercepts = {
    let mut set = DebugRegisterIntercepts::EMPTY;
    let mut register = 0;
    while register < REGISTERS {
        set = set.with_write(register);
        register += 1;
    }
    set
};

/// How many control or debug registers the intercept vectors have a bit for.
const REGISTERS: u8 = 16;

/// Every exception vector.
const EVERY_EXCEPTION: ExceptionIntercepts = ExceptionIntercepts::from_bits(u32::MAX);

/// The code segment's selector, as a flat descriptor table would have it.
const CODE_SELECTOR: u16 = 0x08;

/// The other segments' selector, as a flat descriptor table would have it.
const DATA_SELECTOR: u16 = 0x10;

/// The code segment: readable 64-bit code at privilege zero.
const CODE: SegmentAttributes = SegmentAttributes::new()
    .with_kind(CODE_READABLE_ACCESSED)
    .with_descriptor(true)
    .with_present(true)
    .with_long(true)
    .with_granularity(true);

/// Every other segment: writable data at privilege zero.
const DATA: SegmentAttributes = SegmentAttributes::new()
    .with_kind(DATA_WRITABLE_ACCESSED)
    .with_descriptor(true)
    .with_present(true)
    .with_default_size(true)
    .with_granularity(true);

/// A code segment that may be read as well as executed, and has been accessed.
const CODE_READABLE_ACCESSED: u8 = 0xB;

/// A data segment that may be written, and has been accessed.
const DATA_WRITABLE_ACCESSED: u8 = 0x3;

/// The debug status register at reset, whose every defined bit reads inverted.
const DR6_AT_RESET: u64 = 0xFFFF_0FF0;

/// The debug control register at reset, which arms no breakpoint.
const DR7_AT_RESET: u64 = 0x0000_0400;

/// The flags at reset: nothing but the bit that is always set.
const RFLAGS_AT_RESET: u64 = 0x2;

#[cfg(test)]
mod tests {
    //! The control block the guest is built with, as the processor's entry
    //! checks judge it, and what it lets the guest do.

    extern crate std;

    use std::boxed::Box;

    use svm::{ExitCode, Vmcb};
    use vcpu::{AvicLimits, Limits};

    use super::*;

    /// A block programmed as `create` programs one.
    fn block() -> Box<Vmcb> {
        let mut vmcb = Box::new(Vmcb::zeroed());
        program(
            &mut vmcb.control,
            &Setup {
                nested_cr3: PhysAddr::new(0x10_0000),
                asid: 0x7FFF,
                msr_permissions: PhysAddr::new(0x20_0000),
                io_permissions: PhysAddr::new(0x20_4000),
            },
        );
        start(&mut vmcb.save);
        vmcb
    }

    /// A processor of the kind the guest runs on.
    fn limits() -> Limits {
        Limits {
            physical_bits: 48,
            avic: AvicLimits {
                avic: false,
                x2avic: None,
            },
            cr4: (Cr4Flags::PHYSICAL_ADDRESS_EXTENSION
                | Cr4Flags::OSFXSR
                | Cr4Flags::OSXMMEXCPT_ENABLE
                | Cr4Flags::OSXSAVE
                | Cr4Flags::PAGE_GLOBAL)
                .bits(),
            efer: (EferFlags::SYSTEM_CALL_EXTENSIONS
                | EferFlags::LONG_MODE_ENABLE
                | EferFlags::LONG_MODE_ACTIVE
                | EferFlags::NO_EXECUTE_ENABLE
                | EferFlags::SECURE_VIRTUAL_MACHINE_ENABLE)
                .bits(),
            asids: 0x8000,
        }
    }

    #[test]
    fn the_processor_would_enter_the_block() {
        let vmcb = block();
        assert_eq!(vcpu::check(&vmcb.control, &vmcb.save, limits()), None);
    }

    #[test]
    fn the_guest_starts_in_64_bit_mode_at_its_entry_point() {
        let save = block().save;
        assert!(save.cs.attributes.long() && !save.cs.attributes.default_size());
        assert_eq!(save.rip, image::ENTRY);
        assert_eq!(save.cr3, tpm_guest::layout::PAGING.base);
        assert!(Cr0Flags::from_bits_truncate(save.cr0).contains(Cr0Flags::PAGING));
        assert!(
            !Cr0Flags::from_bits_truncate(save.cr0)
                .intersects(Cr0Flags::TASK_SWITCHED | Cr0Flags::EMULATE_COPROCESSOR),
            "the vector registers are usable"
        );
    }

    #[test]
    fn every_exit_but_computing_is_intercepted() {
        let control = block().control;
        let intercepted = control.intercept_bitmap();
        for code in [
            ExitCode::INTR,
            ExitCode::NMI,
            ExitCode::HLT,
            ExitCode::VMMCALL,
            ExitCode::VMRUN,
            ExitCode::XSETBV,
            ExitCode::MWAIT,
            ExitCode::IOIO,
            ExitCode::MSR,
            ExitCode::SHUTDOWN,
            ExitCode::write_control_register(0),
            ExitCode::write_control_register(15),
            ExitCode::write_debug_register(7),
        ] {
            assert!(intercepted.intercepts(code), "{code:?}");
        }
        assert_eq!(control.intercept_exceptions.bits(), u32::MAX);
        for code in [ExitCode::CPUID, ExitCode::RDTSC, ExitCode::RDTSCP] {
            assert!(!intercepted.intercepts(code), "{code:?}");
        }
        assert!(control.interrupt_control.intercept_interrupt_masking());
        assert!(control.nested_paging.enabled());
    }
}
