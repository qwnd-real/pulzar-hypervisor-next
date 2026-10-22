//! The machine's idle states, as its firmware describes them.
//!
//! ACPI describes a processor's idle states two ways, and an operating system
//! may use either. The current one is `_CST`, an object under each processor
//! listing its states one package at a time: the register that enters the
//! state, its type, and what it costs. The older one is the processor block,
//! six bytes of ports a processor object names, two of which enter the second
//! and third states when read — offered only where the fixed description says
//! their latency is low enough to be worth it.
//!
//! What this hypervisor needs from either is the ports. A state entered through
//! a port is entered by reading it, and the read is what has to be intercepted:
//! the guest reads it with its interrupts masked, expecting any interrupt to
//! wake it, and an interrupt the hypervisor owes it is not one. The states
//! entered by an instruction are reached through that instruction, which is
//! intercepted whatever firmware says, and are kept here to be described.

use alloc::vec::Vec;

use log::info;
use spin::Once;
use svm::permissions::{IoRange, IoWidth};
use thiserror::Error;

/// One idle state of the machine's processors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cstate {
    /// How the state is entered.
    pub entry: Entry,
    /// How deep ACPI says it is.
    pub depth: Depth,
    /// The worst-case time to enter and leave it, in microseconds.
    pub latency: u32,
    /// The average power drawn in it, in milliwatts, where firmware says.
    pub power: u32,
}

impl Cstate {
    /// The state one `_CST` package describes: `register`, the buffer holding
    /// the generic register descriptor that enters it, and the three integers
    /// after it.
    ///
    /// # Errors
    ///
    /// [`Malformed`] for a buffer that is not one generic register descriptor
    /// of the two address spaces `_CST` allows, for a port beyond the port
    /// space, or for a type ACPI does not define.
    pub fn from_cst(
        register: &[u8],
        kind: u64,
        latency: u64,
        power: u64,
    ) -> Result<Self, Malformed> {
        Ok(Self {
            entry: Entry::from_descriptor(register)?,
            depth: Depth::from_type(kind)?,
            latency: saturated(latency),
            power: saturated(power),
        })
    }

    /// The state the processor block at `block`, `length` bytes long, offers
    /// at `depth`, where the fixed description gives entering and leaving it
    /// `latency` microseconds — or `None` where it offers none: the first
    /// state is the halt, the block is too short to hold the state's port, or
    /// the latency is the value ACPI says means the state is not supported.
    #[must_use]
    pub fn legacy(block: u32, length: u8, depth: Depth, latency: u16) -> Option<Self> {
        let (offset, limit) = match depth {
            Depth::C1 => return None,
            Depth::C2 => (LEVEL_2, LEVEL_2_LIMIT),
            Depth::C3 => (LEVEL_3, LEVEL_3_LIMIT),
        };
        if block == 0 || u32::from(length) <= offset || latency > limit {
            return None;
        }
        let port = u16::try_from(block.checked_add(offset)?).ok()?;
        Some(Self {
            entry: Entry::Port {
                port,
                width: IoWidth::Byte,
            },
            depth,
            latency: u32::from(latency),
            power: 0,
        })
    }
}

/// How an idle state is entered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// Reading this port, at this width.
    Port {
        /// The port.
        port: u16,
        /// How wide the read is.
        width: IoWidth,
    },
    /// An instruction of the processor vendor's, named by functional fixed
    /// hardware: the vendor's number, the class of instruction, and the
    /// address field, which for the native idle instruction is its hint.
    FixedHardware {
        /// Which vendor's encoding this is.
        vendor: u8,
        /// Which of the vendor's instructions it names.
        class: u8,
        /// What the instruction is given.
        address: u64,
    },
}

