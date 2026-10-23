//! Recovering the immediate RAM source of one faulting MOVSB element.
//!
//! No instruction is executed and no source payload is read. The destination
//! must be the exact byte of an interposed region reported by a missing-page
//! write fault. Register history and the identity of a firmware cache are not
//! inferred from the address.

use iced_x86::{Code, Register};
use memory::{Access, GuestPhysical, Linear};
use svm::exit::NestedPageFault;
use vcpu::Vcpu;
use x86_64::PhysAddr;

use crate::{
    EmulateError, Provenance, Width, gpr,
    machine::{Cpu, Guest},
    mmio::decode,
    operand::{DESTINATION, Place, SOURCE},
    plan::{Direction, Plan},
    string,
};

/// Returns the immediate source GPA of a one-byte MOVSB to `destination`.
///
/// Accepts non-repeated MOVSB and REP MOVSB only when its address-sized count
/// is exactly one. Segment and address-size overrides are honored; REPNE and
/// LOCK are refused, as are wider strings and register-backed stores. The
/// fault must be a final, not-present ordinary data write to this exact byte
/// of an interposed region. The source must translate outside every interposed
/// region and differ physically from the destination.
///
/// Call once [`crate::install`] has run, and from then on whenever a fault is
/// to be authenticated. Instruction bytes and guest page tables must remain
/// stable while the address is recovered and used; the returned GPA is not a
/// pinned mapping or proof of cache ownership.
/// The guest CPU state is unchanged and neither operand's payload is read or
/// written. Instruction decoding may fetch code and read guest page tables.
///
/// # Errors
///
/// [`EmulateError::Unsupported`] for an unsupported instruction, prefix,
/// repetition count or source; [`EmulateError::FetchFault`] for an instruction
/// fetch fault; [`EmulateError::CopyFault`] for permission, reserved-bit or
/// shadow-stack status; [`EmulateError::Provenance`] or
/// [`EmulateError::NotTrapped`] if the operands do not authenticate the
/// reported destination; and whatever decoding or checked operand translation
/// reports.
pub fn copy_source<P: GuestPhysical>(
    vcpu: &Vcpu,
    guest: Linear<'_, P>,
    destination: PhysAddr,
    cause: NestedPageFault,
) -> Result<PhysAddr, EmulateError> {
    recover(vcpu, &guest, destination, cause)
}

/// Resolves the same copy against the emulator's register and memory backends.
fn recover(
    cpu: &impl Cpu,
    guest: &impl Guest,
    destination: PhysAddr,
    cause: NestedPageFault,
) -> Result<PhysAddr, EmulateError> {
    let rip = cpu.save().rip;
    let provenance = |reason| EmulateError::Provenance {
        rip,
        gpa: destination.as_u64(),
        reason,
    };
    if cause.instruction_fetch() {
        return Err(EmulateError::FetchFault {
            gpa: destination.as_u64(),
        });
    }
    if cause.page_table_walk() {
        return Err(provenance(Provenance::PageTableWalk));
    }
    if !cause.final_address() {
        return Err(provenance(Provenance::NotFinal));
    }
    if !cause.write() {
        return Err(provenance(Provenance::Direction {
            reported: Direction::Read.name(),
            decoded: Direction::Write.name(),
        }));
    }
    if cause.present()
        || cause.reserved_bit()
        || cause.shadow_stack()
        || cause.supervisor_shadow_stack()
    {
        return Err(EmulateError::CopyFault { rip, cause });
    }
    let instruction = decode::instruction(cpu, guest)?;
    let unsupported = |instruction| EmulateError::Unsupported { rip, instruction };
    if instruction.code() != Code::Movsb_m8_m8 {
        return Err(unsupported("an instruction other than MOVSB"));
    }
    if instruction.has_repne_prefix() || instruction.has_lock_prefix() {
        return Err(unsupported(
            "MOVSB with an unsupported repetition or lock prefix",
        ));
    }
    if instruction.has_rep_prefix() {
        let counting = string::address_width(&instruction).ok_or(EmulateError::Operand {
            rip,
            operand: DESTINATION,
        })?;
        let register = match counting {
            Width::Word => Register::CX,
            Width::Long => Register::ECX,
            _ => Register::RCX,
        };
        if gpr::read(cpu, register)?.as_u64() != 1 {
            return Err(unsupported("MOVSB with a repetition count other than one"));
        }
    }
    let plan = Plan::moving(
        cpu,
        guest,
        &instruction,
        (Width::Byte, Width::Byte),
        (SOURCE, DESTINATION),
    )?;
    // A one-byte destination span authenticates equality, not just membership
    // in the trapped page.
    plan.authenticate(rip, destination, cause)?;
    let Place::Memory(linear) = plan.from.place else {
        return Err(unsupported("MOVSB from an interposed region"));
    };
    let source = guest.translate(linear, Access::Read)?;
    if guest.device(source).is_some() {
        return Err(unsupported("MOVSB from an interposed region"));
    }
    if source == destination {
        return Err(unsupported(
            "MOVSB with identical physical source and destination",
        ));
    }
    Ok(source)
}

