//! Control requests fragmented across rings, events and DMA buffers.

use alloc::{boxed::Box, vec::Vec};

use usb::{Direction, RequestType, hid::ReportDescriptor};

use super::{Ep0, Error, REQUESTS, Transfers};
use crate::{
    DmaSpace, Iova,
    device::Device,
    iova::TestMemory,
    layout::{
        CompletionCode, DataStageTrb, EndpointId, EventDataTrb, InterrupterTarget, LinkTrb,
        NormalTrb, Ptr16, ResidualLength, SetupStageTrb, StatusStageTrb, TransferEventTrb,
        TransferLength, TransferType, Trb, TrbView,
    },
};

const RING: u64 = 0x1_0000;
const DATA: u64 = 0x2_0000;
const SERIAL_INDEX: u8 = 3;

/// A string descriptor with a recognizable serial.
fn serial() -> Vec<u8> {
    string("SN-ABC123456789")
}

fn string(text: &str) -> Vec<u8> {
    let mut bytes = Vec::from([0, 3]);
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    bytes[0] = u8::try_from(bytes.len()).expect("a USB string");
    bytes
}

fn ptr(at: u64) -> Ptr16 {
    Ptr16::new(Iova::new(at)).expect("aligned")
}

fn setup(index: u8, length: usize) -> Trb {
    SetupStageTrb::typed()
        .with_bm_request_type(RequestType::from_bits(0x80))
        .with_b_request(6)
        .with_w_value(0x0300 | u16::from(index))
        .with_w_index(0x0409)
        .with_w_length(u16::try_from(length).expect("a control request"))
        .with_trb_transfer_length(TransferLength::new(8).expect("eight"))
        .with_immediate_data(true)
        .with_transfer_type(TransferType::InDataStage)
        .into_trb()
}

fn status() -> Trb {
    StatusStageTrb::typed()
        .with_direction(Direction::Out)
        .with_interrupt_on_completion(true)
        .into_trb()
}

fn event(at: u64, code: CompletionCode, length: usize, data: bool) -> TransferEventTrb {
    TransferEventTrb::typed()
        .with_trb_pointer(at)
        .with_endpoint_id(EndpointId::new(1).expect("EP0"))
        .with_slot_id(1)
        .with_completion_code(code.into())
        .with_trb_transfer_length(
            ResidualLength::new(u32::try_from(length).expect("length")).expect("residual"),
        )
        .with_event_data(data)
}

/// State and memory shared with a controller that writes responses explicitly.
struct Case {
    memory: TestMemory,
    ep0: Box<Ep0>,
    transfers: Box<Transfers>,
    device: Device,
    scratch: Box<ReportDescriptor>,
    next: u64,
}

impl Case {
    fn new() -> Self {
        let memory = TestMemory::new();
        memory.ram(Iova::new(RING), 0x2_0000);
        let mut ep0 = Box::new(Ep0::new());
        let mut transfers = Box::new(Transfers::new());
        transfers.re_seat(1, &mut ep0, ptr(RING), true);
        let mut device = Device::new();
        let mut scratch = Box::new(ReportDescriptor::new());
        let bytes = [
            18,
            1,
            0,
            2,
            0,
            0,
            0,
            64,
            0x32,
            0x15,
            1,
            0,
            0,
            1,
            1,
            2,
            SERIAL_INDEX,
            1,
        ];
        let request = SetupStageTrb::typed()
            .with_bm_request_type(RequestType::from_bits(0x80))
            .with_b_request(6)
            .with_w_value(0x0100)
            .with_w_length(18)
            .setup_packet();
        device.observe(request, &bytes, &mut scratch);
        Self {
            memory,
            ep0,
            transfers,
            device,
            scratch,
            next: RING,
        }
    }

    fn push(&mut self, trb: Trb) -> u64 {
        let at = self.next;
        self.memory
            .write(Iova::new(at), &trb.with_cycle_bit(true).to_le_bytes())
            .expect("TRB");
        self.next += 16;
        at
    }

    fn snapshot(&mut self) {
        self.transfers
            .read(&self.memory, 1, &mut self.ep0)
            .expect("snapshot");
    }

