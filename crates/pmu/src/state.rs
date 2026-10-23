//! One processor's guest's counters.
//!
//! # What the guest sees
//!
//! A machine of its own. Its event selects and global control read back as it
//! wrote them, whatever the machine is actually given for them, and its
//! host-only and guest-only qualifiers divide its own two levels of guest —
//! itself, and the guests it runs — rather than the processor's: to the
//! processor both are guest mode, and nothing this hypervisor runs is either.
//!
//! # What the machine is given
//!
//! Every select reaches the machine qualified to guest mode and to nothing
//! else, so nothing this hypervisor runs is counted. Which level counts is
//! decided at every entry by enabling the counters whose qualifiers choose the
//! level about to run (APM Table 13-4):
//!
//! - neither qualifier: counts at both levels, whether or not the guest has
//!   enabled its virtualization extension;
//! - both: counts at both levels while the extension is enabled, so the machine
//!   counts the guest and its guests alike;
//! - host only: counts the guest and not its guests, while the extension is
//!   enabled;
//! - guest only: counts the guest's guests and not the guest, while the
//!   extension is enabled.
//!
//! A guest that does not intercept these registers for its own guest shares
//! them with it, so the guest's guest writes the same selects.
//!
//! # Where the counters are
//!
//! In one of two places at a time, and moved only when an entry needs the
//! other:
//!
//! - **The registers.** The machine's own selects hold the guest's, and the
//!   counters and the global status are the guest's as they stand, which is
//!   what lets the guest read them, and `RDPMC` them, without an exit. The
//!   level is chosen through the global control where the machine has one, one
//!   write for all of them. The retired-instructions counter has no qualifier
//!   at all, so it is held here across every exit and given back at the entry.
//! - **The control block.** Where the processor keeps a guest's counters for
//!   it, it swaps them, the retired-instructions counter included, at every
//!   entry and exit. That needs the interrupt they raise delivered into the
//!   guest without an exit; this implementation uses interrupt acceleration's
//!   delivery path. It only serves the guest: its guest runs in a block of its
//!   own, and moving the counters at every switch between the two would cost
//!   more than it saves. So the block holds them only for an entry of the guest
//!   whose block the acceleration drives, and only until the guest first runs a
//!   guest of its own.

use svm::CleanBits;
use vcpu::{BlockId, Vcpu};

use crate::{
    block,
    hardware::{self, Register},
    machine::{COUNTERS, Machine},
    selector::{Level, Selector},
};

/// The guest's counters on one processor.
#[derive(Debug)]
pub(crate) struct Pmu {
    /// The selects as the guest wrote them.
    selectors: [Selector; COUNTERS],
    /// The global control as the guest wrote it.
    global: u64,
    /// Whether the guest enabled the retired-instructions counter.
    instructions: bool,
    /// Where the counters are.
    location: Location,
    /// The level the machine's counters are armed for, which is the level of
    /// the last entry.
    level: Level,
    /// Whether the guest's virtualization extension was enabled at that entry.
    svme: bool,
    /// The guest's retired-instructions count, held across an exit while the
    /// counters are in the registers and the guest has it counting.
    retired: Option<u64>,
    /// Whether the guest has run a guest of its own since it was last reset.
    nested: bool,
}

/// Where the counters are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Location {
    /// The machine's registers.
    Registers,
    /// The guest's control block.
    Block,
}

/// A register access the guest earns a general protection fault for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault;

impl Pmu {
    /// Takes over the counters as this processor's firmware left them: the
    /// selects and the global control are the guest's from here on, and the
    /// machine is given them qualified to the guest.
    pub(crate) fn claim(machine: &Machine) -> Self {
        let mut selectors = [Selector::new(); COUNTERS];
        for index in machine.indices() {
            selectors[index] =
                Selector::from_bits(hardware::read(machine, Register::Select(index)));
        }
        let pmu = Self {
            selectors,
            global: if machine.global() {
                hardware::read(machine, Register::GlobalControl)
            } else {
                0
            },
            instructions: machine.instructions()
                && hardware::read(machine, Register::Configuration) & IRPERF_ENABLE != 0,
            location: Location::Registers,
            level: Level::Guest,
            svme: false,
            retired: None,
            nested: false,
        };
        pmu.program_registers(machine);
        pmu
    }

