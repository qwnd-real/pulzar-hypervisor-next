//! One processor's guest's counters.
//!
//! # Where the counters are
//!
//! In one of two places at a time, and moved only when an entry needs the
//! other:
//!
//! - **The registers.** The machine's own selects hold the guest's, qualified
//!   to the processor's guest mode, so nothing this hypervisor runs is counted;
//!   the counters and the global status are the guest's as they stand, which is
//!   what lets the guest read them, and `RDPMC` them, without an exit. Which
//!   level counts is chosen at every entry by enabling the counters armed for
//!   it — through the global control where the machine has one, one write for
//!   all of them. The retired-instructions counter has no qualifier at all, so
//!   it is held here across every exit and given back at the entry.
//! - **The control block.** Where the processor keeps a guest's counters for
//!   it, it swaps them, the retired-instructions counter included, at every
//!   entry and exit. That needs the interrupt they raise delivered into the
//!   guest without an exit; this implementation uses interrupt acceleration's
//!   delivery path. It only serves the guest: its guest runs in a block of its
//!   own, and moving the counters at every switch between the two would cost
//!   more than it saves. So the block holds them only for an entry of the guest
//!   whose block the acceleration drives, and only until the guest first runs a
//!   guest of its own.
//!
//! # What is counted that the hardware did not count
//!
//! An instruction this hypervisor performs for a guest never retires in it, so
//! [`Pmu::retire`] counts it: one, in every counter of retired instructions
//! armed where it ran, and in the retired-instructions counter. Of every other
//! event an emulated instruction is charged nothing, except `CPUID`, whose
//! cost is learned by running it here ([`Pmu::cpuid`]). The guest's `VMRUN`
//! retires when its guest exits to it, which is the next entry of the guest
//! after an entry of its guest.
//!
//! An exit of the guest's guest answered without the guest's handler running
//! is charged what that handler cost the last time it ran
//! ([`Pmu::replay`]), measured from the guest resuming at its `VMRUN` to its
//! next `VMRUN` ([`Pmu::open`], [`Pmu::close`]). A measurement anything else
//! could have run inside — an exit that is not one of the guest's
//! instructions, an event delivered to it — is dropped.
//!
//! A count that overflows a counter here sets its overflow bit, freezes the
//! counters where the guest asked for that, and raises the counter's
//! interrupt — which the caller delivers.

use bitflags::bitflags;
use svm::{CleanBits, ExitCode};
use vcpu::{BlockId, Vcpu};

use crate::{
    block,
    hardware::{self, Register},
    ledger::{Event, Ledger, Site},
    machine::{COUNTERS, Machine},
    measure,
    selector::{Config, Level, Selector},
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
    /// Whether any configuration can charge an emulated retirement. Updated
    /// only when the guest changes selectors, global control or `IRPerf`.
    retirement_work: Work,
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
    /// What spared work costs.
    ledger: Ledger,
    /// The measurement of a handler of the guest's that is under way.
    window: Option<Window>,
}

/// Where the counters are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Location {
    /// The machine's registers.
    Registers,
    /// The guest's control block.
    Block,
}

/// A handler of the guest's being measured.
#[derive(Clone, Copy, Debug)]
struct Window {
    /// What the handler is spared at.
    site: Site,
    /// What each counter armed in the guest counted, and where it started.
    counters: [Option<(Config, u64)>; COUNTERS],
    /// Where the retired-instructions counter started, if it counts.
    instructions: Option<u64>,
}

/// A register access the guest earns a general protection fault for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault;

