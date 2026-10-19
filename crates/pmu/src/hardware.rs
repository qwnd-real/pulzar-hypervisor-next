//! The machine's own performance-monitoring registers.
//!
//! Reached through a closed set of names rather than by index, because the set
//! is what makes an access sound: every register here exists on a machine whose
//! [`Machine`] reports it, and none of them holds anything the host's own
//! memory safety depends on. A write of a value a register does not take is
//! the one access that can still fault, so a value the guest chose goes
//! through [`probe`] first ([`accepts`]), and only values that register has
//! already taken, or that this crate built from one, are written here.

use x86_64::registers::model_specific::Msr;

use crate::machine::Machine;

/// One of the registers this crate reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Register {
    /// A core counter's event select.
    Select(usize),
    /// A core counter.
    Counter(usize),
    /// Which counters may count at all, where the global registers exist.
    GlobalControl,
    /// Which counters have overflowed, and whether the counters are frozen.
    GlobalStatus,
    /// Clears bits of the global status.
    StatusClear,
    /// Sets bits of the global status, raising nothing for it.
    StatusSet,
    /// The retired-instructions counter.
    Instructions,
    /// The hardware configuration register, whose bit enables the
    /// retired-instructions counter.
    Configuration,
    /// The debug control register, whose bit freezes the counters when one of
    /// them interrupts.
    DebugControl,
}

impl Register {
    /// The register's index, as this machine has it.
    ///
    /// A counter or select names the extended set where the machine has it,
    /// which is the only set the fifth and sixth exist in and the one the
    /// first four alias.
    pub(crate) const fn msr(self, machine: &Machine) -> u32 {
        match self {
            Self::Select(index) if machine.extended() => EXTENDED_SELECT + 2 * offset(index),
            Self::Counter(index) if machine.extended() => EXTENDED_SELECT + 2 * offset(index) + 1,
            Self::Select(index) => LEGACY_SELECT + offset(index),
            Self::Counter(index) => LEGACY_COUNTER + offset(index),
            Self::GlobalControl => GLOBAL_CONTROL,
            Self::GlobalStatus => GLOBAL_STATUS,
            Self::StatusClear => GLOBAL_STATUS_CLEAR,
            Self::StatusSet => GLOBAL_STATUS_SET,
            Self::Instructions => INSTRUCTIONS,
            Self::Configuration => HARDWARE_CONFIGURATION,
            Self::DebugControl => DEBUG_CONTROL,
        }
    }
}

/// A counter's index as a distance between register indices.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a counter index is below six, which every register index width holds"
)]
const fn offset(index: usize) -> u32 {
    index as u32
}

/// What the register holds.
pub(crate) fn read(machine: &Machine, register: Register) -> u64 {
    // SAFETY: every register of the set exists where `machine` says the
    // facility it belongs to does, which is the only way a caller reaches one,
    // and reading any of them has no effect on anything.
    unsafe { Msr::new(register.msr(machine)).read() }
}

/// Writes the register.
///
/// `value` is one the register has taken before or one built from such a
/// value by changing only bits the architecture defines in it.
pub(crate) fn write(machine: &Machine, register: Register, value: u64) {
    let mut msr = Msr::new(register.msr(machine));
    // SAFETY: as in `read` for the register's existence. What is written
    // changes how the counters count and nothing else: none of these registers
    // reaches memory, translation or control flow, and the one bit of the
    // configuration register written here enables a counter.
    unsafe { msr.write(value) };
}

/// Whether the register takes `value`, which is then what it holds.
///
/// The machine is the only authority on which bits of a select its
/// implementation reserves, so a value the guest chose is tried on the real
/// register rather than judged here.
pub(crate) fn accepts(machine: &Machine, register: Register, value: u64) -> bool {
    probe::write(register.msr(machine), value).is_ok()
}

/// The first legacy event select.
pub(crate) const LEGACY_SELECT: u32 = 0xC001_0000;

/// The first legacy counter.
const LEGACY_COUNTER: u32 = 0xC001_0004;

/// The first extended event select, each followed by its counter.
pub(crate) const EXTENDED_SELECT: u32 = 0xC001_0200;

/// The global status register.
const GLOBAL_STATUS: u32 = 0xC000_0300;

/// The global control register.
pub(crate) const GLOBAL_CONTROL: u32 = 0xC000_0301;

/// The global status register's clearing half.
const GLOBAL_STATUS_CLEAR: u32 = 0xC000_0302;

/// The global status register's setting half.
const GLOBAL_STATUS_SET: u32 = 0xC000_0303;

/// The retired-instructions counter.
const INSTRUCTIONS: u32 = 0xC000_00E9;

/// The hardware configuration register.
pub(crate) const HARDWARE_CONFIGURATION: u32 = 0xC001_0015;

/// The debug control register.
const DEBUG_CONTROL: u32 = 0x1D9;