    /// Whether an exit has anything to take in: the guest's
    /// retired-instructions count, which only the registers can hold.
    pub(crate) fn holding(&self) -> bool {
        self.location == Location::Registers && self.instructions
    }

    /// Prepares the entry `vcpu` is about to make, for a guest whose
    /// virtualization extension is enabled where `svme` says and whose block
    /// the interrupt acceleration drives where `accelerated` says.
    pub(crate) fn entering(
        &mut self,
        machine: &Machine,
        vcpu: &mut Vcpu,
        svme: bool,
        accelerated: bool,
    ) {
        let level = Level::of(vcpu.selected());
        if level == Level::Inner {
            self.nested = true;
        }
        let location = location(machine, level, accelerated, self.nested);
        if location != self.location {
            self.relocate(machine, vcpu, location, level, svme);
        } else if (level, svme) != (self.level, self.svme) {
            self.rearm(machine, vcpu, level, svme);
        }
        if let Some(count) = self.retired.take() {
            hardware::write(machine, Register::Instructions, count);
        }
    }

    /// Takes in an exit of the guest: its retired-instructions count is taken
    /// out of the machine's, which counts what this hypervisor runs from here.
    pub(crate) fn exited(&mut self, machine: &Machine) {
        if self.holding() && self.retired.is_none() {
            self.retired = Some(hardware::read(machine, Register::Instructions));
        }
    }

    /// Forgets that the guest ran guests of its own, for a processor whose
    /// guest is being reset, before the reset replaces the block the counters
    /// may be in.
    ///
    /// The counters are armed for the guest from here, because the reset ends
    /// any guest of its own it was running without that guest exiting to it.
    pub(crate) fn reset(&mut self, machine: &Machine, vcpu: &mut Vcpu) {
        self.nested = false;
        match self.location {
            Location::Block => {
                self.relocate(machine, vcpu, Location::Registers, Level::Guest, self.svme);
            }
            Location::Registers if self.level == Level::Inner => {
                self.rearm(machine, vcpu, Level::Guest, self.svme);
            }
            Location::Registers => {}
        }
    }

    /// What the guest reads from one of the registers answered here.
    pub(crate) fn read(&self, machine: &Machine, msr: u32) -> Result<u64, Fault> {
        match Answered::of(msr, || machine).ok_or(Fault)? {
            Answered::Select(index) => Ok(self.selectors[index].into_bits()),
            Answered::GlobalControl => Ok(self.global),
            Answered::Configuration => probe::read(msr).map_err(|_| Fault),
        }
    }

    /// What a write of one of them does.
    pub(crate) fn write(
        &mut self,
        machine: &Machine,
        vcpu: &mut Vcpu,
        msr: u32,
        value: u64,
    ) -> Result<(), Fault> {
        match Answered::of(msr, || machine).ok_or(Fault)? {
            Answered::Select(index) => self.write_select(machine, vcpu, index, value),
            Answered::GlobalControl => self.write_global(machine, vcpu, value),
            Answered::Configuration => self.write_configuration(machine, value),
        }
    }

    /// Stores a write of select `index`.
    fn write_select(
        &mut self,
        machine: &Machine,
        vcpu: &mut Vcpu,
        index: usize,
        value: u64,
    ) -> Result<(), Fault> {
        let kept = self.selectors[index];
        self.selectors[index] = Selector::from_bits(value);
        let programmed = self.programmed(machine, index).into_bits();
        let register = Register::Select(index);
        let accepted = match self.location {
            Location::Registers => hardware::accepts(machine, register, programmed),
            Location::Block => {
                // Tried on the register the host is not using, and put back.
                let idle = Selector::from_bits(programmed).with_enabled(false);
                let accepted = hardware::accepts(machine, register, idle.into_bits());
                hardware::write(machine, register, 0);
                if accepted && let Some(select) = block::select(vcpu.primary_save_mut(), index) {
                    *select = programmed;
                }
                accepted
            }
        };
        if !accepted {
            self.selectors[index] = kept;
            return Err(Fault);
        }
        Ok(())
    }

