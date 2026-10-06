//! Each performed encoding against a guest memory standing in for the page,
//! with every effect it owes and nothing else, and every refusal.

use svm::exit::NestedPageFault;
use x86_64::PhysAddr;

use super::{Watched, perform};
use crate::{
    EmulateError, Outcome, Provenance, Width,
    machine::{
        Cpu, Guest,
        tests::{Machine, Memory},
    },
};

/// Where the instruction is.
const RIP: u64 = 0x1000;
/// The linear page the watched entries are at.
const DATA: u64 = 0x7000;
/// The number of the accumulator.
const RAX: u8 = 0;
/// The number of the count register.
const RCX: u8 = 1;
/// The number of the data register.
const RDX: u8 = 2;
/// The number of the base register, which every operand here is addressed by.
const RBX: u8 = 3;
/// The flags this file checks.
const CF: u64 = 1;
const PF: u64 = 1 << 2;
const AF: u64 = 1 << 4;
const ZF: u64 = 1 << 6;
const SF: u64 = 1 << 7;
const OF: u64 = 1 << 11;

/// A guest about to execute `code` on the watched page, with the quadword at
/// `DATA + offset` holding `entry` and the base register pointing at it.
struct Run {
    machine: Machine,
    memory: Memory,
    offset: u64,
}

impl Run {
    fn new(code: &[u8], offset: u64, entry: u64) -> Self {
        let mut machine = Machine::long_mode().at(RIP).with_fetched(code);
        machine.set_gpr(RBX, DATA + offset);
        let mut memory = Memory::new(&machine);
        memory.map(RIP).map(DATA);
        memory.fill(DATA + offset, &entry.to_le_bytes());
        Self {
            machine,
            memory,
            offset,
        }
    }

    /// Sets a register.
    fn with(mut self, number: u8, value: u64) -> Self {
        self.machine.set_gpr(number, value);
        self
    }

    /// The write the hardware reported, at the entry.
    fn perform(&mut self) -> Result<Watched, EmulateError> {
        let gpa = PhysAddr::new(self.memory.gpa_of(DATA + self.offset));
        let cause = NestedPageFault::new()
            .with_write(true)
            .with_final_address(true);
        perform(&mut self.machine, &self.memory, gpa, cause)
    }

    /// The quadword at the entry.
    fn entry(&self) -> u64 {
        let mut bytes = [0; 8];
        bytes.copy_from_slice(&self.memory.peek(DATA + self.offset, 8));
        u64::from_le_bytes(bytes)
    }

    /// A register.
    fn register(&self, number: u8) -> u64 {
        self.machine.gpr(number)
    }

    /// The flags.
    fn flags(&self) -> u64 {
        self.machine.save().rflags
    }

    /// Whether the instruction, `length` bytes long, was stepped past.
    fn stepped(&self, length: u64) -> bool {
        self.machine.save().rip == RIP + length
    }
}

/// The answer of a completed write of `width` bytes at byte `offset`.
fn written(offset: u16, width: Width) -> Watched {
    Watched::Written {
        offset,
        width,
        outcome: Outcome::Stepped,
    }
}

#[test]
fn a_store_writes_the_entry_in_one_access_and_leaves_the_flags() {
    // mov qword [rbx], rax
    let mut run = Run::new(&[0x48, 0x89, 0x03], 0x18, 0).with(RAX, 0x8000_0000_1234_5007);
    run.machine.save_mut().rflags = 0x2 | CF;
    assert_eq!(run.perform(), Ok(written(0x18, Width::Quad)));
    assert_eq!(run.entry(), 0x8000_0000_1234_5007);
    assert!(run.stepped(3));
    assert_eq!(run.flags(), 0x2 | CF);
    // mov dword [rbx], 0x12345678
    let mut run = Run::new(&[0xC7, 0x03, 0x78, 0x56, 0x34, 0x12], 0, u64::MAX);
    assert_eq!(run.perform(), Ok(written(0, Width::Long)));
    assert_eq!(run.entry(), 0xFFFF_FFFF_1234_5678);
    assert!(run.stepped(6));
}

#[test]
fn an_exchange_puts_the_old_entry_in_the_register() {
    // xchg [rbx], rax
    let mut run = Run::new(&[0x48, 0x87, 0x03], 8, 0x5007).with(RAX, 0x6007);
    assert_eq!(run.perform(), Ok(written(8, Width::Quad)));
    assert_eq!((run.entry(), run.register(RAX)), (0x6007, 0x5007));
}

