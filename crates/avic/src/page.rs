//! The register page: one processor's controller registers, laid out as the
//! architecture lays out the memory-mapped face.
//!
//! Every register is 32 bits at the start of a sixteen-byte slot, and the
//! offset of that slot is the register's name in both faces — through x2APIC
//! the model-specific register index is derived from it. [`Register`] is that
//! name and [`RegisterPage`] is the storage.
//!
//! # Every word is atomic
//!
//! A page has writers this crate does not control: the processor whose guest it
//! belongs to stores into it while that guest runs, and every other processor's
//! hardware sets request bits in it when its guest sends an interrupt here. So
//! the page is an array of atomic words and nothing ever forms a plain
//! reference into it — not even into the twelve bytes of each slot the
//! architecture reserves, which a guest can store into through the page.

use core::sync::atomic::{AtomicU32, Ordering};

use apic::{REGISTER_STRIDE, VECTOR_WORDS, X2APIC_BASE_MSR};
use paging::{AddressSpace, PagingError};
use x86_64::PhysAddr;

/// How many bytes a register page is.
pub const PAGE_BYTES: usize = 4096;

/// How many register slots a page holds.
const SLOTS: usize = PAGE_BYTES / REGISTER_STRIDE as usize;

/// How many 32-bit words one register slot is.
const SLOT_WORDS: usize = REGISTER_STRIDE as usize / size_of::<u32>();

/// The last model-specific register index x2APIC dedicates to the controller.
///
/// The end of the whole range rather than of the quarter of it that holds
/// registers: an index in the range that names no register still has to be
/// answered, with a fault, by whatever intercepts the range.
pub const X2APIC_LAST_MSR: u32 = 0xBFF;

/// One of the controller's registers, named by its offset in the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Register(u32);

impl Register {
    /// This processor's identifier.
    pub const ID: Self = Self(0x20);
    /// The controller's version, and how many local vector table entries it
    /// reports.
    pub const VERSION: Self = Self(0x30);
    /// Task priority: which interrupt priorities the guest will accept.
    pub const TASK_PRIORITY: Self = Self(0x80);
    /// Arbitration priority. Absent in x2APIC.
    pub const ARBITRATION_PRIORITY: Self = Self(0x90);
    /// The priority the guest is servicing at.
    pub const PROCESSOR_PRIORITY: Self = Self(0xA0);
    /// Written to acknowledge the interrupt being serviced.
    pub const END_OF_INTERRUPT: Self = Self(0xB0);
    /// Remote read. Absent in x2APIC.
    pub const REMOTE_READ: Self = Self(0xC0);
    /// Which logical destinations this processor answers to.
    pub const LOGICAL_DESTINATION: Self = Self(0xD0);
    /// How a logical destination is matched. Absent in x2APIC.
    pub const DESTINATION_FORMAT: Self = Self(0xE0);
    /// Spurious interrupt vector, and the bit that software-enables the
    /// controller.
    pub const SPURIOUS: Self = Self(0xF0);
    /// First of the eight registers saying which vectors are in service.
    pub const IN_SERVICE: Self = Self(0x100);
    /// First of the eight saying which of them arrived level triggered.
    pub const TRIGGER_MODE: Self = Self(0x180);
    /// First of the eight saying which vectors are requested.
    pub const INTERRUPT_REQUEST: Self = Self(0x200);
    /// Errors the controller noticed, latched by a write.
    pub const ERROR_STATUS: Self = Self(0x280);
    /// Local vector table entry for corrected machine-check errors.
    pub const LVT_CORRECTED_MACHINE_CHECK: Self = Self(0x2F0);
    /// The low half of the interrupt command, and the whole of it in x2APIC.
    pub const COMMAND_LOW: Self = Self(0x300);
    /// The high half of the interrupt command: the destination. Absent in
    /// x2APIC, where it is the upper half of one wide register.
    pub const COMMAND_HIGH: Self = Self(0x310);
    /// Local vector table entry for the controller's own timer.
    pub const LVT_TIMER: Self = Self(0x320);
    /// Local vector table entry for the thermal sensor.
    pub const LVT_THERMAL: Self = Self(0x330);
    /// Local vector table entry for the performance counters.
    pub const LVT_PERFORMANCE: Self = Self(0x340);
    /// Local vector table entry for the first local interrupt pin.
    pub const LVT_LINT0: Self = Self(0x350);
    /// Local vector table entry for the second local interrupt pin.
    pub const LVT_LINT1: Self = Self(0x360);
    /// Local vector table entry for the controller's own errors.
    pub const LVT_ERROR: Self = Self(0x370);
    /// What the timer counts down from.
    pub const TIMER_INITIAL_COUNT: Self = Self(0x380);
    /// What the timer has left.
    pub const TIMER_CURRENT_COUNT: Self = Self(0x390);
    /// How far the bus clock is divided before the timer counts it.
    pub const TIMER_DIVIDE: Self = Self(0x3E0);
    /// Sending oneself an interrupt. Exists only in x2APIC.
    pub const SELF_IPI: Self = Self(0x3F0);
    /// First of AMD's extended interrupt local vector table entries.
    pub const EXTENDED_LVT: Self = Self(0x500);