#[cfg(test)]
mod tests {
    //! Exact source addresses and fail-closed recovery over the existing
    //! harness.

    use alloc::{format, vec};

    use memory::MemoryError;
    use npt::{Answered, Range, RegionTag};
    use svm::exit::NestedPageFault;
    use x86_64::{PhysAddr, registers::rflags::RFlags};

    use super::recover;
    use crate::{
        EmulateError, Fault, Provenance, Undecodable, gpr,
        machine::{
            Cpu,
            tests::{Machine, Memory, PAGE},
        },
    };

    const RIP: u64 = 0x1000;
    const SOURCE: u64 = 0x2fed;
    const DESTINATION: u64 = 0x3abc;
    const SOURCE_PAGE: u64 = 0x8000_0000;
    const DESTINATION_PAGE: u64 = 0x4000_0000;
    const REGION: RegionTag = RegionTag::new(0);
    const MOVSB: &[u8] = &[0xa4];
    const REP_MOVSB: &[u8] = &[0xf3, 0xa4];

    struct Fixture {
        cpu: Machine,
        memory: Memory,
    }

    impl Fixture {
        fn new(cpu: Machine, code: &[u8]) -> Self {
            let mut cpu = cpu.at(RIP).with_fetched(code);
            cpu.set_gpr(gpr::RSI, SOURCE);
            cpu.set_gpr(gpr::RDI, DESTINATION);
            cpu.set_gpr(gpr::RCX, 1);
            let mut memory = Memory::new(&cpu);
            memory
                .map_at(SOURCE, SOURCE_PAGE)
                .map_at(DESTINATION, DESTINATION_PAGE)
                .fill(SOURCE, &[0x5a])
                .fill(DESTINATION, &[0xa5])
                .describing(vec![region(DESTINATION_PAGE)]);
            Self { cpu, memory }
        }

        fn recover(&self) -> Result<PhysAddr, EmulateError> {
            recover(&self.cpu, &self.memory, destination(), write_fault())
        }
    }

    fn region(page: u64) -> Answered {
        Answered {
            tag: REGION,
            range: Range::new(PhysAddr::new(page), PAGE).expect("one aligned page"),
        }
    }

    fn destination() -> PhysAddr {
        PhysAddr::new(DESTINATION_PAGE + DESTINATION % PAGE)
    }

    fn source() -> PhysAddr {
        PhysAddr::new(SOURCE_PAGE + SOURCE % PAGE)
    }

    fn write_fault() -> NestedPageFault {
        NestedPageFault::new()
            .with_write(true)
            .with_final_address(true)
    }

