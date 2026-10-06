//! A guest's write to a page of its own memory whose writes are watched.
//!
//! A guest that runs guests of its own keeps their nested page tables in its
//! memory, and the tables composed from them have to hear of every write it
//! makes to them: so those pages' writes fault, and the write is performed
//! here, on the page itself, before whatever watches the page is told which
//! bytes changed.
//!
//! # A few encodings, performed exactly
//!
//! What a hypervisor writes its page tables with is a handful of instructions:
//! a move, an exchange, a compare-exchange — which every other atomic update
//! of an entry is built out of — and the locked logical operations and bit
//! updates that set or clear one bit of one. Those are performed here, one
//! encoding at a time ([`form`]), every effect included: the flags each leaves,
//! the register each writes back, the guest's own page tables recording the
//! write, and the debug events its retirement owes.
//!
//! Anything else is refused by name, and is not a failure the guest notices:
//! whoever watches the page stops watching it, and the guest executes the
//! instruction itself. Being exact about a few and refusing the rest is what
//! keeps this short, where a general emulator would be most of an
//! instruction set.
//!
//! # Atomically, against everything else writing the entry
//!
//! The guest's other processors write the same entries meanwhile — each of
//! their writes faulting and performed here as well — and so does whatever
//! records accesses in them on the guest's behalf. So a read-modify-write is
//! one locked compare-exchange on the aligned doubleword or quadword the
//! operand lies in, retried until nothing changed the word between its read
//! and its replacement; a store is one access of its width, which the window
//! onto memory makes indivisible where it is naturally aligned. An operand a
//! locked compare-exchange of one aligned word cannot reach is refused.

use iced_x86::{Code, Instruction, OpKind, Register};
use memory::{Access, GuestPhysical, Linear, Written};
use svm::exit::NestedPageFault;
use vcpu::Vcpu;
use x86_64::{PhysAddr, registers::rflags::RFlags};

use crate::{
    EmulateError, Outcome, Provenance, Undecodable, gpr,
    machine::{Cpu, Guest},
    mmio::decode,
    mov,
    operand::{self, Place},
    plan::{self, Direction, End, Fault, PAGE, Plan},
    retire::Retirement,
    value::{Data, Width},
};

/// What a guest's write to a watched page came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "the bytes written are what whoever watches the page has to be told of"]
pub enum Watched {
    /// The instruction was performed and retired: the `width` bytes from
    /// byte `offset` of the page were written — whatever they say now, even
    /// what they said before — and the instruction retired as `outcome` says.
    Written {
        /// Where in the page the write began.
        offset: u16,
        /// How many bytes it wrote.
        width: Width,
        /// How the instruction retired.
        outcome: Outcome,
    },
    /// The instruction owes the guest a fault, and wrote nothing.
    Faulted(Fault),
}

/// Performs the guest's write at `gpa`, which is in a page whose writes are
/// watched, as the instruction at its instruction pointer makes it, against
/// `guest`, its memory.
///
/// # Errors
///
/// [`EmulateError::Unsupported`] for an instruction outside the encodings
/// performed here or an operand no compare-exchange of one aligned word
/// reaches, [`EmulateError::Provenance`] where the instruction does not
/// account for the write the hardware reported, and whatever decoding it or
/// reaching the guest's memory reports — none of which has changed anything.
pub fn watched<P: GuestPhysical>(
    vcpu: &mut Vcpu,
    guest: Linear<'_, P>,
    gpa: PhysAddr,
    cause: NestedPageFault,
) -> Result<Watched, EmulateError> {
    perform(vcpu, &guest, gpa, cause)
}

