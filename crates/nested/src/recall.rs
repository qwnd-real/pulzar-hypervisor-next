//! The guest's answers to its guest's `CPUID`, remembered.
//!
//! A hypervisor intercepts its guests' `CPUID` — every one does — and here
//! each such exit is three trips through the processor's world switch rather
//! than the one it is on a machine of the guest's own: out of the guest's
//! guest, into the guest and out again at its `VMRUN`, and back into its
//! guest. What the guest answers is a function of the question and of a
//! little of the asking guest's state, so each slot keeps the last few answers
//! its guest's guest was given and asks the guest only what it has not
//! answered already.
//!
//! # Learning an answer
//!
//! An answer is what the guest's guest holds when the guest next enters it
//! after a `CPUID` that went to the guest — past the instruction, with nothing
//! injected, which only completing the instruction leaves it: the four
//! registers then are what the guest's guest is told, whatever the guest did
//! to put them there. A guest that resumes its guest anywhere else, or raises
//! anything in it on the way in, answered something other than the question,
//! and nothing is learned.
//!
//! With the hypervisor interface enabled, its nesting indicator, depth and
//! relaxed-timing recommendation are removed from that completed answer before
//! the guest's guest resumes. The same answer is remembered, so a cached reply
//! reports the same view.
//!
//! # What an answer depends on
//!
//! Beside its leaf and subleaf, an answer may follow the state of the guest's
//! guest that asked, as the processor's own answers do:
//!
//! - whether it asked at privilege level zero, where a guest refuses the
//!   instruction to anything else;
//! - `CR4.OSXSAVE`, which the standard feature leaf reports;
//! - `CR4.PKE`, which the structured extended feature leaf reports;
//! - `XCR0`, and with it `IA32_XSS`, whose enabled components the extended
//!   state leaf's sizes are of;
//! - `IA32_APIC_BASE`, whose enable bit the standard feature leaf reports.
//!
//! All but the last are part of the question, read as it is asked, so an
//! answer is given again only to the state it was given to. The last is never
//! read: this hypervisor intercepts every access to the register, so a write
//! of it by the guest's guest is seen, and makes the slot forget every answer.
//! So does a write of the hardware configuration register, which refuses
//! `CPUID` to anything but privilege level zero, and of the registers that
//! override what the feature leaves report — wherever the guest intercepts
//! those writes, which is the only way they can change what the guest
//! answers.
//!
//! An extended state question asked where `XCR0` cannot be read — the host
//! has not enabled the instructions that read it — is never remembered.
//!
//! # Whose answers
//!
//! A slot keeps answers for the guest's guest it runs. A guest may reuse a
//! block for another guest, so a slot whose block names another address space
//! identifier or other nested tables of the guest's forgets them too.

use core::ops::RangeInclusive;

use processor::CpuidResult;
use svm::{ControlArea, ExitCode, permissions::MsrAccess};
use vcpu::{AuxiliarySlot, Vcpu};
use x86_64::registers::{
    control::{Cr4, Cr4Flags},
    xcontrol::XCr0,
};

use crate::Nested;

/// How many answers a slot keeps: enough for the handful of leaves software
/// asks over and over, in a few hundred bytes.
const ENTRIES: usize = 8;

/// The answers the guest gave its guest in one slot.
#[derive(Clone, Copy, Debug)]
pub struct Answers {
    entries: [Option<Entry>; ENTRIES],
    /// The entry the next answer learned replaces, where its question is new.
    next: usize,
    /// The guest's guest the answers are of.
    owner: Option<Owner>,
    /// The question that went to the guest, while the guest has not entered
    /// its guest again since.
    asked: Option<Asked>,
}

/// A `CPUID` of the guest's guest, with everything its answer may depend on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Question {
    leaf: u32,
    subleaf: u32,
    /// The state the leaf reports, or zero for a leaf that reports none.
    state: u64,
    /// Whether it was asked at privilege level zero.
    privileged: bool,
}

/// One remembered answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    question: Question,
    answer: CpuidResult,
}

