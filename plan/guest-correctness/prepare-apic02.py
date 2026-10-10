from pathlib import Path
import difflib
import json
import subprocess

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / '.tmp/guest-correctness/apic02-proposed'
before = {}
after = {}


def read(path):
    source = (ROOT / path).read_text(encoding='utf-8')
    before[path] = source
    after[path] = source


def replace(path, old, new, count=1):
    assert after[path].count(old) == count, (path, old[:100], after[path].count(old))
    after[path] = after[path].replace(old, new)


paths = [
    'crates/vcpu/src/vcpu.rs',
    'crates/exits/src/lib.rs',
    'crates/exits/src/inner.rs',
    'crates/nested/src/handle.rs',
    'crates/vlapic/src/avic/activation.rs',
    'crates/vlapic/src/avic/backing.rs',
    'crates/vlapic/src/machine/exits.rs',
    'crates/vlapic/src/lib.rs',
    'crates/vlapic/src/registers/task_priority.rs',
    'crates/vlapic/src/priority.rs',
    'crates/emulate/src/control.rs',
    'crates/emulate/src/lib.rs',
    'crates/emulate/src/mmio/decode.rs',
]
for path in paths:
    read(path)

p = 'crates/vcpu/src/vcpu.rs'
replace(p, 'intercept::{Intercepts1, Intercepts2, Intercepts2Flags, TlbControl},',
        'intercept::{InterceptBitmap, Intercepts1, Intercepts2, Intercepts2Flags, TlbControl},')
replace(p, '''    #[must_use]
    pub fn avic_refusal(&self, x2avic: bool, max_index: u16) -> Option<Invalid> {
        invalid::arming(
            self.primary_control(),''', '''    ///
    /// Successful arming removes the software-owned CR8-write intercept. Check
    /// that planned state without weakening validation of the block actually
    /// entered or removing the live intercept before preparation succeeds.
    #[must_use]
    pub fn avic_refusal(&self, x2avic: bool, max_index: u16) -> Option<Invalid> {
        let mut planned = *self.primary_control();
        intercept_task_priority(&mut planned, false);
        invalid::arming(
            &planned,''')
replace(p, '''    /// Marks the groups of the selected control block that have just been
''', '''    /// Selects interception of primary CR8 writes.
    ///
    /// Software delivery must observe every write, including one that keeps
    /// the priority class but clears the subclass. Hardware delivery performs
    /// that update in the backing page and forbids this intercept.
    pub fn intercept_task_priority(&mut self, intercepted: bool) {
        if intercept_task_priority(self.primary_control_mut(), intercepted) {
            self.soil_block(BlockId::Primary, CleanBits::INTERCEPTS);
        }
    }

    /// Marks the groups of the selected control block that have just been
''')
replace(p, '''/// Which side of a guest transition [`Vcpu::run`] is invoking its callback.
''', '''/// Edits only the CR8-write intercept, returning whether it changed.
fn intercept_task_priority(control: &mut ControlArea, intercepted: bool) -> bool {
    let before = control.intercept_bitmap();
    let after = if intercepted {
        before.with(CR8_WRITE)
    } else {
        before.difference(InterceptBitmap::EMPTY.with(CR8_WRITE))
    };
    if before == after {
        return false;
    }
    control.set_intercept_bitmap(after);
    true
}

/// Which side of a guest transition [`Vcpu::run`] is invoking its callback.
''')
replace(p, '''const NUMBER: u8 = 0xF;
''', '''const NUMBER: u8 = 0xF;

/// The task-priority register, whose software writes must reach the model.
const CR8_WRITE: ExitCode = ExitCode::write_control_register(8);
''')
replace(p, '''    use svm::{
        CleanBits,
        intercept::TlbControl,''', '''    use processor::SvmFeatures;
    use svm::{
        CleanBits, ControlArea, ExitCode,
        avic::AvicPhysicalTable,
        control::NestedPagingControl,
        intercept::{InterceptBitmap, TlbControl},''')