/// [`watched`], over any register file and memory.
pub(crate) fn perform(
    cpu: &mut impl Cpu,
    guest: &impl Guest,
    gpa: PhysAddr,
    cause: NestedPageFault,
) -> Result<Watched, EmulateError> {
    let rip = cpu.save().rip;
    let provenance = |reason| EmulateError::Provenance {
        rip,
        gpa: gpa.as_u64(),
        reason,
    };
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
    let instruction = match decode::instruction(cpu, guest) {
        Ok(instruction) => instruction,
        Err(error) => return faulted(error),
    };
    let unsupported = || EmulateError::Unsupported {
        rip,
        instruction: mov::name(&instruction),
    };
    let form = form(instruction.code()).ok_or_else(unsupported)?;
    if !operand::in_memory(instruction.op0_kind()) {
        return Err(provenance(Provenance::Elsewhere));
    }
    let width = form.width;
    let linear =
        match operand::checked_address(cpu, guest, &instruction, 0, width, Direction::Write) {
            Ok(linear) => linear,
            Err(error) => return faulted(error),
        };
    let (first, last) = match plan::translated(guest, linear, width, Direction::Write) {
        Ok(ends) => ends,
        Err(error) => return faulted(error),
    };
    let page = gpa.align_down(PAGE);
    if first.align_down(PAGE) != page || last.align_down(PAGE) != page {
        return Err(provenance(Provenance::Elsewhere));
    }
    let offset = u16::try_from(first - page).map_err(|_| unsupported())?;
    let mut retirement = Retirement::capture(cpu);
    let performed = match form.operation {
        Operation::Store => store(cpu, guest, &instruction, width, linear),
        operation => update(cpu, guest, &instruction, operation, width, linear),
    };
    if let Err(error) = performed {
        return faulted(error);
    }
    retirement.record(&Plan {
        from: End {
            place: Place::Immediate(0),
            width,
            direction: Direction::Read,
        },
        to: End {
            place: Place::Memory(linear),
            width,
            direction: Direction::Write,
        },
    });
    let next = plan::after(cpu.save(), instruction.len()).ok_or(EmulateError::Undecodable {
        rip,
        bytes: instruction.len(),
        reason: Undecodable::Overlong,
    })?;
    let outcome = retirement.finish(cpu, true);
    cpu.save_mut().rip = next;
    Ok(Watched::Written {
        offset,
        width,
        outcome,
    })
}

/// The fault `error` owes the guest, as the answer, or `error` itself where it
/// owes none.
fn faulted(error: EmulateError) -> Result<Watched, EmulateError> {
    error.guest_fault().map(Watched::Faulted).ok_or(error)
}

/// What one accepted encoding does to its memory operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Form {
    /// What it does.
    pub(crate) operation: Operation,
    /// How wide its memory operand is.
    pub(crate) width: Width,
}

/// The operations performed on a watched page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operation {
    /// The second operand stored.
    Store,
    /// The second operand stored and the old value put in it.
    Exchange,
    /// The second operand stored where the accumulator holds the old value,
    /// and the old value put in the accumulator where it does not.
    CompareExchange,
    /// The same of a quadword, against `EDX:EAX`, with `ECX:EBX`.
    CompareExchange8,
    /// The old value with the second operand's bits set.
    Or,
    /// The old value with only the second operand's bits kept.
    And,
    /// The old value with the second operand's bits flipped.
    Xor,
    /// The old value plus the second operand.
    Add,
    /// The old value less the second operand.
    Sub,
    /// The bit the second operand names set, its old value in the carry.
    SetBit,
    /// The same bit cleared.
    ClearBit,
    /// The same bit flipped.
    FlipBit,
}

