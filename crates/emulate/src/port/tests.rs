//! Architectural port effects and restart state over the shared emulator model.

use alloc::{boxed::Box, vec::Vec};

use memory::Access;
use npt::RegionTag;
use svm::{exit::IoAccess, permissions::IoWidth};
use x86_64::registers::{
    control::{Cr0Flags, Cr4Flags},
    debug::{
        BreakpointCondition, BreakpointSize, DebugAddressRegisterNumber, Dr6Flags, Dr7Flags,
        Dr7Value,
    },
    rflags::RFlags,
};

use super::{Ports, execute};
use crate::{
    Capability, Data, EmulateError, Fault, Mmio, Outcome, Width,
    dispatch::{Answer, Decision, Event, Recorder},
    machine::{
        Cpu,
        tests::{Machine, Memory, PAGE},
    },
    mmio::harness::Harness,
};

const RIP: u64 = 0x1000;
const NEXT: u64 = 0x1002;
const BUFFER: u64 = 0x4000;
const PORT: u16 = 0xb05;
const INPUT: u32 = 0x7856_3412;
const RAX: u8 = 0;
const RCX: u8 = 1;
const RDX: u8 = 2;
const RSI: u8 = 6;
const RDI: u8 = 7;
const REGION: RegionTag = RegionTag::new(0);
const APERTURE: u64 = 0xfed8_0000;

#[test]
fn scalar_widths_commit_once_and_preserve_the_right_accumulator_bits() {
    for (width, result) in [
        (IoWidth::Byte, 0xaaaa_bbbb_cccc_dd12),
        (IoWidth::Word, 0xaaaa_bbbb_cccc_3412),
        (IoWidth::Dword, u64::from(INPUT)),
    ] {
        for port in [0x80, PORT, u16::MAX] {
            for input in [false, true] {
                let mut cpu = Machine::long_mode().at(RIP);
                cpu.set_gpr(RAX, 0xaaaa_bbbb_cccc_dddd);
                cpu.set_gpr(RDX, 0x9876);
                let memory = Memory::new(&cpu);
                let mut ports = Trace::default();
                let access = scalar(width, input).with_port(port);
                assert_eq!(
                    execute(&Mmio::new(), &mut cpu, &memory, &mut ports, access, 0),
                    Ok(Outcome::Stepped)
                );
                assert_eq!(
                    cpu.save().rip,
                    0,
                    "EXITINFO2 zero is a valid completion address"
                );
                assert_eq!(
                    cpu.gpr(RAX),
                    if input { result } else { 0xaaaa_bbbb_cccc_dddd }
                );
                assert_eq!(
                    ports.events,
                    [(input, port, width, if input { INPUT } else { 0xcccc_dddd })]
                );
                assert!(
                    memory.fetches().is_empty(),
                    "scalar metadata does not require another fetch"
                );
            }
        }
    }
}

#[test]
fn malformed_width_and_rep_metadata_never_touch_ports() {
    for access in [
        IoAccess::new().with_port(PORT),
        scalar(IoWidth::Byte, true).with_operand_16(true),
        scalar(IoWidth::Word, false).with_repeated(true),
    ] {
        let mut cpu = Machine::long_mode().at(RIP);
        let memory = Memory::new(&cpu);
        let mut ports = Trace::default();
        assert!(matches!(
            execute(&Mmio::new(), &mut cpu, &memory, &mut ports, access, NEXT),
            Err(EmulateError::PortInstruction { .. })
        ));
        assert_eq!(cpu.save().rip, RIP);
        assert!(ports.events.is_empty());
    }
}

#[test]
fn string_metadata_must_match_decoded_operands_before_memory_or_ports() {
    let access = string(IoWidth::Byte, true, Width::Quad, true);
    for invalid in [
        access.with_is_input(false),
        access.with_port(PORT + 1),
        access.with_repeated(false),
        access.with_segment(3),
        access.with_address_64(false).with_address_32(true),
        access.with_operand_8(false).with_operand_16(true),
    ] {
        let mut cpu = Machine::long_mode().at(RIP).with_fetched(&[0xf3, 0x6c]);
        cpu.set_gpr(RDX, u64::from(PORT));
        cpu.set_gpr(RCX, 1);
        let memory = Memory::new(&cpu);
        let mut ports = Trace::default();
        assert!(matches!(
            execute(&Mmio::new(), &mut cpu, &memory, &mut ports, invalid, NEXT),
            Err(EmulateError::PortInstruction { .. })
        ));
        assert_eq!(memory.walks(), 0);
        assert!(ports.events.is_empty());
    }
}