    fn complete(&mut self, event: TransferEventTrb) -> Result<(), Error> {
        let mut data = [0; 4096];
        self.transfers
            .event(
                &self.memory,
                event,
                &mut self.device,
                &mut data,
                &mut self.scratch,
            )
            .map(drop)
    }

    fn read(&self, at: u64, length: usize) -> Vec<u8> {
        let mut bytes = alloc::vec![0; length];
        self.memory.read(Iova::new(at), &mut bytes).expect("buffer");
        bytes
    }
}

#[test]
fn every_buffer_split_is_patched_at_each_data_event_and_only_once() {
    for original in [serial(), string(&"X".repeat(126))] {
        let mut expected = original.clone();
        spoof::serial_fragment(&mut expected[2..], 0, &config::serial_seed());
        for chunk in 1..=original.len() {
            let mut case = Case::new();
            case.push(setup(SERIAL_INDEX, original.len()));
            let mut buffers = Vec::new();
            for (index, bytes) in original.chunks(chunk).enumerate() {
                let at = DATA + u64::try_from(index).expect("index") * 256;
                let length = TransferLength::new(u32::try_from(bytes.len()).expect("length"))
                    .expect("length");
                let trb = if index == 0 {
                    DataStageTrb::typed()
                        .with_direction(Direction::In)
                        .with_data_buffer_pointer(at)
                        .with_trb_transfer_length(length)
                        .with_interrupt_on_completion(true)
                        .with_chain_bit(true)
                        .into_trb()
                } else {
                    NormalTrb::typed()
                        .with_data_buffer_pointer(at)
                        .with_trb_transfer_length(length)
                        .with_interrupt_on_completion(true)
                        .with_chain_bit(index * chunk + bytes.len() < original.len())
                        .into_trb()
                };
                let trb = case.push(trb);
                buffers.push((trb, at, bytes));
            }
            let status = case.push(status());
            case.snapshot();
            let mut offset = 0;
            for (trb, at, bytes) in &buffers {
                case.memory.write(Iova::new(*at), bytes).expect("DMA");
                case.complete(event(*trb, CompletionCode::Success, 0, false))
                    .expect("data event");
                assert_eq!(
                    case.read(*at, bytes.len()),
                    expected[offset..offset + bytes.len()]
                );
                offset += bytes.len();
            }
            case.complete(event(status, CompletionCode::Success, 0, false))
                .expect("status event");
            let actual: Vec<_> = buffers
                .iter()
                .flat_map(|(_, at, bytes)| case.read(*at, bytes.len()))
                .collect();
            assert_eq!(actual, expected);
        }
    }
}

#[test]
fn a_short_packet_is_patched_before_status_and_leaves_the_tail_alone() {
    let original = serial();
    let mut case = Case::new();
    case.push(setup(SERIAL_INDEX, 128));
    let data = case.push(
        DataStageTrb::typed()
            .with_direction(Direction::In)
            .with_data_buffer_pointer(DATA)
            .with_trb_transfer_length(TransferLength::new(128).expect("length"))
            .with_interrupt_on_short_packet(true)
            .into_trb(),
    );
    let status = case.push(status());
    case.memory
        .write(Iova::new(DATA), &[0xCC; 128])
        .expect("sentinel");
    case.memory.write(Iova::new(DATA), &original).expect("DMA");
    case.snapshot();
    case.complete(event(
        data,
        CompletionCode::ShortPacket,
        128 - original.len(),
        false,
    ))
    .expect("short");
    let once = case.read(DATA, 128);
    assert_ne!(&once[..original.len()], &original);
    assert_eq!(&once[original.len()..], &[0xCC; 128][original.len()..]);
    case.complete(event(status, CompletionCode::Success, 0, false))
        .expect("status");
    assert_eq!(case.read(DATA, 128), once);
}