replace(p, '''    use super::{AuxiliarySlot, BlockId, Entries, Entry, MsrPassthrough, intercept, passthrough};
''', '''    use x86_64::PhysAddr;

    use super::{
        AuxiliarySlot, BlockId, CR8_WRITE, Entries, Entry, MsrPassthrough, intercept,
        intercept_task_priority, passthrough,
    };
    use crate::invalid::{self, AvicField, AvicLimits, Invalid};
''')
replace(p, '''    #[test]
    fn intercepting_sets_both_directions() {''', '''    #[test]
    fn task_priority_interception_changes_only_its_write_bit() {
        let other = InterceptBitmap::EMPTY
            .with(ExitCode::read_control_register(8))
            .with(ExitCode::write_control_register(3))
            .with(ExitCode::write_debug_register(7))
            .with(ExitCode::CPUID)
            .with(ExitCode::VMRUN);
        let mut control = ControlArea::zeroed();
        control.set_intercept_bitmap(other);
        assert!(intercept_task_priority(&mut control, true));
        assert_eq!(control.intercept_bitmap(), other.with(CR8_WRITE));
        assert!(!intercept_task_priority(&mut control, true));
        assert!(intercept_task_priority(&mut control, false));
        assert_eq!(control.intercept_bitmap(), other);
        assert!(!intercept_task_priority(&mut control, false));
    }

    #[test]
    fn planned_hardware_delivery_still_checks_every_other_arming_rule() {
        let mut control = ControlArea::zeroed();
        control.nested_paging = NestedPagingControl::new().with_enabled(true);
        control.avic_apic_bar = 0xFEE0_0000;
        control.avic_backing_page = 0x1000;
        control.avic_logical_table = 0x2000;
        control.avic_physical_table =
            AvicPhysicalTable::new().with_address(PhysAddr::new(0x3000));
        let limits = AvicLimits::of(SvmFeatures::AVIC);
        intercept_task_priority(&mut control, true);
        assert_eq!(
            invalid::arming(&control, false, 0, 48, limits),
            Some(Invalid::AvicCr8Intercepted)
        );
        let mut planned = control;
        intercept_task_priority(&mut planned, false);
        assert_eq!(invalid::arming(&planned, false, 0, 48, limits), None);
        assert!(control.intercept_bitmap().intercepts(CR8_WRITE));
        planned.avic_backing_page = 0;
        assert_eq!(
            invalid::arming(&planned, false, 0, 48, limits),
            Some(Invalid::AvicPointerZero {
                field: AvicField::BackingPage,
            })
        );
    }

    #[test]
    fn intercepting_sets_both_directions() {''')

p = 'crates/exits/src/lib.rs'
replace(p, 'mod npf;\n', 'mod npf;\nmod task_priority;\n')
replace(p, '''//! - The two exits a hardware-driven interrupt controller raises:''', '''//! - Writes of CR8 while interrupt delivery is in software, which update the
//!   controller's whole task-priority byte and the control block's class.
//! - The two exits a hardware-driven interrupt controller raises:''')
replace(p, '''    /// field; the guest's task priority has to be taken out of whichever
    /// authority owned it before anything consults it, because the guest
    /// moves that register without exiting either way — through the control
    /// block where interrupt masking is virtualized, and through the
    /// backing page while the hardware drives its controller; and both have
''', '''    /// field; the guest's task priority has to be taken out of the backing
    /// page before anything consults it while hardware drives the controller,
    /// because the guest moves it there without exiting; and both have
''')
replace(p, '''        vlapic::observe_task_priority(
            vlapic::avic_accelerated(vcpu),
            vcpu.primary_control().interrupt_control.virtual_tpr(),
        );''', '''        vlapic::observe_task_priority(vlapic::avic_accelerated(vcpu));''')
replace(p, '''            ExitCode::CPUID | ExitCode::MSR | ExitCode::VMMCALL | ExitCode::HLT => {
''', '''            ExitCode::CPUID
            | ExitCode::MSR
            | ExitCode::VMMCALL
            | ExitCode::HLT
            | task_priority::WRITE => {
''')
replace(p, '''            ExitCode::HLT => self.halted(vcpu, completed),''', '''            ExitCode::HLT => self.halted(vcpu, completed),
            task_priority::WRITE => task_priority::exit(
                vcpu,
                self.partition,
                None,
                true,
                &mut self.interrupts,
                completed,
            ),''')