#[test]
fn ins_and_outs_cover_every_width_address_size_and_direction() {
    for (base, addressing) in [
        (Machine::real(), Width::Word),
        (Machine::protected(), Width::Long),
        (Machine::long_mode(), Width::Quad),
    ] {
        for width in [IoWidth::Byte, IoWidth::Word, IoWidth::Dword] {
            for input in [false, true] {
                for backwards in [false, true] {
                    let bytes = instruction(width, input, addressing, true);
                    let mut cpu = base.clone().at(RIP).with_fetched(&bytes);
                    if backwards {
                        cpu = cpu.backwards();
                    }
                    let index = if input { RDI } else { RSI };
                    cpu.set_gpr(index, BUFFER + 16);
                    cpu.set_gpr(RCX, 3);
                    cpu.set_gpr(RDX, u64::from(PORT));
                    let mut memory = Memory::new(&cpu);
                    memory.fill(BUFFER, &[0x42; 32]);
                    let mut ports = Trace::default();
                    let access = string(width, input, addressing, true);
                    assert_eq!(
                        execute(&Mmio::new(), &mut cpu, &memory, &mut ports, access, NEXT),
                        Ok(Outcome::Stepped),
                        "{width:?} {addressing:?} input={input} backwards={backwards}"
                    );
                    assert_eq!(ports.events.len(), 3);
                    assert!(
                        ports
                            .events
                            .iter()
                            .all(|&(read, port, got, _)| (read, port, got) == (input, PORT, width))
                    );
                    assert_eq!(
                        cpu.gpr(index),
                        if backwards {
                            BUFFER + 16 - 3 * u64::from(width.bytes())
                        } else {
                            BUFFER + 16 + 3 * u64::from(width.bytes())
                        }
                    );
                    assert_eq!(cpu.gpr(RCX), 0);
                    assert_eq!(cpu.save().rip, NEXT);
                    if input {
                        assert_eq!(
                            memory.peek(BUFFER + 16, usize::from(width.bytes())),
                            INPUT.to_le_bytes()[..usize::from(width.bytes())]
                        );
                    } else {
                        let expected =
                            Data::from_u64(0x4242_4242, super::data_width(width)).as_u64();
                        assert!(
                            ports
                                .events
                                .iter()
                                .all(|event| u64::from(event.3) == expected)
                        );
                        assert_eq!(memory.peek(BUFFER, 32), [0x42; 32]);
                    }
                }
            }
        }
    }
}

#[test]
fn count_and_indices_follow_address_size_wrap_and_partial_register_rules() {
    for (machine, addressing, start, expected) in [
        (Machine::real(), Width::Word, 0xabcd_ffff, 0xabcd_0000),
        (Machine::protected(), Width::Long, 0xabcd_ffff_ffff, 0),
        (
            Machine::long_mode(),
            Width::Quad,
            0x0000_7fff_ffff_ffff,
            0x0000_8000_0000_0000,
        ),
    ] {
        for input in [false, true] {
            let width = IoWidth::Byte;
            let bytes = instruction(width, input, addressing, true);
            let mut cpu = machine.clone().at(RIP).with_fetched(&bytes);
            let index = if input { RDI } else { RSI };
            cpu.set_gpr(index, start);
            cpu.set_gpr(
                RCX,
                1 | if addressing == Width::Word {
                    0xabcd_0000
                } else {
                    0
                },
            );
            cpu.set_gpr(RDX, u64::from(PORT));
            let mut memory = Memory::new(&cpu);
            memory.map(start & addressing.mask());
            let mut ports = Trace::default();
            assert_eq!(
                execute(
                    &Mmio::new(),
                    &mut cpu,
                    &memory,
                    &mut ports,
                    string(width, input, addressing, true),
                    NEXT
                ),
                Ok(Outcome::Stepped)
            );
            assert_eq!(cpu.gpr(index), expected);
            assert_eq!(
                cpu.gpr(RCX),
                if addressing == Width::Word {
                    0xabcd_0000
                } else {
                    0
                }
            );
            assert_eq!(ports.events.len(), 1);
        }
    }
}