    /// Stores a write of the global control.
    fn write_global(
        &mut self,
        machine: &Machine,
        vcpu: &mut Vcpu,
        value: u64,
    ) -> Result<(), Fault> {
        let register = Register::GlobalControl;
        self.store_global(
            machine,
            value,
            || hardware::read(machine, register),
            |value| hardware::accepts(machine, register, value),
            |value| hardware::write(machine, register, value),
        )?;
        if self.location == Location::Block {
            self.program_block(machine, vcpu);
        }
        Ok(())
    }

    /// Validates the guest's unmasked global control before publishing it and
    /// leaves the physical register holding the value its location needs.
    fn store_global(
        &mut self,
        machine: &Machine,
        value: u64,
        read: impl FnOnce() -> u64,
        accepts: impl FnOnce(u64) -> bool,
        write: impl FnOnce(u64),
    ) -> Result<(), Fault> {
        // Only block mode borrows a host register that must be restored. In
        // register mode its final value is entirely determined by the guest.
        let kept = (self.location == Location::Block).then(read);
        if !accepts(value) {
            return Err(Fault);
        }
        self.global = value;
        let desired = kept.unwrap_or_else(|| self.armed_global(machine));
        // A successful validation already wrote `value`. Global control is an
        // enable bitmap, not a command or a write-one-to-clear register.
        if desired != value {
            write(desired);
        }
        Ok(())
    }

    /// Stores a write of the hardware configuration register, which is the
    /// machine's own and only watched here for the bit that enables the
    /// retired-instructions counter.
    fn write_configuration(&mut self, machine: &Machine, value: u64) -> Result<(), Fault> {
        probe::write(hardware::HARDWARE_CONFIGURATION, value).map_err(|_| Fault)?;
        let enabled = value & IRPERF_ENABLE != 0;
        if enabled != self.instructions && self.location == Location::Registers {
            if enabled {
                // It was not counting, so it holds the guest's count still.
                self.retired = Some(hardware::read(machine, Register::Instructions));
            } else if let Some(count) = self.retired.take() {
                hardware::write(machine, Register::Instructions, count);
            }
        }
        self.instructions = enabled;
        Ok(())
    }

    /// The counters qualified to count at the level the machine is armed for,
    /// as global control bits.
    fn qualified(&self, machine: &Machine) -> u64 {
        machine
            .indices()
            .filter(|index| self.selectors[*index].counts_in(self.level, self.svme))
            .fold(0, |bits, index| bits | 1 << index)
    }

    /// The global control the machine is given: the guest's, less the counters
    /// that do not count at the level it is armed for.
    fn armed_global(&self, machine: &Machine) -> u64 {
        self.global & self.qualified(machine)
    }

    /// The select the machine is given for counter `index`.
    ///
    /// Enabled as the guest enabled it where the global control chooses the
    /// level, and only where it counts at the level armed for where there is
    /// no global control to choose it.
    fn programmed(&self, machine: &Machine, index: usize) -> Selector {
        let select = self.selectors[index];
        select.hardware(
            select.enabled() && (machine.global() || select.counts_in(self.level, self.svme)),
        )
    }

    /// Gives the machine's registers every select and the global control.
    fn program_registers(&self, machine: &Machine) {
        for index in machine.indices() {
            hardware::write(
                machine,
                Register::Select(index),
                self.programmed(machine, index).into_bits(),
            );
        }
        if machine.global() {
            hardware::write(machine, Register::GlobalControl, self.armed_global(machine));
        }
    }

    /// Gives the control block every select and the global control.
    fn program_block(&self, machine: &Machine, vcpu: &mut Vcpu) {
        let control = if machine.global() {
            self.armed_global(machine)
        } else {
            machine.all()
        };
        let save = vcpu.primary_save_mut();
        for index in machine.indices() {
            if let Some(select) = block::select(save, index) {
                *select = self.programmed(machine, index).into_bits();
            }
        }
        save.performance_control = u32::try_from(control).unwrap_or(u32::MAX);
    }