    /// How many extended interrupt local vector table entries the architecture
    /// defines: eight, at 0x500 through 0x570, whatever count a controller's
    /// extended feature register reports. The hardware gives every one of the
    /// eight the same treatment while it drives a controller, so a write to
    /// any of them is completed before the exit on a processor that reports
    /// it, and is never one the guest is still at.
    pub const EXTENDED_LVT_ENTRIES: u32 = 8;

    /// The register a byte offset into the page names, if any.
    ///
    /// Only offsets on a sixteen-byte boundary name anything: the other
    /// twelve bytes of a slot are undefined, and an access to them is an
    /// access to a reserved address rather than to part of a register.
    #[must_use]
    pub const fn at(offset: u64) -> Option<Self> {
        if offset >= PAGE_BYTES as u64 || !offset.is_multiple_of(REGISTER_STRIDE as u64) {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the offset was just bounded by the size of the page"
        )]
        Some(Self(offset as u32))
    }

    /// The register a model-specific register index names, if any.
    ///
    /// Bounded by the page as well as by the range x2APIC reserves: the
    /// indices whose derived offset is past the end of the page name nothing.
    #[must_use]
    pub const fn from_msr(index: u32) -> Option<Self> {
        if index < X2APIC_BASE_MSR || index > X2APIC_LAST_MSR {
            return None;
        }
        Self::at((index - X2APIC_BASE_MSR) as u64 * REGISTER_STRIDE as u64)
    }

    /// The model-specific register index x2APIC reaches this register by.
    #[must_use]
    pub const fn msr(self) -> u32 {
        X2APIC_BASE_MSR + self.0 / REGISTER_STRIDE
    }

    /// Its offset in the page.
    #[must_use]
    pub const fn offset(self) -> u32 {
        self.0
    }

    /// Which bank of one-bit-per-vector registers this is in, and which of its
    /// eight slots, if it is in one at all.
    #[must_use]
    pub const fn bank(self) -> Option<(Bank, usize)> {
        let banks = [Bank::InService, Bank::TriggerMode, Bank::InterruptRequest];
        let mut index = 0;
        while index < banks.len() {
            let bank = banks[index];
            let first = bank.first().0;
            if self.0 >= first {
                let slot = ((self.0 - first) / REGISTER_STRIDE) as usize;
                if slot < VECTOR_WORDS {
                    return Some((bank, slot));
                }
            }
            index += 1;
        }
        None
    }

    /// Whether this is one of AMD's extended interrupt local vector table
    /// entries, which reset to masked rather than to zero.
    #[must_use]
    pub const fn is_extended_lvt(self) -> bool {
        self.0 >= Self::EXTENDED_LVT.0
            && self.0 < Self::EXTENDED_LVT.0 + Self::EXTENDED_LVT_ENTRIES * REGISTER_STRIDE
    }

    /// Which slot of the page this register is.
    const fn slot(self) -> usize {
        (self.0 / REGISTER_STRIDE) as usize
    }
}

/// One of the three registers that give every vector a bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bank {
    /// Accepted and not yet acknowledged.
    InService,
    /// Which of those arrived level triggered.
    TriggerMode,
    /// Delivered and not yet accepted.
    InterruptRequest,
}

impl Bank {
    /// The register the bank's first slot is.
    #[must_use]
    pub const fn first(self) -> Register {
        match self {
            Self::InService => Register::IN_SERVICE,
            Self::TriggerMode => Register::TRIGGER_MODE,
            Self::InterruptRequest => Register::INTERRUPT_REQUEST,
        }
    }
}

/// One sixteen-byte register slot: the register's word, and the three the
/// architecture reserves after it.
#[derive(Debug)]
#[repr(C, align(16))]
pub struct Slot([AtomicU32; SLOT_WORDS]);

impl Slot {
    /// A slot holding zero.
    const fn new() -> Self {
        Self([const { AtomicU32::new(0) }; SLOT_WORDS])
    }

    /// The register's word.
    #[must_use]
    pub const fn word(&self) -> &AtomicU32 {
        &self.0[0]
    }
}

