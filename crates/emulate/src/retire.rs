//! Debug events and interruptibility at a software completion boundary.
//!
//! Only instructions whose effects are performed by software enter this path.
//! Fault exits, hardware-completed traps, and retries do not retire twice.

use svm::CleanBits;
use vcpu::Vcpu;
use x86_64::registers::{
    debug::{
        BreakpointCondition, BreakpointSize, DebugAddressRegister, DebugAddressRegisterNumber, Dr0,
        Dr1, Dr2, Dr3, Dr6Flags, Dr7Flags, Dr7Value,
    },
    model_specific::{EferFlags, Msr},
    rflags::RFlags,
};

use crate::{
    Outcome,
    machine::Cpu,
    plan::{Direction, Plan},
};

/// Debug state that ordinary SVM entry and exit leave in hardware.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DebugState {
    /// Linear addresses compared by DR0 through DR3.
    pub(crate) addresses: [u64; 4],
    /// Additional address bits excluded by AMD's breakpoint-mask extension.
    pub(crate) masks: [u64; 4],
    /// Whether TF reports only control transfers.
    pub(crate) branch_step: bool,
    /// A saved STI or stack-segment interrupt shadow.
    pub(crate) shadow: bool,
}

/// Pre-instruction debug controls for a completion with no memory or port
/// access.
///
/// Address breakpoints cannot match such an instruction. Only TF and the
/// branch-step control must survive its effects; live DR0–DR3 and their mask
/// MSRs are deliberately not read.
#[derive(Clone, Copy, Debug)]
pub struct InstructionRetirement {
    single_step: bool,
}

impl InstructionRetirement {
    /// Captures TF and branch-step policy before the instruction changes state.
    #[must_use]
    pub fn prepare(vcpu: &Vcpu) -> Self {
        Self::capture(vcpu.save().rflags, branch_step(vcpu))
    }

    /// Completes a successful non-memory instruction and reports a debug trap.
    #[must_use]
    #[inline]
    pub fn complete(self, vcpu: &mut Vcpu, next_rip: u64) -> bool {
        vcpu.save_mut().rip = next_rip;
        matches!(
            finish(vcpu, true, self.single_step, 0, self.single_step),
            Outcome::DebugTrap { .. }
        )
    }

    const fn capture(flags: u64, branch_step: bool) -> Self {
        Self {
            single_step: flags & RFlags::TRAP_FLAG.bits() != 0 && !branch_step,
        }
    }
}

/// The debug controls in effect before this instruction's emulated effects.
#[derive(Clone, Copy, Debug)]
pub struct Retirement {
    debug: DebugState,
    control: Dr7Value,
    single_step: bool,
    long_mode_active: bool,
    address_mask: u64,
    io_breakpoints: bool,
    matched: u64,
}

impl Retirement {
    /// Captures the current guest's debug controls before instruction effects.
    ///
    /// The guest owns the live debug-address and debug-control registers on
    /// this processor while its exit is handled. Retaining these controls also
    /// keeps an emulated write to `DebugCtl` from changing its own completion.
    #[must_use]
    pub fn prepare(vcpu: &Vcpu) -> Self {
        Self::capture(vcpu)
    }

    /// Retires a successfully emulated non-memory instruction at its prepared
    /// RIP, returning whether a debug exception must be queued.
    ///
    /// TF stays set in the guest's saved flags for the exception frame;
    /// exception entry clears it. A fault or an already-completed hardware
    /// trap must not be completed here.
    #[must_use]
    pub fn complete(self, vcpu: &mut Vcpu, next_rip: u64) -> bool {
        vcpu.save_mut().rip = next_rip;
        matches!(self.finish(vcpu, true), Outcome::DebugTrap { .. })
    }

    /// Retires a port instruction whose access software performed, `bytes`
    /// wide at `port`, as [`Retirement::complete`] retires any other — and
    /// with the access compared against the guest's port breakpoints, which
    /// trap after it as they would after the processor's own.
    #[must_use]
    pub fn complete_port(mut self, vcpu: &mut Vcpu, next_rip: u64, port: u16, bytes: u8) -> bool {
        self.record_io(port, bytes);
        self.complete(vcpu, next_rip)
    }

