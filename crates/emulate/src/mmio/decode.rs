//! Getting the instruction the guest stopped on, and reading it.
//!
//! # Where the bytes come from
//!
//! Prefer the bytes hardware supplies in the control block for data page
//! faults. Decode assistance records up to fifteen bytes from guest CS:RIP,
//! stopping early on a fetch fault. Using them avoids another software read
//! after the exit; instruction-fetch faults do not supply this assistance.
//!
//! When it has not, the bytes come out of the guest at the instruction's
//! linear address. The CS base contributes outside 64-bit code and is ignored
//! in 64-bit code, even if a preceding mode left a nonzero hidden base. Each
//! fallback byte is fetched only after the decoder says it needs more input.
//! Its code-segment bounds, canonicality, and execute permissions are checked
//! before the read. A complete instruction never asks about the next byte;
//! a fault on a required byte is retained with its architectural metadata.
//!
//! # Instruction-byte stability
//!
//! Bytes read back out of the guest are not a snapshot of the instruction the
//! processor executed. Nothing here stops the other processors, and nothing
//! here stops a device writing the page — so between the fault and this read,
//! the bytes may have changed. Separately read bytes may not have coexisted.
//!
//! [`Provenance`](crate::Provenance) checks that the decoded access agrees with
//! the reported fault address and direction. That agreement does not establish
//! instruction identity: another encoding can access the same byte with a
//! different destination register or length. Stopping other processors after
//! the exit cannot recover bytes already overwritten. Software fallback
//! therefore requires stable instruction bytes until emulation completes.
//! Hardware assistance avoids that later read, but its documented format does
//! not promise an atomic snapshot relative to concurrent code modification.
//! Incomplete assistance remains a decode failure; combining it with newer
//! software-fetched bytes would not establish the original instruction.
//! The decoder can request additional bytes for an already-invalid opcode.
//! Those requests do not establish hardware exception priority for malformed
//! or concurrently modified fallback bytes.
//!
//! # Why the tables are built before any guest runs
//!
//! The decoder's tables are built once, on first use, and building them takes
//! several thousand heap allocations. On a guest's first intercepted access
//! that would be a long pause at the worst moment, and on a short heap it would
//! be an allocation failure inside an exit handler — which is a panic, on the
//! one path in this hypervisor that must not have one. So [`warm`] decodes
//! something during bring-up, where a failure is a boot that stops with a
//! reason.

use iced_x86::{Decoder, DecoderError, DecoderOptions, Instruction};
use memory::{Access, Addressing, Segment};

use crate::{
    EmulateError, Undecodable, as_u64,
    machine::{Cpu, Guest},
};

/// Bytes in the longest instruction the architecture allows.
const LONGEST: usize = 15;

/// An instruction the decoder is certain about, so that the tables behind it
/// exist before anything time-critical needs them.
///
/// Returns what it decoded, which is worth logging: it says the decoder works
/// on this machine, and it is the only thing that will say so until a guest
/// runs.
///
/// # Errors
///
/// [`EmulateError::Undecodable`] if the decoder cannot read an encoding this
/// crate chose itself, which would mean the crate was built wrong rather than
/// anything about the machine.
pub(crate) fn warm() -> Result<usize, EmulateError> {
    /// `movdqu [rdi], xmm3`: a vector move to memory, which is the shape of the
    /// hardest thing this crate emulates and reaches the widest part of the
    /// decode tables on the way in.
    const SAMPLE: [u8; 5] = [0xF3, 0x0F, 0x7F, 0x1F, 0x90];

    let mut decoder = Decoder::with_ip(64, &SAMPLE, 0, DecoderOptions::NONE);
    let instruction = decoder.decode();
    if decoder.last_error() != DecoderError::None {
        return Err(EmulateError::Undecodable {
            rip: 0,
            bytes: SAMPLE.len(),
            reason: reason(decoder.last_error()),
        });
    }
    Ok(instruction.len())
}

/// The instruction the guest stopped on.
///
/// # Errors
///
/// [`EmulateError::Undecodable`] if the bytes available are not a complete
/// instruction, or [`EmulateError::Memory`] if they could not be read out of
/// the guest at all. Segment and canonical-address violations return
/// [`EmulateError::Fault`].
pub(crate) fn instruction(cpu: &impl Cpu, guest: &impl Guest) -> Result<Instruction, EmulateError> {
    let fetched = cpu.fetched();
    let rip = cpu.save().rip;
    let bitness = bitness(guest.addressing());
    if !fetched.is_empty() {
        return decoded(bitness, &fetched[..fetched.len().min(LONGEST)], rip);
    }

    let mut buffer = [0; LONGEST];
    let mut taken = 0;
    loop {
        fetch(cpu, guest, as_u64(taken), &mut buffer[taken..=taken])?;
        taken += 1;
        match decoded(bitness, &buffer[..taken], rip) {
            Err(EmulateError::Undecodable {
                reason: Undecodable::Incomplete,
                ..
            }) if taken < LONGEST => {}
            result => return result,
        }
    }
}