#[test]
fn zero_count_retires_without_resolving_an_invalid_operand() {
    for input in [false, true] {
        let bytes = instruction(IoWidth::Byte, input, Width::Quad, true);
        let mut cpu = Machine::long_mode().at(RIP).with_fetched(&bytes);
        cpu.set_gpr(RDX, u64::from(PORT));
        cpu.set_gpr(RDI, u64::MAX);
        cpu.set_gpr(RSI, u64::MAX);
        let memory = Memory::new(&cpu);
        let mut ports = Trace::default();
        assert_eq!(
            execute(
                &Mmio::new(),
                &mut cpu,
                &memory,
                &mut ports,
                string(IoWidth::Byte, input, Width::Quad, true),
                0
            ),
            Ok(Outcome::Stepped)
        );
        assert_eq!(cpu.save().rip, 0);
        assert_eq!(memory.walks(), 0);
        assert!(ports.events.is_empty());
    }
}

#[test]
fn a_partial_rep_resumes_after_the_last_committed_element() {
    for input in [false, true] {
        let bytes = instruction(IoWidth::Byte, input, Width::Quad, true);
        let mut cpu = Machine::long_mode().at(RIP).with_fetched(&bytes);
        let index = if input { RDI } else { RSI };
        cpu.set_gpr(index, BUFFER + PAGE - 2);
        cpu.set_gpr(RCX, 4);
        cpu.set_gpr(RDX, u64::from(PORT));
        let mut memory = Memory::new(&cpu);
        memory.map(BUFFER);
        let mut ports = Trace::default();
        let access = string(IoWidth::Byte, input, Width::Quad, true);
        assert_eq!(
            execute(&Mmio::new(), &mut cpu, &memory, &mut ports, access, NEXT),
            Ok(Outcome::Faulted(Fault::page(
                BUFFER + PAGE,
                if input { 2 } else { 0 }
            )))
        );
        assert_eq!(ports.events.len(), 2);
        assert_eq!(cpu.gpr(index), BUFFER + PAGE);
        assert_eq!(cpu.gpr(RCX), 2);
        assert_eq!(cpu.save().rip, RIP);
        memory.map(BUFFER + PAGE);
        assert_eq!(
            execute(&Mmio::new(), &mut cpu, &memory, &mut ports, access, NEXT),
            Ok(Outcome::Stepped)
        );
        assert_eq!(ports.events.len(), 4);
        assert_eq!(cpu.gpr(index), BUFFER + PAGE + 2);
        assert_eq!(cpu.gpr(RCX), 0);
    }
}

#[test]
fn ins_validates_both_pages_and_readonly_backing_before_input() {
    for readonly in [false, true] {
        let mut cpu = Machine::long_mode().at(RIP).with_fetched(&[0x6d]);
        cpu.set_gpr(RDX, u64::from(PORT));
        cpu.set_gpr(RDI, BUFFER + PAGE - 2);
        let mut memory = Memory::new(&cpu);
        memory.map(BUFFER);
        if readonly {
            memory.map_read_only(BUFFER + PAGE);
        }
        let mut ports = Trace::default();
        let result = execute(
            &Mmio::new(),
            &mut cpu,
            &memory,
            &mut ports,
            string(IoWidth::Dword, true, Width::Quad, false),
            NEXT,
        );
        if readonly {
            assert!(matches!(result, Err(EmulateError::Discarded { .. })));
        } else {
            assert_eq!(result, Ok(Outcome::Faulted(Fault::page(BUFFER + PAGE, 2))));
        }
        assert!(ports.events.is_empty());
        assert_eq!(memory.peek(BUFFER + PAGE - 2, 2), [0; 2]);
        assert_eq!(cpu.gpr(RDI), BUFFER + PAGE - 2);
    }
}