    /// Captures controls before the first register or memory effect.
    pub(crate) fn capture(cpu: &impl Cpu) -> Self {
        let debug = cpu.debug_state();
        let save = cpu.save();
        Self {
            debug,
            control: Dr7Value::from_bits_truncate(save.dr7),
            single_step: save.rflags & RFlags::TRAP_FLAG.bits() != 0 && !debug.branch_step,
            long_mode_active: save.efer & EferFlags::LONG_MODE_ACTIVE.bits() != 0,
            address_mask: if save.efer & EferFlags::LONG_MODE_ACTIVE.bits() != 0
                && save.cs.attributes.long()
            {
                u64::MAX
            } else {
                u64::from(u32::MAX)
            },
            matched: 0,
            io_breakpoints: save.cr4
                & x86_64::registers::control::Cr4Flags::DEBUGGING_EXTENSIONS.bits()
                != 0,
        }
    }

    /// Records accesses only after both instruction operands have committed.
    pub(crate) fn record(&mut self, plan: &Plan) {
        for end in [plan.from, plan.to] {
            self.record_memory(end);
        }
    }

    /// Records one committed implicit memory operand of a port instruction.
    pub(crate) fn record_memory(&mut self, end: crate::plan::End) {
        let Some(linear) = end.place.linear() else {
            return;
        };
        for register in BREAKPOINTS {
            let enabled = Dr7Flags::local_breakpoint_enable(register)
                | Dr7Flags::global_breakpoint_enable(register);
            if !self.control.flags().intersects(enabled) {
                continue;
            }
            let applies = match self.control.condition(register) {
                BreakpointCondition::DataReadsWrites => true,
                BreakpointCondition::DataWrites => end.direction == Direction::Write,
                BreakpointCondition::InstructionExecution | BreakpointCondition::IoReadsWrites => {
                    false
                }
            };
            if !applies {
                continue;
            }
            let length = match self.control.size(register) {
                BreakpointSize::Length1B => 1,
                BreakpointSize::Length2B => 2,
                BreakpointSize::Length4B => 4,
                BreakpointSize::Length8B if self.long_mode_active => 8,
                // The encoding has no architectural meaning outside long mode.
                BreakpointSize::Length8B => continue,
            };
            let index = usize::from(register.get());
            let compared = !(self.debug.masks[index] | (length - 1)) & self.address_mask;
            if (0..end.width.span()).any(|offset| {
                let address = linear.wrapping_add(offset);
                (address ^ self.debug.addresses[index]) & compared == 0
            }) {
                self.matched |= 1 << register.get();
            }
        }
    }

    /// Records the port range after its native operation has completed.
    pub(crate) fn record_io(&mut self, port: u16, bytes: u8) {
        if !self.io_breakpoints {
            return;
        }
        for register in BREAKPOINTS {
            let enabled = Dr7Flags::local_breakpoint_enable(register)
                | Dr7Flags::global_breakpoint_enable(register);
            if !self.control.flags().intersects(enabled)
                || self.control.condition(register) != BreakpointCondition::IoReadsWrites
            {
                continue;
            }
            let length = match self.control.size(register) {
                BreakpointSize::Length1B => 1,
                BreakpointSize::Length2B => 2,
                BreakpointSize::Length4B => 4,
                BreakpointSize::Length8B => continue,
            };
            let address = self.debug.addresses[usize::from(register.get())];
            if (0..u64::from(bytes))
                .any(|offset| ((u64::from(port) + offset) ^ address) & !(length - 1) == 0)
            {
                self.matched |= 1 << register.get();
            }
        }
    }

    /// Whether this completion boundary owes a debug trap.
    ///
    /// The saved shadow bit cannot distinguish STI from MOV SS. Partial REP
    /// keeps the existing no-synthetic-debug-event behavior in that case;
    /// the exact shadowed REP debug schedule still needs processor validation.
    pub(crate) const fn traps(self, completed: bool) -> bool {
        (completed || !self.debug.shadow) && (self.single_step || self.matched != 0)
    }