/// The form `code` is performed as, or `None` for an encoding that is not.
///
/// By exact encoding, as every instruction this crate performs: the same
/// mnemonic writes a segment selector or a control register into memory in
/// other encodings, and widens or narrows its immediate in others still.
pub(crate) const fn form(code: Code) -> Option<Form> {
    use Operation::{
        Add, And, ClearBit, CompareExchange, CompareExchange8, Exchange, FlipBit, Or, SetBit,
        Store, Sub, Xor,
    };
    use Width::{Byte, Long, Quad, Word};
    let (operation, width) = match code {
        Code::Mov_rm8_r8 | Code::Mov_rm8_imm8 => (Store, Byte),
        Code::Mov_rm16_r16 | Code::Mov_rm16_imm16 => (Store, Word),
        Code::Mov_rm32_r32 | Code::Mov_rm32_imm32 => (Store, Long),
        Code::Mov_rm64_r64 | Code::Mov_rm64_imm32 => (Store, Quad),
        Code::Xchg_rm8_r8 => (Exchange, Byte),
        Code::Xchg_rm16_r16 => (Exchange, Word),
        Code::Xchg_rm32_r32 => (Exchange, Long),
        Code::Xchg_rm64_r64 => (Exchange, Quad),
        Code::Cmpxchg_rm8_r8 => (CompareExchange, Byte),
        Code::Cmpxchg_rm16_r16 => (CompareExchange, Word),
        Code::Cmpxchg_rm32_r32 => (CompareExchange, Long),
        Code::Cmpxchg_rm64_r64 => (CompareExchange, Quad),
        Code::Cmpxchg8b_m64 => (CompareExchange8, Quad),
        Code::Or_rm8_r8 | Code::Or_rm8_imm8 | Code::Or_rm8_imm8_82 => (Or, Byte),
        Code::Or_rm16_r16 | Code::Or_rm16_imm16 | Code::Or_rm16_imm8 => (Or, Word),
        Code::Or_rm32_r32 | Code::Or_rm32_imm32 | Code::Or_rm32_imm8 => (Or, Long),
        Code::Or_rm64_r64 | Code::Or_rm64_imm32 | Code::Or_rm64_imm8 => (Or, Quad),
        Code::And_rm8_r8 | Code::And_rm8_imm8 | Code::And_rm8_imm8_82 => (And, Byte),
        Code::And_rm16_r16 | Code::And_rm16_imm16 | Code::And_rm16_imm8 => (And, Word),
        Code::And_rm32_r32 | Code::And_rm32_imm32 | Code::And_rm32_imm8 => (And, Long),
        Code::And_rm64_r64 | Code::And_rm64_imm32 | Code::And_rm64_imm8 => (And, Quad),
        Code::Xor_rm8_r8 | Code::Xor_rm8_imm8 | Code::Xor_rm8_imm8_82 => (Xor, Byte),
        Code::Xor_rm16_r16 | Code::Xor_rm16_imm16 | Code::Xor_rm16_imm8 => (Xor, Word),
        Code::Xor_rm32_r32 | Code::Xor_rm32_imm32 | Code::Xor_rm32_imm8 => (Xor, Long),
        Code::Xor_rm64_r64 | Code::Xor_rm64_imm32 | Code::Xor_rm64_imm8 => (Xor, Quad),
        Code::Add_rm8_r8 | Code::Add_rm8_imm8 | Code::Add_rm8_imm8_82 => (Add, Byte),
        Code::Add_rm16_r16 | Code::Add_rm16_imm16 | Code::Add_rm16_imm8 => (Add, Word),
        Code::Add_rm32_r32 | Code::Add_rm32_imm32 | Code::Add_rm32_imm8 => (Add, Long),
        Code::Add_rm64_r64 | Code::Add_rm64_imm32 | Code::Add_rm64_imm8 => (Add, Quad),
        Code::Sub_rm8_r8 | Code::Sub_rm8_imm8 | Code::Sub_rm8_imm8_82 => (Sub, Byte),
        Code::Sub_rm16_r16 | Code::Sub_rm16_imm16 | Code::Sub_rm16_imm8 => (Sub, Word),
        Code::Sub_rm32_r32 | Code::Sub_rm32_imm32 | Code::Sub_rm32_imm8 => (Sub, Long),
        Code::Sub_rm64_r64 | Code::Sub_rm64_imm32 | Code::Sub_rm64_imm8 => (Sub, Quad),
        Code::Bts_rm16_r16 | Code::Bts_rm16_imm8 => (SetBit, Word),
        Code::Bts_rm32_r32 | Code::Bts_rm32_imm8 => (SetBit, Long),
        Code::Bts_rm64_r64 | Code::Bts_rm64_imm8 => (SetBit, Quad),
        Code::Btr_rm16_r16 | Code::Btr_rm16_imm8 => (ClearBit, Word),
        Code::Btr_rm32_r32 | Code::Btr_rm32_imm8 => (ClearBit, Long),
        Code::Btr_rm64_r64 | Code::Btr_rm64_imm8 => (ClearBit, Quad),
        Code::Btc_rm16_r16 | Code::Btc_rm16_imm8 => (FlipBit, Word),
        Code::Btc_rm32_r32 | Code::Btc_rm32_imm8 => (FlipBit, Long),
        Code::Btc_rm64_r64 | Code::Btc_rm64_imm8 => (FlipBit, Quad),
        _ => return None,
    };
    Some(Form { operation, width })
}

