//! Native register sequencing, bounded abort, and payload provenance checks.

use alloc::{collections::VecDeque, vec, vec::Vec};
use core::time::Duration;

use super::{
    BLOCK_DATA, Budget, COMMAND, CONTROL, DATA0, DATA1, HardwareError, INTERRUPT_ENABLE, KILL,
    OPERATION_MICROS, POLL_ATTEMPTS, POLL_MICROS, Registers, START, STATUS,
};
use crate::{
    proxy::{Protocol, Transaction},
    spd::{Generation, Serial, Spd},
    transport::{Endpoint, Transport},
};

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
fn a_ddr3_program_and_readback_share_one_whole_operation_wait_bound() {
    let mut bytes = [0; 256];
    bytes[1] = 0x10;
    bytes[2] = Generation::Ddr3.memory_type();
    let endpoint = Endpoint::new(
        0x50,
        Spd::parse(&bytes).unwrap(),
        Serial::new([1, 2, 3, 4]),
        0,
        0,
        0,
    )
    .unwrap();
    let mut transport = Transport::new(0, vec![endpoint]).unwrap();
    let mut statuses = vec![0, 0, 2];
    for _ in 0..64 {
        statuses.extend([0, 0]);
        statuses.extend(core::iter::repeat_n(1, POLL_ATTEMPTS - 1));
        statuses.push(4);
    }
    let mut registers = Fake::new(statuses);
    let mut transaction = request(Protocol::ByteData, false);
    transaction.length = 1;
    let mut budget = Budget::start();
    let result = crate::service::run_transport(&mut transport, &transaction, |packet| {
        super::run(&mut registers, packet, &mut budget)
    });
    assert!(matches!(result, Err(HardwareError::OperationTimeout)));
    let waited: u64 = registers
        .trace
        .iter()
        .filter_map(|access| match access {
            Access::Delay(micros) => Some(micros),
            _ => None,
        })
        .sum();
    assert!(
        waited <= OPERATION_MICROS,
        "whole operation waited {waited} us"
    );
}