#[test]
fn a_compare_exchange_replaces_only_what_the_accumulator_expects() {
    // lock cmpxchg [rbx], rcx
    let code = [0xF0, 0x48, 0x0F, 0xB1, 0x0B];
    let mut run = Run::new(&code, 0, 0x5007)
        .with(RAX, 0x5007)
        .with(RCX, 0x6007);
    assert_eq!(run.perform(), Ok(written(0, Width::Quad)));
    assert_eq!((run.entry(), run.register(RAX)), (0x6007, 0x5007));
    assert_eq!(run.flags() & (ZF | CF), ZF);

    let mut run = Run::new(&code, 0, 0x5027)
        .with(RAX, 0x5007)
        .with(RCX, 0x6007);
    assert_eq!(run.perform(), Ok(written(0, Width::Quad)));
    assert_eq!(
        (run.entry(), run.register(RAX)),
        (0x5027, 0x5027),
        "the entry changed meanwhile, and the guest is told what it is now"
    );
    assert_eq!(run.flags() & ZF, 0);
    assert_eq!(run.flags() & CF, CF, "the flags of the comparison");
    assert!(run.stepped(5));
}

#[test]
fn a_quadword_compare_exchange_works_in_register_halves() {
    // lock cmpxchg8b [rbx]
    let code = [0xF0, 0x0F, 0xC7, 0x0B];
    let entry = 0x0000_0001_2345_6007;
    let mut run = Run::new(&code, 0, entry)
        .with(RDX, 1)
        .with(RAX, 0x2345_6007)
        .with(RCX, 2)
        .with(RBX, DATA);
    // The base register is also the low half of the replacement here.
    assert_eq!(run.perform(), Ok(written(0, Width::Quad)));
    assert_eq!(run.entry(), (2 << 32) | DATA);
    assert_eq!(run.flags() & ZF, ZF);

    let mut run = Run::new(&code, 0, entry)
        .with(RDX, 0xFFFF_FFFF_0000_0009)
        .with(RAX, 0);
    assert_eq!(run.perform(), Ok(written(0, Width::Quad)));
    assert_eq!(run.entry(), entry);
    assert_eq!(
        (run.register(RDX), run.register(RAX)),
        (1, 0x2345_6007),
        "both halves loaded, each as a doubleword"
    );
    assert_eq!(run.flags() & ZF, 0);
}

#[test]
fn a_locked_logical_operation_sets_the_flags_of_its_result() {
    // lock or qword [rbx], 0x20
    let mut run = Run::new(&[0xF0, 0x48, 0x83, 0x0B, 0x20], 0, 0x5007);
    run.machine.save_mut().rflags = 0x2 | CF | OF | AF;
    assert_eq!(run.perform(), Ok(written(0, Width::Quad)));
    assert_eq!(run.entry(), 0x5027);
    assert_eq!(
        run.flags(),
        0x2 | PF | AF,
        "carry and overflow cleared, four bits set in the low byte, the auxiliary carry left"
    );
    // lock and qword [rbx], -2: the immediate is sign-extended.
    let mut run = Run::new(&[0xF0, 0x48, 0x83, 0x23, 0xFE], 0, 0x8000_0000_0000_5007);
    assert_eq!(run.perform(), Ok(written(0, Width::Quad)));
    assert_eq!(run.entry(), 0x8000_0000_0000_5006);
    assert_eq!(run.flags() & (SF | ZF | PF), SF | PF);
}

#[test]
fn a_bit_update_puts_the_old_bit_in_the_carry() {
    // lock btr qword [rbx], 5
    let mut run = Run::new(&[0xF0, 0x48, 0x0F, 0xBA, 0x33, 0x05], 0, 0x5027);
    assert_eq!(run.perform(), Ok(written(0, Width::Quad)));
    assert_eq!(run.entry(), 0x5007);
    assert_eq!(run.flags() & CF, CF);
    // lock bts dword [rbx], 33: the immediate is taken modulo the width.
    let mut run = Run::new(&[0xF0, 0x0F, 0xBA, 0x2B, 0x21], 0, 0x5005);
    assert_eq!(run.perform(), Ok(written(0, Width::Long)));
    assert_eq!(run.entry(), 0x5007);
    assert_eq!(run.flags() & CF, 0);
    // lock btr qword [rbx], rcx with a bit beyond the operand reaches past it.
    let mut run = Run::new(&[0xF0, 0x48, 0x0F, 0xB3, 0x0B], 0, 0x5027).with(RCX, 64);
    assert!(matches!(
        run.perform(),
        Err(EmulateError::Unsupported { .. })
    ));
    assert_eq!(run.entry(), 0x5027);
}