#[test]
fn event_data_lengths_accumulate_and_status_event_data_does_not_patch_twice() {
    let original = serial();
    let mut case = Case::new();
    case.push(setup(SERIAL_INDEX, original.len()));
    case.push(
        DataStageTrb::typed()
            .with_direction(Direction::In)
            .with_data_buffer_pointer(DATA)
            .with_trb_transfer_length(TransferLength::new(8).expect("length"))
            .with_chain_bit(true)
            .into_trb(),
    );
    case.push(
        EventDataTrb::typed()
            .with_event_data(11)
            .with_chain_bit(true)
            .with_interrupt_on_completion(true)
            .into_trb(),
    );
    case.push(
        NormalTrb::typed()
            .with_data_buffer_pointer(DATA + 8)
            .with_trb_transfer_length(
                TransferLength::new(u32::try_from(original.len() - 8).expect("length"))
                    .expect("length"),
            )
            .with_chain_bit(true)
            .into_trb(),
    );
    case.push(
        EventDataTrb::typed()
            .with_event_data(12)
            .with_interrupt_on_completion(true)
            .into_trb(),
    );
    case.push(
        StatusStageTrb::typed()
            .with_direction(Direction::Out)
            .with_chain_bit(true)
            .into_trb(),
    );
    case.push(
        EventDataTrb::typed()
            .with_event_data(13)
            .with_interrupt_on_completion(true)
            .into_trb(),
    );
    case.memory.write(Iova::new(DATA), &original).expect("DMA");
    case.snapshot();
    case.complete(event(11, CompletionCode::Success, 8, true))
        .expect("first data");
    let first = case.read(DATA, 8);
    case.complete(event(12, CompletionCode::Success, original.len() - 8, true))
        .expect("second data");
    assert_eq!(case.read(DATA, 8), first);
    let whole = case.read(DATA, original.len());
    case.complete(event(13, CompletionCode::Success, 0, true))
        .expect("status");
    assert_eq!(case.read(DATA, original.len()), whole);
}

#[test]
fn queued_requests_keep_their_own_buffers_and_product_name() {
    let mut case = Case::new();
    let serial = serial();
    let product = string("Razer Viper V3 Pro");
    let mut ends = Vec::new();
    for (index, bytes, at) in [(SERIAL_INDEX, &serial, DATA), (2, &product, DATA + 256)] {
        case.push(setup(index, bytes.len()));
        case.push(
            DataStageTrb::typed()
                .with_direction(Direction::In)
                .with_data_buffer_pointer(at)
                .with_trb_transfer_length(
                    TransferLength::new(u32::try_from(bytes.len()).expect("length"))
                        .expect("length"),
                )
                .into_trb(),
        );
        ends.push(case.push(status()));
        case.memory.write(Iova::new(at), bytes).expect("DMA");
    }
    case.snapshot();
    case.complete(event(ends[0], CompletionCode::Success, 0, false))
        .expect("serial");
    assert_ne!(case.read(DATA, serial.len()), serial);
    case.complete(event(ends[1], CompletionCode::Success, 0, false))
        .expect("product");
    assert_eq!(case.device.evidence().product_name(), "Razer Viper V3 Pro");
    assert_eq!(case.read(DATA + 256, product.len()), product);
}

#[test]
fn links_and_setup_completions_preserve_the_request() {
    let mut case = Case::new();
    let original = serial();
    let setup = SetupStageTrb::from_trb(setup(SERIAL_INDEX, original.len()))
        .with_interrupt_on_completion(true);
    let setup = case.push(setup.into_trb());
    case.push(
        LinkTrb::typed()
            .with_ring_segment_pointer(ptr(RING + 0x1000))
            .into_trb(),
    );
    case.next = RING + 0x1000;
    case.push(
        DataStageTrb::typed()
            .with_direction(Direction::In)
            .with_data_buffer_pointer(DATA)
            .with_trb_transfer_length(
                TransferLength::new(u32::try_from(original.len()).expect("length"))
                    .expect("length"),
            )
            .into_trb(),
    );
    let status = case.push(status());
    case.snapshot();
    case.complete(event(setup, CompletionCode::Success, 0, false))
        .expect("setup");
    case.memory.write(Iova::new(DATA), &original).expect("DMA");
    case.complete(event(status, CompletionCode::Success, 0, false))
        .expect("status");
    assert_ne!(case.read(DATA, original.len()), original);
}