    #[test]
    fn one_byte_copies_leave_cpu_payloads_and_paging_effects_unchanged() {
        for code in [MOVSB, REP_MOVSB] {
            for backwards in [false, true] {
                let mut fixture = Fixture::new(Machine::long_mode(), code);
                fixture.cpu.save_mut().rflags = (RFlags::TRAP_FLAG
                    | RFlags::RESUME_FLAG
                    | RFlags::CARRY_FLAG
                    | if backwards {
                        RFlags::DIRECTION_FLAG
                    } else {
                        RFlags::empty()
                    })
                .bits();
                fixture.cpu.save_mut().dr6 = 0xdead;
                fixture.cpu.debug.shadow = true;
                let stopped = format!("{:?}", fixture.cpu);
                assert_eq!(fixture.recover(), Ok(source()));
                assert_eq!(format!("{:?}", fixture.cpu), stopped);
                assert_eq!(fixture.memory.peek(SOURCE, 1), vec![0x5a]);
                assert_eq!(fixture.memory.peek(DESTINATION, 1), vec![0xa5]);
                assert!(fixture.memory.touches().is_empty());
                assert!(fixture.memory.fetches().is_empty());
            }
        }
    }

    #[test]
    fn non_repeated_movsb_does_not_consult_the_count() {
        for count in [0, 2, u64::MAX] {
            let mut fixture = Fixture::new(Machine::long_mode(), MOVSB);
            fixture.cpu.set_gpr(gpr::RCX, count);
            assert_eq!(fixture.recover(), Ok(source()));
        }
    }

    #[test]
    fn rep_requires_exactly_one_at_the_address_sized_count() {
        for (machine, code, mask) in [
            (Machine::long_mode as fn() -> Machine, REP_MOVSB, u64::MAX),
            (Machine::long_mode, &[0x67, 0xf3, 0xa4], u64::from(u32::MAX)),
            (Machine::protected, REP_MOVSB, u64::from(u32::MAX)),
            (Machine::protected, &[0x67, 0xf3, 0xa4], u64::from(u16::MAX)),
            (Machine::real, REP_MOVSB, u64::from(u16::MAX)),
            (Machine::real, &[0x67, 0xf3, 0xa4], u64::from(u32::MAX)),
        ] {
            for count in [0, 1, 2, mask, !mask, !mask | 1, !mask | 2] {
                let mut fixture = Fixture::new(machine(), code);
                fixture.cpu.set_gpr(gpr::RCX, count);
                if count & mask == 1 {
                    assert_eq!(fixture.recover(), Ok(source()), "{code:x?}, {count:#x}");
                } else {
                    assert!(
                        matches!(fixture.recover(), Err(EmulateError::Unsupported { .. })),
                        "{code:x?}, {count:#x}"
                    );
                    assert_eq!(fixture.memory.walks(), 0);
                }
            }
        }
    }

    #[test]
    fn address_sized_indices_ignore_only_the_architecturally_unused_bits() {
        for (machine, code, high) in [
            (
                Machine::long_mode as fn() -> Machine,
                &[0x67, 0xf3, 0xa4][..],
                1 << 32,
            ),
            (Machine::protected, REP_MOVSB, 1 << 32),
            (Machine::protected, &[0x67, 0xf3, 0xa4], 1 << 16),
            (Machine::real, REP_MOVSB, 1 << 16),
            (Machine::real, &[0x67, 0xf3, 0xa4], 1 << 32),
        ] {
            let mut fixture = Fixture::new(machine(), code);
            fixture.cpu.set_gpr(gpr::RSI, high | SOURCE);
            fixture.cpu.set_gpr(gpr::RDI, high | DESTINATION);
            assert_eq!(fixture.recover(), Ok(source()), "{code:x?}");
        }
    }