/// One processor's register page.
///
/// The storage of every register the hardware moves on its own — the three
/// banks, the task priority, the interrupt command and the processor priority —
/// and the copy the hardware serves of every other one.
#[derive(Debug)]
#[repr(C, align(4096))]
pub struct RegisterPage([Slot; SLOTS]);

impl RegisterPage {
    /// A page holding zero everywhere.
    ///
    /// Not the reset state: the extended local vector table entries reset to
    /// masked, and [`RegisterPage::reset_extended`] is what puts them there.
    #[must_use]
    pub const fn new() -> Self {
        Self([const { Slot::new() }; SLOTS])
    }

    /// Allocates a page out of the reserved chunk, puts the registers the
    /// controller model does not keep at their reset value, and answers with it
    /// and where it is.
    ///
    /// The page is never released: the hardware reads it by physical address
    /// for as long as the machine runs.
    ///
    /// # Errors
    ///
    /// [`PagingError`] if the chunk has no frame left or the window does not
    /// reach the one it handed out.
    pub fn allocate(space: &mut AddressSpace) -> Result<(&'static Self, PhysAddr), PagingError> {
        let frame = space.frames().allocate(0)?.start_address();
        let pointer = space.direct_map().ptr::<Self>(frame)?;
        // SAFETY: the frame was just allocated out of the reserved chunk for this
        // page alone and is never released, so it is RAM that lives as long as
        // the machine; the allocator zeroed it, and all zeroes is a valid page
        // of atomic words; the window maps it for the machine's life; and every
        // access to it from here on, the hardware's included, is an aligned
        // atomic word access, which is the only kind a `RegisterPage` allows.
        let page: &'static Self = unsafe { pointer.as_ref() };
        page.reset_extended();
        Ok((page, frame))
    }

    /// The word of `register`.
    #[must_use]
    pub const fn register(&self, register: Register) -> &AtomicU32 {
        self.0[register.slot()].word()
    }

    /// The eight slots of `bank`.
    #[must_use]
    pub fn bank(&self, bank: Bank) -> &[Slot; VECTOR_WORDS] {
        let (banks, _) = self.0.as_chunks::<VECTOR_WORDS>();
        &banks[bank.first().slot() / VECTOR_WORDS]
    }

    /// Puts the extended local vector table entries at their reset value,
    /// which is masked.
    ///
    /// The controller model offers no extended space, so nothing else writes
    /// these: they are what a guest reads through the page on a processor that
    /// serves those reads out of it.
    pub fn reset_extended(&self) {
        for entry in 0..Register::EXTENDED_LVT_ENTRIES {
            let register = Register(Register::EXTENDED_LVT.0 + entry * REGISTER_STRIDE);
            self.restore(register);
        }
    }

    /// Puts a register the controller model does not keep back at its reset
    /// value: masked for an extended local vector table entry, zero for
    /// anything else.
    ///
    /// For a write the hardware stored into a slot that holds no register of
    /// the model's, which the page must not go on answering with.
    pub fn restore(&self, register: Register) {
        let reset = if register.is_extended_lvt() {
            MASKED_ENTRY
        } else {
            0
        };
        self.register(register).store(reset, Ordering::Release);
    }

    /// Copies the page into `into`, a word at a time.
    ///
    /// A snapshot rather than an instant: other processors' hardware may be
    /// setting request bits while this runs.
    pub fn copy_into(&self, into: &mut [u8; PAGE_BYTES]) {
        let (bytes, _) = into.as_chunks_mut::<{ size_of::<u32>() }>();
        let words = self.0.iter().flat_map(|slot| slot.0.iter());
        for (out, word) in bytes.iter_mut().zip(words) {
            *out = word.load(Ordering::Relaxed).to_le_bytes();
        }
    }
}

impl Default for RegisterPage {
    fn default() -> Self {
        Self::new()
    }
}

/// A local vector table entry with only its mask bit set, which is what every
/// entry resets to.
pub const MASKED_ENTRY: u32 = 1 << 16;

const _: () = assert!(
    size_of::<RegisterPage>() == PAGE_BYTES && align_of::<RegisterPage>() == PAGE_BYTES,
    "a register page is exactly one aligned frame",
);

#[cfg(test)]
mod tests {
    //! The layout is the architecture's and a wrong number here is a register
    //! read out of another one's slot, so every boundary is asserted.

    use alloc::boxed::Box;
    use core::sync::atomic::Ordering;

    use apic::{REGISTER_STRIDE, X2APIC_BASE_MSR};

    use super::{Bank, MASKED_ENTRY, PAGE_BYTES, Register, RegisterPage, X2APIC_LAST_MSR};