/// Stores the second operand at `linear`, in one access of its width.
fn store(
    cpu: &impl Cpu,
    guest: &impl Guest,
    instruction: &Instruction,
    width: Width,
    linear: u64,
) -> Result<(), EmulateError> {
    let value = source(cpu, instruction, width)?;
    match guest.write(linear, value.bytes())? {
        Written::Committed => Ok(()),
        Written::Discarded => Err(EmulateError::Discarded {
            linear,
            bytes: width.bytes(),
        }),
    }
}

/// Performs a read-modify-write `operation` on the `width` bytes at `linear`,
/// as one locked compare-exchange of the aligned word they lie in, and leaves
/// the registers and flags it owes.
fn update(
    cpu: &mut impl Cpu,
    guest: &impl Guest,
    instruction: &Instruction,
    operation: Operation,
    width: Width,
    linear: u64,
) -> Result<(), EmulateError> {
    let rip = cpu.save().rip;
    let (word, whole, shift) = container(linear, width).ok_or(EmulateError::Unsupported {
        rip,
        instruction: mov::name(instruction),
    })?;
    // What every operand but the old value is, read before anything changes:
    // an exchange writes the very register its value came from.
    let operands = Operands::read(cpu, instruction, operation, width)?;
    // The guest's own page tables record the write, as the instruction's own
    // access would have them do.
    guest.touch(linear, width, Access::Write)?;
    loop {
        let mut bytes = [0; size_of::<u64>()];
        guest.read(word, &mut bytes[..whole.bytes()])?;
        let held = u64::from_le_bytes(bytes);
        let old = (held >> shift) & width.mask();
        let effect = operands.apply(operation, old, width);
        let replaced = match effect.value {
            Some(new) => {
                let mask = width.mask() << shift;
                let updated = (held & !mask) | ((new << shift) & mask);
                guest.replace(word, whole, held, updated)?
            }
            None => true,
        };
        if replaced {
            effect.retire(cpu, instruction, operation, width)?;
            return Ok(());
        }
    }
}

/// The aligned doubleword or quadword the `width` bytes at `linear` lie in,
/// with its width and how far into it they begin in bits — or `None` where
/// they lie in no single one.
fn container(linear: u64, width: Width) -> Option<(u64, Width, u32)> {
    match width {
        Width::Quad if linear.is_multiple_of(8) => Some((linear, Width::Quad, 0)),
        Width::Quad | Width::Vector => None,
        Width::Byte | Width::Word | Width::Long => {
            let word = linear & !3;
            let within = linear - word;
            (within + width.span() <= 4).then(|| {
                // At most three bytes in.
                let bits = u32::try_from(within * 8).unwrap_or(0);
                (word, Width::Long, bits)
            })
        }
    }
}

/// The operands of a read-modify-write besides the old value, as they were
/// before it.
#[derive(Clone, Copy, Debug)]
struct Operands {
    /// The second operand, or for a bit update the bit it names.
    source: u64,
    /// The accumulator, or for the quadword compare-exchange `EDX:EAX`.
    expected: u64,
    /// For the quadword compare-exchange, `ECX:EBX`.
    replacement: u64,
}

impl Operands {
    /// Reads them for `operation` on a `width` operand.
    fn read(
        cpu: &impl Cpu,
        instruction: &Instruction,
        operation: Operation,
        width: Width,
    ) -> Result<Self, EmulateError> {
        let rip = cpu.save().rip;
        let mut operands = Self {
            source: 0,
            expected: 0,
            replacement: 0,
        };
        match operation {
            Operation::CompareExchange8 => {
                operands.expected = pair(cpu, Register::EDX, Register::EAX)?;
                operands.replacement = pair(cpu, Register::ECX, Register::EBX)?;
            }
            Operation::SetBit | Operation::ClearBit | Operation::FlipBit => {
                let bits = width.span() * 8;
                let named = source(cpu, instruction, width)?.as_u64();
                operands.source = if instruction.op1_kind() == OpKind::Register {
                    // A register names a bit anywhere around the operand, which
                    // reaches past it for anything but the operand's own bits.
                    (named < bits)
                        .then_some(named)
                        .ok_or(EmulateError::Unsupported {
                            rip,
                            instruction: mov::name(instruction),
                        })?
                } else {
                    named & (bits - 1)
                };
            }
            Operation::CompareExchange => {
                operands.source = source(cpu, instruction, width)?.as_u64();
                operands.expected = gpr::read(cpu, accumulator(width))?.as_u64();
            }
            Operation::Store
            | Operation::Exchange
            | Operation::Or
            | Operation::And
            | Operation::Xor
            | Operation::Add
            | Operation::Sub => {
                operands.source = source(cpu, instruction, width)?.as_u64();
            }
        }
        Ok(operands)
    }