    #[test]
    fn long_mode_indices_retain_their_high_bits() {
        let mut fixture = Fixture::new(Machine::long_mode(), REP_MOVSB);
        let high = 1 << 32;
        fixture.cpu.set_gpr(gpr::RSI, high | SOURCE);
        fixture.cpu.set_gpr(gpr::RDI, high | DESTINATION);
        fixture
            .memory
            .map_at(high | SOURCE, SOURCE_PAGE)
            .map_at(high | DESTINATION, DESTINATION_PAGE);
        assert_eq!(fixture.recover(), Ok(source()));
    }

    #[test]
    fn source_segment_overrides_are_honored_and_destination_stays_es() {
        for code in [&[0x64, 0xf3, 0xa4][..], &[0x65, 0xf3, 0xa4]] {
            let mut cpu = Machine::long_mode();
            cpu.save_mut().fs.base = PAGE;
            cpu.save_mut().gs.base = PAGE;
            cpu.save_mut().es.base = 2 * PAGE;
            cpu.save_mut().ds.base = 3 * PAGE;
            let mut fixture = Fixture::new(cpu, code);
            fixture.cpu.set_gpr(gpr::RSI, SOURCE - PAGE);
            assert_eq!(fixture.recover(), Ok(source()));
        }
    }

    #[test]
    fn legacy_segment_bases_and_overrides_resolve_both_operands() {
        for (mut cpu, code) in [
            (Machine::protected(), REP_MOVSB),
            (Machine::real(), REP_MOVSB),
            (Machine::protected(), &[0x64, 0xf3, 0xa4]),
        ] {
            cpu.save_mut().ds.base = PAGE;
            cpu.save_mut().fs.base = PAGE;
            cpu.save_mut().es.base = 2 * PAGE;
            let mut fixture = Fixture::new(cpu, code);
            fixture.cpu.set_gpr(gpr::RSI, SOURCE - PAGE);
            fixture.cpu.set_gpr(gpr::RDI, DESTINATION - 2 * PAGE);
            assert_eq!(fixture.recover(), Ok(source()));
        }
    }

    #[test]
    fn segment_limits_and_destination_write_access_are_checked() {
        for source_limit in [false, true] {
            let mut cpu = Machine::protected();
            if source_limit {
                cpu.save_mut().ds.limit = u32::try_from(SOURCE - 1).expect("low offset");
            } else {
                cpu.save_mut().es.limit = u32::try_from(DESTINATION - 1).expect("low offset");
            }
            let fixture = Fixture::new(cpu, REP_MOVSB);
            assert_eq!(
                fixture.recover(),
                Err(EmulateError::Fault(Fault::protection()))
            );
        }
        let mut cpu = Machine::protected();
        cpu.save_mut().es.attributes = cpu.save().es.attributes.with_kind(1);
        let fixture = Fixture::new(cpu, REP_MOVSB);
        assert_eq!(
            fixture.recover(),
            Err(EmulateError::Fault(Fault::protection()))
        );
    }

    #[test]
    fn noncanonical_source_and_destination_are_not_recovered() {
        for index in [gpr::RSI, gpr::RDI] {
            let mut fixture = Fixture::new(Machine::long_mode(), REP_MOVSB);
            fixture.cpu.set_gpr(index, 0x0000_8000_0000_0000);
            assert_eq!(
                fixture.recover(),
                Err(EmulateError::Fault(Fault::protection()))
            );
        }
    }

    #[test]
    fn unsupported_strings_scalar_and_vector_stores_are_rejected() {
        for code in [
            &[0xf3, 0x66, 0xa5][..],   // REP MOVSW
            &[0xf3, 0xa5],             // REP MOVSD
            &[0xf3, 0x48, 0xa5],       // REP MOVSQ
            &[0xaa],                   // STOSB
            &[0xf3, 0xaa],             // REP STOSB
            &[0xac],                   // LODSB
            &[0x88, 0x07],             // MOV [RDI], AL
            &[0xc6, 0x07, 0x01],       // MOV byte [RDI], 1
            &[0xf3, 0x0f, 0x7f, 0x07], // MOVDQU [RDI], XMM0
            &[0xf3, 0x0f, 0x11, 0x07], // MOVSS [RDI], XMM0
            &[0xf2, 0x0f, 0x11, 0x07], // MOVSD [RDI], XMM0
            &[0x90],                   // NOP
        ] {
            let fixture = Fixture::new(Machine::long_mode(), code);
            assert!(matches!(
                fixture.recover(),
                Err(EmulateError::Unsupported { .. })
            ));
            assert_eq!(fixture.memory.walks(), 0);
        }
    }