#[test]
fn a_cross_page_ins_consumes_one_input_for_scattered_ram() {
    let mut cpu = Machine::long_mode().at(RIP).with_fetched(&[0x6d]);
    cpu.set_gpr(RDX, u64::from(PORT));
    cpu.set_gpr(RDI, BUFFER + PAGE - 2);
    let mut memory = Memory::new(&cpu);
    memory.map(BUFFER).map(BUFFER + PAGE);
    let mut ports = Trace::default();
    assert_eq!(
        execute(
            &Mmio::new(),
            &mut cpu,
            &memory,
            &mut ports,
            string(IoWidth::Dword, true, Width::Quad, false),
            NEXT
        ),
        Ok(Outcome::Stepped)
    );
    assert_eq!(memory.peek(BUFFER + PAGE - 2, 4), INPUT.to_le_bytes());
    assert_eq!(ports.events.len(), 1);
}

#[test]
fn source_segment_overrides_and_fixed_es_destination_are_respected() {
    for (prefix, segment) in [
        (0x2e, 1),
        (0x36, 2),
        (0x3e, 3),
        (0x26, 0),
        (0x64, 4),
        (0x65, 5),
    ] {
        for input in [false, true] {
            let mut cpu = Machine::protected()
                .at(RIP)
                .with_fetched(&[prefix, if input { 0x6c } else { 0x6e }]);
            cpu.save_mut().cs.base = 0x10_0000;
            cpu.save_mut().ss.base = 0x20_0000;
            cpu.save_mut().ds.base = 0x30_0000;
            cpu.save_mut().es.base = 0x40_0000;
            cpu.save_mut().fs.base = 0x50_0000;
            cpu.save_mut().gs.base = 0x60_0000;
            cpu.set_gpr(RSI, BUFFER);
            cpu.set_gpr(RDI, BUFFER);
            cpu.set_gpr(RDX, u64::from(PORT));
            let base = if input {
                0x40_0000
            } else {
                [
                    0x40_0000, 0x10_0000, 0x20_0000, 0x30_0000, 0x50_0000, 0x60_0000,
                ][usize::from(segment)]
            };
            let mut memory = Memory::new(&cpu);
            memory.fill(base + BUFFER, &[0x5a]);
            let mut ports = Trace::default();
            let access = string(IoWidth::Byte, input, Width::Long, false).with_segment(if input {
                0
            } else {
                segment
            });
            assert_eq!(
                execute(&Mmio::new(), &mut cpu, &memory, &mut ports, access, NEXT),
                Ok(Outcome::Stepped)
            );
            assert_eq!(ports.events.len(), 1);
            if input {
                assert_eq!(memory.peek(base + BUFFER, 1), [0x12]);
            } else {
                assert_eq!(ports.events[0].3, 0x5a);
            }
        }
    }
}

#[test]
fn alignment_faults_precede_any_port_effect() {
    let mut cpu = Machine::long_mode().at(RIP).with_fetched(&[0x6d]);
    cpu.save_mut().cpl = 3;
    cpu.save_mut().cr0 |= Cr0Flags::ALIGNMENT_MASK.bits();
    cpu.save_mut().rflags |= RFlags::ALIGNMENT_CHECK.bits();
    cpu.set_gpr(RDX, u64::from(PORT));
    cpu.set_gpr(RDI, BUFFER + 1);
    let mut memory = Memory::new(&cpu);
    memory.map(BUFFER);
    let mut ports = Trace::default();
    assert_eq!(
        execute(
            &Mmio::new(),
            &mut cpu,
            &memory,
            &mut ports,
            string(IoWidth::Dword, true, Width::Quad, false),
            NEXT
        ),
        Ok(Outcome::Faulted(Fault::alignment()))
    );
    assert!(ports.events.is_empty());
}