    /// What `operation` makes of the old value `old`.
    fn apply(self, operation: Operation, old: u64, width: Width) -> Effect {
        let mask = width.mask();
        let mut effect = Effect {
            old,
            value: None,
            flags: Flags::NONE,
            succeeded: false,
        };
        match operation {
            Operation::Store | Operation::Exchange => effect.value = Some(self.source),
            Operation::CompareExchange => {
                let (_, flags) = subtract(self.expected, old, width);
                effect.flags = flags;
                effect.succeeded = self.expected & mask == old;
                effect.value = effect.succeeded.then_some(self.source);
            }
            Operation::CompareExchange8 => {
                effect.succeeded = self.expected == old;
                effect.flags = Flags {
                    changed: ZF,
                    set: if effect.succeeded { ZF } else { 0 },
                };
                effect.value = effect.succeeded.then_some(self.replacement);
            }
            Operation::Or | Operation::And | Operation::Xor => {
                let value = match operation {
                    Operation::Or => old | self.source,
                    Operation::And => old & self.source,
                    _ => old ^ self.source,
                } & mask;
                effect.value = Some(value);
                effect.flags = logical(value, width);
            }
            Operation::Add => {
                let (value, flags) = add(old, self.source, width);
                effect.value = Some(value);
                effect.flags = flags;
            }
            Operation::Sub => {
                let (value, flags) = subtract(old, self.source, width);
                effect.value = Some(value);
                effect.flags = flags;
            }
            Operation::SetBit | Operation::ClearBit | Operation::FlipBit => {
                // Inside the operand, which reading it saw to.
                let bit = 1u64
                    .checked_shl(u32::try_from(self.source).unwrap_or(u32::MAX))
                    .unwrap_or(0);
                effect.flags = Flags {
                    changed: CF,
                    set: if old & bit != 0 { CF } else { 0 },
                };
                effect.value = Some(match operation {
                    Operation::SetBit => old | bit,
                    Operation::ClearBit => old & !bit,
                    _ => old ^ bit,
                });
            }
        }
        effect
    }
}

/// What a read-modify-write did, to be made the guest's once it is in
/// memory.
#[derive(Clone, Copy, Debug)]
struct Effect {
    /// The value the operand held.
    old: u64,
    /// What it holds now, or `None` where it was left as it was.
    value: Option<u64>,
    /// The flags the operation leaves.
    flags: Flags,
    /// For a compare-exchange, whether the comparison held.
    succeeded: bool,
}

impl Effect {
    /// Leaves the registers and flags the operation owes the guest.
    fn retire(
        self,
        cpu: &mut impl Cpu,
        instruction: &Instruction,
        operation: Operation,
        width: Width,
    ) -> Result<(), EmulateError> {
        match operation {
            Operation::Exchange => {
                gpr::write(
                    cpu,
                    instruction.op1_register(),
                    Data::from_u64(self.old, width),
                )?;
            }
            Operation::CompareExchange if !self.succeeded => {
                gpr::write(cpu, accumulator(width), Data::from_u64(self.old, width))?;
            }
            Operation::CompareExchange8 if !self.succeeded => {
                gpr::write(cpu, Register::EAX, Data::from_u64(self.old, Width::Long))?;
                gpr::write(
                    cpu,
                    Register::EDX,
                    Data::from_u64(self.old >> 32, Width::Long),
                )?;
            }
            _ => {}
        }
        let rflags = &mut cpu.save_mut().rflags;
        *rflags = (*rflags & !self.flags.changed) | self.flags.set;
        Ok(())
    }
}

/// Flags an operation leaves: which it changes, and which of those it sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Flags {
    changed: u64,
    set: u64,
}

impl Flags {
    /// None changed.
    const NONE: Self = Self { changed: 0, set: 0 };
}