#[test]
fn busy_recovery_retains_all_obligations_until_native_idle() {
    let mut ownership = ownership();
    let mut registers = Fake::new([]);
    registers.default_status = 1;
    registers.values[usize::from(CONTROL)] = 8 | INTERRUPT_ENABLE;
    registers.values[usize::from(DATA0)] = 0xa5;
    let mut imc = Fake::new([]);
    let mut budget = Budget::start();
    assert!(matches!(
        super::restore_ownership(
            &mut ownership,
            &mut budget,
            &mut registers,
            &mut imc,
            |_, _| { panic!("BUSY must be checked before restoring the mux") }
        ),
        Err(HardwareError::Stuck)
    ));
    assert_eq!(ownership.previous_mux, Some((0x2c, 0x82)));
    assert!(ownership.semaphore && ownership.sleeping);
    assert!(imc.trace.is_empty());
    assert_eq!(registers.values[usize::from(DATA0)], 0xa5);
    assert_eq!(
        registers.trace,
        [
            Access::Read(CONTROL),
            Access::Write(CONTROL, 8),
            Access::Read(STATUS),
        ]
    );

    registers.default_status = 16;
    imc.ack_after = Some(0);
    let mut restored_mux = None;
    super::restore_ownership(
        &mut ownership,
        &mut Budget::start(),
        &mut registers,
        &mut imc,
        |register, before| {
            restored_mux = Some((register, before));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(restored_mux, Some((0x2c, 0x82)));
    assert!(ownership.previous_mux.is_none());
    assert!(!ownership.semaphore && !ownership.sleeping);
    assert!(registers.trace.contains(&Access::Write(
        super::SLAVE_CONTROL,
        super::SEMAPHORE_RELEASE
    )));
    assert_eq!(registers.values[usize::from(CONTROL)] & INTERRUPT_ENABLE, 0);
}

#[test]
fn failed_mux_restore_cannot_release_semaphore_or_notify_imc() {
    let mut ownership = ownership();
    let mut registers = Fake::new([]);
    let mut imc = Fake::new([]);
    assert!(matches!(
        super::restore_ownership(
            &mut ownership,
            &mut Budget::start(),
            &mut registers,
            &mut imc,
            |_, _| { Err(HardwareError::NoAlias) }
        ),
        Err(HardwareError::NoAlias)
    ));
    assert_eq!(ownership.previous_mux, Some((0x2c, 0x82)));
    assert!(ownership.semaphore && ownership.sleeping);
    assert!(imc.trace.is_empty());
    assert!(
        !registers
            .trace
            .iter()
            .any(|access| matches!(access, Access::Write(super::SLAVE_CONTROL, _)))
    );
}

#[test]
fn imc_cleanup_exhaustion_retains_only_the_remaining_obligations() {
    let mut ownership = ownership();
    let mut registers = Fake::new([]);
    let mut imc = Fake::new([]);
    let mut budget = Budget::start();
    let work = OPERATION_MICROS - 2 * super::OWNERSHIP_MICROS;
    budget.delay(&mut registers, work).unwrap();
    imc.elapsed = registers.elapsed;
    assert!(matches!(
        super::restore_ownership(
            &mut ownership,
            &mut budget,
            &mut registers,
            &mut imc,
            |_, _| Ok(())
        ),
        Err(HardwareError::OperationTimeout)
    ));
    assert!(ownership.previous_mux.is_none());
    assert!(ownership.semaphore && ownership.sleeping);
    assert_eq!(imc.elapsed, OPERATION_MICROS);
    assert!(
        !registers
            .trace
            .iter()
            .any(|access| matches!(access, Access::Write(super::SLAVE_CONTROL, _)))
    );

    registers.elapsed = imc.elapsed;
    imc.ack_after = Some(imc.elapsed);
    super::restore_ownership(
        &mut ownership,
        &mut Budget::start(),
        &mut registers,
        &mut imc,
        |_, _| panic!("the already restored mux must not be restored twice"),
    )
    .unwrap();
    assert!(!ownership.semaphore && !ownership.sleeping);
}

#[test]
fn a_packet_abort_inherits_work_already_spent_and_keeps_irq_masked() {
    let mut registers = Fake::new([0, 0]);
    registers.default_status = 1;
    let mut budget = Budget::start();
    budget
        .delay(&mut registers, OPERATION_MICROS - POLL_MICROS)
        .unwrap();
    assert!(matches!(
        super::run(
            &mut registers,
            &request(Protocol::ByteData, true),
            &mut budget
        ),
        Err(HardwareError::Stuck)
    ));
    assert_eq!(registers.elapsed, OPERATION_MICROS);
    assert!(registers.trace.contains(&Access::Write(CONTROL, 8 | KILL)));
    assert_eq!(registers.values[usize::from(CONTROL)], 8);
}

#[test]
fn semaphore_acquisition_uses_the_budget_left_by_recovery() {
    let mut registers = Fake::new([]);
    registers.semaphore_denied = true;
    let mut budget = Budget::start();
    budget
        .delay(
            &mut registers,
            OPERATION_MICROS - 2 * super::OWNERSHIP_MICROS,
        )
        .unwrap();
    assert!(matches!(
        super::acquire(&mut registers, &mut budget),
        Err(HardwareError::OperationTimeout)
    ));
    assert_eq!(registers.elapsed, OPERATION_MICROS);
}

#[test]
fn elapsed_time_without_polling_also_exhausts_the_operation() {
    let mut registers = Fake::new([]);
    let mut budget = Budget::start();
    budget.check(&mut registers).unwrap();
    registers.elapsed = OPERATION_MICROS + 1;
    assert!(matches!(
        super::run(
            &mut registers,
            &request(Protocol::ByteData, true),
            &mut budget
        ),
        Err(HardwareError::OperationTimeout)
    ));
    assert!(registers.trace.is_empty());
}

#[test]
fn preexisting_busy_has_no_transaction_setup_or_start_side_effects() {
    let mut registers = Fake::new([]);
    registers.default_status = 1;
    assert!(matches!(
        run(&mut registers, &request(Protocol::ByteData, true)),
        Err(HardwareError::Busy)
    ));
    assert!(!registers.trace.iter().any(|access| {
        matches!(access, Access::Write(STATUS | COMMAND | super::ADDRESS, _))
            || matches!(access, Access::Write(CONTROL, control) if control & START != 0)
    }));
}

#[test]
fn an_unavailable_or_retained_completion_is_masked_before_rejection() {
    for (status, pending) in [(0, false), (1, false), (2, true)] {
        let mut registers = Fake::new([status]);
        registers.values[usize::from(CONTROL)] = 8 | INTERRUPT_ENABLE;
        assert!(matches!(
            super::signal(&mut registers, true, pending),
            Err(HardwareError::NoCompletionSignal)
        ));
        assert_eq!(registers.values[usize::from(CONTROL)], 8);
        assert_eq!(
            registers.trace,
            [
                Access::Read(CONTROL),
                Access::Write(CONTROL, 8),
                Access::Read(STATUS),
            ]
        );
    }
}

fn ownership() -> super::Ownership {
    super::Ownership {
        base: crate::amd::BaseSource::Pm { offset: 0x2c }
            .decode(0xb01, None)
            .unwrap(),
        semaphore: true,
        sleeping: true,
        previous_mux: Some((0x2c, 0x82)),
    }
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

fn run(
    registers: &mut Fake,
    transaction: &Transaction,
) -> Result<crate::proxy::Completion, HardwareError> {
    super::run(registers, transaction, &mut Budget::start())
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
    values: [u8; 256],
    fifo: VecDeque<u8>,
    trace: Vec<Access>,
    elapsed: u64,
    ack_after: Option<u64>,
    semaphore_denied: bool,
}

impl Fake {
    fn new(statuses: impl IntoIterator<Item = u8>) -> Self {
        Self {
            statuses: statuses.into_iter().collect(),
            default_status: 0,
            values: [0; 256],
            fifo: VecDeque::new(),
            trace: Vec::new(),
            elapsed: 0,
            ack_after: None,
            semaphore_denied: false,
        }
    }
}

impl Registers for Fake {
    fn read(&mut self, offset: u16) -> u8 {
        self.trace.push(Access::Read(offset));
        match offset {
            STATUS => self.statuses.pop_front().unwrap_or(self.default_status),
            BLOCK_DATA => self.fifo.pop_front().unwrap(),
            super::SLAVE_CONTROL if self.semaphore_denied => 0,
            offset
                if offset == u16::from(super::IMC_RESPONSE_REGISTER)
                    && self.ack_after.is_some_and(|at| self.elapsed >= at) =>
            {
                super::IMC_ACKNOWLEDGE
            }
            _ => self.values[usize::from(offset)],
        }
    }

    fn write(&mut self, offset: u16, value: u8) {
        self.trace.push(Access::Write(offset, value));
        if offset != STATUS {
            self.values[usize::from(offset)] = value;
        }
    }

    fn delay(&mut self, micros: u64) -> Result<(), HardwareError> {
        self.trace.push(Access::Delay(micros));
        self.elapsed += micros;
        Ok(())
    }

    fn now(&mut self) -> Result<Duration, HardwareError> {
        Ok(Duration::from_micros(self.elapsed))
    }
}