    /// Publishes completed effects, preserving fault/restart RIP for partial
    /// REP.
    pub(crate) fn finish(self, cpu: &mut impl Cpu, completed: bool) -> Outcome {
        finish(
            cpu,
            completed,
            self.single_step,
            self.matched,
            self.traps(completed),
        )
    }
}

/// Publishes the same architectural retirement boundary for every capture.
fn finish(
    cpu: &mut impl Cpu,
    completed: bool,
    single_step: bool,
    matched: u64,
    debug: bool,
) -> Outcome {
    if completed {
        cpu.save_mut().rflags &= !RFlags::RESUME_FLAG.bits();
    }
    if debug {
        let step = if single_step {
            Dr6Flags::STEP.bits()
        } else {
            0
        };
        cpu.save_mut().dr6 = (cpu.save().dr6 & !BREAKPOINT_STATUS) | matched | step;
    }
    cpu.retired(completed, debug);
    if debug {
        Outcome::DebugTrap { completed }
    } else if completed {
        Outcome::Stepped
    } else {
        Outcome::Repeating
    }
}

/// Reads the state retained in hardware only when the guest enables debug use.
pub(crate) fn state(vcpu: &Vcpu) -> DebugState {
    let save = vcpu.save();
    let addresses = if save.dr7 & BREAKPOINT_ENABLE != 0 {
        [Dr0::read(), Dr1::read(), Dr2::read(), Dr3::read()]
    } else {
        [0; 4]
    };
    DebugState {
        addresses,
        masks: if save.dr7 & BREAKPOINT_ENABLE != 0 {
            address_masks()
        } else {
            [0; 4]
        },
        branch_step: branch_step(vcpu),
        shadow: vcpu.control().interrupt_state.interrupt_shadow(),
    }
}

/// Reads only the control that can turn TF into branch-only stepping.
fn branch_step(vcpu: &Vcpu) -> bool {
    let save = vcpu.save();
    if save.rflags & RFlags::TRAP_FLAG.bits() == 0 {
        false
    } else if vcpu.control().virtualization_control.last_branch_record() {
        save.dbgctl & BRANCH_STEP != 0
    } else {
        // SAFETY: this runs at CPL0 on the SVM processor whose guest just exited.
        // DebugCtl is architectural on the supported AMD processors and ordinary
        // SVM exits preserve it when branch-record virtualization is disabled.
        unsafe { Msr::new(DEBUG_CONTROL).read() & BRANCH_STEP != 0 }
    }
}

/// Reads only the data-breakpoint mask registers implemented by this CPU.
fn address_masks() -> [u64; 4] {
    let features = processor::features();
    if !features.contains(processor::Features::BREAKPOINT_ADDRESS_MASK) {
        return [0; 4];
    }
    let extended = features.contains(processor::Features::EXTENDED_BREAKPOINT_ADDRESS_MASK);
    let mut masks = [0; 4];
    for (index, (mask, register)) in masks.iter_mut().zip(BREAKPOINT_MASKS).enumerate() {
        if index == 0 || extended {
            // SAFETY: CPUID confirms the AMD breakpoint-mask MSRs exist and
            // this runs at CPL0 on the processor whose guest state remains
            // live. Reading them does not modify the guest's debug controls.
            *mask = unsafe { Msr::new(register).read() } & u64::from(u32::MAX);
        }
    }
    masks
}

/// Publishes VMCB fields changed by software retirement.
pub(crate) fn published(vcpu: &mut Vcpu, completed: bool, debug: bool) {
    if completed {
        let state = vcpu.control().interrupt_state.with_interrupt_shadow(false);
        vcpu.control_mut().interrupt_state = state;
    }
    if debug {
        vcpu.soil(CleanBits::DEBUG_REGISTERS);
    }
}