/// Which guest's guest a slot's answers are of, as its block names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Owner {
    asid: u32,
    /// The guest's nested tables for it, or zero where it runs without.
    nested_cr3: u64,
}

/// A question that went to the guest, and where its guest resumes once the
/// guest has answered it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Asked {
    question: Question,
    next_rip: u64,
}

impl Answers {
    /// No answers, of no guest's guest.
    pub const EMPTY: Self = Self {
        entries: [None; ENTRIES],
        next: 0,
        owner: None,
        asked: None,
    };

    /// The answer remembered for `question`, if there is one.
    #[must_use]
    pub fn recall(&self, question: &Question) -> Option<CpuidResult> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.question == *question)
            .map(|entry| entry.answer)
    }

    /// Records that `question` went to the guest, its guest resuming at
    /// `next_rip` once it is answered.
    pub const fn ask(&mut self, question: Question, next_rip: u64) {
        self.asked = Some(Asked { question, next_rip });
    }

    /// Takes in the guest's entry of the guest's guest whose block names
    /// `owner`, resuming at `rip` with `answer` in its registers, and having
    /// an event injected where `injected` says so: the answer to the question
    /// asked last, where the entry completes it. Returns the answer to give
    /// that guest's guest, with nesting and relaxed timing removed where the
    /// interface is enabled.
    fn entered(
        &mut self,
        owner: Owner,
        rip: u64,
        injected: bool,
        answer: CpuidResult,
    ) -> Option<CpuidResult> {
        let asked = self.asked.take();
        if self.owner != Some(owner) {
            self.forget();
            self.owner = Some(owner);
            return None;
        }
        let asked = asked.filter(|asked| asked.next_rip == rip && !injected)?;
        let answer = if tlfs::ENABLED {
            tlfs::cpuid::without_nesting(asked.question.leaf(), answer)
        } else {
            answer
        };
        self.learn(asked.question, answer);
        Some(answer)
    }

    /// Remembers `answer` to `question`, in place of an earlier answer to the
    /// same question or of the entry learned longest ago.
    fn learn(&mut self, question: Question, answer: CpuidResult) {
        let at = self
            .entries
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry.question == question))
            .unwrap_or_else(|| {
                let at = self.next;
                self.next = (at + 1) % ENTRIES;
                at
            });
        self.entries[at] = Some(Entry { question, answer });
    }

    /// Forgets every answer, and the question asked last.
    pub const fn forget(&mut self) {
        self.entries = [None; ENTRIES];
        self.next = 0;
        self.asked = None;
    }
}

impl Question {
    /// The leaf asked.
    #[must_use]
    pub const fn leaf(&self) -> u32 {
        self.leaf
    }

    /// The subleaf asked.
    #[must_use]
    pub const fn subleaf(&self) -> u32 {
        self.subleaf
    }

    /// The state of the asking guest the answer depends on, or zero for a
    /// leaf that reports none.
    #[must_use]
    pub const fn state(&self) -> u64 {
        self.state
    }

    /// Whether it was asked at privilege level zero.
    #[must_use]
    pub const fn privileged(&self) -> bool {
        self.privileged
    }

    /// The question of a `CPUID` of `leaf` and `subleaf`, asked at privilege
    /// level `cpl` with `cr4`, the extended state leaf's state read by
    /// `extended` for the subleaf — or `None` where that state cannot be read,
    /// and the question is not to be remembered.
    fn new(
        leaf: u32,
        subleaf: u32,
        cpl: u8,
        cr4: u64,
        extended: impl FnOnce(u32) -> Option<u64>,
    ) -> Option<Self> {
        let state = match (leaf, subleaf) {
            (STANDARD_FEATURES, _) => cr4 & Cr4Flags::OSXSAVE.bits(),
            (STRUCTURED_EXTENDED_FEATURES, 0) => cr4 & Cr4Flags::PROTECTION_KEY_USER.bits(),
            (EXTENDED_STATE, EXTENDED_STATE_INFO | EXTENDED_STATE_INSTRUCTIONS) => {
                extended(subleaf)?
            }
            _ => 0,
        };
        Some(Self {
            leaf,
            subleaf,
            state,
            privileged: cpl == 0,
        })
    }

