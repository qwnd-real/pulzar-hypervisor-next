//! A controller's PCI configuration space, as the layer reads it again.
//!
//! The guest's accesses to configuration space are not intercepted: what it
//! changes there is found by reading the space again at the moments that
//! matter — the guest's slow register writes and the watchdog — and comparing
//! with what was read last.

/// How a function signals its interrupts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signalling {
    /// The `INTx` pin: neither message mechanism is enabled.
    Pin,
    /// MSI.
    Msi,
    /// MSI-X.
    MsiX,
}

/// What the layer needs of a function's configuration space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a separate bit of the function's configuration space"
)]
pub struct ConfigSnapshot {
    /// Where BAR0 places the registers.
    pub bar: u64,
    /// Whether the command register enables memory space.
    pub memory_space: bool,
    /// Whether it enables bus mastering: the function's reach into memory.
    pub bus_master: bool,
    /// Whether the function is in D0.
    pub powered: bool,
    /// How it signals its interrupts.
    pub signalling: Signalling,
    /// Whether MSI-X holds every message back: the Function Mask of the MSI-X
    /// capability. Meaningless unless `signalling` is MSI-X.
    pub function_masked: bool,
}

/// What changed between two reads of the configuration space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Change {
    /// Nothing that matters.
    Unchanged,
    /// How the function signals its interrupts.
    Signalling,
    /// The registers are no longer where the layer intercepts them: BAR0
    /// moved.
    Moved,
    /// The function can no longer reach memory: bus mastering was disabled.
    Unreachable,
    /// The function left D0, losing its state.
    PowerLost,
}

impl ConfigSnapshot {
    /// Whether the function would write the message of an unmasked MSI-X entry
    /// now: MSI-X is how it signals, nothing masks the whole function, and it
    /// is powered and may master the bus.
    #[must_use]
    pub const fn message_open(&self) -> bool {
        matches!(self.signalling, Signalling::MsiX)
            && !self.function_masked
            && self.powered
            && self.bus_master
    }

    /// What changed from this read to `now`, the most consequential change
    /// first.
    #[must_use]
    pub fn change(&self, now: &Self) -> Change {
        if self.powered && !now.powered {
            Change::PowerLost
        } else if self.bar != now.bar {
            Change::Moved
        } else if self.bus_master && !now.bus_master {
            Change::Unreachable
        } else if self.signalling != now.signalling {
            Change::Signalling
        } else {
            Change::Unchanged
        }
    }
}

/// A function's configuration space, read on demand.
pub trait ConfigAccess {
    /// What the configuration space holds now.
    fn snapshot(&self) -> ConfigSnapshot;
}

#[cfg(test)]
mod tests {
    use super::{Change, ConfigSnapshot, Signalling};

    #[test]
    fn a_message_is_written_only_by_a_powered_unmasked_function_that_masters_the_bus() {
        let open = ConfigSnapshot {
            bar: 0,
            memory_space: true,
            bus_master: true,
            powered: true,
            signalling: Signalling::MsiX,
            function_masked: false,
        };
        assert!(open.message_open());
        assert!(
            !ConfigSnapshot {
                function_masked: true,
                ..open
            }
            .message_open()
        );
        assert!(
            !ConfigSnapshot {
                bus_master: false,
                ..open
            }
            .message_open()
        );
        assert!(
            !ConfigSnapshot {
                powered: false,
                ..open
            }
            .message_open()
        );
        for signalling in [Signalling::Pin, Signalling::Msi] {
            assert!(!ConfigSnapshot { signalling, ..open }.message_open());
        }
    }

    #[test]
    fn the_change_that_matters_most_is_the_one_reported() {
        let baseline = ConfigSnapshot {
            bar: 0xF000_0000,
            memory_space: true,
            bus_master: true,
            powered: true,
            signalling: Signalling::MsiX,
            function_masked: false,
        };
        let changed = |change: fn(&mut ConfigSnapshot)| {
            let mut now = baseline;
            change(&mut now);
            baseline.change(&now)
        };
        assert_eq!(changed(|_| {}), Change::Unchanged);
        assert_eq!(
            changed(|now| now.signalling = Signalling::Msi),
            Change::Signalling
        );
        assert_eq!(changed(|now| now.bus_master = false), Change::Unreachable);
        // Memory space switched off reaches nobody; where the registers come
        // back is what matters.
        assert_eq!(changed(|now| now.memory_space = false), Change::Unchanged);
        // The mask gates messages and is not a change of how they are made.
        assert_eq!(changed(|now| now.function_masked = true), Change::Unchanged);
        assert_eq!(changed(|now| now.bar = 0xE000_0000), Change::Moved);
        assert_eq!(
            changed(|now| {
                now.powered = false;
                now.bar = 0;
            }),
            Change::PowerLost
        );
    }
}