replace(p, '''        let driving = Driving::of(vlapic::avic_accelerated(vcpu));
''', '''        let driving = Driving::of(vlapic::avic_accelerated(vcpu));
        vcpu.intercept_task_priority(driving.mirrors_task_priority());
''')
replace(p, '''        if driving.mirrors_task_priority() {
            // Before anything below reads the controller, because the interrupt
            // window one of them arms is judged by the processor against exactly
            // this field.
            Self::mirror_task_priority(vcpu);
        }
''', '''        // CR8 reads use V_TPR with either delivery mode. A nested guest may
        // have updated the shared controller while the primary block was idle.
        Self::mirror_task_priority(vcpu);
''')
replace(p, '''    /// [`Exits::exit`] reads the first into the second on the way out, where
    /// the block is the authority for it; this writes the second back into
    /// the first on the way in, so that a guest which lowered its priority
    /// through the register file finds its own `CR8` answering the same
    /// number and its pending interrupts judged against it.
''', '''    /// Every CR8 write is intercepted while software delivers, so the model
    /// owns the complete byte. This mirrors its class before entry, giving
    /// native CR8 reads and interrupt windows the same priority as the model.
''')
replace(p, '''    /// Done on every entry the software delivers for, rather than only after an
    /// exit, which is what covers the two entries that follow no exit at all:
    /// the first one, where the copy still reads zero and the emulated
    /// register holds what firmware left, and the one after a startup
    /// message, where the emulated register has just been reset and the
    /// copy has not.
    ///
    /// Not done at all where the hardware drives the controller. The guest
    /// writes its task priority into the backing page there and the
    /// processor judges nothing against this field — the interrupt window
    /// it is compared with is one the acceleration ignores — so the model
    /// is given the page's byte at the exit instead, and the block's copy
    /// is left as the last software-driven entry wrote it.
''', '''    /// Hardware delivery takes the class from its backing page, because AVIC
    /// also returns CR8 reads from V_TPR. The primary block may be stale after
    /// a shared-controller CR8 write by a nested guest updated only its own
    /// selected block. The actual primary delivery mode chooses the authority.
    ///
    /// Every primary entry mirrors it, including first entry, reset and return
    /// from a nested guest. An unchanged class leaves the clean group alone.
''')
replace(p, 'let Ok(priority) = vlapic::task_priority() else {',
        'let Ok(priority) = vlapic::held_task_priority(vlapic::avic_accelerated(vcpu)) else {')
replace(p, '''    /// Whether the control block's own task-priority field is written from the
    /// emulated register, it being what the processor answers a `CR8` access
    /// from and compares an armed interrupt window against.
''', '''    /// Whether CR8 writes must exit to update the model's complete byte.
''')
replace(p, 'mirrors_task_priority', 'intercepts_task_priority', count=6)

p = 'crates/exits/src/inner.rs'
replace(p, 'use partition::{Addressing, Partition};', 'use partition::Partition;')
replace(p, 'use svm::{Event, ExitCode, exit::MovCr};', 'use svm::{Event, ExitCode};')
replace(p, '    handle::{self, Answer, Owed},', '    handle::{Answer, Owed},')
replace(p, '    npf, park,', '    npf, park, task_priority,')
replace(p, '''                task_priority(vcpu, partition, running, write, raised, completed)''',
        '''                task_priority::exit(vcpu, partition, running, write, raised, completed)''')
start = after[p].index("/// Answers a move of the guest's guest to or from `CR8`")
end = after[p].index("/// Answers the instruction the guest's guest is at", start)
after[p] = after[p][:start] + after[p][end:]

p = 'crates/nested/src/handle.rs'
replace(p, 'use descriptors::Vector;\n', '')
replace(p, '    CleanBits, Event, ExitCode,', '    ExitCode,')
start = after[p].index("/// Performs a move of the guest's guest to or from `CR8`")
end = after[p].index('/// The low half of a register', start)
after[p] = after[p][:start] + after[p][end:]
replace(p, '''
/// The largest priority class, which is all the register holds.
const CLASS: u8 = 0xF;
''', '')