    /// The question of the `CPUID` the guest's guest `vcpu` runs exited on, or
    /// `None` where it is not to be remembered.
    fn asked(vcpu: &Vcpu) -> Option<Self> {
        let save = vcpu.save();
        Self::new(
            low(save.rax),
            low(vcpu.registers().rcx),
            save.cpl,
            save.cr4,
            extended_state,
        )
    }
}

impl Nested {
    /// The question of the `CPUID` the guest's guest `vcpu` runs exited on, or
    /// `None` where it is not one whose answer is remembered.
    #[must_use]
    pub fn question(&self, vcpu: &Vcpu) -> Option<Question> {
        Question::asked(vcpu)
    }

    /// What the guest answered before to the `CPUID` its guest in `slot` exited
    /// on, where it has and nothing since could have changed the answer.
    pub(crate) fn recalled(&self, vcpu: &Vcpu, slot: AuxiliarySlot) -> Option<CpuidResult> {
        let question = Question::asked(vcpu)?;
        self.slots.slot(slot).answers().recall(&question)
    }

    /// Records that the `CPUID` the guest's guest in `slot` exited on goes to
    /// the guest, whose answer is learned when it next enters its guest.
    pub(crate) fn ask(&mut self, vcpu: &Vcpu, slot: AuxiliarySlot) {
        let next_rip = vcpu.control().next_rip;
        // Without the address after the instruction, nothing says where an
        // entry that completes it resumes.
        if next_rip == 0 {
            return;
        }
        if let Some(question) = Question::asked(vcpu) {
            self.slots
                .slot_mut(slot)
                .answers_mut()
                .ask(question, next_rip);
        }
    }

    /// Takes in the guest's entry of its guest in `slot` with `control`, the
    /// selected block loaded with that guest's registers: learns the answer to
    /// the question that went to the guest, where the entry completes it,
    /// and gives both the live and cached answer the same nesting and timing
    /// view. Answers whether the entry completed the instruction.
    pub(crate) fn learn(
        &mut self,
        vcpu: &mut Vcpu,
        slot: AuxiliarySlot,
        control: &ControlArea,
    ) -> bool {
        let owner = Owner {
            asid: control.asid,
            nested_cr3: if control.nested_paging.enabled() {
                control.nested_cr3
            } else {
                0
            },
        };
        let save = vcpu.save();
        let registers = vcpu.registers();
        let answer = CpuidResult {
            eax: low(save.rax),
            ebx: low(registers.rbx),
            ecx: low(registers.rcx),
            edx: low(registers.rdx),
        };
        let Some(reported) = self.slots.slot_mut(slot).answers_mut().entered(
            owner,
            save.rip,
            control.event_injection.valid(),
            answer,
        ) else {
            return false;
        };
        if reported.eax != answer.eax {
            vcpu.save_mut().rax = u64::from(reported.eax);
        }
        true
    }

    /// Forgets every answer the guest gave its guest in `slot`, where that
    /// guest exited on a write of a register that can change them.
    pub fn forget_written(&mut self, vcpu: &Vcpu, slot: AuxiliarySlot) {
        let control = vcpu.control();
        if control.exit_code == ExitCode::MSR
            && MsrAccess::from_exit_info(control.exit_info_1) == MsrAccess::Write
            && forgets(low(vcpu.registers().rcx))
        {
            self.slots.slot_mut(slot).answers_mut().forget();
        }
    }
}

/// What the extended state leaf's `subleaf` reports the sizes of, as the
/// guest's guest that exited has it — or `None` where `XCR0` cannot be read.
///
/// Neither register is swapped by an exit, so both are still that guest's.
/// A machine without `IA32_XSS` has no supervisor state to enable.
fn extended_state(subleaf: u32) -> Option<u64> {
    if !Cr4::read().contains(Cr4Flags::OSXSAVE) {
        return None;
    }
    let xcr0 = XCr0::read_raw();
    Some(if subleaf == EXTENDED_STATE_INSTRUCTIONS {
        xcr0 | probe::read(IA32_XSS).unwrap_or(0)
    } else {
        xcr0
    })
}

