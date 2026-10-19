//! SPD bus fixtures validate page restoration and prohibit EEPROM data writes.

use alloc::{vec, vec::Vec};

use pci::{Address, Bus as PciBus, Segment};

use super::{
    Bus, COMPLETE, DDR4_PAGE0, DEVICE_NACK, HUB_INTERFACE, HUB_MODE, HUB_NVM, HUB_PAGE_MASK,
    HUB_TYPE, ProbeError, inventory,
};
use crate::{
    proxy::{Completion, Protocol, Transaction},
    spd::Generation,
};

#[test]
fn ddr3_snapshot_reads_every_byte_and_leaves_a_pointer_only_handoff() {
    let mut bus = Device::new(Generation::Ddr3);
    let original = bus.memory.clone();
    let snapshots = inventory(&mut bus, address()).unwrap();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].bytes, original);
    assert_eq!(snapshots[0].pointer, 0);
    assert_eq!(bus.pointer, 0);
    assert!(bus.writes_are_non_nvm());
    assert_eq!(snapshots[0].endpoint.controller, address());
}

#[test]
fn ddr4_initial_page_one_is_discovered_and_restored_after_all_reads() {
    let mut bus = Device::new(Generation::Ddr4);
    bus.page = 1;
    let original = bus.memory.clone();
    let snapshots = inventory(&mut bus, address()).unwrap();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].bytes, original);
    assert_eq!(snapshots[0].ddr4_page, Some(1));
    assert_eq!(snapshots[0].pointer, 256);
    assert_eq!(bus.page, 1);
    assert_eq!(bus.pointer, 256);
    assert!(bus.writes_are_non_nvm());
}

#[test]
fn a_page_change_with_late_nack_is_verified_by_rpa() {
    let mut bus = Device::new(Generation::Ddr4);
    bus.selector_nack = true;
    let snapshots = inventory(&mut bus, address()).unwrap();
    assert_eq!(snapshots[0].bytes, bus.memory);
    assert_eq!(bus.page, 0);
}

#[test]
fn ddr4_read_failure_restores_original_page() {
    let mut bus = Device::new(Generation::Ddr4);
    bus.fail_at = Some(300);
    assert!(matches!(
        inventory(&mut bus, address()),
        Err(ProbeError::Transaction { .. })
    ));
    assert_eq!(bus.page, 0);
    assert!(bus.writes_are_non_nvm());
}

#[test]
fn ddr5_nvm_is_read_separately_from_registers_and_mode_is_restored() {
    let mut bus = Device::new(Generation::Ddr5);
    bus.mode = 5;
    bus.interface = 0x10;
    let original = bus.memory.clone();
    let snapshots = inventory(&mut bus, address()).unwrap();
    assert_eq!(snapshots[0].bytes, original);
    assert_eq!(snapshots[0].ddr5_mr11, Some(5));
    assert_eq!(snapshots[0].ddr5_mr18, Some(0x10));
    assert_eq!(snapshots[0].pointer, 5 * 128);
    assert_eq!(bus.mode, 5);
    assert_eq!(bus.pointer, 5 * 128);
    assert!(bus.writes_are_non_nvm());
}

#[test]
fn ddr5_read_failure_restores_mode_and_never_writes_nvm() {
    let mut bus = Device::new(Generation::Ddr5);
    bus.mode = 6;
    bus.fail_at = Some(380);
    assert!(matches!(
        inventory(&mut bus, address()),
        Err(ProbeError::Transaction { .. })
    ));
    assert_eq!(bus.mode, 6);
    assert!(bus.writes_are_non_nvm());
}

#[test]
fn unsupported_ddr5_two_byte_mode_is_left_unchanged() {
    let mut bus = Device::new(Generation::Ddr5);
    bus.mode = 0x0b;
    assert!(matches!(
        inventory(&mut bus, address()),
        Err(ProbeError::AddressMode { mode: 0x0b, .. })
    ));
    assert_eq!(bus.mode, 0x0b);
    assert!(bus.transactions.iter().all(|request| request.read));
}