p = 'crates/exits/src/task_priority.rs'
after[p] = '''//! CR8 accesses to the primary guest's interrupt controller.
//!
//! Software delivery intercepts every primary write so that the model retains
//! the full TPR byte across unrelated exits. A nested guest whose hypervisor
//! leaves interrupt masking unvirtualized reaches the same controller through
//! this handler, with its own selected registers and control block.

use descriptors::Vector;
use log::error;
use memory::NestedTables;
use partition::{Addressing, Partition};
use svm::{CleanBits, Event, ExitCode, exit::MovCr};
use vcpu::{Flow, Vcpu};
use vlapic::VlapicError;

use crate::{
    deliver::Deliver,
    instruction::{self, Completion},
};

/// The primary write intercepted while software owns the task-priority byte.
pub(crate) const WRITE: ExitCode = ExitCode::write_control_register(8);

/// Answers a CR8 access, resolving its operand through `running` when needed.
pub(crate) fn exit(
    vcpu: &mut Vcpu,
    partition: &Partition,
    running: Option<NestedTables>,
    write: bool,
    deliver: &mut impl Deliver,
    completed: Completion,
) -> Flow {
    let addressing = Addressing::from_vcpu(vcpu);
    let reported = MovCr::from_bits(vcpu.control().exit_info_1);
    let register = if reported.is_mov() {
        reported.register()
    } else {
        let decoded = partition.with_running_memory(running, addressing, |guest| {
            emulate::task_priority_operand(vcpu, guest, write)
        });
        match decoded {
            Ok(Some(register)) => register,
            // The instruction changed after the exit; retry its current bytes.
            Ok(None) => return Flow::Resume,
            Err(error) => return instruction::failed(vcpu, error, deliver),
        }
    };
    match access(vcpu, write, register, addressing.long_mode()) {
        Ok(None) => completed.apply(vcpu, deliver),
        Ok(Some(fault)) => deliver.exception(vcpu, fault, None),
        Err(error) => {
            error!("exits: the move of CR8 could not be answered: {error}");
            return Flow::Leave;
        }
    }
    Flow::Resume
}

/// Applies an access to the primary controller and the selected guest state.
fn access(
    vcpu: &mut Vcpu,
    write: bool,
    register: u8,
    long_mode: bool,
) -> Result<Option<Event>, VlapicError> {
    // The primary block owns the controller even when an auxiliary block ran.
    let accelerated = vlapic::avic_accelerated(vcpu);
    if !write {
        let class = vlapic::held_task_priority(accelerated)?.class();
        vcpu.set_gpr(register, u64::from(class));
        return Ok(None);
    }
    let Some(class) = written_class(vcpu.gpr(register), long_mode) else {
        return Ok(Some(Event::exception_with_code(
            Vector::GENERAL_PROTECTION,
            0,
        )));
    };
    vlapic::set_held_task_priority(accelerated, class)?;
    let control = vcpu.control_mut();
    if control.interrupt_control.virtual_tpr() != class {
        control.interrupt_control = control.interrupt_control.with_virtual_tpr(class);
        vcpu.soil(CleanBits::INTERRUPT);
    }
    Ok(None)
}

/// The written class, after narrowing the source to the instruction's width.
fn written_class(value: u64, long_mode: bool) -> Option<u8> {
    // MOV CR uses r32 outside 64-bit code, including 16-bit and compatibility
    // code. High saved GPR bits are not part of that architectural operand.
    let value = if long_mode {
        value
    } else {
        value & u64::from(u32::MAX)
    };
    u8::try_from(value).ok().filter(|&class| class <= CLASS)
}

/// The largest priority class, which is all CR8 holds.
const CLASS: u8 = 0xF;

#[cfg(test)]
mod tests {
    //! Reserved-bit validation follows the executing code's operand width.

    use super::written_class;

    #[test]
    fn a_cr8_write_checks_only_the_architectural_source_bits() {
        for (value, wide, narrow) in [
            (0, Some(0), Some(0)),
            (15, Some(15), Some(15)),
            (16, None, None),
            (0x8000_0000, None, None),
            (0x1_0000_0000, None, Some(0)),
            (0xDEAD_BEEF_0000_0003, None, Some(3)),
            (0xFFFF_FFFF_FFFF_FFFF, None, None),
        ] {
            assert_eq!(written_class(value, true), wide, "64-bit {value:#x}");
            assert_eq!(written_class(value, false), narrow, "32-bit {value:#x}");
        }
    }
}
'''

