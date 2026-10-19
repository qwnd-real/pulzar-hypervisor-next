//! A core counter's event select, and what it asks to be counted where.

use bitfield_struct::bitfield;
use vcpu::BlockId;

/// A core performance event-select register (APM Figure 13-11).
#[bitfield(u64)]
#[derive(PartialEq, Eq)]
pub(crate) struct Selector {
    /// The event, low eight bits.
    event_low: u8,
    /// Which part of the event.
    unit_mask: u8,
    /// Count at privilege levels above zero.
    pub(crate) user: bool,
    /// Count at privilege level zero.
    pub(crate) system: bool,
    /// Count transitions into the event rather than its occurrences.
    edge: bool,
    #[bits(1)]
    __: u8,
    /// Interrupt when the counter overflows.
    pub(crate) interrupt: bool,
    #[bits(1)]
    __: u8,
    /// Count at all.
    pub(crate) enabled: bool,
    /// Compare the per-cycle count below the mask rather than at or above it.
    inverted: bool,
    /// The per-cycle count compared against, or zero to count every event.
    count_mask: u8,
    /// The event, high four bits.
    #[bits(4)]
    event_high: u8,
    #[bits(4)]
    __: u8,
    /// Count only in guest mode.
    pub(crate) guest_only: bool,
    /// Count only in host mode.
    pub(crate) host_only: bool,
    #[bits(1)]
    __: u8,
    /// Count retire events precisely, where the processor offers it.
    precise: bool,
    #[bits(20)]
    __: u32,
}

/// Which guest a counter is counting in.
///
/// To the guest, the machine it runs on is its own and it is the host: the
/// processor's host mode is the guest running, and its guest mode is the
/// guest's own guest running. Neither is the processor's — every instruction
/// of either runs in the processor's guest mode, and nothing this hypervisor
/// runs is either.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// The guest, which is host mode to it.
    Guest,
    /// The guest's guest, which is guest mode to it.
    Inner,
}

impl Level {
    /// The level the control block `block` runs.
    #[must_use]
    pub const fn of(block: BlockId) -> Self {
        match block {
            BlockId::Primary => Self::Guest,
            BlockId::Auxiliary(_) => Self::Inner,
        }
    }
}

/// What a select counts, without where or whether.
///
/// The bits that choose the event and shape its count: two selects with the
/// same configuration count the same thing at the same place, and a cost
/// learned for one is a cost for the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Config(u64);

impl Selector {
    /// Whether the counter counts at `level`, for a guest whose own
    /// virtualization extension is enabled where `svme` says.
    ///
    /// APM Table 13-4: neither qualifier counts everywhere; either counts only
    /// while the extension is enabled; both count in both modes.
    pub(crate) const fn counts_in(self, level: Level, svme: bool) -> bool {
        match (self.host_only(), self.guest_only()) {
            (false, false) => true,
            _ if !svme => false,
            (true, true) => true,
            (true, false) => matches!(level, Level::Guest),
            (false, true) => matches!(level, Level::Inner),
        }
    }

    /// Whether the counter counts at privilege level `cpl` (APM Table 13-6).
    pub(crate) const fn counts_at(self, cpl: u8) -> bool {
        if cpl == 0 { self.system() } else { self.user() }
    }

    /// The select the machine is given for the guest's, counting where
    /// `enabled` says.
    ///
    /// Always qualified to the processor's guest mode, which is where every
    /// level of the guest runs and where nothing of this hypervisor's does;
    /// which level counts is decided by enabling the counter or not.
    pub(crate) const fn hardware(self, enabled: bool) -> Self {
        self.with_host_only(false)
            .with_guest_only(true)
            .with_enabled(enabled)
    }

    /// What the select counts.
    pub(crate) const fn config(self) -> Config {
        Config(self.into_bits() & CONFIG)
    }
}

impl Config {
    /// Whether this counts retired instructions, one per instruction and
    /// nothing else: the event, with no unit mask and no per-cycle shaping.
    pub(crate) const fn retired_instructions(self) -> bool {
        let select = Selector::from_bits(self.0);
        select.event_low() == RETIRED_INSTRUCTIONS
            && select.event_high() == 0
            && select.unit_mask() == 0
            && !select.edge()
            && !select.inverted()
            && select.count_mask() == 0
    }

