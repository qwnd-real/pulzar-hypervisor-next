//! A core counter's event select, and where it asks to count.

use bitfield_struct::bitfield;
use vcpu::BlockId;

/// A core performance event-select register (APM Figure 13-11), down to the
/// bits this crate acts on.
///
/// Everything else in it is the guest's to choose and the machine's to judge,
/// and travels with the value untouched.
#[bitfield(u64)]
pub(crate) struct Selector {
    #[bits(22)]
    __: u32,
    /// Count at all.
    pub(crate) enabled: bool,
    #[bits(17)]
    __: u32,
    /// Count only in guest mode.
    pub(crate) guest_only: bool,
    /// Count only in host mode.
    pub(crate) host_only: bool,
    #[bits(22)]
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
}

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
            let select = qualified(host, guest).with_enabled(true);
            let hardware = select.hardware(false);
            assert!(hardware.guest_only() && !hardware.host_only() && !hardware.enabled());
            assert!(select.hardware(true).enabled());
        }
    }

    #[test]
    fn a_select_travels_whole_but_for_the_qualifiers_and_enable() {
        let select = Selector::from_bits(0x0003_0076 | 3 << 40);
        let hardware = select.hardware(true);
        assert_eq!(hardware.into_bits(), 0x0003_0076 | 1 << 22 | 1 << 40);
        assert_eq!(
            select.with_enabled(true).hardware(true).into_bits(),
            hardware.into_bits()
        );
    }
}