/// Decodes only the bytes already supplied, retaining the decoder's complaint.
fn decoded(bitness: u32, bytes: &[u8], rip: u64) -> Result<Instruction, EmulateError> {
    let mut decoder = Decoder::with_ip(bitness, bytes, rip, DecoderOptions::NONE);
    let instruction = decoder.decode();
    if decoder.last_error() != DecoderError::None {
        return Err(EmulateError::Undecodable {
            rip,
            bytes: bytes.len(),
            reason: reason(decoder.last_error()),
        });
    }
    Ok(instruction)
}

/// What the decoder objected to, kept rather than flattened.
///
/// The difference matters to whoever reads the log. Running out of bytes is
/// ordinary — it is what a fetch stopped at a page boundary reports when the
/// instruction continues on the next page, and it says the fetch was too short.
/// An invalid encoding says the opposite: the bytes were there and they are not
/// an instruction, which is a guest executing something it should not or a
/// fetch that read the wrong address entirely.
///
/// The decoder has no third complaint. An encoding longer than the architecture
/// allows is reported as an invalid one, so [`Undecodable::Overlong`] comes
/// from the length check in [`crate::plan::after`] rather than from here.
const fn reason(error: DecoderError) -> Undecodable {
    match error {
        DecoderError::NoMoreBytes => Undecodable::Incomplete,
        // `None` cannot reach here — it is checked for before this is called —
        // and `InvalidInstruction` is the remaining case the decoder defines. The
        // catch-all is for a complaint a later version of the decoder might add,
        // which is by definition a decode that did not succeed.
        _ => Undecodable::Invalid,
    }
}

/// How wide the instruction's operands and addresses default to.
///
/// The mode alone does not answer this. A long-mode guest running compatibility
/// code has a code segment that says 32-bit or 16-bit, and decoding its
/// instructions as 64-bit would read a REX prefix out of an opcode.
fn bitness(addressing: &Addressing) -> u32 {
    if addressing.long_mode() {
        64
    } else if addressing.default_size() {
        32
    } else {
        16
    }
}

