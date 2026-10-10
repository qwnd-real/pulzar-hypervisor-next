import sys

def edit(path, pairs):
    s = open(path, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            sys.exit(f'{path}: {s.count(old)} matches for {old[:120]!r}')
        s = s.replace(old, new)
    open(path, 'w', encoding='utf-8', newline='').write(s)
    print(path, len(pairs))

edit('crates/descriptors/src/vector.rs', [
("""    /// `#DF`, the one vector the architecture gives no way back from.""",
"""    /// `#DB`, raised by a breakpoint, a single step, a task switch's trap or
    /// a debug register accessed while access to them is detected.
    pub const DEBUG: Self = Self(1);

    /// `#DF`, the one vector the architecture gives no way back from."""),
])

edit('crates/svm/src/intercept.rs', [
("""    /// Whether this exception is intercepted.
    #[must_use]
    pub const fn intercepts(self, vector: Vector) -> bool {""",
"""    /// The same set, less this exception.
    ///
    /// A vector that is not an exception leaves the set unchanged, as for
    /// [`ExceptionIntercepts::with`].
    #[must_use]
    pub const fn without(self, vector: Vector) -> Self {
        if !vector.is_exception() {
            return self;
        }
        Self(self.0 & !(1 << vector.number()))
    }

    /// Whether this exception is intercepted.
    #[must_use]
    pub const fn intercepts(self, vector: Vector) -> bool {"""),
])

edit('crates/exits/src/instruction.rs', [
("""    deliver.exception(vcpu, Event::exception(DEBUG), None);""",
"""    deliver.exception(vcpu, Event::exception(Vector::DEBUG), None);"""),
("""
/// The architectural debug exception vector.
const DEBUG: Vector = Vector::new(1);
""", ""),
])

edit('crates/inject/Cargo.toml', [
("""vlapic = { workspace = true }
""",
"""vlapic = { workspace = true }
# The debug registers' flags, which say what raised a debug exception and which
# kind of breakpoint each address register is.
x86_64 = { workspace = true }
"""),
])

edit('crates/inject/src/lib.rs', [
("""//! What lets the guest know the flag has opened differs between the two.""",
"""//! While the flag is clear a debug exception raised only by breakpoints is
//! discarded, as the processor discards one: [`discard_breakpoints`] drops one
//! the injection field holds, wherever it came from.
//!
//! What lets the guest know the flag has opened differs between the two."""),
("""use descriptors::Vector;
use log::{trace, warn};
use processor::SvmFeatures;
use svm::{CleanBits, Event, EventKind, control::InterruptControl, intercept::Intercepts1};
use vcpu::{BlockId, Vcpu};
use vlapic::Priority;""",
"""use descriptors::Vector;
use log::{trace, warn};
use processor::SvmFeatures;
use svm::{CleanBits, Event, EventKind, control::InterruptControl, intercept::Intercepts1};
use vcpu::{BlockId, Vcpu};
use vlapic::Priority;
use x86_64::registers::{
    debug::{BreakpointCondition, DebugAddressRegisterNumber, Dr6Flags, Dr7Value},
    rflags::RFlags,
};"""),
("""/// Whether the guest's block keeps its global interrupt flag, so that the""",
"""/// Drops a debug exception the guest's injection field holds that only
/// breakpoints raised, where the guest's global interrupt flag — as [`gif`]
/// reads it with `software_gif` — is clear, as the processor discards one.
///
/// What raised it is read from the debug status register, which says so
/// before the exception is delivered: a single step, a task switch's trap or a
/// detected debug-register access alongside the breakpoints keeps it. An
/// instruction breakpoint faults at the instruction rather than after it, so
/// the guest resumes there with its resume flag set, which is what keeps the
/// breakpoint from faulting again for the instruction it was discarded at.
pub fn discard_breakpoints(vcpu: &mut Vcpu, software_gif: Option<bool>) {
    let injected = vcpu.primary_control().event_injection;
    if !injected.valid()
        || injected.kind() != EventKind::Exception
        || injected.vector() != Vector::DEBUG
        || gif(vcpu, software_gif)
    {
        return;
    }
    let save = vcpu.primary_save();
    let status = Dr6Flags::from_bits_truncate(save.dr6);
    let raised = BREAKPOINTS
        .into_iter()
        .filter(|&register| status.contains(Dr6Flags::trap(register)));
    if raised.clone().next().is_none()
        || status.intersects(Dr6Flags::STEP | Dr6Flags::SWITCH | Dr6Flags::ACCESS_DETECTED)
    {
        return;
    }
    let control = Dr7Value::from_bits_truncate(save.dr7);
    let faulted = raised.into_iter().any(|register| {
        control.condition(register) == BreakpointCondition::InstructionExecution
    });
    trace!("inject: discarding a breakpoint's debug exception behind the global interrupt flag");
    vcpu.primary_control_mut().event_injection = Event::none();
    if faulted {
        vcpu.primary_save_mut().rflags |= RFlags::RESUME_FLAG.bits();
    }
    vcpu.soil_block(BlockId::Primary, CleanBits::INTERRUPT);
}

/// The four debug address registers, each a breakpoint.
const BREAKPOINTS: [DebugAddressRegisterNumber; 4] = [
    DebugAddressRegisterNumber::Dr0,
    DebugAddressRegisterNumber::Dr1,
    DebugAddressRegisterNumber::Dr2,
    DebugAddressRegisterNumber::Dr3,
];

/// Whether the guest's block keeps its global interrupt flag, so that the"""),
])

edit('crates/nested/src/lib.rs', [
("""    /// Where the guest resumes, after its `VMRUN`.
    next_rip: u64,
}""",
"""    /// Where the guest resumes, after its `VMRUN`.
    next_rip: u64,
    /// Whether the guest single-steps its `VMRUN`: its trap flag was set, so a
    /// debug exception is owed once the instruction completes.
    stepped: bool,
}"""),
("""    /// Whether an `INIT` is held for the guest's global interrupt flag, which
    /// keeps its `STGI` intercepted to say when the flag is set.
    init_held: bool,""",
"""    /// Whether an `INIT` is held for the guest's global interrupt flag, which
    /// keeps its `STGI` intercepted to say when the flag is set.
    init_held: bool,
    /// Whether the guest is owed the single step's debug exception of a
    /// `VMRUN` that has just completed.
    step_owed: bool,"""),
("""            init_held: false,
            census""",
"""            init_held: false,
            step_owed: false,
            census"""),
("""        self.svm.reset();
        self.init_held = false;""",
"""        self.svm.reset();
        self.init_held = false;
        self.step_owed = false;"""),
("""    /// Records whether an `INIT` is held for the guest's global interrupt""",
"""    /// Takes the single step's debug exception the guest is owed for a
    /// `VMRUN` that completed when its guest exited to it, answering whether it
    /// was owed — for the guest's own events to raise, after the instruction.
    pub const fn take_step(&mut self) -> bool {
        core::mem::replace(&mut self.step_owed, false)
    }

    /// Records whether an `INIT` is held for the guest's global interrupt"""),
])

edit('crates/nested/src/vmrun.rs', [
("""    /// The guest's `VMRUN` is not complete until its guest exits to it, so
    /// what it resumes with then — the block's address, as named in its
    /// accumulator, and the instruction after its `VMRUN` — is kept, and so is
    /// whether the guest could be interrupted, in the gate that decides when
    /// an interrupt of its own may end its guest's run.""",
"""    /// The guest's `VMRUN` is not complete until its guest exits to it, so
    /// what it resumes with then — the block's address, as named in its
    /// accumulator, the instruction after its `VMRUN`, and whether it was
    /// single-stepping the instruction — is kept, and so is whether the guest
    /// could be interrupted, in the gate that decides when an interrupt of its
    /// own may end its guest's run."""),
("""        self.host = Host {
            vmcb12: address,
            next_rip,
        };""",
"""        self.host = Host {
            vmcb12: address,
            next_rip,
            stepped: RFlags::from_bits_retain(guest_rflags).contains(RFlags::TRAP_FLAG),
        };"""),
("""        let interruptible = RFlags::from_bits_retain(guest.rflags).contains(RFlags::INTERRUPT_FLAG);""",
"""        let guest_rflags = guest.rflags;
        let interruptible = RFlags::from_bits_retain(guest_rflags).contains(RFlags::INTERRUPT_FLAG);"""),
])

edit('crates/nested/src/reflect.rs', [
("""//! It resumes after its `VMRUN`, with the address of the block it ran in the
//! accumulator, every breakpoint disabled, its global interrupt flag clear and
//! no interrupt shadow left over from the instruction.""",
"""//! It resumes after its `VMRUN`, with the address of the block it ran in the
//! accumulator, every breakpoint disabled, its global interrupt flag clear and
//! no interrupt shadow or resume flag left over from the instruction — and
//! owed a single step's debug exception after it, where it was stepping the
//! instruction."""),
("""        to.dr6 = ran.dr6;
        to.cr2 = ran.cr2;""",
"""        to.dr6 = if self.host.stepped {
            ran.dr6 | Dr6Flags::STEP.bits()
        } else {
            ran.dr6
        };
        self.step_owed = self.host.stepped;
        to.cr2 = ran.cr2;"""),
("""use x86_64::registers::{model_specific::EferFlags, rflags::RFlags};""",
"""use x86_64::registers::{debug::Dr6Flags, model_specific::EferFlags, rflags::RFlags};"""),
])

edit('crates/nested/src/svm_insn.rs', [
("""    /// Sets or clears the guest's global interrupt flag, wherever it is kept.
    ///
    /// Nothing the flag was holding back is delivered here: whatever the guest
    /// is owed is decided at its next entry, which is where the flag is
    /// consulted.
    pub(crate) fn set_gif(&mut self, vcpu: &mut Vcpu, gif: bool) {
        let interrupts = vcpu.primary_control().interrupt_control;
        if !interrupts.virtual_gif_enable() {
            self.svm.set_gif(gif);
            return;
        }""",
"""    /// Sets or clears the guest's global interrupt flag, wherever it is kept.
    ///
    /// Nothing the flag was holding back is delivered here: whatever the guest
    /// is owed is decided at its next entry, which is where the flag is
    /// consulted.
    ///
    /// Where the flag is kept here, the processor delivers the guest's
    /// breakpoints whatever it says, so debug exceptions are intercepted
    /// while it is clear, for the ones breakpoints raised to be discarded.
    pub(crate) fn set_gif(&mut self, vcpu: &mut Vcpu, gif: bool) {
        let interrupts = vcpu.primary_control().interrupt_control;
        if !interrupts.virtual_gif_enable() {
            self.svm.set_gif(gif);
            let control = vcpu.primary_control_mut();
            let exceptions = if gif {
                control.intercept_exceptions.without(Vector::DEBUG)
            } else {
                control.intercept_exceptions.with(Vector::DEBUG)
            };
            if exceptions != control.intercept_exceptions {
                control.intercept_exceptions = exceptions;
                vcpu.soil_block(BlockId::Primary, CleanBits::INTERCEPTS);
            }
            return;
        }"""),
])

edit('crates/exits/src/lib.rs', [
("""            // The guest left an interrupt handler, which ends the window during
            // which it takes no further non-maskable interrupt.
            ExitCode::IRET => {
                self.interrupts.intercepted_iret(vcpu);
                Flow::Resume
            }""",
"""            // The guest left an interrupt handler, which ends the window during
            // which it takes no further non-maskable interrupt.
            ExitCode::IRET => {
                self.interrupts.intercepted_iret(vcpu);
                Flow::Resume
            }
            // Intercepted only while the guest's global interrupt flag is kept
            // here and clear: the exception goes back to the guest, and the
            // next entry discards it where only breakpoints raised it.
            DEBUG_EXCEPTION => {
                self.interrupts
                    .raise_exception(vcpu, Event::exception(Vector::DEBUG));
                Flow::Resume
            }"""),
("""        // A startup message is not something an entry can carry: it says this""",
"""        // The single step of a `VMRUN` the guest's guest has just exited from,
        // which completed the instruction.
        if let Some(nested) = &mut self.nested
            && nested.take_step()
        {
            self.interrupts
                .raise_exception(vcpu, Event::exception(Vector::DEBUG));
        }
        // A startup message is not something an entry can carry: it says this"""),
("""        let mut nomination = vlapic::nominate().unwrap_or_default();""",
"""        inject::discard_breakpoints(vcpu, self.software_gif());
        let mut nomination = vlapic::nominate().unwrap_or_default();"""),
("""/// Why the exit loop stopped entering the guest.""",
"""/// The exit of a debug exception the guest raised.
const DEBUG_EXCEPTION: ExitCode = match ExitCode::exception(Vector::DEBUG) {
    Some(code) => code,
    None => panic!("a debug exception has an exit code"),
};

/// Why the exit loop stopped entering the guest."""),
])