/// `DebugCtl` MSR and its branch-single-step bit.
const DEBUG_CONTROL: u32 = 0x1d9;
const BRANCH_STEP: u64 = 1 << 1;
/// Local and global enables for the four address breakpoints.
const BREAKPOINT_ENABLE: u64 = 0xff;
/// AMD's DR0 through DR3 address masks; only DR0 masks data in the base form.
const BREAKPOINT_MASKS: [u32; 4] = [0xc001_1027, 0xc001_1019, 0xc001_101a, 0xc001_101b];
/// The four current address-match status bits; the other DR6 status is sticky.
const BREAKPOINT_STATUS: u64 = Dr6Flags::TRAP.bits();
const BREAKPOINTS: [DebugAddressRegisterNumber; 4] = [
    DebugAddressRegisterNumber::Dr0,
    DebugAddressRegisterNumber::Dr1,
    DebugAddressRegisterNumber::Dr2,
    DebugAddressRegisterNumber::Dr3,
];

#[cfg(test)]
mod tests {
    //! Architectural completion tests over a register file without privileged
    //! I/O.

    use x86_64::registers::{
        debug::{
            BreakpointCondition, BreakpointSize, DebugAddressRegisterNumber, Dr6Flags, Dr7Flags,
            Dr7Value,
        },
        rflags::RFlags,
    };

    use super::{BREAKPOINT_STATUS, InstructionRetirement, Retirement};
    use crate::{
        Outcome, Width,
        machine::{Cpu, tests::Machine},
        operand::Place,
        plan::{Direction, End, Plan},
    };

    fn access(at: u64, width: Width, direction: Direction) -> Plan {
        Plan {
            from: End {
                place: Place::Memory(at),
                width,
                direction,
            },
            to: End {
                place: Place::Immediate(0),
                width,
                direction: Direction::Read,
            },
        }
    }

    fn watch(cpu: &mut Machine, at: u64, condition: BreakpointCondition, size: BreakpointSize) {
        let register = DebugAddressRegisterNumber::Dr0;
        let mut control = Dr7Value::from(Dr7Flags::LOCAL_BREAKPOINT_0_ENABLE);
        control.set_condition(register, condition);
        control.set_size(register, size);
        cpu.save_mut().dr7 = control.bits();
        cpu.debug.addresses[0] = at;
    }

    fn modes() -> [Machine; 4] {
        let mut compatibility = Machine::long_mode();
        compatibility.save_mut().cs.attributes = compatibility
            .save()
            .cs
            .attributes
            .with_long(false)
            .with_default_size(true);
        [
            Machine::real(),
            Machine::protected(),
            compatibility,
            Machine::long_mode(),
        ]
    }

    #[test]
    fn instruction_capture_matches_full_retirement_without_operand_accesses() {
        for mut cpu in modes() {
            for flags in [
                RFlags::empty(),
                RFlags::TRAP_FLAG,
                RFlags::RESUME_FLAG,
                RFlags::TRAP_FLAG | RFlags::RESUME_FLAG | RFlags::CARRY_FLAG,
            ] {
                for branch_step in [false, true] {
                    for shadow in [false, true] {
                        cpu.save_mut().rflags = flags.bits();
                        cpu.save_mut().dr6 =
                            (Dr6Flags::TRAP0 | Dr6Flags::STEP | Dr6Flags::ACCESS_DETECTED).bits();
                        cpu.debug.branch_step = branch_step;
                        cpu.debug.shadow = shadow;
                        watch(
                            &mut cpu,
                            0x1234,
                            BreakpointCondition::DataReadsWrites,
                            BreakpointSize::Length4B,
                        );
                        let small = InstructionRetirement::capture(flags.bits(), branch_step);
                        let full = Retirement::capture(&cpu);
                        let mut expected = cpu.clone();
                        let mut actual = cpu.clone();
                        assert_eq!(
                            super::finish(
                                &mut actual,
                                true,
                                small.single_step,
                                0,
                                small.single_step
                            ),
                            full.finish(&mut expected, true)
                        );
                        assert_eq!(actual.save().rflags, expected.save().rflags);
                        assert_eq!(actual.save().dr6, expected.save().dr6);
                        assert_eq!(actual.debug.shadow, expected.debug.shadow);
                    }
                }
            }
        }
        assert_eq!(size_of::<InstructionRetirement>(), 1);
    }