#[test]
fn a_stopped_transfer_resumes_without_spoofing_its_prefix_twice() {
    let mut case = Case::new();
    let original = serial();
    case.push(setup(SERIAL_INDEX, original.len()));
    let data = case.push(
        DataStageTrb::typed()
            .with_direction(Direction::In)
            .with_data_buffer_pointer(DATA)
            .with_trb_transfer_length(
                TransferLength::new(u32::try_from(original.len()).expect("length"))
                    .expect("length"),
            )
            .into_trb(),
    );
    let status = case.push(status());
    case.snapshot();
    case.memory
        .write(Iova::new(DATA), &original[..8])
        .expect("partial DMA");
    case.complete(event(
        data,
        CompletionCode::Stopped,
        original.len() - 8,
        false,
    ))
    .expect("stopped");
    let first = case.read(DATA, 8);
    case.transfers.re_seat(1, &mut case.ep0, ptr(data), true);
    case.snapshot();
    case.memory
        .write(Iova::new(DATA + 8), &original[8..])
        .expect("resumed DMA");
    case.complete(event(status, CompletionCode::Success, 0, false))
        .expect("status");
    assert_eq!(case.read(DATA, 8), first);
    assert_ne!(case.read(DATA, original.len()), original);
}

#[test]
fn status_on_another_interrupter_can_arrive_before_the_data_event() {
    let mut case = Case::new();
    let original = serial();
    case.push(setup(SERIAL_INDEX, original.len()));
    let data = case.push(
        DataStageTrb::typed()
            .with_direction(Direction::In)
            .with_data_buffer_pointer(DATA)
            .with_trb_transfer_length(
                TransferLength::new(u32::try_from(original.len()).expect("length"))
                    .expect("length"),
            )
            .with_interrupter_target(InterrupterTarget::new(1).expect("secondary"))
            .with_interrupt_on_completion(true)
            .into_trb(),
    );
    let status = case.push(status());
    case.snapshot();
    case.memory.write(Iova::new(DATA), &original).expect("DMA");
    case.complete(event(status, CompletionCode::Success, 0, false))
        .expect("status first");
    let once = case.read(DATA, original.len());
    case.snapshot();
    case.complete(event(data, CompletionCode::Success, 0, false))
        .expect("data later");
    assert_eq!(case.read(DATA, original.len()), once);
}

#[test]
fn capacity_and_malformed_serials_are_errors_instead_of_unpatched_completions() {
    let mut case = Case::new();
    for _ in 0..=REQUESTS {
        case.push(setup(SERIAL_INDEX, 4));
    }
    assert!(matches!(
        case.transfers.read(&case.memory, 1, &mut case.ep0),
        Err(Error::Capacity)
    ));
    let mut case = Case::new();
    case.push(setup(SERIAL_INDEX, 4));
    case.push(
        DataStageTrb::typed()
            .with_direction(Direction::In)
            .with_data_buffer_pointer(DATA)
            .with_trb_transfer_length(TransferLength::new(4).expect("length"))
            .into_trb(),
    );
    let status = case.push(status());
    case.memory
        .write(Iova::new(DATA), &[4, 1, b'A', 0])
        .expect("malformed");
    case.snapshot();
    assert!(matches!(
        case.complete(event(status, CompletionCode::Success, 0, false)),
        Err(Error::Invalid)
    ));
}