#[test]
fn rep_has_a_bounded_batch_and_debug_traps_after_committed_elements() {
    for single_step in [false, true] {
        let mut cpu = Machine::long_mode().at(RIP).with_fetched(&[0xf3, 0x6c]);
        cpu.save_mut().rflags = RFlags::RESUME_FLAG.bits()
            | if single_step {
                RFlags::TRAP_FLAG.bits()
            } else {
                0
            };
        cpu.set_gpr(RDX, u64::from(PORT));
        cpu.set_gpr(RDI, BUFFER);
        cpu.set_gpr(RCX, 100);
        let mut memory = Memory::new(&cpu);
        memory.map(BUFFER);
        let mut ports = Trace::default();
        let result = execute(
            &Mmio::new(),
            &mut cpu,
            &memory,
            &mut ports,
            string(IoWidth::Byte, true, Width::Quad, true),
            NEXT,
        );
        assert_eq!(
            result,
            Ok(if single_step {
                Outcome::DebugTrap { completed: false }
            } else {
                Outcome::Repeating
            })
        );
        let completed = if single_step { 1 } else { 64 };
        assert_eq!(ports.events.len(), completed);
        assert_eq!(cpu.gpr(RCX), 100 - crate::as_u64(completed));
        assert_eq!(cpu.gpr(RDI), BUFFER + crate::as_u64(completed));
        assert_eq!(cpu.save().rip, RIP);
        assert_ne!(cpu.save().rflags & RFlags::RESUME_FLAG.bits(), 0);
    }
}

#[test]
fn io_breakpoints_require_de_and_match_any_accessed_port_byte() {
    for enabled in [false, true] {
        let mut cpu = Machine::long_mode().at(RIP);
        let mut debug = Dr7Value::from(Dr7Flags::LOCAL_BREAKPOINT_0_ENABLE);
        debug.set_condition(
            DebugAddressRegisterNumber::Dr0,
            BreakpointCondition::IoReadsWrites,
        );
        debug.set_size(DebugAddressRegisterNumber::Dr0, BreakpointSize::Length1B);
        cpu.save_mut().dr7 = debug.bits();
        cpu.debug.addresses[0] = u64::from(PORT + 3);
        if enabled {
            cpu.save_mut().cr4 |= Cr4Flags::DEBUGGING_EXTENSIONS.bits();
        }
        let memory = Memory::new(&cpu);
        let mut ports = Trace::default();
        assert_eq!(
            execute(
                &Mmio::new(),
                &mut cpu,
                &memory,
                &mut ports,
                scalar(IoWidth::Dword, true),
                NEXT
            ),
            Ok(if enabled {
                Outcome::DebugTrap { completed: true }
            } else {
                Outcome::Stepped
            })
        );
        assert_eq!(ports.events.len(), 1);
        assert_eq!(cpu.save().dr6 & Dr6Flags::TRAP0.bits(), u64::from(enabled));
    }
}

#[test]
fn mmio_ins_checks_admission_and_paging_before_consuming_input() {
    for refused in [false, true] {
        let recorder = Recorder::new().answering(Capability::only(Width::Long));
        let log = recorder.log();
        let (mmio, regions) = Harness::new()
            .region(REGION, APERTURE, PAGE, Box::new(recorder))
            .seal();
        let mut cpu = Machine::long_mode().at(RIP).with_fetched(&[0x6d]);
        cpu.set_gpr(RDX, u64::from(PORT));
        cpu.set_gpr(RDI, BUFFER);
        let mut memory = Memory::new(&cpu);
        memory.map_at(BUFFER, APERTURE).describing(regions);
        if refused {
            memory.refuse_touch(BUFFER, 3);
        }
        let mut ports = Trace::default();
        let result = execute(
            &mmio,
            &mut cpu,
            &memory,
            &mut ports,
            string(IoWidth::Dword, true, Width::Quad, false),
            NEXT,
        );
        if refused {
            assert_eq!(result, Ok(Outcome::Faulted(Fault::page(BUFFER, 3))));
            assert!(ports.events.is_empty());
            assert!(log.lock().is_empty());
        } else {
            assert_eq!(result, Ok(Outcome::Stepped));
            assert_eq!(ports.events.len(), 1);
            assert_eq!(
                log.lock()[0],
                Event::Write {
                    offset: 0,
                    value: Data::from_u64(u64::from(INPUT), Width::Long)
                }
            );
        }
        assert_eq!(memory.touches(), [(BUFFER, Width::Long, Access::Write)]);
    }
}