    #[test]
    fn a_bank_is_eight_consecutive_registers_and_stops_below_the_next() {
        for (bank, first) in [
            (Bank::InService, 0x100_u64),
            (Bank::TriggerMode, 0x180),
            (Bank::InterruptRequest, 0x200),
        ] {
            for (slot, offset) in (first..first + 0x80).step_by(0x10).enumerate() {
                let register = Register::at(offset).expect("a bank sits inside the page");
                assert_eq!(register.bank(), Some((bank, slot)), "{offset:#x}");
            }
        }
        assert_eq!(Register::ERROR_STATUS.bank(), None);
        assert_eq!(Register::SPURIOUS.bank(), None);
    }

    #[test]
    fn a_banks_slots_are_the_words_at_its_offsets() {
        // The bank view and the register view must be the same memory, or a
        // request bit the hardware sets is one the model never reads.
        let page = Box::new(RegisterPage::new());
        for bank in [Bank::InService, Bank::TriggerMode, Bank::InterruptRequest] {
            let offsets = (bank.first().offset()..).step_by(0x10);
            for (slot, offset) in page.bank(bank).iter().zip(offsets) {
                let register = Register::at(u64::from(offset)).expect("inside the page");
                slot.word().store(0xA5A5_0000 | offset, Ordering::Relaxed);
                assert_eq!(
                    page.register(register).load(Ordering::Relaxed),
                    0xA5A5_0000 | offset
                );
            }
        }
    }

    #[test]
    fn an_index_and_an_offset_name_the_same_register() {
        for index in X2APIC_BASE_MSR..=X2APIC_LAST_MSR {
            let offset = u64::from(index - X2APIC_BASE_MSR) * u64::from(REGISTER_STRIDE);
            assert_eq!(
                Register::from_msr(index),
                Register::at(offset),
                "{index:#x}"
            );
        }
        assert_eq!(Register::from_msr(X2APIC_BASE_MSR - 1), None);
        assert_eq!(Register::from_msr(X2APIC_LAST_MSR + 1), None);
        assert_eq!(Register::from_msr(0x900), None);
        assert_eq!(Register::from_msr(0x83F), Some(Register::SELF_IPI));
        assert_eq!(Register::COMMAND_LOW.msr(), 0x830);
        assert_eq!(Register::TASK_PRIORITY.msr(), 0x808);
    }

    #[test]
    fn only_an_offset_on_a_boundary_inside_the_page_names_a_register() {
        assert_eq!(Register::at(0x20), Some(Register::ID));
        assert_eq!(Register::at(0x24), None);
        assert_eq!(Register::at(0xFFC), None);
        assert_eq!(Register::at(PAGE_BYTES as u64), None);
        assert!(Register::at(PAGE_BYTES as u64 - u64::from(REGISTER_STRIDE)).is_some());
    }

    #[test]
    fn the_extended_entries_reset_to_masked_and_nothing_else_does() {
        let page = Box::new(RegisterPage::new());
        page.reset_extended();
        for offset in (0..PAGE_BYTES as u64).step_by(0x10) {
            let register = Register::at(offset).expect("inside the page");
            let expected = if (0x500..0x580).contains(&offset) {
                MASKED_ENTRY
            } else {
                0
            };
            assert_eq!(
                page.register(register).load(Ordering::Relaxed),
                expected,
                "{offset:#x}"
            );
        }
    }

    #[test]
    fn restoring_a_slot_undoes_what_was_stored_there() {
        let page = Box::new(RegisterPage::new());
        for register in [Register::at(0x40), Register::at(0x510), Register::at(0x800)] {
            let register = register.expect("inside the page");
            page.register(register)
                .store(0xDEAD_BEEF, Ordering::Relaxed);
            page.restore(register);
            let expected = if register.is_extended_lvt() {
                MASKED_ENTRY
            } else {
                0
            };
            assert_eq!(page.register(register).load(Ordering::Relaxed), expected);
        }
    }

    #[test]
    fn a_copy_is_the_page_in_order() {
        let page = Box::new(RegisterPage::new());
        page.register(Register::ID)
            .store(0x0700_0000, Ordering::Relaxed);
        page.register(Register::TIMER_DIVIDE)
            .store(0x0000_000B, Ordering::Relaxed);
        let mut bytes = [0; PAGE_BYTES];
        page.copy_into(&mut bytes);
        assert_eq!(bytes[0x20..0x24], 0x0700_0000_u32.to_le_bytes());
        assert_eq!(bytes[0x3E0..0x3E4], 0x0000_000B_u32.to_le_bytes());
        assert!(bytes[0x24..0x3E0].iter().all(|byte| *byte == 0));
    }
}
