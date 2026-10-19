//! Native register sequencing, bounded abort, and payload provenance checks.

use alloc::{collections::VecDeque, vec, vec::Vec};

use super::{
    BLOCK_DATA, COMMAND, CONTROL, DATA0, DATA1, HardwareError, INTERRUPT_ENABLE, KILL,
    POLL_ATTEMPTS, POLL_MICROS, Registers, START, STATUS, run,
};
use crate::proxy::{Protocol, Transaction};

#[test]
fn a_native_word_read_masks_interrupts_and_keeps_completion_latched() {
    let mut registers = Fake::new([0, 0, 1, 2]);
    registers.values[usize::from(DATA0)] = 0x34;
    registers.values[usize::from(DATA1)] = 0x12;
    let mut request = request(Protocol::WordData, true);
    request.control |= INTERRUPT_ENABLE;
    let result = run(&mut registers, &request).unwrap();
    assert_eq!(result.status, 2);
    assert_eq!(result.length, 2);
    assert_eq!(&result.data[..2], &[0x34, 0x12]);
    assert!(
        registers
            .trace
            .contains(&Access::Write(CONTROL, 0x0c | START))
    );
    assert_eq!(
        registers
            .trace
            .iter()
            .filter(|access| matches!(access, Access::Write(STATUS, _)))
            .count(),
        1,
    );
    assert_eq!(registers.trace.last(), Some(&Access::Read(DATA1)));
}

#[test]
fn target_errors_never_read_stale_payload_registers() {
    for error in [4, 8, 16] {
        let mut registers = Fake::new([0, 0, error]);
        let result = run(&mut registers, &request(Protocol::WordData, true)).unwrap();
        assert_eq!(result.status, error);
        assert_eq!(result.length, 0);
        assert!(
            !registers
                .trace
                .iter()
                .any(|access| { matches!(access, Access::Read(DATA0 | DATA1 | BLOCK_DATA)) })
        );
    }
}

#[test]
fn block_reads_use_the_native_count_and_rewind_before_fifo_access() {
    let mut registers = Fake::new([0, 0, 2]);
    registers.values[usize::from(DATA0)] = 3;
    registers.fifo = VecDeque::from([0x45, 0x46, 0x47]);
    let result = run(&mut registers, &request(Protocol::Block, true)).unwrap();
    assert_eq!(result.length, 3);
    assert_eq!(&result.data[..3], &[0x45, 0x46, 0x47]);
    assert!(registers.trace.ends_with(&[
        Access::Read(DATA0),
        Access::Read(CONTROL),
        Access::Read(BLOCK_DATA),
        Access::Read(BLOCK_DATA),
        Access::Read(BLOCK_DATA),
    ]));
}

#[test]
fn malformed_block_counts_do_not_consume_fifo_bytes() {
    for count in [0, 33, u8::MAX] {
        let mut registers = Fake::new([0, 0, 2]);
        registers.values[usize::from(DATA0)] = count;
        assert!(
            matches!(run(&mut registers, &request(Protocol::Block, true)),
            Err(HardwareError::BlockCount(value)) if value == count)
        );
        assert!(!registers.trace.contains(&Access::Read(BLOCK_DATA)));
    }
}

#[test]
fn timeout_kills_once_and_waits_for_abort_before_returning() {
    let mut statuses = vec![0, 0];
    statuses.extend(core::iter::repeat_n(1, POLL_ATTEMPTS + 3));
    statuses.push(16);
    let mut registers = Fake::new(statuses);
    assert!(matches!(
        run(&mut registers, &request(Protocol::ByteData, true)),
        Err(HardwareError::Timeout)
    ));
    assert_eq!(
        registers
            .trace
            .iter()
            .filter(|access| { **access == Access::Write(CONTROL, 8 | START) })
            .count(),
        1
    );
    assert!(registers.trace.ends_with(&[
        Access::Delay(POLL_MICROS),
        Access::Read(STATUS),
        Access::Write(CONTROL, 8),
    ]));
    assert!(registers.trace.contains(&Access::Write(CONTROL, 8 | KILL)));
}

#[test]
fn an_unabortable_packet_is_distinct_from_an_idle_controller() {
    let mut registers = Fake::new([0, 0]);
    registers.default_status = 1;
    assert!(matches!(
        run(&mut registers, &request(Protocol::ByteData, true)),
        Err(HardwareError::Stuck)
    ));
    let delays = registers
        .trace
        .iter()
        .filter(|access| matches!(access, Access::Delay(_)))
        .count();
    assert_eq!(delays, POLL_ATTEMPTS * 2);
}

#[test]
fn unsupported_and_invalid_packets_have_no_register_side_effects() {
    for protocol in [
        Protocol::ProcessCall,
        Protocol::I2cBlock,
        Protocol::BlockProcessCall,
    ] {
        let mut registers = Fake::new([]);
        assert!(matches!(
            run(&mut registers, &request(protocol, true)),
            Err(HardwareError::UnsupportedPacket)
        ));
        assert!(registers.trace.is_empty());
    }
    let mut registers = Fake::new([]);
    assert!(matches!(
        run(&mut registers, &request(Protocol::Block, false)),
        Err(HardwareError::InvalidPacket)
    ));
    assert!(registers.trace.is_empty());
}

#[test]
fn receive_byte_ignores_the_command_register_and_uses_data0() {
    let mut registers = Fake::new([0, 0, 2]);
    registers.values[usize::from(DATA0)] = 0xad;
    let result = run(&mut registers, &request(Protocol::Byte, true)).unwrap();
    assert_eq!(result.data[0], 0xad);
    assert!(
        !registers
            .trace
            .iter()
            .any(|access| matches!(access, Access::Write(COMMAND, _)))
    );
}

fn request(protocol: Protocol, read: bool) -> Transaction {
    Transaction {
        address: 0x50,
        read,
        protocol,
        command: 0x7a,
        data: [0; 32],
        length: 0,
        control: protocol.selector(),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Access {
    Read(u16),
    Write(u16, u8),
    Delay(u64),
}

struct Fake {
    statuses: VecDeque<u8>,
    default_status: u8,
    values: [u8; 8],
    fifo: VecDeque<u8>,
    trace: Vec<Access>,
}

impl Fake {
    fn new(statuses: impl IntoIterator<Item = u8>) -> Self {
        Self {
            statuses: statuses.into_iter().collect(),
            default_status: 0,
            values: [0; 8],
            fifo: VecDeque::new(),
            trace: Vec::new(),
        }
    }
}

impl Registers for Fake {
    fn read(&mut self, offset: u16) -> u8 {
        self.trace.push(Access::Read(offset));
        match offset {
            STATUS => self.statuses.pop_front().unwrap_or(self.default_status),
            BLOCK_DATA => self.fifo.pop_front().unwrap(),
            _ => self.values[usize::from(offset)],
        }
    }

    fn write(&mut self, offset: u16, value: u8) {
        self.trace.push(Access::Write(offset, value));
    }

    fn delay(&mut self, micros: u64) -> Result<(), HardwareError> {
        self.trace.push(Access::Delay(micros));
        Ok(())
    }
}