/// Whether a write of the register `msr` makes a slot forget its answers.
fn forgets(msr: u32) -> bool {
    msr == IA32_APIC_BASE || msr == HWCR || FEATURE_OVERRIDES.contains(&msr)
}

/// The low half of a register, which is the whole of a leaf, a subleaf, a
/// register index and of each register of an answer.
fn low(value: u64) -> u32 {
    let [a, b, c, d, ..] = value.to_le_bytes();
    u32::from_le_bytes([a, b, c, d])
}

/// The standard feature leaf.
const STANDARD_FEATURES: u32 = 0x1;

/// The structured extended feature leaf.
const STRUCTURED_EXTENDED_FEATURES: u32 = 0x7;

/// The extended state enumeration leaf.
const EXTENDED_STATE: u32 = 0xD;

/// Its subleaf with the size of the user state `XCR0` enables.
const EXTENDED_STATE_INFO: u32 = 0;

/// Its subleaf with the size of the state `XCR0` and `IA32_XSS` enable.
const EXTENDED_STATE_INSTRUCTIONS: u32 = 1;

/// The supervisor extended state register.
const IA32_XSS: u32 = 0xDA0;

/// The local interrupt controller's base register.
const IA32_APIC_BASE: u32 = 0x1B;

/// The hardware configuration register.
const HWCR: u32 = 0xC001_0015;

/// The registers that override what the feature leaves report.
const FEATURE_OVERRIDES: RangeInclusive<u32> = 0xC001_1002..=0xC001_1005;

#[cfg(test)]
mod tests {
    //! What is remembered, and when it is given again.

    use processor::CpuidResult;
    use x86_64::registers::control::Cr4Flags;

    use super::{Answers, ENTRIES, Owner, Question};

    const OWNER: Owner = Owner {
        asid: 1,
        nested_cr3: 0x1000,
    };

    const ANSWER: CpuidResult = CpuidResult {
        eax: 1,
        ebx: 2,
        ecx: 3,
        edx: 4,
    };

    const NEXT_RIP: u64 = 0x2002;

    fn question(leaf: u32) -> Question {
        Question::new(leaf, 0, 0, 0, |_| Some(0)).unwrap()
    }

    /// Answers of `OWNER`, with `question` asked and answered.
    fn answered(question: Question) -> Answers {
        let mut answers = Answers::EMPTY;
        assert_eq!(answers.entered(OWNER, 0, false, ANSWER), None);
        answers.ask(question, NEXT_RIP);
        assert_eq!(
            answers.entered(OWNER, NEXT_RIP, false, ANSWER),
            Some(ANSWER)
        );
        answers
    }

    #[test]
    fn an_entry_past_the_instruction_answers_it() {
        let answers = answered(question(0));
        assert_eq!(answers.recall(&question(0)), Some(ANSWER));
        assert_eq!(answers.recall(&question(1)), None);
    }

    #[test]
    fn an_entry_elsewhere_or_injecting_answers_nothing() {
        let mut answers = Answers::EMPTY;
        assert_eq!(answers.entered(OWNER, 0, false, ANSWER), None);
        answers.ask(question(0), NEXT_RIP);
        assert_eq!(answers.entered(OWNER, NEXT_RIP - 2, false, ANSWER), None);
        assert_eq!(answers.recall(&question(0)), None);
        answers.ask(question(0), NEXT_RIP);
        assert_eq!(answers.entered(OWNER, NEXT_RIP, true, ANSWER), None);
        assert_eq!(answers.recall(&question(0)), None);
        // Asked once, entered twice: the second entry answers nothing.
        assert_eq!(answers.entered(OWNER, NEXT_RIP, false, ANSWER), None);
        assert_eq!(answers.recall(&question(0)), None);
    }

    #[test]
    fn another_guests_guest_forgets_every_answer() {
        let mut answers = answered(question(0));
        answers.ask(question(1), NEXT_RIP);
        assert_eq!(
            answers.entered(Owner { asid: 2, ..OWNER }, NEXT_RIP, false, ANSWER),
            None
        );
        assert_eq!(answers.recall(&question(0)), None);
        assert_eq!(answers.recall(&question(1)), None);
    }