p = 'crates/vlapic/src/machine/exits.rs'
start = after[p].index('/// Records the task priority the guest was running at')
end = after[p].index('/// The task priority this processor\'s guest has set.', start)
after[p] = after[p][:start] + '''/// Imports the complete task-priority byte where hardware owned it.
///
/// `accelerated` is the actual state of the primary control block for the run
/// that just ended. Otherwise the model already owns the byte: every CR8 write
/// was intercepted, and the control block's four-bit copy cannot replace it.
///
/// A failure is deliberately not reported. This runs on every exit before
/// anything has been decided: a processor with no controller has nothing that
/// could want the value, and a page that cannot be reached would say so several
/// thousand times a second — the access that meets the same failure in the
/// face's own path is what demotes the controller, once, and says so there.
pub fn observe_task_priority(accelerated: bool) {
    let Ok(vlapic) = current() else {
        return;
    };
    if TaskPriority::owner(accelerated) == TaskPriority::Backing {
        let _ = activation::sync_task_priority(vlapic);
    }
}

''' + after[p][end:]
replace(p, '''/// exiting — and the model otherwise, which every exit brings up to date out
/// of the control block.''', '''/// exiting — and the model otherwise, which every intercepted write updates.''')
replace(p, '''    vlapic.heard();
    vlapic.observe_task_priority(class);''', '''    vlapic.heard();
    let priority = Priority::of_class(class);
    vlapic.set_task_priority(u32::from(priority.get()));''')
replace(p, 'activation::backing_write_task_priority(Priority::of_class(class).get().into())',
        'activation::backing_write_task_priority(u32::from(priority.get()))')
replace(p, 'TaskPriority::Block', 'TaskPriority::Model', count=2)
replace(p, '''/// The model takes the class either way. Where the backing page is the''',
        '''/// An explicit CR8 write clears the subclass even when the class is unchanged.
/// The model takes the class either way. Where the backing page is the''')
start = after[p].index("/// The task priority this processor's guest has set.")
end = after[p].index("/// The task priority this processor's guest is running at", start)
after[p] = after[p][:start] + after[p][end:]

p = 'crates/vlapic/src/lib.rs'
replace(p, 'set_away, set_held_task_priority, take_nmi, task_priority,',
        'set_away, set_held_task_priority, take_nmi,')

p = 'crates/vlapic/src/registers/task_priority.rs'
start = after[p].index('    /// Records the priority class the guest set')
end = after[p].index('    /// The priority this controller is actually servicing at.', start)
after[p] = after[p][:start] + after[p][end:]

p = 'crates/vlapic/src/avic/activation.rs'
replace(p, '''    let control = vcpu.primary_control_mut();
    // The table's extent is published with the enable bits''', '''    // Preparation succeeded: hardware now owns CR8 writes and forbids their
    // interception. The enable bits are committed immediately afterward.
    vcpu.intercept_task_priority(false);
    let control = vcpu.primary_control_mut();
    // The table's extent is published with the enable bits''')
start = after[p].index('/// Which of the two copies of the guest\'s task priority an exit owes the model.')
end = after[p].index('#[derive(Clone, Copy, Debug, PartialEq, Eq)]', start)
after[p] = after[p][:start] + '''/// Which authority holds the guest's complete task-priority byte.
///
/// The backing page owns it while hardware drives the controller. Otherwise
/// the model owns it and every CR8 write is intercepted. The control block's
/// four-bit class is only a projection for native reads and interrupt windows.
''' + after[p][end:]
replace(p, '''    /// The control block's class, which is what the processor kept for it.
    Block,''', '''    /// The model's byte, which every emulated access updates.
    Model,''')
replace(p, 'Self::Block', 'Self::Model')
replace(p, 'TaskPriority::Block', 'TaskPriority::Model')
replace(p, '''/// the choice between this and the control block's copy is made — so the model''',
        '''/// the choice to import the backing byte is made — so the model''')

p = 'crates/vlapic/src/priority.rs'
start = after[p].index('///\n/// # The subclass is arithmetically right and currently unobservable')
end = after[p].index('pub(crate) fn processor_priority', start)
after[p] = after[p][:start] + after[p][end:]
replace(p, '''/// the whole byte — and zero otherwise. As with [`processor_priority`], that
/// subclass is arithmetically right and unobservable through a guest.''',
        '''/// the whole byte — and zero otherwise.''')