    /// Arms the counters for `level`, with the counters where they are.
    fn rearm(&mut self, machine: &Machine, vcpu: &mut Vcpu, level: Level, svme: bool) {
        let before: [bool; COUNTERS] =
            core::array::from_fn(|index| self.programmed(machine, index).enabled());
        self.level = level;
        self.svme = svme;
        match self.location {
            Location::Block => self.program_block(machine, vcpu),
            Location::Registers if machine.global() => {
                hardware::write(machine, Register::GlobalControl, self.armed_global(machine));
            }
            Location::Registers => {
                for index in machine.indices() {
                    let programmed = self.programmed(machine, index);
                    if programmed.enabled() != before[index] {
                        hardware::write(machine, Register::Select(index), programmed.into_bits());
                    }
                }
            }
        }
    }

    /// Moves the counters to `to`, armed for `level`.
    fn relocate(
        &mut self,
        machine: &Machine,
        vcpu: &mut Vcpu,
        to: Location,
        level: Level,
        svme: bool,
    ) {
        self.level = level;
        self.svme = svme;
        match to {
            Location::Block => {
                let counts: [u64; COUNTERS] = core::array::from_fn(|index| {
                    if index < machine.counters {
                        hardware::read(machine, Register::Counter(index))
                    } else {
                        0
                    }
                });
                let status = if machine.global() {
                    hardware::read(machine, Register::GlobalStatus)
                } else {
                    0
                };
                let retired = match self.retired.take() {
                    Some(count) => count,
                    None if machine.instructions() => {
                        hardware::read(machine, Register::Instructions)
                    }
                    None => 0,
                };
                // The machine's own counters are the host's while the block
                // holds the guest's: none counting, none overflowed.
                for index in machine.indices() {
                    hardware::write(machine, Register::Select(index), 0);
                }
                if machine.global() {
                    hardware::write(machine, Register::GlobalControl, 0);
                    hardware::write(machine, Register::StatusClear, STATUS);
                }
                self.program_block(machine, vcpu);
                let save = vcpu.primary_save_mut();
                for (index, count) in counts.into_iter().enumerate() {
                    if let Some(counter) = block::counter(save, index) {
                        *counter = count;
                    }
                }
                save.performance_status = status;
                save.instructions_retired = retired;
            }
            Location::Registers => {
                let save = vcpu.primary_save_mut();
                let status = save.performance_status;
                let retired = save.instructions_retired;
                for index in machine.indices() {
                    let count = block::counter(save, index).map_or(0, |count| *count);
                    hardware::write(machine, Register::Counter(index), count);
                }
                if machine.global() {
                    hardware::write(machine, Register::StatusClear, STATUS);
                    hardware::write(machine, Register::StatusSet, status & STATUS);
                }
                if machine.instructions() {
                    if self.instructions {
                        self.retired = Some(retired);
                    } else {
                        hardware::write(machine, Register::Instructions, retired);
                    }
                }
                self.program_registers(machine);
            }
        }
        let control = vcpu.primary_control_mut();
        control.virtualization_control = control
            .virtualization_control
            .with_performance_counters(to == Location::Block);
        vcpu.soil_block(BlockId::Primary, CleanBits::INTERCEPTS);
        self.location = to;
    }
}

/// Which of the registers answered here an index names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answered {
    /// A select, legacy or extended, by counter.
    Select(usize),
    /// The global control.
    GlobalControl,
    /// The hardware configuration register.
    Configuration,
}

impl Answered {
    /// The register `msr` names, if it is one answered on this machine.
    ///
    /// Rejects indices outside the entire possible set before asking for the
    /// machine, so unrelated accesses cannot initialize or probe the counters.
    fn of<'a>(msr: u32, machine: impl FnOnce() -> &'a Machine) -> Option<Self> {
        let legacy = msr.wrapping_sub(hardware::LEGACY_SELECT) as usize;
        let extended = msr.wrapping_sub(hardware::EXTENDED_SELECT) as usize;
        let answered = match msr {
            _ if legacy < LEGACY_SELECTS => Self::Select(legacy),
            _ if extended.is_multiple_of(2) && extended / 2 < COUNTERS => {
                Self::Select(extended / 2)
            }
            hardware::GLOBAL_CONTROL => Self::GlobalControl,
            hardware::HARDWARE_CONFIGURATION => Self::Configuration,
            _ => return None,
        };
        let machine = machine();
        match answered {
            Self::Select(index)
                if legacy < LEGACY_SELECTS || (machine.extended() && index < machine.counters) =>
            {
                Some(answered)
            }
            Self::GlobalControl if machine.global() => Some(answered),
            Self::Configuration if machine.instructions() => Some(answered),
            _ => None,
        }
    }
}

