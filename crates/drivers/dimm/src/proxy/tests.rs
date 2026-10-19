//! Register-latch, operand atomicity and FIFO behavior without physical I/O.

use super::{
    BLOCK_BYTES, Completion, Controller, Protocol, STATUS_BUSY, STATUS_COMPLETE,
    STATUS_DEVICE_ERROR, STATUS_FAILED,
};

fn complete(data: &[u8]) -> Completion {
    let mut result = Completion {
        status: STATUS_COMPLETE,
        data: [0; BLOCK_BYTES],
        length: u8::try_from(data.len()).unwrap(),
    };
    result.data[..data.len()].copy_from_slice(data);
    result
}

fn start(controller: &mut Controller, protocol: Protocol, command: u8) {
    controller
        .write(3, 2, u32::from(command) | 0xa1_00)
        .unwrap();
    controller
        .write(2, 1, u32::from(protocol.selector() | 0x40))
        .unwrap()
        .unwrap();
}

#[test]
fn start_captures_the_complete_operand_and_ignores_later_setup() {
    let mut controller = Controller::default();
    let request = controller.write(2, 4, 0x55_a1_7a_4c).unwrap().unwrap();
    assert_eq!(request.protocol, Protocol::WordData);
    assert_eq!(request.command, 122);
    assert_eq!(request.address, 0x50);
    assert!(request.read);
    assert_eq!(request.data[0], 0x55);
    assert_eq!(controller.read(0, 1).unwrap(), u32::from(STATUS_BUSY));
    assert!(controller.write(2, 4, 0x66_a3_90_48).unwrap().is_none());
    controller.complete(complete(&[0x12, 0x34]));
    assert_eq!(controller.read(5, 2).unwrap(), 0x3412);
    assert_eq!(controller.read(3, 2).unwrap(), 0xa390);
}

#[test]
fn completed_data_survives_status_clear_busy_and_error() {
    let mut controller = Controller::default();
    start(&mut controller, Protocol::WordData, 121);
    controller.complete(complete(&[0xab, 0xcd]));
    controller.write(0, 1, 0xff).unwrap();
    assert_eq!(controller.read(6, 1).unwrap(), 0xcd);
    assert_eq!(controller.read(5, 1).unwrap(), 0xab);
    start(&mut controller, Protocol::ByteData, 88);
    assert_eq!(controller.read(5, 2).unwrap(), 0xcdab);
    controller.complete(Completion {
        status: STATUS_DEVICE_ERROR,
        ..complete(&[9])
    });
    assert_eq!(controller.read(5, 2).unwrap(), 0xcdab);
    assert_eq!(
        controller.read(0, 1).unwrap(),
        u32::from(STATUS_DEVICE_ERROR)
    );
}

#[test]
fn control_reads_rewind_the_fifo_including_wider_operands() {
    let mut controller = Controller::default();
    start(&mut controller, Protocol::Block, 120);
    controller.complete(complete(&[17, 18, 19]));
    assert_eq!(controller.read(7, 1).unwrap(), 17);
    assert_eq!(controller.read(7, 1).unwrap(), 18);
    controller.read(0, 4).unwrap();
    assert_eq!(controller.read(7, 1).unwrap(), 17);
    assert_eq!(controller.read(5, 1).unwrap(), 3);
    controller.read(2, 1).unwrap();
    for expected in [17, 18, 19] {
        assert_eq!(controller.read(7, 1).unwrap(), expected);
    }
}

#[test]
fn block_writes_capture_all_fifo_bytes_and_count() {
    let mut controller = Controller::default();
    controller.write(3, 4, 0x00_03_a0_11).unwrap();
    controller.read(2, 1).unwrap();
    for byte in [0xab, 0xcd, 0xef] {
        controller.write(7, 1, byte).unwrap();
    }
    let request = controller.write(2, 1, 0x54).unwrap().unwrap();
    assert_eq!(request.length, 3);
    assert_eq!(&request.data[..3], &[0xab, 0xcd, 0xef]);
    assert!(!request.read);
    assert_eq!(request.command, 17);
}

#[test]
fn malformed_access_has_no_partial_effect() {
    let mut controller = Controller::default();
    controller.write(6, 1, 0xab).unwrap();
    assert!(controller.write(6, 4, u32::MAX).is_err());
    assert!(controller.write(2, 3, u32::MAX).is_err());
    assert!(controller.read(7, 2).is_err());
    assert_eq!(controller.read(6, 1).unwrap(), 0xab);
    assert_eq!(controller.read(0, 1).unwrap(), 0);
}

#[test]
fn kill_and_reset_cancel_pending_completion() {
    let mut controller = Controller::default();
    start(&mut controller, Protocol::ByteData, 122);
    controller.write(2, 1, 0x02).unwrap();
    controller.complete(complete(&[0xee]));
    assert_eq!(controller.read(0, 1).unwrap(), u32::from(STATUS_FAILED));
    assert_eq!(controller.read(5, 1).unwrap(), 0);
    controller.write(2, 1, 0x80).unwrap();
    assert_eq!(controller.read(0, 4).unwrap(), 0);
    assert_eq!(controller.read(4, 4).unwrap(), 0);
}

#[test]
fn terminal_status_controls_interrupt_and_write_one_to_clear() {
    let mut controller = Controller::default();
    controller.write(4, 1, 0xa1).unwrap();
    controller.write(2, 1, 0x49).unwrap().unwrap();
    assert!(!controller.interrupt_pending());
    controller.complete(complete(&[0x12]));
    assert!(controller.interrupt_pending());
    controller.write(0, 1, 0x04).unwrap();
    assert!(controller.interrupt_pending());
    controller.write(0, 1, 0x02).unwrap();
    assert!(!controller.interrupt_pending());
}

#[test]
fn every_selector_round_trips_without_protocol_aliases() {
    let protocols = [
        Protocol::Quick,
        Protocol::Byte,
        Protocol::ByteData,
        Protocol::WordData,
        Protocol::ProcessCall,
        Protocol::Block,
        Protocol::I2cBlock,
        Protocol::BlockProcessCall,
    ];
    for protocol in protocols {
        assert_eq!(Protocol::from_control(protocol.selector() | 0xe3), protocol);
    }
}