#[test]
fn unknown_spd_address_responders_are_not_assumed_to_be_eeproms() {
    let mut bus = Device::new(Generation::Ddr3);
    bus.memory[2] = 0;
    let original = bus.memory.clone();
    assert!(inventory(&mut bus, address()).unwrap().is_empty());
    assert_eq!(bus.memory, original);
    assert!(bus.writes_are_non_nvm());
}

fn address() -> Address {
    Address::new(Segment::new(0), PciBus::new(0), 0x14, 0).unwrap()
}

struct Device {
    generation: Generation,
    memory: Vec<u8>,
    page: u8,
    mode: u8,
    interface: u8,
    pointer: usize,
    selector_nack: bool,
    fail_at: Option<usize>,
    transactions: Vec<Transaction>,
}

impl Device {
    fn new(generation: Generation) -> Self {
        let mut memory = vec![0x63; generation.bytes()];
        memory[1] = 0x10;
        memory[2] = generation.memory_type();
        memory[generation.serial_offset()..generation.serial_offset() + 4]
            .copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
        Self {
            generation,
            memory,
            page: 0,
            mode: 0,
            interface: 0,
            pointer: 0,
            selector_nack: false,
            fail_at: None,
            transactions: Vec::new(),
        }
    }

    fn writes_are_non_nvm(&self) -> bool {
        self.transactions.iter().all(|request| {
            request.read
                || request.protocol == Protocol::Byte
                || (self.generation == Generation::Ddr5 && request.command == HUB_MODE)
        })
    }

    fn read(&mut self, command: u8) -> Completion {
        let absolute = match self.generation {
            Generation::Ddr3 => usize::from(command),
            Generation::Ddr4 => usize::from(self.page) * 256 + usize::from(command),
            Generation::Ddr5 => {
                if command & HUB_NVM == 0 {
                    return success(match command {
                        0 => HUB_TYPE[0],
                        1 => HUB_TYPE[1],
                        2 => 0x10,
                        HUB_MODE => self.mode,
                        HUB_INTERFACE => self.interface,
                        _ => 0,
                    });
                }
                usize::from(self.mode & HUB_PAGE_MASK) * 128 + usize::from(command & !HUB_NVM)
            }
        };
        if self.fail_at == Some(absolute) {
            self.fail_at = None;
            return nack();
        }
        self.pointer = absolute + 1;
        success(self.memory[absolute])
    }
}

impl Bus for Device {
    fn execute(&mut self, request: &Transaction) -> Result<Completion, ProbeError> {
        self.transactions.push(*request);
        if request.address == DDR4_PAGE0 || request.address == DDR4_PAGE0 + 1 {
            if self.generation != Generation::Ddr4 {
                return Ok(nack());
            }
            if request.read {
                return Ok(if self.page == 0 { success(0) } else { nack() });
            }
            self.page = request.address - DDR4_PAGE0;
            return Ok(if self.selector_nack {
                nack()
            } else {
                success(0)
            });
        }
        if request.address != 0x50 {
            return Ok(nack());
        }
        if request.read {
            assert_eq!(request.protocol, Protocol::ByteData);
            return Ok(self.read(request.command));
        }
        if request.protocol == Protocol::Byte {
            self.pointer = match self.generation {
                Generation::Ddr3 => usize::from(request.command),
                Generation::Ddr4 => usize::from(self.page) * 256 + usize::from(request.command),
                Generation::Ddr5 => {
                    usize::from(self.mode & HUB_PAGE_MASK) * 128
                        + usize::from(request.command & !HUB_NVM)
                }
            };
        } else {
            assert_eq!(
                self.generation,
                Generation::Ddr5,
                "EEPROM data write during inventory"
            );
            assert_eq!(
                request.command, HUB_MODE,
                "hub configuration changed beyond MR11"
            );
            self.mode = request.data[0];
        }
        Ok(success(0))
    }
}

fn success(byte: u8) -> Completion {
    let mut data = [0; 32];
    data[0] = byte;
    Completion {
        status: COMPLETE,
        data,
        length: 1,
    }
}

fn nack() -> Completion {
    Completion {
        status: DEVICE_NACK,
        data: [0; 32],
        length: 0,
    }
}