p = 'crates/vlapic/src/avic/backing.rs'
replace(p, '''    #[test]
    fn the_projection_leaves_the_slots_it_does_not_carry_alone() {''', '''    #[test]
    fn carrying_task_priority_preserves_the_subclass_and_a_cr8_write_clears_it() {
        let page = filled(0);
        let mut image = ResetImage::new(ID, VERSION);
        let projection = Projection {
            task_priority: 0x35,
            ..Projection::default()
        };
        projection.overlay(&mut image);
        image
            .publish(Life::Ended, |offset| slot(&page, offset), |_| ())
            .expect("the complete backing page is available");
        let taken = Projection::take(|offset| slot(&page, offset)).expect("read the backing page");
        assert_eq!(taken.task_priority, 0x35);
        assert_eq!(holds(&page, Register::TASK_PRIORITY.offset()), 0x35);

        // An accelerated CR8=3 writes the full byte as 0x30 in hardware.
        slot(&page, Register::TASK_PRIORITY.offset())
            .expect("task priority is in the page")
            .store(0x30, Ordering::Relaxed);
        let taken = Projection::take(|offset| slot(&page, offset)).expect("read the backing page");
        assert_eq!(taken.task_priority, 0x30);
    }

    #[test]
    fn the_projection_leaves_the_slots_it_does_not_carry_alone() {''')

p = 'crates/emulate/src/control.rs'
after[p] = '''//! Operand decoding for a CR8 access that had no hardware decode assist.
//!
//! The exit names the access direction and CR8. A fallback fetch must still
//! name that operation; otherwise the guest retries its changed instruction.

use iced_x86::{Code, Register};
use memory::{GuestPhysical, Linear};
use vcpu::Vcpu;

use crate::{
    EmulateError, gpr,
    machine::{Cpu, Guest},
    mmio,
};

/// The encoded general-purpose register for a CR8 access at the guest's RIP.
///
/// `write` selects moves to CR8. Returns `None` if the bytes now describe a
/// different instruction, control register or direction.
///
/// # Errors
///
/// [`EmulateError::Undecodable`] if the bytes do not encode a whole instruction,
/// [`EmulateError::Memory`] if they cannot be read, or [`EmulateError::Fault`]
/// if the fetch violates the guest's segment or canonical-address rules.
pub fn task_priority_operand<P: GuestPhysical>(
    vcpu: &Vcpu,
    guest: Linear<'_, P>,
    write: bool,
) -> Result<Option<u8>, EmulateError> {
    operand(vcpu, &guest, write)
}

/// The same, against any processor and guest memory.
fn operand(cpu: &impl Cpu, guest: &impl Guest, write: bool) -> Result<Option<u8>, EmulateError> {
    let instruction = mmio::decode::instruction(cpu, guest)?;
    let register = match (write, instruction.code()) {
        (false, Code::Mov_r32_cr | Code::Mov_r64_cr)
            if instruction.op1_register() == Register::CR8 =>
        {
            instruction.op0_register()
        }
        (true, Code::Mov_cr_r32 | Code::Mov_cr_r64)
            if instruction.op0_register() == Register::CR8 =>
        {
            instruction.op1_register()
        }
        _ => return Ok(None),
    };
    gpr::number(register).map(Some)
}

#[cfg(test)]
mod tests {
    //! Both directions, AMD alternate encodings, and changed instructions.

    use super::operand;
    use crate::{
        machine::{
            Cpu,
            tests::{Machine, Memory},
        },
        mmio,
    };

    /// What decoding `bytes` at 0x1000 in long mode finds.
    fn decode(bytes: &[u8], write: bool) -> Option<u8> {
        let cpu = Machine::long_mode().at(0x1000).with_fetched(bytes);
        operand(&cpu, &Memory::new(&cpu), write).expect("a whole instruction")
    }

    #[test]
    fn the_register_moved_through_is_named_by_its_number() {
        assert_eq!(decode(&[0x44, 0x0F, 0x20, 0xC0], false), Some(0));
        assert_eq!(decode(&[0x44, 0x0F, 0x22, 0xC3], true), Some(3));
        assert_eq!(decode(&[0x4D, 0x0F, 0x22, 0xC7], true), Some(15));
        assert_eq!(decode(&[0x44, 0x0F, 0x22, 0xC4], true), Some(4));
    }

    #[test]
    fn amd_lock_cr8_forms_decode_at_every_code_width() {
        let mut compatibility = Machine::long_mode();
        compatibility.save_mut().cs.attributes = compatibility
            .save()
            .cs
            .attributes
            .with_long(false)
            .with_default_size(true);
        let mut protected16 = Machine::protected();
        protected16.save_mut().cs.attributes = protected16
            .save()
            .cs
            .attributes
            .with_default_size(false);
        for cpu in [
            Machine::long_mode(),
            compatibility,
            Machine::protected(),
            protected16,
        ] {
            let cpu = cpu.at(0x1000);
            let mut memory = Memory::new(&cpu);
            for (bytes, write) in [
                (&[0xF0, 0x0F, 0x20, 0xC3][..], false),
                (&[0xF0, 0x0F, 0x22, 0xC3][..], true),
                (&[0x66, 0xF0, 0x0F, 0x22, 0xC3][..], true),
            ] {
                memory.fill(0x1000, bytes);
                assert_eq!(operand(&cpu, &memory, write).expect("AMD CR8 move"), Some(3));
                let decoded = mmio::decode::instruction(&cpu, &memory).expect("complete instruction");
                assert_eq!(decoded.len(), bytes.len());
                assert_eq!(
                    crate::decoded_next(&cpu, &memory).expect("fallback completion"),
                    0x1000 + u64::try_from(bytes.len()).expect("short instruction")
                );
            }
        }
    }

    #[test]
    fn changed_registers_and_directions_are_retried_without_an_operand() {
        assert_eq!(decode(&[0x41, 0x0F, 0x20, 0xD9], false), None);
        assert_eq!(decode(&[0x44, 0x0F, 0x20, 0xC0], true), None);
        assert_eq!(decode(&[0x44, 0x0F, 0x22, 0xC3], false), None);
        for bytes in [&[0x90][..], &[0x0F, 0x06][..], &[0x0F, 0x21, 0xC0][..]] {
            assert_eq!(decode(bytes, false), None);
            assert_eq!(decode(bytes, true), None);
        }
    }
}
'''