    /// A select that counts this in host mode at privilege level zero, which
    /// is where this hypervisor runs an instruction to learn its cost.
    pub(crate) const fn measuring(self) -> Selector {
        Selector::from_bits(self.0)
            .with_system(true)
            .with_host_only(true)
            .with_enabled(true)
    }
}

/// The bits of a select that say what it counts.
const CONFIG: u64 = Selector::new()
    .with_event_low(u8::MAX)
    .with_unit_mask(u8::MAX)
    .with_edge(true)
    .with_inverted(true)
    .with_count_mask(u8::MAX)
    .with_event_high(0xF)
    .with_precise(true)
    .into_bits();

/// The retired-instructions event.
const RETIRED_INSTRUCTIONS: u8 = 0xC0;

#[cfg(test)]
mod tests {
    //! Where a select counts, and what the machine is given for it.

    use super::{Level, Selector};

    fn qualified(host: bool, guest: bool) -> Selector {
        Selector::new().with_host_only(host).with_guest_only(guest)
    }

    #[test]
    fn the_qualifiers_choose_a_level_only_while_the_extension_is_enabled() {
        for level in [Level::Guest, Level::Inner] {
            assert!(qualified(false, false).counts_in(level, false));
            assert!(qualified(false, false).counts_in(level, true));
            assert!(qualified(true, true).counts_in(level, true));
            for (host, guest) in [(true, false), (false, true), (true, true)] {
                assert!(!qualified(host, guest).counts_in(level, false));
            }
        }
        assert!(qualified(true, false).counts_in(Level::Guest, true));
        assert!(!qualified(true, false).counts_in(Level::Inner, true));
        assert!(qualified(false, true).counts_in(Level::Inner, true));
        assert!(!qualified(false, true).counts_in(Level::Guest, true));
    }

    #[test]
    fn the_machine_counts_only_in_guest_mode() {
        for (host, guest) in [(false, false), (true, false), (false, true), (true, true)] {
            let select = qualified(host, guest)
                .with_enabled(true)
                .with_interrupt(true);
            let hardware = select.hardware(false);
            assert!(hardware.guest_only() && !hardware.host_only() && !hardware.enabled());
            assert!(hardware.interrupt());
            assert_eq!(hardware.config(), select.config());
            assert!(select.hardware(true).enabled());
        }
    }

    #[test]
    fn privilege_follows_the_two_mode_bits() {
        let select = Selector::new();
        assert!(!select.counts_at(0) && !select.counts_at(3));
        assert!(select.with_system(true).counts_at(0));
        assert!(!select.with_system(true).counts_at(3));
        assert!(select.with_user(true).counts_at(3));
        assert!(!select.with_user(true).counts_at(0));
    }

    #[test]
    fn only_plain_retired_instructions_count_one_per_instruction() {
        let retired = Selector::new().with_event_low(0xC0);
        assert!(retired.config().retired_instructions());
        assert!(
            retired
                .with_system(true)
                .with_enabled(true)
                .config()
                .retired_instructions()
        );
        assert!(!retired.with_unit_mask(1).config().retired_instructions());
        assert!(!retired.with_count_mask(1).config().retired_instructions());
        assert!(!retired.with_edge(true).config().retired_instructions());
        assert!(!retired.with_event_high(1).config().retired_instructions());
        assert!(
            !Selector::new()
                .with_event_low(0xC2)
                .config()
                .retired_instructions()
        );
    }

    #[test]
    fn the_configuration_ignores_where_and_whether() {
        let select = Selector::new().with_event_low(0x76).with_unit_mask(3);
        let elsewhere = select
            .with_user(true)
            .with_system(true)
            .with_enabled(true)
            .with_interrupt(true)
            .with_host_only(true);
        assert_eq!(select.config(), elsewhere.config());
        assert_ne!(select.config(), select.with_count_mask(2).config());
    }
}
