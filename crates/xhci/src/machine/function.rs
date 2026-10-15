//! A controller's PCI function as the layer reads it again, and the guest's
//! interrupts it makes.

use log::trace;

use crate::{
    config::{ConfigAccess, ConfigSnapshot, Signalling},
    controller::{Deliver, Nanos},
    interrupt::Message,
    layout::InterrupterTarget,
    mmio::join,
};

/// A controller's function, whose configuration space is read on demand.
#[derive(Clone, Copy, Debug)]
pub struct Function {
    /// The function, as the survey found it.
    function: &'static pci::Function,
}

impl Function {
    /// The function `function`.
    pub(super) const fn new(function: &'static pci::Function) -> Self {
        Self { function }
    }

    /// The function, as the survey found it.
    #[must_use]
    pub const fn surveyed(&self) -> &'static pci::Function {
        self.function
    }

    /// What the survey read, for a function whose configuration space can no
    /// longer be read: the answer that changes nothing.
    fn surveyed_snapshot(self) -> ConfigSnapshot {
        let function = self.function;
        let msi_x = function.msi_x();
        let msi = function.msi();
        let live = pci::Live {
            command: function.command(),
            power_state: function.power_state(),
            base: [0; 2],
            msi: msi.is_some_and(|msi| msi.on()),
            msi_x: msi_x.is_some_and(|msi_x| msi_x.on()),
            msi_x_masked: msi_x.is_some_and(|msi_x| msi_x.masked()),
        };
        ConfigSnapshot {
            bar: self.surveyed_bar(),
            ..snapshot(&live, self.wide())
        }
    }

    /// Whether BAR0 is a 64-bit register, whose upper half is BAR1.
    fn wide(self) -> bool {
        matches!(
            self.function.bars().first(),
            Some(pci::bar::Bar::Memory {
                width: pci::bar::Width::Bits64,
                ..
            })
        )
    }

    /// Where the survey found BAR0 placing the registers.
    fn surveyed_bar(self) -> u64 {
        self.function
            .bars()
            .first()
            .and_then(|bar| bar.memory_base())
            .map_or(0, x86_64::PhysAddr::as_u64)
    }
}

impl ConfigAccess for Function {
    fn snapshot(&self) -> ConfigSnapshot {
        pci::live(self.function).map_or_else(
            |_| self.surveyed_snapshot(),
            |live| snapshot(&live, self.wide()),
        )
    }
}

/// Bits of a memory BAR below its base: the type and prefetch flags.
const BAR_FLAGS: u64 = 16;

/// What `live` says, BAR0 being 64 bits wide if `wide`.
fn snapshot(live: &pci::Live, wide: bool) -> ConfigSnapshot {
    let [low, high] = live.base;
    let raw = if wide {
        join(low, high)
    } else {
        u64::from(low)
    };
    ConfigSnapshot {
        bar: raw - raw % BAR_FLAGS,
        memory_space: live.command.memory_space(),
        bus_master: live.command.bus_master(),
        powered: live.power_state == 0,
        signalling: if live.msi_x {
            Signalling::MsiX
        } else if live.msi {
            Signalling::Msi
        } else {
            Signalling::Pin
        },
        function_masked: live.msi_x_masked,
    }
}

/// The interrupts the layer makes, written into the guest's interrupt
/// controllers as the function's messages would be.
#[derive(Clone, Copy, Debug, Default)]
pub struct Messages;

impl Deliver for Messages {
    fn message(&self, interrupter: InterrupterTarget, message: Message, _now: Nanos) {
        if let Err(error) = vlapic::deliver_message(message.address, message.data) {
            // A message the guest's controllers cannot place is one the
            // function's own write would not have delivered either.
            trace!(
                "xhci: interrupter {} wrote a message nobody took: {error}",
                interrupter.get()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::snapshot;
    use crate::config::Signalling;

    fn live(msi: bool, msi_x: bool) -> pci::Live {
        pci::Live {
            command: pci::header::Command::new()
                .with_memory_space(true)
                .with_bus_master(true),
            power_state: 0,
            base: [0xF000_000C, 0x1],
            msi,
            msi_x,
            msi_x_masked: false,
        }
    }

    #[test]
    fn a_read_says_where_the_registers_are_and_how_interrupts_go() {
        let both = snapshot(&live(true, true), true);
        assert_eq!(both.bar, 0x1_F000_0000);
        assert_eq!(both.signalling, Signalling::MsiX);
        assert!(both.message_open());
        let narrow = snapshot(&live(true, false), false);
        assert_eq!(narrow.bar, 0xF000_0000);
        assert_eq!(narrow.signalling, Signalling::Msi);
        assert_eq!(
            snapshot(&live(false, false), true).signalling,
            Signalling::Pin
        );
    }
}