p = 'crates/emulate/src/lib.rs'
replace(p, 'control::control_register_operand,', 'control::task_priority_operand,')

p = 'crates/emulate/src/mmio/decode.rs'
replace(p, 'DecoderOptions::NONE', 'DecoderOptions::AMD', count=2)

for path, source in after.items():
    target = OUT / path
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(source, encoding='utf-8', newline='\n')

result = subprocess.run(
    ['rustfmt', '--edition', '2024', '--config-path', str(ROOT / 'rustfmt.toml'),
     '--config', 'skip_children=true', *[str(OUT / path) for path in after]],
    cwd=ROOT, capture_output=True, text=True,
)
(OUT / 'rustfmt.log').write_text(result.stdout + result.stderr, encoding='utf-8')
if result.returncode:
    raise RuntimeError(result.stdout + result.stderr)

patch = ['*** Begin Patch\n']
counts = {}
for path in after:
    source = (OUT / path).read_text(encoding='utf-8')
    if path not in before:
        patch.append(f'*** Add File: {path}\n')
        patch.extend('+' + line for line in source.splitlines(keepends=True))
        counts[path] = {'added': len(source.splitlines()), 'removed': 0}
        continue
    if source == before[path]:
        continue
    patch.append(f'*** Update File: {path}\n')
    delta = list(difflib.unified_diff(before[path].splitlines(keepends=True), source.splitlines(keepends=True), n=3))[2:]
    # apply_patch's grammar uses bare @@ hunk markers, not unified line numbers.
    patch.extend('@@\n' if line.startswith('@@') else line for line in delta)
    counts[path] = {
        'added': sum(line.startswith('+') for line in delta),
        'removed': sum(line.startswith('-') for line in delta),
    }
patch.append('*** End Patch\n')
(ROOT / '.tmp/guest-correctness/apic02.patch').write_text(''.join(patch), encoding='utf-8', newline='\n')
(OUT / 'diff-stat.json').write_text(json.dumps(counts, indent=2), encoding='utf-8')
print(json.dumps(counts, indent=2))