impl Entry {
    /// What the generic register descriptor in `descriptor` names.
    ///
    /// # Errors
    ///
    /// As [`Cstate::from_cst`].
    fn from_descriptor(descriptor: &[u8]) -> Result<Self, Malformed> {
        let fields = descriptor
            .get(..DESCRIPTOR_BYTES)
            .filter(|fields| fields[0] == DESCRIPTOR_TAG)
            .ok_or(Malformed::Descriptor)?;
        if u16::from_le_bytes([fields[1], fields[2]]) < DESCRIPTOR_LENGTH {
            return Err(Malformed::Descriptor);
        }
        let (space, bit_width, bit_offset, access) = (fields[3], fields[4], fields[5], fields[6]);
        let mut address = [0; 8];
        address.copy_from_slice(&fields[7..DESCRIPTOR_BYTES]);
        let address = u64::from_le_bytes(address);
        match space {
            SYSTEM_IO => Ok(Self::Port {
                port: u16::try_from(address).map_err(|_| Malformed::Port { address })?,
                width: port_width(access, bit_width),
            }),
            FIXED_HARDWARE => Ok(Self::FixedHardware {
                vendor: bit_width,
                class: bit_offset,
                address,
            }),
            space => Err(Malformed::Space { space }),
        }
    }
}

/// How deep an idle state is, as ACPI numbers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Depth {
    /// The halt's depth: the processor stops, its caches kept.
    C1,
    /// Deeper, with a latency the fixed description bounds.
    C2,
    /// Deepest: the processor may lose its caches' coherence while in it.
    C3,
}

impl Depth {
    /// The depth a `_CST` package's type names.
    ///
    /// # Errors
    ///
    /// [`Malformed::Type`] for any value but the three ACPI defines.
    const fn from_type(kind: u64) -> Result<Self, Malformed> {
        match kind {
            1 => Ok(Self::C1),
            2 => Ok(Self::C2),
            3 => Ok(Self::C3),
            kind => Err(Malformed::Type { kind }),
        }
    }
}

/// Why a `_CST` package was not one this crate could read.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum Malformed {
    /// The register is not one generic register descriptor.
    #[error("the register is not a generic register descriptor")]
    Descriptor,
    /// The register is in an address space `_CST` does not allow.
    #[error("the register is in address space {space:#x}, which an idle state is not entered in")]
    Space {
        /// The space.
        space: u8,
    },
    /// The register names a port beyond the port space.
    #[error("the register names port {address:#x}, beyond the port space")]
    Port {
        /// The address it names.
        address: u64,
    },
    /// The package's type is not one ACPI defines.
    #[error("the state's type is {kind}, which ACPI does not define")]
    Type {
        /// The type.
        kind: u64,
    },
}

/// Every idle state the machine's processors describe, each entered one way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cstates {
    states: Vec<Cstate>,
}

impl Cstates {
    /// No states at all.
    #[must_use]
    pub const fn new() -> Self {
        Self { states: Vec::new() }
    }

    /// Adds `state`, unless a state entered the same way is already here.
    ///
    /// Every processor of a machine describes its states, and they are almost
    /// always the same states: one way of entering a state is one state,
    /// whichever processor said so first.
    pub fn insert(&mut self, state: Cstate) {
        if self.states.iter().all(|known| known.entry != state.entry) {
            self.states.push(state);
        }
    }

    /// Every permission bit a read entering one of the states takes up.
    pub fn ports(&self) -> impl Iterator<Item = IoRange> + '_ {
        self.states.iter().filter_map(|state| match state.entry {
            Entry::Port { port, width } => Some(IoRange::operand(port, width)),
            Entry::FixedHardware { .. } => None,
        })
    }

    /// The state a read of `port` enters, if one does.
    #[must_use]
    pub fn port(&self, port: u16) -> Option<&Cstate> {
        self.states
            .iter()
            .find(|state| matches!(state.entry, Entry::Port { port: known, .. } if known == port))
    }

    /// Logs every state.
    pub fn describe(&self, who: &str) {
        if self.states.is_empty() {
            info!("{who}: the machine describes no idle state beyond the halt");
        }
        for state in &self.states {
            match state.entry {
                Entry::Port { port, width } => info!(
                    "{who}: idle state {:?} entered by a {}-byte read of port {port:#x}, {} us, \
                     {} mW",
                    state.depth,
                    width.bytes(),
                    state.latency,
                    state.power
                ),
                Entry::FixedHardware {
                    vendor,
                    class,
                    address,
                } => info!(
                    "{who}: idle state {:?} entered by vendor {vendor} instruction class {class} \
                     with {address:#x}, {} us, {} mW",
                    state.depth, state.latency, state.power
                ),
            }
        }
    }
}