#[test]
fn slots_can_interleave_partial_submissions_and_retire_independently() {
    let mut case = Case::new();
    let original = serial();
    case.push(setup(SERIAL_INDEX, original.len()));
    case.snapshot();
    let resume = case.next;
    let mut other = Ep0::new();
    case.next = RING + 0x1000;
    case.transfers.re_seat(2, &mut other, ptr(case.next), true);
    let product = string("Second mouse");
    case.push(setup(2, product.len()));
    case.push(
        DataStageTrb::typed()
            .with_direction(Direction::In)
            .with_data_buffer_pointer(DATA + 256)
            .with_trb_transfer_length(
                TransferLength::new(u32::try_from(product.len()).expect("length")).expect("length"),
            )
            .into_trb(),
    );
    let second = case.push(status());
    case.transfers
        .read(&case.memory, 2, &mut other)
        .expect("second slot");
    case.next = resume;
    case.push(
        DataStageTrb::typed()
            .with_direction(Direction::In)
            .with_data_buffer_pointer(DATA)
            .with_trb_transfer_length(
                TransferLength::new(u32::try_from(original.len()).expect("length"))
                    .expect("length"),
            )
            .into_trb(),
    );
    let first = case.push(status());
    case.snapshot();
    case.memory
        .write(Iova::new(DATA), &original)
        .expect("serial DMA");
    case.memory
        .write(Iova::new(DATA + 256), &product)
        .expect("product DMA");
    case.complete(event(second, CompletionCode::Success, 0, false).with_slot_id(2))
        .expect("second completes first");
    case.snapshot();
    case.complete(event(first, CompletionCode::Success, 0, false))
        .expect("first completes");
    assert_ne!(case.read(DATA, original.len()), original);
    assert_eq!(case.read(DATA + 256, product.len()), product);
    assert_eq!(case.device.evidence().product_name(), "Second mouse");
    case.snapshot();
    assert!(case.transfers.entries.is_empty());
    assert!(case.transfers.requests.is_empty());
}

#[test]
fn an_unwritable_serial_buffer_rejects_the_completion() {
    let mut case = Case::new();
    let original = serial();
    case.push(setup(SERIAL_INDEX, original.len()));
    case.push(
        DataStageTrb::typed()
            .with_direction(Direction::In)
            .with_data_buffer_pointer(DATA)
            .with_trb_transfer_length(
                TransferLength::new(u32::try_from(original.len()).expect("length"))
                    .expect("length"),
            )
            .into_trb(),
    );
    let status = case.push(status());
    case.memory.write(Iova::new(DATA), &original).expect("DMA");
    case.snapshot();
    case.memory.read_only(Iova::new(DATA), 4096);
    assert!(matches!(
        case.complete(event(status, CompletionCode::Success, 0, false)),
        Err(Error::Memory)
    ));
}

#[test]
fn a_stop_allows_the_unconsumed_buffer_to_be_replaced() {
    let mut case = Case::new();
    let original = serial();
    case.push(setup(SERIAL_INDEX, original.len()));
    let first = case.push(
        DataStageTrb::typed()
            .with_direction(Direction::In)
            .with_data_buffer_pointer(DATA)
            .with_trb_transfer_length(TransferLength::new(8).expect("length"))
            .with_chain_bit(true)
            .into_trb(),
    );
    let rest = NormalTrb::typed()
        .with_data_buffer_pointer(DATA + 8)
        .with_trb_transfer_length(
            TransferLength::new(u32::try_from(original.len() - 8).expect("length"))
                .expect("length"),
        );
    let second = case.push(rest.into_trb());
    let status = case.push(status());
    case.snapshot();
    case.memory
        .write(Iova::new(DATA), &original[..8])
        .expect("first DMA");
    case.complete(event(first, CompletionCode::Success, 0, false))
        .expect("first completed");
    let prefix = case.read(DATA, 8);
    case.transfers.re_seat(1, &mut case.ep0, ptr(second), true);
    case.memory
        .write(
            Iova::new(second),
            &rest
                .with_data_buffer_pointer(DATA + 256)
                .with_cycle_bit(true)
                .into_trb()
                .to_le_bytes(),
        )
        .expect("new buffer");
    case.snapshot();
    case.memory
        .write(Iova::new(DATA + 256), &original[8..])
        .expect("new DMA");
    case.complete(event(status, CompletionCode::Success, 0, false))
        .expect("status");
    assert_eq!(case.read(DATA, 8), prefix);
    let mut actual = prefix;
    actual.extend(case.read(DATA + 256, original.len() - 8));
    let mut expected = original;
    spoof::serial_fragment(&mut expected[2..], 0, &config::serial_seed());
    assert_eq!(actual, expected);
}