    #[test]
    fn the_state_a_leaf_reports_is_part_of_its_question() {
        let osxsave = Cr4Flags::OSXSAVE.bits();
        let pke = Cr4Flags::PROTECTION_KEY_USER.bits();
        let asked = |leaf, subleaf, cpl, cr4| Question::new(leaf, subleaf, cpl, cr4, |_| Some(0));
        assert_ne!(asked(1, 0, 0, 0), asked(1, 0, 0, osxsave));
        assert_eq!(asked(1, 0, 0, pke), asked(1, 0, 0, 0));
        assert_ne!(asked(7, 0, 0, 0), asked(7, 0, 0, pke));
        assert_eq!(asked(7, 1, 0, 0), asked(7, 1, 0, pke));
        assert_eq!(asked(0, 0, 0, 0), asked(0, 0, 0, osxsave | pke));
        assert_ne!(asked(0, 0, 0, 0), asked(0, 0, 3, 0));
        let extended = |subleaf, xcr0| Question::new(0xD, subleaf, 0, 0, |_| xcr0);
        assert_ne!(extended(0, Some(3)), extended(0, Some(7)));
        assert_ne!(extended(1, Some(3)), extended(1, Some(7)));
        assert_eq!(extended(0, None), None);
        assert_eq!(extended(2, None), Question::new(0xD, 2, 0, 0, |_| Some(1)));
    }

    #[test]
    fn a_new_answer_replaces_the_oldest() {
        let mut answers = Answers::EMPTY;
        assert_eq!(answers.entered(OWNER, 0, false, ANSWER), None);
        let entries = u32::try_from(ENTRIES).unwrap();
        for leaf in 0..=entries {
            answers.ask(question(leaf), NEXT_RIP);
            assert_eq!(
                answers.entered(OWNER, NEXT_RIP, false, ANSWER),
                Some(ANSWER)
            );
        }
        assert_eq!(answers.recall(&question(0)), None);
        for leaf in 1..=entries {
            assert_eq!(answers.recall(&question(leaf)), Some(ANSWER));
        }
        // Answered again, a question keeps its one entry.
        let other = CpuidResult { eax: 9, ..ANSWER };
        answers.ask(question(1), NEXT_RIP);
        assert_eq!(answers.entered(OWNER, NEXT_RIP, false, other), Some(other));
        assert_eq!(answers.recall(&question(1)), Some(other));
        assert_eq!(answers.recall(&question(2)), Some(ANSWER));
    }

    #[test]
    fn forgetting_leaves_nothing_to_learn() {
        let mut answers = answered(question(0));
        answers.ask(question(1), NEXT_RIP);
        answers.forget();
        assert_eq!(answers.entered(OWNER, NEXT_RIP, false, ANSWER), None);
        assert_eq!(answers.recall(&question(0)), None);
        assert_eq!(answers.recall(&question(1)), None);
    }

    #[test]
    fn completed_and_cached_answers_have_the_same_nesting_and_timing_view() {
        for (leaf, original, unnested) in [
            (tlfs::cpuid::RECOMMENDATIONS, 0x0094_1D3C, 0x0094_0D1C),
            (tlfs::cpuid::RECOMMENDATIONS, 0x0094_0D3C, 0x0094_0D1C),
            (tlfs::cpuid::HARDWARE, 0x081E_3C0E, 0x081E_000E),
            (tlfs::cpuid::FEATURES, u32::MAX, u32::MAX),
        ] {
            let original = CpuidResult {
                eax: original,
                ..ANSWER
            };
            let expected = CpuidResult {
                eax: if tlfs::ENABLED {
                    unnested
                } else {
                    original.eax
                },
                ..original
            };
            let mut answers = Answers::EMPTY;
            assert_eq!(answers.entered(OWNER, 0, false, original), None);
            answers.ask(question(leaf), NEXT_RIP);
            assert_eq!(
                answers.entered(OWNER, NEXT_RIP, false, original),
                Some(expected)
            );
            assert_eq!(answers.recall(&question(leaf)), Some(expected));
        }
    }
}