/// Publishes the machine's idle states, for every processor to answer its
/// guest's reads of their ports by. Once: a later call leaves the first
/// states published, and answers with them.
pub fn publish(states: Cstates) -> &'static Cstates {
    MACHINE.call_once(|| states)
}

/// The machine's idle states, or `None` before they are published.
#[must_use]
pub fn machine() -> Option<&'static Cstates> {
    MACHINE.get()
}

/// The machine's idle states, once published.
static MACHINE: Once<Cstates> = Once::new();

/// How wide a port read a descriptor names is: its access size where it gives
/// one, its width where it gives only that, and a byte otherwise — which is
/// the width ACPI gives the processor block's level registers.
const fn port_width(access: u8, bit_width: u8) -> IoWidth {
    match (access, bit_width) {
        (2, _) | (0, 16) => IoWidth::Word,
        (3, _) | (0, 32) => IoWidth::Dword,
        _ => IoWidth::Byte,
    }
}

/// An integer of firmware's, in thirty-two bits, the largest standing in for
/// anything larger.
fn saturated(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// The tag of a generic register descriptor: a large resource item, number 2.
const DESCRIPTOR_TAG: u8 = 0x82;

/// The length a generic register descriptor's header gives the fields after
/// it.
const DESCRIPTOR_LENGTH: u16 = 12;

/// Bytes of a generic register descriptor: the tag, the length, and the
/// fields.
const DESCRIPTOR_BYTES: usize = 15;

/// The port address space.
const SYSTEM_IO: u8 = 0x01;

/// Functional fixed hardware: an instruction of the processor vendor's.
const FIXED_HARDWARE: u8 = 0x7F;

/// Where the processor block's level-2 register is.
const LEVEL_2: u32 = 4;

/// Where its level-3 register is.
const LEVEL_3: u32 = 5;

/// The largest level-2 latency that still means the state is supported.
const LEVEL_2_LIMIT: u16 = 100;

/// The largest level-3 latency that still means the state is supported.
const LEVEL_3_LIMIT: u16 = 1000;

#[cfg(test)]
mod tests {
    //! Descriptors as firmware writes them, the processor block's rules, and
    //! the table's handling of states described more than once.

    use alloc::{vec, vec::Vec};

    use svm::permissions::{IoRange, IoWidth};

    use super::{Cstate, Cstates, Depth, Entry, Malformed};

    /// A generic register descriptor naming `address` in `space`, followed by
    /// the end tag firmware puts after it.
    fn descriptor(space: u8, bit_width: u8, bit_offset: u8, access: u8, address: u64) -> Vec<u8> {
        let mut bytes = vec![0x82, 0x0C, 0x00, space, bit_width, bit_offset, access];
        bytes.extend_from_slice(&address.to_le_bytes());
        bytes.extend_from_slice(&[0x79, 0x00]);
        bytes
    }

    #[test]
    fn a_port_state_is_entered_by_a_read_of_its_width() {
        let state = Cstate::from_cst(&descriptor(0x01, 8, 0, 1, 0x414), 2, 18, 0).expect("valid");
        assert_eq!(
            state,
            Cstate {
                entry: Entry::Port {
                    port: 0x414,
                    width: IoWidth::Byte
                },
                depth: Depth::C2,
                latency: 18,
                power: 0,
            }
        );
        for (access, bit_width, width) in [
            (2, 0, IoWidth::Word),
            (3, 0, IoWidth::Dword),
            (0, 16, IoWidth::Word),
            (0, 32, IoWidth::Dword),
            (0, 0, IoWidth::Byte),
        ] {
            let entry = Cstate::from_cst(&descriptor(0x01, bit_width, 0, access, 0x415), 3, 350, 0)
                .expect("valid")
                .entry;
            assert_eq!(entry, Entry::Port { port: 0x415, width });
        }
    }

    #[test]
    fn a_fixed_hardware_state_keeps_the_vendors_fields() {
        let state =
            Cstate::from_cst(&descriptor(0x7F, 1, 2, 1, 0x20), 2, 100, 1500).expect("valid");
        assert_eq!(
            state.entry,
            Entry::FixedHardware {
                vendor: 1,
                class: 2,
                address: 0x20
            }
        );
        assert_eq!(state.power, 1500);
    }

    #[test]
    fn what_is_not_a_state_firmware_may_describe_is_refused() {
        assert_eq!(
            Cstate::from_cst(&descriptor(0x00, 8, 0, 1, 0x1000), 2, 1, 0),
            Err(Malformed::Space { space: 0 })
        );
        assert_eq!(
            Cstate::from_cst(&descriptor(0x01, 8, 0, 1, 0x1_0000), 2, 1, 0),
            Err(Malformed::Port { address: 0x1_0000 })
        );
        assert_eq!(
            Cstate::from_cst(&descriptor(0x01, 8, 0, 1, 0x414), 4, 1, 0),
            Err(Malformed::Type { kind: 4 })
        );
        let mut short = descriptor(0x01, 8, 0, 1, 0x414);
        short.truncate(10);
        assert_eq!(
            Cstate::from_cst(&short, 2, 1, 0),
            Err(Malformed::Descriptor)
        );
        let mut retagged = descriptor(0x01, 8, 0, 1, 0x414);
        retagged[0] = 0x86;
        assert_eq!(
            Cstate::from_cst(&retagged, 2, 1, 0),
            Err(Malformed::Descriptor)
        );
    }

    #[test]
    fn the_processor_block_offers_a_level_only_where_its_latency_says_so() {
        let level_2 = Cstate::legacy(0x410, 6, Depth::C2, 100).expect("supported");
        assert_eq!(
            level_2.entry,
            Entry::Port {
                port: 0x414,
                width: IoWidth::Byte
            }
        );
        let level_3 = Cstate::legacy(0x410, 6, Depth::C3, 1000).expect("supported");
        assert_eq!(
            level_3.entry,
            Entry::Port {
                port: 0x415,
                width: IoWidth::Byte
            }
        );
        assert_eq!(Cstate::legacy(0x410, 6, Depth::C2, 101), None);
        assert_eq!(Cstate::legacy(0x410, 6, Depth::C3, 1001), None);
        assert_eq!(Cstate::legacy(0x410, 6, Depth::C1, 0), None);
        assert_eq!(Cstate::legacy(0x410, 5, Depth::C3, 10), None);
        assert_eq!(Cstate::legacy(0, 6, Depth::C2, 10), None);
        assert_eq!(Cstate::legacy(0xFFFF, 6, Depth::C2, 10), None);
    }

    #[test]
    fn a_state_entered_one_way_is_one_state() {
        let mut states = Cstates::new();
        let first = Cstate::legacy(0x410, 6, Depth::C2, 20).expect("supported");
        states.insert(first);
        states.insert(Cstate {
            latency: 99,
            ..first
        });
        states.insert(Cstate::legacy(0x410, 6, Depth::C3, 300).expect("supported"));
        assert_eq!(states.port(0x414), Some(&first));
        assert_eq!(states.port(0x413), None);
        let ports: Vec<_> = states.ports().collect();
        assert_eq!(
            ports,
            [
                IoRange::operand(0x414, IoWidth::Byte),
                IoRange::operand(0x415, IoWidth::Byte)
            ]
        );
    }
}