    #[test]
    fn repne_and_lock_prefixes_are_refused_without_operand_accesses() {
        let fixture = Fixture::new(Machine::long_mode(), &[0xf2, 0xa4]);
        assert!(matches!(
            fixture.recover(),
            Err(EmulateError::Unsupported { .. })
        ));
        assert_eq!(fixture.memory.walks(), 0);
        for code in [&[0xf0, 0xa4][..], &[0xf0, 0xf3, 0xa4]] {
            let fixture = Fixture::new(Machine::long_mode(), code);
            assert!(matches!(
                fixture.recover(),
                Err(EmulateError::Undecodable { .. })
            ));
            assert_eq!(fixture.memory.walks(), 0);
        }
    }

    #[test]
    fn the_reported_destination_must_equal_the_translated_byte() {
        let fixture = Fixture::new(Machine::long_mode(), REP_MOVSB);
        for reported in [destination() - 1, destination() + 1, source()] {
            assert_eq!(
                recover(&fixture.cpu, &fixture.memory, reported, write_fault()),
                Err(EmulateError::Provenance {
                    rip: RIP,
                    gpa: reported.as_u64(),
                    reason: Provenance::Elsewhere,
                })
            );
        }
    }

    #[test]
    fn an_uninterposed_destination_cannot_authenticate_the_trap() {
        let mut fixture = Fixture::new(Machine::long_mode(), REP_MOVSB);
        fixture.memory.describing(vec![]);
        assert_eq!(
            fixture.recover(),
            Err(EmulateError::NotTrapped {
                gpa: destination().as_u64(),
            })
        );
    }

    #[test]
    fn fetch_walk_nonfinal_and_read_faults_are_rejected_before_decoding() {
        let fixture = Fixture::new(Machine::long_mode(), &[]);
        for (cause, expected) in [
            (
                write_fault().with_instruction_fetch(true),
                EmulateError::FetchFault {
                    gpa: destination().as_u64(),
                },
            ),
            (
                write_fault().with_page_table_walk(true),
                EmulateError::Provenance {
                    rip: RIP,
                    gpa: destination().as_u64(),
                    reason: Provenance::PageTableWalk,
                },
            ),
            (
                write_fault().with_final_address(false),
                EmulateError::Provenance {
                    rip: RIP,
                    gpa: destination().as_u64(),
                    reason: Provenance::NotFinal,
                },
            ),
            (
                write_fault().with_write(false),
                EmulateError::Provenance {
                    rip: RIP,
                    gpa: destination().as_u64(),
                    reason: Provenance::Direction {
                        reported: "read",
                        decoded: "write",
                    },
                },
            ),
        ] {
            assert_eq!(
                recover(&fixture.cpu, &fixture.memory, destination(), cause),
                Err(expected)
            );
        }
        assert!(fixture.memory.fetches().is_empty());
        assert_eq!(fixture.memory.walks(), 0);
    }

    #[test]
    fn permission_reserved_bit_and_shadow_stack_faults_are_not_copy_faults() {
        let fixture = Fixture::new(Machine::long_mode(), &[]);
        for cause in [
            write_fault().with_present(true),
            write_fault().with_reserved_bit(true),
            write_fault().with_shadow_stack(true),
            write_fault().with_supervisor_shadow_stack(true),
        ] {
            assert_eq!(
                recover(&fixture.cpu, &fixture.memory, destination(), cause),
                Err(EmulateError::CopyFault { rip: RIP, cause })
            );
        }
        assert!(fixture.memory.fetches().is_empty());
        assert_eq!(fixture.memory.walks(), 0);
    }