#[test]
fn arithmetic_sets_carry_overflow_and_the_auxiliary_carry() {
    // lock add dword [rbx], ecx
    let mut run = Run::new(&[0xF0, 0x01, 0x0B], 0, 0x7FFF_FFFF).with(RCX, 1);
    assert_eq!(run.perform(), Ok(written(0, Width::Long)));
    assert_eq!(run.entry(), 0x8000_0000);
    assert_eq!(run.flags() & (CF | OF | SF | ZF | AF), OF | SF | AF);
    // lock sub byte [rbx+1], 1: a byte inside the doubleword it is in.
    let mut run = Run::new(&[0xF0, 0x80, 0x6B, 0x01, 0x01], 0, 0x0000_00AA);
    assert_eq!(run.perform(), Ok(written(1, Width::Byte)));
    assert_eq!(run.entry(), 0x0000_FFAA, "only the byte, and borrowing");
    assert_eq!(run.flags() & (CF | SF | ZF), CF | SF);
}

#[test]
fn a_compare_exchange_another_processor_overtakes_is_made_again() {
    // lock or qword [rbx], 0x20, with the guest's other processor setting
    // bit 6 just before the first attempt replaces the entry.
    let mut run = Run::new(&[0xF0, 0x48, 0x83, 0x0B, 0x20], 0, 0x5007);
    run.memory.racing(DATA, &0x5047u64.to_le_bytes());
    assert_eq!(run.perform(), Ok(written(0, Width::Quad)));
    assert_eq!(run.entry(), 0x5067, "both bits are set");
}

#[test]
fn what_cannot_be_performed_exactly_is_refused_untouched() {
    // lock xadd [rbx], rax
    let mut run = Run::new(&[0xF0, 0x48, 0x0F, 0xC1, 0x03], 0, 0x5007).with(RAX, 1);
    assert!(matches!(
        run.perform(),
        Err(EmulateError::Unsupported { .. })
    ));
    assert_eq!((run.entry(), run.register(RAX)), (0x5007, 1));
    assert!(run.stepped(0));
    // lock or qword [rbx+4], 1, which no aligned quadword holds.
    let mut run = Run::new(&[0xF0, 0x48, 0x83, 0x4B, 0x04, 0x01], 0, 0);
    assert!(matches!(
        run.perform(),
        Err(EmulateError::Unsupported { .. })
    ));
    // A store at the same place is one access all the same.
    let mut run = Run::new(&[0x48, 0x89, 0x43, 0x04], 0, 0).with(RAX, 7);
    let gpa = PhysAddr::new(run.memory.gpa_of(DATA + 4));
    let cause = NestedPageFault::new()
        .with_write(true)
        .with_final_address(true);
    assert_eq!(
        perform(&mut run.machine, &run.memory, gpa, cause),
        Ok(written(4, Width::Quad))
    );
}

#[test]
fn an_instruction_that_does_not_account_for_the_write_is_refused() {
    let mut run = Run::new(&[0x48, 0x89, 0x03], 0, 0);
    // The write the hardware reported was somewhere else.
    run.memory.map(DATA + 0x1000);
    let gpa = PhysAddr::new(run.memory.gpa_of(DATA + 0x1000));
    let write = NestedPageFault::new()
        .with_write(true)
        .with_final_address(true);
    assert!(matches!(
        perform(&mut run.machine, &run.memory, gpa, write),
        Err(EmulateError::Provenance {
            reason: Provenance::Elsewhere,
            ..
        })
    ));
    let at = PhysAddr::new(run.memory.gpa_of(DATA));
    let walk = write.with_page_table_walk(true);
    assert!(matches!(
        perform(&mut run.machine, &run.memory, at, walk),
        Err(EmulateError::Provenance {
            reason: Provenance::PageTableWalk,
            ..
        })
    ));
    assert!(run.stepped(0));
}

#[test]
fn a_fault_the_guests_own_tables_owe_is_the_answer() {
    // mov qword [rbx], rax, with nothing at the address.
    let mut run = Run::new(&[0x48, 0x89, 0x03], 0, 0).with(RBX, 0x9000);
    let gpa = PhysAddr::new(run.memory.gpa_of(DATA));
    let cause = NestedPageFault::new()
        .with_write(true)
        .with_final_address(true);
    assert!(matches!(
        perform(&mut run.machine, &run.memory, gpa, cause),
        Ok(Watched::Faulted(_))
    ));
    assert!(run.stepped(0));
    assert_eq!(Guest::addressing(&run.memory).cpl(), 0);
}