#[test]
fn failed_mmio_commit_after_input_is_never_reported_as_retryable() {
    let recorder = Recorder::new().writes(Decision::ReplaceWidth(Width::Byte, 0));
    let (mmio, regions) = Harness::new()
        .region(REGION, APERTURE, PAGE, Box::new(recorder))
        .seal();
    let mut cpu = Machine::long_mode().at(RIP).with_fetched(&[0x6d]);
    cpu.set_gpr(RDX, u64::from(PORT));
    cpu.set_gpr(RDI, BUFFER);
    let mut memory = Memory::new(&cpu);
    memory.map_at(BUFFER, APERTURE).describing(regions);
    let mut ports = Trace::default();
    assert!(matches!(
        execute(
            &mmio,
            &mut cpu,
            &memory,
            &mut ports,
            string(IoWidth::Dword, true, Width::Quad, false),
            NEXT
        ),
        Err(EmulateError::PortCommitted {
            port: PORT,
            bytes: 4
        })
    ));
    assert_eq!(ports.events.len(), 1);
    assert_eq!(cpu.gpr(RDI), BUFFER);
    assert_eq!(cpu.save().rip, RIP);
}

#[test]
fn outs_reads_mmio_once_before_issuing_the_port_write() {
    let recorder = Recorder::new().untouched().reads(Answer::Invented(0x1234));
    let log = recorder.log();
    let (mmio, regions) = Harness::new()
        .region(REGION, APERTURE, PAGE, Box::new(recorder))
        .seal();
    let mut cpu = Machine::long_mode().at(RIP).with_fetched(&[0x66, 0x6f]);
    cpu.set_gpr(RDX, u64::from(PORT));
    cpu.set_gpr(RSI, BUFFER);
    let mut memory = Memory::new(&cpu);
    memory.map_at(BUFFER, APERTURE).describing(regions);
    let mut ports = Trace::default();
    assert_eq!(
        execute(
            &mmio,
            &mut cpu,
            &memory,
            &mut ports,
            string(IoWidth::Word, false, Width::Quad, false),
            NEXT
        ),
        Ok(Outcome::Stepped)
    );
    assert_eq!(
        *log.lock(),
        [Event::Read {
            offset: 0,
            width: Width::Word
        }]
    );
    assert_eq!(ports.events, [(false, PORT, IoWidth::Word, 0x1234)]);
    assert_eq!(memory.touches(), [(BUFFER, Width::Word, Access::Read)]);
}

/// One record per actual backend call, retaining the original operand width.
#[derive(Default)]
struct Trace {
    events: Vec<(bool, u16, IoWidth, u32)>,
}

impl Ports for Trace {
    fn input(&mut self, port: u16, width: IoWidth) -> u32 {
        self.events.push((true, port, width, INPUT));
        INPUT
    }

    fn output(&mut self, port: u16, width: IoWidth, value: u32) {
        self.events.push((false, port, width, value));
    }
}

fn scalar(width: IoWidth, input: bool) -> IoAccess {
    IoAccess::new()
        .with_port(PORT)
        .with_is_input(input)
        .with_operand_8(width == IoWidth::Byte)
        .with_operand_16(width == IoWidth::Word)
        .with_operand_32(width == IoWidth::Dword)
}

fn string(width: IoWidth, input: bool, addressing: Width, repeated: bool) -> IoAccess {
    scalar(width, input)
        .with_string(true)
        .with_repeated(repeated)
        .with_address_16(addressing == Width::Word)
        .with_address_32(addressing == Width::Long)
        .with_address_64(addressing == Width::Quad)
        .with_segment(if input { 0 } else { 3 })
}

fn instruction(width: IoWidth, input: bool, addressing: Width, repeated: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    if repeated {
        bytes.push(0xf3);
    }
    if width != IoWidth::Byte && (width == IoWidth::Word) != (addressing == Width::Word) {
        bytes.push(0x66);
    }
    bytes.push(match (width, input) {
        (IoWidth::Byte, true) => 0x6c,
        (IoWidth::Byte, false) => 0x6e,
        (_, true) => 0x6d,
        (_, false) => 0x6f,
    });
    bytes
}