/// Whether the register is answered here, without reading the machine for an
/// index that no PMU can own.
pub(crate) fn claims<'a>(msr: u32, machine: impl FnOnce() -> &'a Machine) -> bool {
    Answered::of(msr, machine).is_some()
}

/// Every register answered here on this machine.
pub(crate) fn intercepted(machine: &Machine) -> impl Iterator<Item = u32> {
    let legacy = (hardware::LEGACY_SELECT..).take(LEGACY_SELECTS);
    let extended = machine
        .indices()
        .filter(|_| machine.extended())
        .map(|index| Register::Select(index).msr(machine));
    legacy
        .chain(extended)
        .chain(machine.global().then_some(hardware::GLOBAL_CONTROL))
        .chain(
            machine
                .instructions()
                .then_some(hardware::HARDWARE_CONFIGURATION),
        )
}

/// Where counters may reside for this entry. Without a delivery path that
/// carries hardware overflows directly to this guest, block mode loses PMIs.
fn location(machine: &Machine, level: Level, accelerated: bool, nested: bool) -> Location {
    if machine.virtualized() && level == Level::Guest && accelerated && !nested {
        Location::Block
    } else {
        Location::Registers
    }
}

/// How many selects the legacy set has.
const LEGACY_SELECTS: usize = 4;

/// `HWCR[IRPerfEn]`, which enables the retired-instructions counter.
const IRPERF_ENABLE: u64 = 1 << 30;

/// `PerfCntGlobalStatus[PMCF]`: the counters are frozen.
const FROZEN: u64 = 1 << 59;

/// Every bit the global status defines: the six overflows, the branch-record
/// freeze and the counters' freeze.
const STATUS: u64 = 0x3F | 1 << 58 | FROZEN;

#[cfg(test)]
mod tests {
    //! Ownership parity, global-control validation, safe block eligibility and
    //! which counters the machine is given enabled at each level.

    use alloc::vec::Vec;
    use core::cell::{Cell, RefCell};

    use super::{Answered, Fault, Location, Pmu, claims, intercepted, location};
    use crate::{
        hardware,
        machine::{COUNTERS, Facilities, Machine},
        selector::{Level, Selector},
    };

    fn machine(counters: usize, facilities: Facilities) -> Machine {
        Machine {
            counters,
            facilities,
            limit: (1 << 48) - 1,
        }
    }

    fn pmu(location: Location, level: Level, svme: bool) -> Pmu {
        Pmu {
            selectors: [Selector::new(); COUNTERS],
            global: 0,
            instructions: false,
            location,
            level,
            svme,
            retired: None,
            nested: false,
        }
    }