    #[test]
    fn instruction_controls_survive_instruction_effects() {
        let mut cpu = Machine::long_mode();
        cpu.save_mut().rflags = (RFlags::TRAP_FLAG | RFlags::RESUME_FLAG).bits();
        let prepared = InstructionRetirement::capture(cpu.save().rflags, false);
        cpu.debug.branch_step = true;
        assert_eq!(
            super::finish(
                &mut cpu,
                true,
                prepared.single_step,
                0,
                prepared.single_step
            ),
            Outcome::DebugTrap { completed: true }
        );
        assert_eq!(
            cpu.save().dr6 & Dr6Flags::STEP.bits(),
            Dr6Flags::STEP.bits()
        );
        assert_eq!(cpu.save().rflags & RFlags::RESUME_FLAG.bits(), 0);
    }

    #[test]
    fn completed_single_step_preserves_tf_clears_rf_and_consumes_shadow() {
        for mut cpu in modes() {
            cpu.save_mut().rflags =
                (RFlags::TRAP_FLAG | RFlags::RESUME_FLAG | RFlags::DIRECTION_FLAG).bits();
            cpu.save_mut().dr6 = Dr6Flags::ACCESS_DETECTED.bits() | BREAKPOINT_STATUS;
            cpu.debug.shadow = true;
            let retired = Retirement::capture(&cpu).finish(&mut cpu, true);
            assert_eq!(retired, Outcome::DebugTrap { completed: true });
            assert_eq!(
                cpu.save().rflags,
                (RFlags::TRAP_FLAG | RFlags::DIRECTION_FLAG).bits()
            );
            assert_eq!(
                cpu.save().dr6,
                (Dr6Flags::ACCESS_DETECTED | Dr6Flags::STEP).bits()
            );
            assert!(!cpu.debug.shadow);
        }
    }

    #[test]
    fn branch_step_does_not_trap_an_ordinary_move() {
        let mut cpu = Machine::long_mode();
        cpu.save_mut().rflags = RFlags::TRAP_FLAG.bits();
        cpu.debug.branch_step = true;
        assert_eq!(
            Retirement::capture(&cpu).finish(&mut cpu, true),
            Outcome::Stepped
        );
        assert_eq!(cpu.save().dr6, 0);
    }

    #[test]
    fn completion_without_a_debug_event_keeps_status_and_consumes_rf_and_shadow() {
        for mut cpu in modes() {
            cpu.save_mut().rflags = (RFlags::RESUME_FLAG | RFlags::CARRY_FLAG).bits();
            let status = (Dr6Flags::TRAP0 | Dr6Flags::ACCESS_DETECTED | Dr6Flags::STEP).bits();
            cpu.save_mut().dr6 = status;
            cpu.debug.shadow = true;
            assert_eq!(
                Retirement::capture(&cpu).finish(&mut cpu, true),
                Outcome::Stepped
            );
            assert_eq!(cpu.save().rflags, RFlags::CARRY_FLAG.bits());
            assert_eq!(cpu.save().dr6, status);
            assert!(!cpu.debug.shadow);
        }
    }

    #[test]
    fn partial_rep_debug_preserves_instruction_pointer_and_resume_flag() {
        let mut cpu = Machine::long_mode().at(0x4321);
        cpu.save_mut().rflags = (RFlags::TRAP_FLAG | RFlags::RESUME_FLAG).bits();
        assert_eq!(
            Retirement::capture(&cpu).finish(&mut cpu, false),
            Outcome::DebugTrap { completed: false }
        );
        assert_eq!(cpu.save().rip, 0x4321);
        assert_ne!(cpu.save().rflags & RFlags::RESUME_FLAG.bits(), 0);
    }

    #[test]
    fn data_breakpoints_match_every_byte_and_ignore_rf() {
        for mut cpu in modes() {
            watch(
                &mut cpu,
                0x1004,
                BreakpointCondition::DataReadsWrites,
                BreakpointSize::Length4B,
            );
            cpu.save_mut().rflags = RFlags::RESUME_FLAG.bits();
            let mut retirement = Retirement::capture(&cpu);
            retirement.record(&access(0x1001, Width::Long, Direction::Read));
            assert!(retirement.traps(true));
            assert_eq!(
                retirement.finish(&mut cpu, true),
                Outcome::DebugTrap { completed: true }
            );
            assert_eq!(cpu.save().dr6 & BREAKPOINT_STATUS, Dr6Flags::TRAP0.bits());
        }
    }