    #[test]
    fn user_write_status_still_authenticates_the_exact_destination() {
        let fixture = Fixture::new(Machine::long_mode(), REP_MOVSB);
        assert_eq!(
            recover(
                &fixture.cpu,
                &fixture.memory,
                destination(),
                write_fault().with_user(true),
            ),
            Ok(source())
        );
    }

    #[test]
    fn interposed_sources_and_physical_aliases_are_refused() {
        let mut fixture = Fixture::new(Machine::long_mode(), REP_MOVSB);
        fixture
            .memory
            .describing(vec![region(DESTINATION_PAGE), region(SOURCE_PAGE)]);
        assert!(matches!(
            fixture.recover(),
            Err(EmulateError::Unsupported { .. })
        ));
        fixture.memory.describing(vec![region(DESTINATION_PAGE)]);
        fixture.memory.map_at(SOURCE, DESTINATION_PAGE);
        fixture
            .cpu
            .set_gpr(gpr::RSI, SOURCE / PAGE * PAGE + DESTINATION % PAGE);
        assert!(matches!(
            fixture.recover(),
            Err(EmulateError::Unsupported { .. })
        ));
    }

    #[test]
    fn missing_source_and_destination_translations_keep_fault_metadata() {
        for (index, error_code) in [(gpr::RSI, 0), (gpr::RDI, 2)] {
            let mut fixture = Fixture::new(Machine::long_mode(), REP_MOVSB);
            let missing = 0x6000;
            fixture.cpu.set_gpr(index, missing);
            assert_eq!(
                fixture.recover(),
                Err(EmulateError::Memory(MemoryError::PageFault {
                    linear: missing,
                    error_code,
                }))
            );
        }
    }

    #[test]
    fn a_byte_at_either_page_end_requires_no_adjacent_translation() {
        let mut fixture = Fixture::new(Machine::long_mode().backwards(), REP_MOVSB);
        fixture
            .cpu
            .set_gpr(gpr::RSI, SOURCE / PAGE * PAGE + PAGE - 1);
        fixture
            .cpu
            .set_gpr(gpr::RDI, DESTINATION / PAGE * PAGE + PAGE - 1);
        assert_eq!(
            recover(
                &fixture.cpu,
                &fixture.memory,
                PhysAddr::new(DESTINATION_PAGE + PAGE - 1),
                write_fault(),
            ),
            Ok(PhysAddr::new(SOURCE_PAGE + PAGE - 1))
        );
    }

    #[test]
    fn fallback_decoding_fetches_only_the_required_instruction_bytes() {
        let mut fixture = Fixture::new(Machine::long_mode(), &[]);
        fixture.memory.fill(RIP, REP_MOVSB);
        assert_eq!(fixture.recover(), Ok(source()));
        assert_eq!(fixture.memory.fetches(), vec![RIP, RIP + 1]);
        assert!(fixture.memory.touches().is_empty());
    }

    #[test]
    fn incomplete_assistance_is_not_combined_with_newer_code_bytes() {
        let mut fixture = Fixture::new(Machine::long_mode(), &[0xf3]);
        fixture.memory.fill(RIP, REP_MOVSB);
        assert_eq!(
            fixture.recover(),
            Err(EmulateError::Undecodable {
                rip: RIP,
                bytes: 1,
                reason: Undecodable::Incomplete,
            })
        );
        assert!(fixture.memory.fetches().is_empty());
    }

    #[test]
    fn failed_fallback_fetches_preserve_their_architectural_fault() {
        let fixture = Fixture::new(Machine::long_mode(), &[]);
        assert_eq!(
            fixture.recover(),
            Err(EmulateError::Memory(MemoryError::PageFault {
                linear: RIP,
                error_code: 0,
            }))
        );
    }
}