/// The flags a logical operation leaving `value` sets: carry and overflow
/// clear, the auxiliary carry left as it was.
fn logical(value: u64, width: Width) -> Flags {
    Flags {
        changed: CF | PF | ZF | SF | OF,
        set: shape(value, width),
    }
}

/// `left + right` at `width`, and the flags it leaves.
fn add(left: u64, right: u64, width: Width) -> (u64, Flags) {
    let mask = width.mask();
    let (left, right) = (left & mask, right & mask);
    // A carry out of the top of a quadword overflows the sum itself; out of
    // anything narrower it is the bit above the width.
    let (sum, overflowed) = left.overflowing_add(right);
    let value = sum & mask;
    let carry = overflowed || sum > mask;
    let overflow = (left ^ value) & (right ^ value) & sign(width) != 0;
    (
        value,
        arithmetic(left, right, value, carry, overflow, width),
    )
}

/// `left - right` at `width`, and the flags it leaves.
fn subtract(left: u64, right: u64, width: Width) -> (u64, Flags) {
    let mask = width.mask();
    let (left, right) = (left & mask, right & mask);
    let value = left.wrapping_sub(right) & mask;
    let borrow = left < right;
    let overflow = (left ^ right) & (left ^ value) & sign(width) != 0;
    (
        value,
        arithmetic(left, right, value, borrow, overflow, width),
    )
}

/// The flags an addition or subtraction of `left` and `right` leaving
/// `value` sets, with its carry and overflow.
fn arithmetic(
    left: u64,
    right: u64,
    value: u64,
    carry: bool,
    overflow: bool,
    width: Width,
) -> Flags {
    let mut set = shape(value, width);
    if carry {
        set |= CF;
    }
    if overflow {
        set |= OF;
    }
    if (left ^ right ^ value) & AUXILIARY != 0 {
        set |= AF;
    }
    Flags {
        changed: CF | PF | AF | ZF | SF | OF,
        set,
    }
}

/// The parity, zero and sign flags of `value` at `width`.
fn shape(value: u64, width: Width) -> u64 {
    let mut set = 0;
    if (value & 0xFF).count_ones().is_multiple_of(2) {
        set |= PF;
    }
    if value & width.mask() == 0 {
        set |= ZF;
    }
    if value & sign(width) != 0 {
        set |= SF;
    }
    set
}

/// The sign bit of a value of `width`.
const fn sign(width: Width) -> u64 {
    (width.mask() >> 1) + 1
}

/// The second operand at `width`: a register, or an immediate as its encoding
/// widened it.
fn source(cpu: &impl Cpu, instruction: &Instruction, width: Width) -> Result<Data, EmulateError> {
    match instruction.op1_kind() {
        OpKind::Register => {
            let value = gpr::read(cpu, instruction.op1_register())?;
            Ok(Data::from_u64(value.as_u64(), width))
        }
        kind if operand::immediate(kind) => Ok(Data::from_u64(instruction.immediate(1), width)),
        _ => Err(EmulateError::Operand {
            rip: cpu.save().rip,
            operand: 1,
        }),
    }
}

/// The accumulator at `width`.
const fn accumulator(width: Width) -> Register {
    match width {
        Width::Byte => Register::AL,
        Width::Word => Register::AX,
        Width::Long => Register::EAX,
        Width::Quad | Width::Vector => Register::RAX,
    }
}

/// Two doubleword registers as one quadword, `high` above `low`.
fn pair(cpu: &impl Cpu, high: Register, low: Register) -> Result<u64, EmulateError> {
    Ok((gpr::read(cpu, high)?.as_u64() << 32) | gpr::read(cpu, low)?.as_u64())
}

/// The carry flag.
const CF: u64 = RFlags::CARRY_FLAG.bits();
/// The parity flag.
const PF: u64 = RFlags::PARITY_FLAG.bits();
/// The auxiliary carry flag.
const AF: u64 = RFlags::AUXILIARY_CARRY_FLAG.bits();
/// The zero flag.
const ZF: u64 = RFlags::ZERO_FLAG.bits();
/// The sign flag.
const SF: u64 = RFlags::SIGN_FLAG.bits();
/// The overflow flag.
const OF: u64 = RFlags::OVERFLOW_FLAG.bits();
/// The bit whose carry out of the low nibble the auxiliary carry records.
const AUXILIARY: u64 = 1 << 4;

#[cfg(test)]
mod tests;