    #[test]
    fn write_only_breakpoints_ignore_reads_and_disabled_slots() {
        let mut cpu = Machine::long_mode();
        watch(
            &mut cpu,
            0x2000,
            BreakpointCondition::DataWrites,
            BreakpointSize::Length8B,
        );
        let mut retirement = Retirement::capture(&cpu);
        retirement.record(&access(0x2000, Width::Quad, Direction::Read));
        assert!(!retirement.traps(true));
        retirement.record(&access(0x2000, Width::Quad, Direction::Write));
        assert!(retirement.traps(true));
        cpu.save_mut().dr7 = 0;
        let mut disabled = Retirement::capture(&cpu);
        disabled.record(&access(0x2000, Width::Quad, Direction::Write));
        assert!(!disabled.traps(true));
    }

    #[test]
    fn captured_branch_step_controls_survive_later_register_changes() {
        let mut cpu = Machine::long_mode();
        cpu.save_mut().rflags = RFlags::TRAP_FLAG.bits();
        let retirement = Retirement::capture(&cpu);
        cpu.debug.branch_step = true;
        assert_eq!(
            retirement.finish(&mut cpu, true),
            Outcome::DebugTrap { completed: true }
        );
        let retirement = Retirement::capture(&cpu);
        cpu.debug.branch_step = false;
        assert_eq!(retirement.finish(&mut cpu, true), Outcome::Stepped);
    }

    #[test]
    fn extended_masks_exclude_noncontiguous_address_bits() {
        let mut cpu = Machine::long_mode();
        watch(
            &mut cpu,
            0x1000,
            BreakpointCondition::DataReadsWrites,
            BreakpointSize::Length1B,
        );
        cpu.debug.masks[0] = 0x5;
        for (address, expected) in [(0x1000, true), (0x1005, true), (0x1002, false)] {
            let mut retirement = Retirement::capture(&cpu);
            retirement.record(&access(address, Width::Byte, Direction::Read));
            assert_eq!(retirement.traps(true), expected);
        }
    }

    #[test]
    fn low_address_bits_of_a_breakpoint_are_masked_by_its_length() {
        let mut cpu = Machine::long_mode();
        watch(
            &mut cpu,
            0xf005,
            BreakpointCondition::DataReadsWrites,
            BreakpointSize::Length8B,
        );
        let mut retirement = Retirement::capture(&cpu);
        retirement.record(&access(0xf000, Width::Byte, Direction::Read));
        assert!(retirement.traps(true));
    }

    #[test]
    fn only_sixty_four_bit_code_compares_the_upper_breakpoint_address_bits() {
        for mut cpu in modes() {
            watch(
                &mut cpu,
                0x1234_0000_2000,
                BreakpointCondition::DataReadsWrites,
                BreakpointSize::Length1B,
            );
            let mut retirement = Retirement::capture(&cpu);
            retirement.record(&access(0x2000, Width::Byte, Direction::Read));
            assert_eq!(retirement.traps(true), !cpu.addressing().long_mode());
        }
    }

    #[test]
    fn eight_byte_breakpoints_also_apply_in_compatibility_mode() {
        let mut compatibility = Machine::long_mode();
        compatibility.save_mut().cs.attributes = compatibility
            .save()
            .cs
            .attributes
            .with_long(false)
            .with_default_size(true);
        for mut cpu in [compatibility, Machine::long_mode()] {
            watch(
                &mut cpu,
                0x2000,
                BreakpointCondition::DataReadsWrites,
                BreakpointSize::Length8B,
            );
            let mut retirement = Retirement::capture(&cpu);
            retirement.record(&access(0x2007, Width::Byte, Direction::Read));
            assert!(retirement.traps(true));
        }
    }
}