/// Fetches one required code byte with its segment and paging semantics.
fn fetch(
    cpu: &impl Cpu,
    guest: &impl Guest,
    index: u64,
    into: &mut [u8],
) -> Result<(), EmulateError> {
    let addressing = guest.addressing();
    let offset = cpu.save().rip.wrapping_add(index);
    let linear = crate::operand::base(addressing, Segment::Cs).wrapping_add(offset);
    let linear = if addressing.long_mode() {
        linear
    } else {
        linear & u64::from(u32::MAX)
    };
    crate::segment::check(
        cpu.save(),
        Segment::Cs,
        offset,
        linear,
        crate::Width::Byte,
        Access::Execute,
    )
    .map_err(EmulateError::Fault)?;
    if !addressing.canonical(linear) {
        return Err(EmulateError::Fault(crate::Fault::protection()));
    }
    guest.fetch(linear, into)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use iced_x86::{Code, DecoderError, Register};

    use super::{instruction, reason, warm};
    use crate::{
        EmulateError, Undecodable,
        machine::{
            Cpu,
            tests::{Machine, Memory},
        },
    };

    /// `mov rax, [rdx]` — seven bytes with a REX prefix, so that decoding it in
    /// the wrong mode produces something visibly different rather than nothing.
    const MOV_RAX_MEM: [u8; 3] = [0x48, 0x8B, 0x02];

    #[test]
    fn the_decoder_reads_its_own_sample_before_a_guest_exists() {
        assert_eq!(warm().expect("the crate's own encoding must decode"), 4);
    }

    #[test]
    fn an_instruction_comes_out_of_the_control_block_when_the_processor_left_it_there() {
        let machine = Machine::long_mode().at(0x1000).with_fetched(&MOV_RAX_MEM);
        // Deliberately no guest memory described at all: if this read the guest
        // rather than the control block, it would fail to translate.
        let memory = Memory::new(&machine);
        let decoded = instruction(&machine, &memory).expect("the bytes are in the control block");
        assert_eq!(decoded.code(), Code::Mov_r64_rm64);
        assert_eq!(decoded.op0_register(), Register::RAX);
        assert_eq!(decoded.len(), MOV_RAX_MEM.len());
    }

    #[test]
    fn an_instruction_comes_out_of_the_guest_when_it_did_not() {
        let machine = Machine::long_mode().at(0x1000);
        let mut memory = Memory::new(&machine);
        memory.fill(0x1000, &MOV_RAX_MEM);
        let decoded = instruction(&machine, &memory).expect("the bytes are in the guest");
        assert_eq!(decoded.code(), Code::Mov_r64_rm64);
    }

    #[test]
    fn the_code_segment_base_is_added_to_the_pointer_outside_long_mode() {
        let mut machine = Machine::protected().at(0x1000);
        machine.save_mut().cs.base = 0x2_0000;
        let mut memory = Memory::new(&machine);
        // The instruction is at CS.base + RIP rather than at RIP.
        memory.fill(0x2_1000, &[0x8B, 0x02]);
        let decoded = instruction(&machine, &memory).expect("the fetch must add the base");
        assert_eq!(decoded.code(), Code::Mov_r32_rm32);
    }

    #[test]
    fn a_fetch_stops_at_the_end_of_a_page_and_carries_on_if_it_can() {
        let machine = Machine::long_mode().at(0xFFE);
        let mut memory = Memory::new(&machine);
        // Two bytes on one page and one on the next: an instruction that really
        // does straddle the boundary.
        memory.fill(0xFFE, &MOV_RAX_MEM);
        let decoded = instruction(&machine, &memory).expect("both pages are described");
        assert_eq!(decoded.code(), Code::Mov_r64_rm64);
        assert_eq!(decoded.len(), 3);
    }

    #[test]
    fn an_instruction_at_a_page_end_decodes_without_the_next_page() {
        // One byte is a whole instruction, so the unreadable next page must not
        // stop it — which is why the fetch reports what it got.
        let machine = Machine::long_mode().at(0xFFF);
        let mut memory = Memory::new(&machine);
        memory.map(0);
        memory.fill(0xFFF, &[0x90]);
        let decoded = instruction(&machine, &memory).expect("a one-byte instruction fits");
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded.code(), Code::Nopd);
        assert_eq!(memory.fetches(), [0xFFF]);
    }

    #[test]
    fn a_required_instruction_byte_keeps_its_page_fault() {
        let machine = Machine::long_mode().at(0xFFF);
        let mut memory = Memory::new(&machine);
        memory.map(0);
        // A REX prefix at the last byte of the page, with the next page absent:
        // the instruction continues where nothing can be read.
        memory.fill(0xFFF, &[0x48]);
        let error = instruction(&machine, &memory).expect_err("the next byte faults");
        assert_eq!(error.guest_fault(), Some(crate::Fault::page(0x1000, 0)));
        assert_eq!(memory.fetches(), [0xFFF, 0x1000]);
    }

    #[test]
    fn bytes_that_are_not_an_instruction_are_reported_as_invalid_rather_than_short() {
        // The distinction the old code lost. This is not a fetch that was too
        // short — there are bytes and they were read — it is a guest executing
        // something that is not an instruction, which a log has to be able to
        // tell apart from an instruction continuing onto an absent page.
        let machine = Machine::long_mode()
            .at(0x1000)
            .with_fetched(&[0xFF, 0xFF, 0xFF]);
        let memory = Memory::new(&machine);
        let error = instruction(&machine, &memory).expect_err("not an encoding");
        assert!(
            matches!(
                error,
                EmulateError::Undecodable {
                    reason: Undecodable::Invalid,
                    ..
                }
            ),
            "an unencodable byte string is invalid, not incomplete: {error:?}"
        );
    }

    #[test]
    fn a_deliberately_undefined_instruction_decodes_as_itself() {
        // `UD2` is a valid encoding of an invalid instruction, which is not a
        // decode failure: the decoder's job is to say what the bytes are, and
        // refusing to perform it belongs to the accepted-code table instead.
        let machine = Machine::long_mode().at(0x1000).with_fetched(&[0x0F, 0x0B]);
        let memory = Memory::new(&machine);
        let decoded = instruction(&machine, &memory).expect("UD2 is a valid encoding");
        assert_eq!(decoded.code(), Code::Ud2);
        assert_eq!(
            crate::mov::form(decoded.code()),
            None,
            "it is still not a move"
        );
    }

    #[test]
    fn a_guest_whose_instruction_page_is_absent_reports_a_memory_failure() {
        let machine = Machine::long_mode().at(0x1000);
        let memory = Memory::new(&machine);
        let error = instruction(&machine, &memory).expect_err("nothing is described");
        assert!(
            matches!(error, EmulateError::Memory(_)),
            "an unreadable instruction page is a memory failure: {error:?}"
        );
    }

    #[test]
    fn each_decoder_complaint_keeps_its_own_identity() {
        assert_eq!(reason(DecoderError::NoMoreBytes), Undecodable::Incomplete);
        assert_eq!(
            reason(DecoderError::InvalidInstruction),
            Undecodable::Invalid
        );
    }

    #[test]
    fn each_mode_decodes_at_its_own_width() {
        // The same two bytes are a 32-bit move in protected mode and a 16-bit one
        // in real mode, which is why the mode is read from the code segment
        // rather than assumed.
        let protected = Machine::protected().at(0x100).with_fetched(&[0x8B, 0x02]);
        let decoded = instruction(&protected, &Memory::new(&protected)).expect("protected");
        assert_eq!(decoded.code(), Code::Mov_r32_rm32);

        let real = Machine::real().at(0x100).with_fetched(&[0x8B, 0x02]);
        let decoded = instruction(&real, &Memory::new(&real)).expect("real");
        assert_eq!(decoded.code(), Code::Mov_r16_rm16);

        let long = Machine::long_mode().at(0x100).with_fetched(&MOV_RAX_MEM);
        let decoded = instruction(&long, &Memory::new(&long)).expect("long");
        assert_eq!(decoded.code(), Code::Mov_r64_rm64);
    }

    #[test]
    fn inactive_long_mode_decodes_legacy_opcodes_and_keeps_the_code_base() {
        for (machine, expected) in [
            (Machine::real(), Code::Inc_r16),
            (Machine::protected(), Code::Inc_r32),
        ] {
            let mut machine = machine.at(0x1000);
            machine.save_mut().cs.attributes = machine.save().cs.attributes.with_long(true);
            machine.save_mut().cs.base = 0x2000;
            let mut memory = Memory::new(&machine);
            memory.fill(0x1000, &[0x90]);
            // 40 is INC outside 64-bit code, rather than a REX prefix.
            memory.fill(0x3000, &[0x40]);
            let decoded = instruction(&machine, &memory).expect("legacy opcode at CS:RIP");
            assert_eq!(decoded.code(), expected);
            assert_eq!(decoded.len(), 1);
            assert_eq!(memory.fetches(), [0x3000]);
        }
    }
    #[test]
    fn a_saved_nonzero_code_base_is_ignored_in_sixty_four_bit_code() {
        let mut machine = Machine::long_mode().at(0x1000);
        machine.save_mut().cs.base = 0x2_0000;
        let mut memory = Memory::new(&machine);
        memory.fill(0x1000, &MOV_RAX_MEM);
        memory.fill(0x2_1000, &[0x90]);
        let decoded = instruction(&machine, &memory).expect("RIP is the linear fetch address");
        assert_eq!(decoded.code(), Code::Mov_r64_rm64);
        assert_eq!(decoded.op0_register(), Register::RAX);
        assert_eq!(decoded.len(), MOV_RAX_MEM.len());
    }

    #[test]
    fn compatibility_code_keeps_its_code_segment_base() {
        let mut machine = Machine::long_mode().at(0x1000);
        machine.save_mut().cs.attributes = svm::SegmentAttributes::new().with_default_size(true);
        machine.save_mut().cs.base = 0x2_0000;
        let mut memory = Memory::new(&machine);
        memory.fill(0x1000, &[0x90]);
        memory.fill(0x2_1000, &[0x8B, 0x02]);
        let decoded = instruction(&machine, &memory).expect("compatibility fetch adds the base");
        assert_eq!(decoded.code(), Code::Mov_r32_rm32);
        assert_eq!(decoded.op0_register(), Register::EAX);
        assert_eq!(decoded.len(), 2);
    }
    #[test]
    fn fallback_fetch_checks_only_required_bytes_at_a_code_segment_end() {
        let mut protected16 = Machine::protected();
        protected16.save_mut().cs.attributes =
            protected16.save().cs.attributes.with_default_size(false);
        let mut compatibility = Machine::long_mode();
        compatibility.save_mut().cs.attributes = compatibility
            .save()
            .cs
            .attributes
            .with_long(false)
            .with_default_size(true);
        for machine in [
            Machine::real(),
            protected16,
            Machine::protected(),
            compatibility,
        ] {
            let mut machine = machine.at(0xFFF);
            machine.save_mut().cs.limit = 0xFFF;
            let mut memory = Memory::new(&machine);
            memory.fill(0xFFF, &[0x90]);
            assert_eq!(
                instruction(&machine, &memory).expect("one byte fits").len(),
                1
            );
            assert_eq!(memory.fetches(), [0xFFF]);

            memory.fill(0xFFF, &[0x66]);
            let error = instruction(&machine, &memory).expect_err("the second byte exceeds CS");
            assert_eq!(error.guest_fault(), Some(crate::Fault::protection()));
            assert_eq!(memory.fetches(), [0xFFF, 0xFFF]);
        }
    }

    #[test]
    fn fallback_fetch_accepts_execute_only_code_without_granting_data_reads() {
        use memory::{Access, Segment};

        let mut compatibility = Machine::long_mode();
        compatibility.save_mut().cs.attributes = compatibility
            .save()
            .cs
            .attributes
            .with_long(false)
            .with_default_size(true);
        for machine in [Machine::protected(), compatibility] {
            let mut machine = machine.at(0x1000);
            machine.save_mut().cs.attributes = machine.save().cs.attributes.with_kind(9);
            let mut memory = Memory::new(&machine);
            memory.fill(0x1000, &[0x90]);
            assert_eq!(
                instruction(&machine, &memory)
                    .expect("execute-only CS")
                    .code(),
                Code::Nopd
            );
            assert_eq!(memory.fetches(), [0x1000]);
            assert_eq!(
                crate::segment::check(
                    machine.save(),
                    Segment::Cs,
                    0x1000,
                    0x1000,
                    crate::Width::Byte,
                    Access::Read
                ),
                Err(crate::Fault::protection())
            );
        }
    }

    #[test]
    fn required_second_page_execute_faults_keep_the_fetch_code_and_address() {
        use x86_64::registers::model_specific::EferFlags;

        for present in [false, true] {
            let mut machine = Machine::long_mode().at(0xFFF);
            machine.save_mut().efer |= EferFlags::NO_EXECUTE_ENABLE.bits();
            machine.save_mut().cpl = 3;
            let mut memory = Memory::new(&machine);
            memory.fill(0xFFF, &[0x48]);
            if present {
                memory.fill(0x1000, &[0x8B, 0x07]);
                memory.no_execute(0x1000);
            }
            let error = instruction(&machine, &memory).expect_err("required fetch faults");
            assert_eq!(
                error.guest_fault(),
                Some(crate::Fault::page(0x1000, if present { 21 } else { 20 }))
            );
            assert_eq!(memory.fetches(), [0xFFF, 0x1000]);
            assert_eq!(machine.save().rip, 0xFFF);
            assert_eq!(machine.save().rax, 0);
        }
    }

    #[test]
    fn fallback_fetch_applies_legacy_linear_base_wrapping() {
        let mut machine = Machine::protected().at(0xFFF);
        machine.save_mut().cs.base = 0xFFFF_F000;
        let mut memory = Memory::new(&machine);
        memory.fill(0xFFFF_FFFF, &[0x66]);
        memory.fill(0, &[0x90]);
        assert_eq!(
            instruction(&machine, &memory)
                .expect("wrapped linear sum")
                .len(),
            2
        );
        assert_eq!(memory.fetches(), [0xFFFF_FFFF, 0]);
    }

    #[test]
    fn a_required_noncanonical_code_byte_faults_without_a_memory_read() {
        let machine = Machine::long_mode().at(0x0000_7FFF_FFFF_FFFF);
        let mut memory = Memory::new(&machine);
        memory.fill(0x0000_7FFF_FFFF_FFFF, &[0x48]);
        let error = instruction(&machine, &memory).expect_err("canonical boundary");
        assert_eq!(error.guest_fault(), Some(crate::Fault::protection()));
        assert_eq!(memory.fetches(), [0x0000_7FFF_FFFF_FFFF]);
    }

    #[test]
    fn a_complete_invalid_fallback_encoding_stops_before_the_next_byte() {
        let machine = Machine::long_mode().at(0xFFE);
        let mut memory = Memory::new(&machine);
        // FF /7 is invalid once its ModRM byte has been consumed.
        memory.fill(0xFFE, &[0xFF, 0xFF]);
        let error = instruction(&machine, &memory).expect_err("invalid group encoding");
        assert!(matches!(
            error,
            EmulateError::Undecodable {
                reason: Undecodable::Invalid,
                bytes: 2,
                ..
            }
        ));
        assert_eq!(memory.fetches(), [0xFFE, 0xFFF]);
    }
}