    #[test]
    fn every_intercept_and_answer_has_the_same_owner_on_every_machine_profile() {
        for flags in 0..=Facilities::all().bits() {
            for counters in 1..=COUNTERS {
                let machine = machine(counters, Facilities::from_bits_retain(flags));
                let owned: Vec<_> = intercepted(&machine).collect();
                for msr in &owned {
                    assert!(claims(*msr, || &machine), "{msr:#x}: {machine:?}");
                    assert!(Answered::of(*msr, || &machine).is_some());
                }
                // This complete MSRPM window contains all PMU-owned indices.
                // Include the other window's global-control register separately.
                for msr in hardware::LEGACY_SELECT..=0xC001_1FFF {
                    assert_eq!(
                        claims(msr, || &machine),
                        owned.contains(&msr),
                        "{msr:#x}: {machine:?}"
                    );
                }
                for msr in 0xC000_0000..=0xC000_1FFF {
                    assert_eq!(
                        claims(msr, || &machine),
                        owned.contains(&msr),
                        "{msr:#x}: {machine:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn aliases_decode_to_the_same_counter_and_counter_reads_are_not_owned() {
        let machine = machine(COUNTERS, Facilities::EXTENDED);
        for index in 0..COUNTERS {
            let offset = u32::try_from(index).unwrap();
            let extended = hardware::EXTENDED_SELECT + 2 * offset;
            assert_eq!(
                Answered::of(extended, || &machine),
                Some(Answered::Select(index))
            );
            assert!(!claims(extended + 1, || &machine));
            if index < 4 {
                assert_eq!(
                    Answered::of(hardware::LEGACY_SELECT + offset, || &machine),
                    Some(Answered::Select(index))
                );
                assert!(!claims(hardware::LEGACY_SELECT + 4 + offset, || &machine));
            }
        }
    }

    #[test]
    fn a_nonowner_never_asks_for_the_machine_even_at_wrapping_boundaries() {
        for msr in [
            0,
            u32::MAX,
            hardware::LEGACY_SELECT - 1,
            hardware::LEGACY_SELECT + 4,
            hardware::EXTENDED_SELECT - 1,
            hardware::EXTENDED_SELECT + 1,
            hardware::EXTENDED_SELECT + 12,
            hardware::GLOBAL_CONTROL - 1,
            hardware::GLOBAL_CONTROL + 1,
            hardware::HARDWARE_CONFIGURATION - 1,
            hardware::HARDWARE_CONFIGURATION + 1,
            0xC000_0080,
            0x277,
            0xC001_0114,
            0xC001_0117,
        ] {
            assert!(!claims(msr, || panic!(
                "nonowner {msr:#x} read the machine"
            )));
        }
    }

    #[test]
    fn block_mode_requires_delivery_to_the_primary_and_no_nested_history() {
        for virtualized in [false, true] {
            let facilities = if virtualized {
                Facilities::VIRTUALIZED
            } else {
                Facilities::empty()
            };
            let machine = machine(COUNTERS, facilities);
            for level in [Level::Guest, Level::Inner] {
                for accelerated in [false, true] {
                    for nested in [false, true] {
                        let expected =
                            virtualized && level == Level::Guest && accelerated && !nested;
                        assert_eq!(
                            location(&machine, level, accelerated, nested) == Location::Block,
                            expected
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn exits_take_in_the_instruction_count_only_where_the_registers_hold_it() {
        let mut pmu = pmu(Location::Registers, Level::Guest, false);
        assert!(!pmu.holding());
        pmu.instructions = true;
        assert!(pmu.holding());
        pmu.location = Location::Block;
        assert!(!pmu.holding());
    }

    #[test]
    fn the_machine_counts_each_level_only_as_the_qualifiers_choose() {
        for global in [false, true] {
            let facilities = if global {
                Facilities::GLOBAL
            } else {
                Facilities::empty()
            };
            let machine = machine(COUNTERS, facilities);
            for (host, guest) in [(false, false), (true, false), (false, true), (true, true)] {
                for level in [Level::Guest, Level::Inner] {
                    for svme in [false, true] {
                        let mut pmu = pmu(Location::Registers, level, svme);
                        pmu.global = 1;
                        pmu.selectors[0] = Selector::new()
                            .with_host_only(host)
                            .with_guest_only(guest)
                            .with_enabled(true);
                        let expected = match (host, guest) {
                            (false, false) => true,
                            _ if !svme => false,
                            (true, true) => true,
                            (true, false) => level == Level::Guest,
                            (false, true) => level == Level::Inner,
                        };
                        let programmed = pmu.programmed(&machine, 0);
                        assert!(programmed.guest_only() && !programmed.host_only());
                        // Where there is a global control it chooses the level
                        // and the select stays as the guest enabled it.
                        let (enabled, armed) = if global {
                            (true, pmu.armed_global(&machine) & 1 != 0)
                        } else {
                            (expected, expected)
                        };
                        assert_eq!(programmed.enabled(), enabled);
                        assert_eq!(armed, expected, "{host} {guest} {level:?} {svme}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_counter_the_guest_left_disabled_is_never_given_enabled() {
        for global in [false, true] {
            let facilities = if global {
                Facilities::GLOBAL
            } else {
                Facilities::empty()
            };
            let machine = machine(COUNTERS, facilities);
            let mut pmu = pmu(Location::Registers, Level::Guest, true);
            pmu.global = 1;
            pmu.selectors[0] = Selector::new().with_host_only(true);
            assert!(!pmu.programmed(&machine, 0).enabled());
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Access {
        Read,
        Probe(u64),
        Write(u64),
    }

    fn store(
        pmu: &mut Pmu,
        machine: &Machine,
        value: u64,
        physical: &Cell<u64>,
        accesses: &RefCell<Vec<Access>>,
    ) -> Result<(), Fault> {
        pmu.store_global(
            machine,
            value,
            || {
                accesses.borrow_mut().push(Access::Read);
                physical.get()
            },
            |value| {
                accesses.borrow_mut().push(Access::Probe(value));
                if value & !machine.all() != 0 {
                    return false;
                }
                physical.set(value);
                true
            },
            |value| {
                accesses.borrow_mut().push(Access::Write(value));
                physical.set(value);
            },
        )
    }

    #[test]
    fn an_equal_global_write_still_validates_and_only_elides_an_equal_final_write() {
        let machine = machine(COUNTERS, Facilities::GLOBAL);
        let mut pmu = pmu(Location::Registers, Level::Guest, false);
        pmu.global = 3;
        let physical = Cell::new(3);
        let accesses = RefCell::new(Vec::new());
        assert_eq!(store(&mut pmu, &machine, 3, &physical, &accesses), Ok(()));
        assert_eq!(accesses.into_inner(), [Access::Probe(3)]);
        assert_eq!(physical.get(), 3);
        assert_eq!(pmu.global, 3);
    }

    #[test]
    fn register_global_writes_keep_the_guest_value_but_program_the_actual_level() {
        let machine = machine(COUNTERS, Facilities::GLOBAL);
        let guest = Selector::new().with_host_only(true).with_enabled(true);
        let inner = Selector::new().with_guest_only(true).with_enabled(true);
        for level in [Level::Guest, Level::Inner] {
            for svme in [false, true] {
                let mut pmu = pmu(Location::Registers, level, svme);
                pmu.selectors[0] = guest;
                pmu.selectors[1] = inner;
                let physical = Cell::new(0);
                let accesses = RefCell::new(Vec::new());
                assert_eq!(store(&mut pmu, &machine, 3, &physical, &accesses), Ok(()));
                let desired = if !svme {
                    0
                } else if level == Level::Guest {
                    1
                } else {
                    2
                };
                assert_eq!(
                    accesses.into_inner(),
                    [Access::Probe(3), Access::Write(desired)]
                );
                assert_eq!(physical.get(), desired);
                assert_eq!(pmu.global, 3);
            }
        }
    }

    #[test]
    fn block_global_writes_restore_the_host_only_if_validation_changed_it() {
        let machine = machine(COUNTERS, Facilities::GLOBAL);
        for kept in [0, 3, 5] {
            let mut pmu = pmu(Location::Block, Level::Guest, false);
            let physical = Cell::new(kept);
            let accesses = RefCell::new(Vec::new());
            assert_eq!(store(&mut pmu, &machine, 3, &physical, &accesses), Ok(()));
            let mut expected = alloc::vec![Access::Read, Access::Probe(3)];
            if kept != 3 {
                expected.push(Access::Write(kept));
            }
            assert_eq!(accesses.into_inner(), expected);
            assert_eq!(physical.get(), kept);
            assert_eq!(pmu.global, 3);
        }
    }

    #[test]
    fn failed_global_validation_neither_commits_nor_finalizes_even_when_masked() {
        let machine = machine(COUNTERS, Facilities::GLOBAL);
        for location in [Location::Registers, Location::Block] {
            let mut pmu = pmu(location, Level::Guest, false);
            pmu.global = 2;
            // SVME is clear, so qualifiers would mask these bits from the final
            // bitmap. The full guest value must nevertheless be probed.
            pmu.selectors[0] = Selector::new().with_guest_only(true);
            let physical = Cell::new(2);
            let accesses = RefCell::new(Vec::new());
            let reserved = 1 << COUNTERS;
            assert_eq!(
                store(&mut pmu, &machine, reserved, &physical, &accesses),
                Err(Fault)
            );
            let expected = if location == Location::Block {
                alloc::vec![Access::Read, Access::Probe(reserved)]
            } else {
                alloc::vec![Access::Probe(reserved)]
            };
            assert_eq!(accesses.into_inner(), expected);
            assert_eq!(physical.get(), 2);
            assert_eq!(pmu.global, 2);
        }
    }
}