bitflags! {
    /// Software accounting that may change state without a configuration write.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Work: u8 {
        /// Save IRPerf across an exit or discard an interrupted measurement.
        const EXIT = 1 << 0;
        /// Charge an emulated instruction to IRPerf or a retired-event counter.
        const RETIREMENT = 1 << 1;
    }
}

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
        let mut pmu = Self {
            selectors,
            global: if machine.global() {
                hardware::read(machine, Register::GlobalControl)
            } else {
                0
            },
            instructions: machine.instructions()
                && hardware::read(machine, Register::Configuration) & IRPERF_ENABLE != 0,
            retirement_work: Work::empty(),
            location: Location::Registers,
            level: Level::Guest,
            svme: false,
            retired: None,
            nested: false,
            ledger: Ledger::EMPTY,
            window: None,
        };
        pmu.refresh_retirement_work(machine);
        pmu.program_registers(machine);
        pmu
    }

    /// A conservative summary, published while the processor's PMU is locked.
    /// Qualifiers, privilege and frozen state may suppress a charge, but cannot
    /// create one that an inactive configuration did not request.
    pub(crate) fn work(&self) -> Work {
        let mut work = Work::empty();
        work.set(
            Work::EXIT,
            self.window.is_some() || (self.location == Location::Registers && self.instructions),
        );
        work |= self.retirement_work;
        work
    }

    /// Prepares the entry `vcpu` is about to make, for a guest whose
    /// virtualization extension is enabled where `svme` says and whose block
    /// the interrupt acceleration drives where `accelerated` says.
    ///
    /// Answers whether the counters owe the guest their interrupt.
    pub(crate) fn entering(
        &mut self,
        machine: &Machine,
        vcpu: &mut Vcpu,
        svme: bool,
        accelerated: bool,
    ) -> bool {
        let level = Level::of(vcpu.selected());
        let cpl = vcpu.primary_save().cpl;
        // The guest's guest exited to it since the last entry, which is where
        // the guest's `VMRUN` completes.
        let interrupt = self.level == Level::Inner
            && level == Level::Guest
            && self.retire(machine, vcpu, Level::Guest, cpl);
        if level == Level::Inner {
            self.nested = true;
        } else if self.window.is_some() && owes(vcpu) {
            self.window = None;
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
        interrupt
    }

    /// Takes in the exit `vcpu` has just made.
    pub(crate) fn exited(&mut self, machine: &Machine, vcpu: &Vcpu) {
        if self.location == Location::Registers && self.instructions && self.retired.is_none() {
            self.retired = Some(hardware::read(machine, Register::Instructions));
        }
        if vcpu.selected() == BlockId::Primary && !instruction(vcpu.control().exit_code) {
            self.window = None;
        }
    }

    /// Counts one instruction this hypervisor performed for the level `vcpu`
    /// exited from, answering whether the counters owe their interrupt.
    pub(crate) fn retired(&mut self, machine: &Machine, vcpu: &mut Vcpu) -> bool {
        let level = Level::of(vcpu.selected());
        let cpl = vcpu.save().cpl;
        self.retire(machine, vcpu, level, cpl)
    }

    /// Counts what a `CPUID` of `leaf` and `subleaf` this hypervisor answered
    /// costs beyond retiring, learning it where it is not known yet.
    pub(crate) fn cpuid(
        &mut self,
        machine: &Machine,
        vcpu: &mut Vcpu,
        leaf: u32,
        subleaf: u32,
    ) -> bool {
        let level = Level::of(vcpu.selected());
        let cpl = vcpu.save().cpl;
        if self.frozen(machine, vcpu) {
            return false;
        }
        let site = Site::Cpuid { leaf, subleaf };
        let mut amounts = [0; COUNTERS];
        for index in machine.indices() {
            let select = self.selectors[index];
            let config = select.config();
            if !self.armed(machine, index, level, self.svme)
                || !select.counts_at(cpl)
                || config.retired_instructions()
            {
                continue;
            }
            amounts[index] = self
                .ledger
                .cost(site, Event::Counter(config))
                .unwrap_or_else(|| {
                    let cost = measure::cpuid(machine, config, leaf, subleaf);
                    self.ledger.learn(site, Event::Counter(config), cost);
                    cost
                });
        }
        self.add(machine, vcpu, amounts, 0)
    }

    /// Counts what the guest's handler cost at `site` the last time it ran,
    /// for an exit of its guest answered without it — or answers `None` where
    /// that is not known for everything the guest counts, or where counting it
    /// would overflow a counter, whose interrupt the handler has to be run for.
    pub(crate) fn replay(
        &mut self,
        machine: &Machine,
        vcpu: &mut Vcpu,
        site: Site,
    ) -> Option<bool> {
        let mut amounts = [0; COUNTERS];
        for index in machine.indices() {
            if !self.armed(machine, index, Level::Guest, true) {
                continue;
            }
            let config = self.selectors[index].config();
            let cost = self.ledger.cost(site, Event::Counter(config))?;
            let count = self.count(machine, vcpu, index);
            if count
                .checked_add(cost)
                .is_none_or(|sum| sum > machine.limit)
            {
                return None;
            }
            amounts[index] = cost;
        }
        let instructions = if self.instructions {
            self.ledger.cost(site, Event::Instructions)?
        } else {
            0
        };
        Some(self.add(machine, vcpu, amounts, instructions))
    }

    /// Starts measuring the guest's handler for the exit of its guest at
    /// `site`, which has just been given to it.
    pub(crate) fn open(&mut self, machine: &Machine, vcpu: &mut Vcpu, site: Site) {
        let mut counters = [None; COUNTERS];
        for index in machine.indices() {
            if self.armed(machine, index, Level::Guest, true) {
                let start = self.count(machine, vcpu, index);
                counters[index] = Some((self.selectors[index].config(), start));
            }
        }
        let instructions = self.retired.filter(|_| self.instructions);
        self.window =
            (counters.iter().any(Option::is_some) || instructions.is_some()).then_some(Window {
                site,
                counters,
                instructions,
            });
    }

    /// Ends the measurement under way at the guest's `VMRUN`: learned from,
    /// where the `VMRUN` completed the exit it was opened for, and dropped
    /// otherwise.
    pub(crate) fn close(&mut self, machine: &Machine, vcpu: &mut Vcpu, completed: bool) {
        let Some(window) = self.window.take() else {
            return;
        };
        if !completed {
            return;
        }
        for (index, measured) in window.counters.into_iter().enumerate() {
            // A counter the handler reconfigured measured something else.
            if let Some((config, start)) = measured
                && self.selectors[index].config() == config
                && self.armed(machine, index, Level::Guest, true)
            {
                let count = self.count(machine, vcpu, index).wrapping_sub(start) & machine.limit;
                self.ledger
                    .learn(window.site, Event::Counter(config), count);
            }
        }
        if let (Some(start), Some(now)) = (window.instructions, self.retired) {
            self.ledger
                .learn(window.site, Event::Instructions, now.wrapping_sub(start));
        }
    }

    /// Forgets what is under way for a processor whose guest is being reset,
    /// before the reset replaces the block the counters may be in.
    ///
    /// The counters are armed for the guest from here, because the reset ends
    /// any guest of its own it was running without that guest exiting to it —
    /// so no `VMRUN` of the guest's completes.
    pub(crate) fn reset(&mut self, machine: &Machine, vcpu: &mut Vcpu) {
        self.window = None;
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

    /// What a write of one of them does, answering whether the counters owe
    /// their interrupt.
    ///
    /// The write is itself an instruction this hypervisor performs, and it is
    /// counted here against the counters as they were before it: a write that
    /// enables a counter is not counted by it, and one that disables a counter
    /// is (APM 13.2.3.1).
    pub(crate) fn write(
        &mut self,
        machine: &Machine,
        vcpu: &mut Vcpu,
        msr: u32,
        value: u64,
    ) -> Result<bool, Fault> {
        let level = Level::of(vcpu.selected());
        let charge = self.retirement(machine, level, vcpu.save().cpl);
        match Answered::of(msr, || machine).ok_or(Fault)? {
            Answered::Select(index) => self.write_select(machine, vcpu, index, value)?,
            Answered::GlobalControl => self.write_global(machine, vcpu, value)?,
            Answered::Configuration => self.write_configuration(machine, value)?,
        }
        self.refresh_retirement_work(machine);
        let (amounts, instructions) = charge;
        Ok(self.add(machine, vcpu, amounts, instructions))
    }

    /// Recomputes configuration-dependent retirement work only after a
    /// successful write, not on the entry/exit path.
    fn refresh_retirement_work(&mut self, machine: &Machine) {
        self.retirement_work.set(
            Work::RETIREMENT,
            self.instructions
                || machine.indices().any(|index| {
                    let select = self.selectors[index];
                    select.enabled()
                        && (!machine.global() || self.global & (1 << index) != 0)
                        && select.config().retired_instructions()
                }),
        );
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

    /// Counts one instruction retiring at `level` and privilege level `cpl`.
    fn retire(&mut self, machine: &Machine, vcpu: &mut Vcpu, level: Level, cpl: u8) -> bool {
        let (amounts, instructions) = self.retirement(machine, level, cpl);
        self.add(machine, vcpu, amounts, instructions)
    }

    /// What one instruction retiring at `level` and `cpl` adds to each counter
    /// and to the retired-instructions counter.
    fn retirement(&self, machine: &Machine, level: Level, cpl: u8) -> ([u64; COUNTERS], u64) {
        let mut amounts = [0; COUNTERS];
        for index in machine.indices() {
            let select = self.selectors[index];
            if self.armed(machine, index, level, self.svme)
                && select.counts_at(cpl)
                && select.config().retired_instructions()
            {
                amounts[index] = 1;
            }
        }
        (amounts, u64::from(self.instructions))
    }

    /// Adds `amounts` to the counters and `instructions` to the
    /// retired-instructions counter, answering whether a counter that
    /// interrupts overflowed.
    fn add(
        &mut self,
        machine: &Machine,
        vcpu: &mut Vcpu,
        amounts: [u64; COUNTERS],
        instructions: u64,
    ) -> bool {
        if instructions != 0 {
            match self.location {
                Location::Registers => {
                    // Not held where the write being counted has just stopped
                    // the counter: the register is the guest's again.
                    let held = self
                        .retired
                        .unwrap_or_else(|| hardware::read(machine, Register::Instructions));
                    let count = held.wrapping_add(instructions);
                    if self.retired.is_some() {
                        self.retired = Some(count);
                    } else {
                        hardware::write(machine, Register::Instructions, count);
                    }
                }
                Location::Block => {
                    let save = vcpu.primary_save_mut();
                    save.instructions_retired =
                        save.instructions_retired.wrapping_add(instructions);
                }
            }
        }
        if amounts.iter().all(|amount| *amount == 0) || self.frozen(machine, vcpu) {
            return false;
        }
        let mut overflowed = 0;
        let mut interrupt = false;
        for (index, amount) in amounts.into_iter().enumerate() {
            if amount == 0 {
                continue;
            }
            let (sum, carried) = self.count(machine, vcpu, index).overflowing_add(amount);
            self.set_count(machine, vcpu, index, sum & machine.limit);
            if carried || sum > machine.limit {
                overflowed |= 1 << index;
                interrupt |= self.selectors[index].interrupt();
            }
        }
        if overflowed != 0 && machine.global() {
            let freeze = interrupt && debug_control(machine, vcpu) & FREEZE_ON_INTERRUPT != 0;
            self.set_status(machine, vcpu, overflowed | if freeze { FROZEN } else { 0 });
        }
        interrupt
    }

    /// Whether the counters are frozen, as an interrupt the guest asked to
    /// freeze them leaves them.
    fn frozen(&self, machine: &Machine, vcpu: &mut Vcpu) -> bool {
        machine.global()
            && match self.location {
                Location::Registers => hardware::read(machine, Register::GlobalStatus),
                Location::Block => vcpu.primary_save().performance_status,
            } & FROZEN
                != 0
    }

    /// Sets `bits` of the global status, raising nothing for it.
    fn set_status(&self, machine: &Machine, vcpu: &mut Vcpu, bits: u64) {
        match self.location {
            Location::Registers => hardware::write(machine, Register::StatusSet, bits),
            Location::Block => vcpu.primary_save_mut().performance_status |= bits,
        }
    }

    /// Counter `index`'s count.
    fn count(&self, machine: &Machine, vcpu: &mut Vcpu, index: usize) -> u64 {
        match self.location {
            Location::Registers => hardware::read(machine, Register::Counter(index)),
            Location::Block => {
                block::counter(vcpu.primary_save_mut(), index).map_or(0, |count| *count)
            }
        }
    }

    /// Sets counter `index`'s count.
    fn set_count(&self, machine: &Machine, vcpu: &mut Vcpu, index: usize, count: u64) {
        match self.location {
            Location::Registers => hardware::write(machine, Register::Counter(index), count),
            Location::Block => {
                if let Some(counter) = block::counter(vcpu.primary_save_mut(), index) {
                    *counter = count;
                }
            }
        }
    }

    /// Whether counter `index` counts at `level`, for a guest whose extension
    /// is enabled where `svme` says.
    fn armed(&self, machine: &Machine, index: usize, level: Level, svme: bool) -> bool {
        let select = self.selectors[index];
        select.enabled()
            && (!machine.global() || self.global & (1 << index) != 0)
            && select.counts_in(level, svme)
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
        select.hardware(if machine.global() {
            select.enabled()
        } else {
            self.armed(machine, index, self.level, self.svme)
        })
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

/// Whether an exit of the guest is one of its instructions, which a handler
/// being measured executes as it would on a machine of its own.
fn instruction(code: ExitCode) -> bool {
    matches!(
        code,
        ExitCode::CPUID
            | ExitCode::MSR
            | ExitCode::IOIO
            | ExitCode::VMMCALL
            | ExitCode::VMRUN
            | ExitCode::VMLOAD
            | ExitCode::VMSAVE
            | ExitCode::STGI
            | ExitCode::CLGI
            | ExitCode::INVLPGA
    )
}

/// Whether the guest's block delivers it an event on the way in, which a
/// handler being measured would then count as its own.
fn owes(vcpu: &Vcpu) -> bool {
    let control = vcpu.primary_control();
    control.event_injection.valid()
        || control.interrupt_control.virtual_irq_pending()
        || control.interrupt_control.virtual_nmi_pending()
}

/// The guest's `DebugCtl`.
///
/// The register itself only until the processor virtualizes branch records,
/// which swaps it around the guest's run: from then on the register is the
/// host's, and the guest's is the field of the block it runs with.
fn debug_control(machine: &Machine, vcpu: &Vcpu) -> u64 {
    if vcpu.control().virtualization_control.last_branch_record() {
        vcpu.save().dbgctl
    } else {
        hardware::read(machine, Register::DebugControl)
    }
}

/// How many selects the legacy set has.
const LEGACY_SELECTS: usize = 4;

/// `HWCR[IRPerfEn]`, which enables the retired-instructions counter.
const IRPERF_ENABLE: u64 = 1 << 30;

/// `DebugCtl[FPMCI]`, which freezes the counters on their interrupt.
const FREEZE_ON_INTERRUPT: u64 = 1 << 12;

/// `PerfCntGlobalStatus[PMCF]`: the counters are frozen.
const FROZEN: u64 = 1 << 59;

/// Every bit the global status defines: the six overflows, the branch-record
/// freeze and the counters' freeze.
const STATUS: u64 = 0x3F | 1 << 58 | FROZEN;

#[cfg(test)]
mod tests {
    //! Ownership parity, global-control validation and safe block eligibility.

    use alloc::vec::Vec;
    use core::cell::{Cell, RefCell};

    use super::{Answered, Fault, Location, Pmu, Window, Work, claims, intercepted, location};
    use crate::{
        hardware,
        ledger::Ledger,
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
            retirement_work: Work::empty(),
            location,
            level,
            svme,
            retired: None,
            nested: false,
            ledger: Ledger::EMPTY,
            window: None,
        }
    }

    const RETIRED_EVENT: u64 = 0xC0;
    const OTHER_EVENT: u64 = 0x76;
    const UNIT_MASK_ONE: u64 = 1 << 8;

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
    fn inactive_retirement_work_implies_no_charge_at_any_level_or_privilege() {
        for global in [false, true] {
            let machine = machine(
                COUNTERS,
                if global {
                    Facilities::GLOBAL
                } else {
                    Facilities::empty()
                },
            );
            for enabled in [false, true] {
                for allowed in [false, true] {
                    for retired in [false, true] {
                        for instructions in [false, true] {
                            let mut pmu = pmu(Location::Registers, Level::Guest, false);
                            pmu.instructions = instructions;
                            pmu.global = u64::from(allowed);
                            pmu.selectors[0] = Selector::from_bits(if retired {
                                RETIRED_EVENT
                            } else {
                                OTHER_EVENT
                            })
                            .with_enabled(enabled)
                            .with_user(true)
                            .with_system(true);
                            pmu.refresh_retirement_work(&machine);
                            let expected =
                                instructions || enabled && retired && (!global || allowed);
                            assert_eq!(pmu.work().contains(Work::RETIREMENT), expected);
                            if !expected {
                                for level in [Level::Guest, Level::Inner] {
                                    for cpl in 0..=3 {
                                        assert_eq!(
                                            pmu.retirement(&machine, level, cpl),
                                            ([0; COUNTERS], 0)
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn retirement_work_stays_conservative_across_qualifiers_and_privilege() {
        let machine = machine(COUNTERS, Facilities::GLOBAL);
        for host in [false, true] {
            for guest in [false, true] {
                for level in [Level::Guest, Level::Inner] {
                    for svme in [false, true] {
                        let mut pmu = pmu(Location::Registers, level, svme);
                        pmu.global = 1;
                        pmu.selectors[0] = Selector::from_bits(RETIRED_EVENT)
                            .with_enabled(true)
                            .with_host_only(host)
                            .with_guest_only(guest);
                        pmu.refresh_retirement_work(&machine);
                        assert!(pmu.work().contains(Work::RETIREMENT));
                        assert_eq!(pmu.retirement(&machine, level, 0), ([0; COUNTERS], 0));
                        assert_eq!(pmu.retirement(&machine, level, 3), ([0; COUNTERS], 0));
                    }
                }
            }
        }
    }

    #[test]
    fn exit_work_tracks_irperf_location_and_measurement_lifetime() {
        let mut pmu = pmu(Location::Registers, Level::Guest, false);
        assert!(!pmu.work().contains(Work::EXIT));
        pmu.instructions = true;
        assert!(pmu.work().contains(Work::EXIT));
        pmu.location = Location::Block;
        assert!(!pmu.work().contains(Work::EXIT));
        pmu.window = Some(Window {
            site: crate::ledger::Site::Cpuid {
                leaf: 0,
                subleaf: 0,
            },
            counters: [None; COUNTERS],
            instructions: Some(0),
        });
        assert!(pmu.work().contains(Work::EXIT));
        pmu.instructions = false;
        assert!(pmu.work().contains(Work::EXIT));
        pmu.window = None;
        assert!(!pmu.work().contains(Work::EXIT));
    }

    #[test]
    fn retirement_work_changes_only_with_successful_counting_configuration() {
        let machine = machine(COUNTERS, Facilities::GLOBAL);
        let mut pmu = pmu(Location::Registers, Level::Guest, false);
        pmu.selectors[0] = Selector::from_bits(RETIRED_EVENT).with_enabled(true);
        pmu.global = 1;
        pmu.refresh_retirement_work(&machine);
        assert!(pmu.work().contains(Work::RETIREMENT));
        pmu.global = 0;
        pmu.refresh_retirement_work(&machine);
        assert!(!pmu.work().contains(Work::RETIREMENT));
        pmu.instructions = true;
        pmu.refresh_retirement_work(&machine);
        assert!(pmu.work().contains(Work::RETIREMENT));
        pmu.instructions = false;
        pmu.global = 1;
        pmu.selectors[0] = pmu.selectors[0].with_enabled(false);
        pmu.refresh_retirement_work(&machine);
        assert!(!pmu.work().contains(Work::RETIREMENT));
        pmu.selectors[0] =
            Selector::from_bits(pmu.selectors[0].into_bits() | UNIT_MASK_ONE).with_enabled(true);
        pmu.refresh_retirement_work(&machine);
        assert!(!pmu.work().contains(Work::RETIREMENT));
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
                // Retirement keeps the old-state enable semantics even though
                // qualification, rather than EN, chooses the physical bitmap.
                assert_eq!(
                    pmu.armed(&machine, usize::from(level == Level::Inner), level, svme),
                    svme
                );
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
