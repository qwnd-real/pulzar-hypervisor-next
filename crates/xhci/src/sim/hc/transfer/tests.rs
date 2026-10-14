//! The transfer engine as a driver meets it: TDs put on a Transfer Ring, a
//! doorbell, and the Transfer Events and buffers that come back.

use alloc::vec::Vec;

use usb::{Direction, Speed};

use crate::{
    DmaSpace, Iova,
    layout::{
        CompletionCode, EndpointState, EndpointType, LinkTrb, TransferEventTrb, TransferType,
        TrbView,
    },
    sim::{
        MICROFRAME, SimConfig, SimKnobs,
        bench::{Bench, Probe},
        config::{ShortFill, StopStyle},
        device::Response,
        guest,
    },
};

/// The interrupt IN endpoint of the tests.
const IN: u8 = 3;

/// The interrupt OUT endpoint of the tests.
const OUT: u8 = 4;

/// A controller with `config`, a device on port 1, and slot 1 addressed and
/// configured with an interrupt IN endpoint at DCI 3 that polls every
/// microframe, and an interrupt OUT endpoint at DCI 4.
fn rig(config: &SimConfig) -> (Bench, Probe, u8) {
    let (bench, probe) = Bench::with_device(config, 1, Speed::High);
    let slot = bench.addressed();
    bench.configure(
        slot,
        &[
            (IN, EndpointType::InterruptIn, 8, 0),
            (OUT, EndpointType::InterruptOut, 8, 0),
        ],
    );
    (bench, probe, slot)
}

/// What an event says, as TRB pointer, residual or length, and code.
fn summary(event: &TransferEventTrb) -> (u64, u32, CompletionCode) {
    (
        event.trb_pointer(),
        event.trb_transfer_length().get(),
        event.completion_code().known().expect("a defined code"),
    )
}

/// The state the Output Endpoint Context of `slot`'s endpoint `dci` says.
fn state(bench: &Bench, slot: u8, dci: u8) -> EndpointState {
    bench
        .endpoint_context(slot, dci)
        .dword0
        .endpoint_state()
        .known()
        .expect("a defined state")
}

/// Answers the next IN transactions with `answers`.
fn inbound(probe: &Probe, answers: impl IntoIterator<Item = Response>) {
    probe.inbound.lock().expect("the probe").extend(answers);
}

/// Lets `microframes` pass and returns the Transfer Events that arrived.
fn run(bench: &Bench, microframes: u64) -> Vec<TransferEventTrb> {
    bench.hc.advance(microframes * MICROFRAME);
    bench.transfers()
}

/// A TD of one Normal TRB for eight bytes with IOC, queued on the IN endpoint.
fn queue(bench: &Bench, slot: u8, buffer: Iova) -> Iova {
    bench.push(
        slot,
        IN,
        guest::normal(buffer.as_u64(), 8).with_interrupt_on_completion(true),
    )
}

#[test]
fn a_control_read_has_a_setup_a_data_and_a_status_stage_each_in_its_own_turn() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    let bytes: Vec<u8> = (1..=18).collect();
    probe
        .script
        .lock()
        .expect("the probe")
        .push_back(Response::Data(bytes.clone()));
    let buffer = bench.buffer(&[]);
    bench.push(
        slot,
        1,
        guest::setup(0x80, 6, 0x100, 0, 18, TransferType::InDataStage),
    );
    bench.push(slot, 1, guest::data(buffer.as_u64(), 18, Direction::In));
    let status = bench.push(
        slot,
        1,
        guest::status(Direction::Out).with_interrupt_on_completion(true),
    );
    bench.doorbell(slot, 1);
    // The Setup stage, three packets of data and the Status stage.
    assert!(run(&bench, 3).is_empty());
    let events = run(&bench, 1);
    assert_eq!(
        events.iter().map(summary).collect::<Vec<_>>(),
        [(status.as_u64(), 0, CompletionCode::Success)]
    );
    assert_eq!(events[0].endpoint_id().get(), 1);
    assert_eq!(events[0].slot_id(), slot);
    assert_eq!(bench.contents(buffer, 18), bytes);
    assert_eq!(
        probe.requests.lock().expect("the probe").last(),
        Some(&(6, 0x100))
    );
    assert!(bench.hc.violations().is_empty());
}

#[test]
fn a_control_write_reaches_the_device_with_its_data_at_the_status_stage() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    let buffer = bench.buffer(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    bench.push(
        slot,
        1,
        guest::setup(0x00, 9, 1, 0, 10, TransferType::OutDataStage),
    );
    bench.push(slot, 1, guest::data(buffer.as_u64(), 10, Direction::Out));
    let status = bench.push(
        slot,
        1,
        guest::status(Direction::In).with_interrupt_on_completion(true),
    );
    bench.doorbell(slot, 1);
    let events = run(&bench, 10);
    assert_eq!(
        events.iter().map(summary).collect::<Vec<_>>(),
        [(status.as_u64(), 0, CompletionCode::Success)]
    );
    assert_eq!(
        *probe.control_data.lock().expect("the probe"),
        [(1..=10).collect::<Vec<u8>>()]
    );
}

#[test]
fn a_control_transfer_without_data_has_two_stages() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    bench.push(
        slot,
        1,
        guest::setup(0x00, 9, 1, 0, 0, TransferType::NoDataStage),
    );
    let status = bench.push(
        slot,
        1,
        guest::status(Direction::In).with_interrupt_on_completion(true),
    );
    bench.doorbell(slot, 1);
    assert_eq!(
        run(&bench, 2).iter().map(summary).collect::<Vec<_>>(),
        [(status.as_u64(), 0, CompletionCode::Success)]
    );
    assert_eq!(
        probe.requests.lock().expect("the probe").last(),
        Some(&(9, 1))
    );
}

#[test]
fn set_address_on_the_default_control_pipe_is_trapped() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    let requests = probe.requests.lock().expect("the probe").len();
    let setup = bench.push(
        slot,
        1,
        guest::setup(0x00, 5, 7, 0, 0, TransferType::NoDataStage),
    );
    bench.push(slot, 1, guest::status(Direction::In));
    bench.doorbell(slot, 1);
    assert_eq!(
        run(&bench, 4).iter().map(summary).collect::<Vec<_>>(),
        [(setup.as_u64(), 0, CompletionCode::TrbError)]
    );
    assert_eq!(state(&bench, slot, 1), EndpointState::Error);
    assert_eq!(probe.requests.lock().expect("the probe").len(), requests);
}

#[test]
fn a_stalled_request_halts_the_control_endpoint_at_the_setup_stage() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    probe
        .script
        .lock()
        .expect("the probe")
        .push_back(Response::Stall);
    let setup = bench.push(
        slot,
        1,
        guest::setup(0x80, 6, 0x100, 0, 8, TransferType::InDataStage),
    );
    bench.push(slot, 1, guest::status(Direction::Out));
    bench.doorbell(slot, 1);
    assert_eq!(
        run(&bench, 4).iter().map(summary).collect::<Vec<_>>(),
        [(setup.as_u64(), 0, CompletionCode::StallError)]
    );
    assert_eq!(state(&bench, slot, 1), EndpointState::Halted);
}

#[test]
fn an_interrupt_endpoint_is_polled_at_its_interval() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    // Interval 4 is 2^4 microframes.
    let (ring, cycle) = bench.ring(slot, 5);
    let input = guest::Input {
        add: alloc::vec![0, 5],
        drop: Vec::new(),
        slot: guest::slot_context(1, 0, 5, 0),
        endpoints: alloc::vec![(
            5,
            guest::endpoint_context(EndpointType::InterruptIn, ring, cycle, 8, 4)
        )],
    };
    let at = bench.input(&input);
    bench.command(guest::configure_endpoint(slot, at, false));
    let data = [1, 2, 3, 4, 5, 6, 7, 8];
    inbound(
        &probe,
        [Response::Nak, Response::Nak, Response::Data(data.to_vec())],
    );
    let buffer = bench.buffer(&[]);
    let td = bench.push(
        slot,
        5,
        guest::normal(buffer.as_u64(), 8).with_interrupt_on_completion(true),
    );
    bench.doorbell(slot, 5);
    assert!(run(&bench, 32 - 1).is_empty());
    assert_eq!(probe.polls.load(core::sync::atomic::Ordering::SeqCst), 2);
    let events = run(&bench, 1);
    assert_eq!(
        events.iter().map(summary).collect::<Vec<_>>(),
        [(td.as_u64(), 0, CompletionCode::Success)]
    );
    assert_eq!(bench.contents(buffer, 8), data);
}

#[test]
fn a_short_packet_is_reported_by_ioc_or_isp_with_the_residual() {
    for (ioc, isp, reported) in [
        (false, false, false),
        (true, false, true),
        (false, true, true),
    ] {
        let (bench, probe, slot) = rig(&SimConfig::default());
        inbound(&probe, [Response::Data(alloc::vec![9, 9, 9])]);
        let buffer = bench.buffer(&[]);
        let td = bench.push(
            slot,
            IN,
            guest::normal(buffer.as_u64(), 8)
                .with_interrupt_on_completion(ioc)
                .with_interrupt_on_short_packet(isp),
        );
        bench.doorbell(slot, IN);
        let events: Vec<_> = run(&bench, 4).iter().map(summary).collect();
        let expected = reported.then_some((td.as_u64(), 5, CompletionCode::ShortPacket));
        assert_eq!(events, expected.into_iter().collect::<Vec<_>>());
        assert_eq!(bench.contents(buffer, 3), [9, 9, 9]);
    }
}

#[test]
fn the_trbs_of_a_chained_td_share_the_packets_and_one_event_ends_it() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    inbound(&probe, [Response::Data((1..=8).collect())]);
    let (first, second) = (bench.buffer(&[]), bench.buffer(&[]));
    bench.push(
        slot,
        IN,
        guest::normal(first.as_u64(), 4).with_chain_bit(true),
    );
    let last = bench.push(
        slot,
        IN,
        guest::normal(second.as_u64(), 4).with_interrupt_on_completion(true),
    );
    bench.doorbell(slot, IN);
    assert_eq!(
        run(&bench, 4).iter().map(summary).collect::<Vec<_>>(),
        [(last.as_u64(), 0, CompletionCode::Success)]
    );
    assert_eq!(bench.contents(first, 4), [1, 2, 3, 4]);
    assert_eq!(bench.contents(second, 4), [5, 6, 7, 8]);
}

#[test]
fn a_short_packet_skips_the_rest_of_the_td_and_the_next_td_goes_on() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    inbound(&probe, [Response::Data(alloc::vec![1, 2])]);
    let (first, second, third) = (bench.buffer(&[]), bench.buffer(&[]), bench.buffer(&[]));
    let short = bench.push(
        slot,
        IN,
        guest::normal(first.as_u64(), 4)
            .with_chain_bit(true)
            .with_interrupt_on_short_packet(true),
    );
    bench.push(
        slot,
        IN,
        guest::normal(second.as_u64(), 4).with_interrupt_on_completion(true),
    );
    let next = queue(&bench, slot, third);
    bench.doorbell(slot, IN);
    inbound(&probe, [Response::Data((1..=8).collect())]);
    assert_eq!(
        run(&bench, 6).iter().map(summary).collect::<Vec<_>>(),
        [
            (short.as_u64(), 2, CompletionCode::ShortPacket),
            (next.as_u64(), 0, CompletionCode::Success),
        ]
    );
}

#[test]
fn a_short_packet_on_an_exact_fill_goes_to_the_trb_the_knob_names() {
    for (fill, pointer, residual) in [(ShortFill::Filled, 0, 0), (ShortFill::Following, 1, 4)] {
        let config = SimConfig {
            knobs: SimKnobs {
                short_fill: fill,
                ..SimKnobs::default()
            },
            ..SimConfig::default()
        };
        let (bench, probe, slot) = rig(&config);
        inbound(&probe, [Response::Data(alloc::vec![1, 2, 3, 4])]);
        let (first, second) = (bench.buffer(&[]), bench.buffer(&[]));
        let trbs = [
            bench.push(
                slot,
                IN,
                guest::normal(first.as_u64(), 4)
                    .with_chain_bit(true)
                    .with_interrupt_on_short_packet(true),
            ),
            bench.push(
                slot,
                IN,
                guest::normal(second.as_u64(), 4).with_interrupt_on_completion(true),
            ),
        ];
        bench.doorbell(slot, IN);
        assert_eq!(
            run(&bench, 4).iter().map(summary).collect::<Vec<_>>(),
            [(
                trbs[pointer].as_u64(),
                residual,
                CompletionCode::ShortPacket
            )]
        );
    }
}

#[test]
fn an_event_data_trb_reports_the_bytes_moved_and_its_own_value() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    inbound(&probe, [Response::Data((1..=8).collect())]);
    let buffer = bench.buffer(&[]);
    bench.push(
        slot,
        IN,
        guest::normal(buffer.as_u64(), 8).with_chain_bit(true),
    );
    bench.push(
        slot,
        IN,
        guest::event_data(0xABC0).with_interrupt_on_completion(true),
    );
    bench.doorbell(slot, IN);
    let events = run(&bench, 4);
    assert_eq!(
        events.iter().map(summary).collect::<Vec<_>>(),
        [(0xABC0, 8, CompletionCode::Success)]
    );
    assert!(events[0].event_data());
}

#[test]
fn after_a_short_packet_event_data_trbs_are_parsed_as_the_controller_parses_them() {
    for (all, events) in [(true, 2), (false, 1)] {
        let config = SimConfig {
            parse_all_event_data: all,
            ..SimConfig::default()
        };
        let (bench, probe, slot) = rig(&config);
        inbound(&probe, [Response::Data(alloc::vec![1, 2, 3])]);
        let buffer = bench.buffer(&[]);
        bench.push(
            slot,
            IN,
            guest::normal(buffer.as_u64(), 8).with_chain_bit(true),
        );
        bench.push(
            slot,
            IN,
            guest::event_data(1)
                .with_chain_bit(true)
                .with_interrupt_on_completion(true),
        );
        bench.push(
            slot,
            IN,
            guest::event_data(2).with_interrupt_on_completion(true),
        );
        bench.doorbell(slot, IN);
        let seen: Vec<_> = run(&bench, 4).iter().map(summary).collect();
        let expected = [
            (1, 3, CompletionCode::ShortPacket),
            (2, 0, CompletionCode::ShortPacket),
        ];
        assert_eq!(seen, expected[..events]);
    }
}

#[test]
fn a_stall_halts_the_endpoint_until_reset_and_a_new_dequeue_pointer() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    inbound(&probe, [Response::Stall]);
    let (first, second) = (bench.buffer(&[]), bench.buffer(&[]));
    let stalled = queue(&bench, slot, first);
    let next = queue(&bench, slot, second);
    bench.doorbell(slot, IN);
    assert_eq!(
        run(&bench, 4).iter().map(summary).collect::<Vec<_>>(),
        [(stalled.as_u64(), 8, CompletionCode::StallError)]
    );
    assert_eq!(state(&bench, slot, IN), EndpointState::Halted);
    // A doorbell does not restart a halted endpoint.
    bench.doorbell(slot, IN);
    assert!(run(&bench, 8).is_empty());
    let event = bench.command(guest::reset_endpoint(slot, IN, false));
    assert_eq!(
        event.completion_code().known(),
        Some(CompletionCode::Success)
    );
    assert_eq!(state(&bench, slot, IN), EndpointState::Stopped);
    bench.command(guest::set_tr_dequeue_pointer(slot, IN, next, true));
    inbound(&probe, [Response::Data((1..=8).collect())]);
    bench.doorbell(slot, IN);
    assert_eq!(
        run(&bench, 4).iter().map(summary).collect::<Vec<_>>(),
        [(next.as_u64(), 0, CompletionCode::Success)]
    );
    assert_eq!(state(&bench, slot, IN), EndpointState::Running);
}

#[test]
fn a_halted_endpoint_stores_the_trb_it_halted_on_as_its_dequeue_pointer() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    inbound(&probe, [Response::Data((1..=8).collect()), Response::Stall]);
    let first = queue(&bench, slot, bench.buffer(&[]));
    // The TD that stalls begins with a No-Op, so that the endpoint has moved
    // on within it by the time it halts.
    bench.push(slot, IN, guest::transfer_no_op().with_chain_bit(true));
    let stalled = queue(&bench, slot, bench.buffer(&[]));
    bench.doorbell(slot, IN);
    assert_eq!(
        run(&bench, 4).iter().map(summary).collect::<Vec<_>>(),
        [
            (first.as_u64(), 0, CompletionCode::Success),
            (stalled.as_u64(), 8, CompletionCode::StallError)
        ]
    );
    // Where the endpoint halted, as the Output Endpoint Context stores it
    // when an endpoint enters the Halted state (xHCI Table 6-10).
    let halted = bench.endpoint_context(slot, IN).tr_dequeue;
    assert_eq!(halted.tr_dequeue_pointer().iova(), stalled);
    assert!(halted.dequeue_cycle_state());
}

#[test]
fn a_halt_past_the_wrap_of_the_ring_stores_the_cycle_state_it_halted_with() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    let (start, _) = bench.ring(slot, IN);
    let buffer = bench.buffer(&[]);
    // 62 TDs, then a TD of a No-Op in the last slot before the Link TRB and a
    // Normal TRB after it, on the next pass of the ring.
    for round in 0..62_u8 {
        queue(&bench, slot, buffer);
        inbound(&probe, [Response::Data(alloc::vec![round; 8])]);
        bench.doorbell(slot, IN);
        assert_eq!(run(&bench, 2).len(), 1);
    }
    bench.push(slot, IN, guest::transfer_no_op().with_chain_bit(true));
    let stalled = queue(&bench, slot, buffer);
    assert_eq!(stalled, start);
    // The Link TRB is part of the TD.
    let link = Iova::new(start.as_u64() + 63 * 16);
    let written = bench.memory.read_trb(link).expect("the Link TRB");
    let chained = LinkTrb::from_trb(written).with_chain_bit(true);
    bench
        .memory
        .publish_trb(link, chained.into_trb())
        .expect("ring memory");
    inbound(&probe, [Response::Stall]);
    bench.doorbell(slot, IN);
    assert_eq!(
        run(&bench, 2).iter().map(summary).collect::<Vec<_>>(),
        [(stalled.as_u64(), 8, CompletionCode::StallError)]
    );
    let halted = bench.endpoint_context(slot, IN).tr_dequeue;
    assert_eq!(halted.tr_dequeue_pointer().iova(), stalled);
    assert!(!halted.dequeue_cycle_state());
}

#[test]
fn transaction_errors_are_retried_until_the_error_count_runs_out() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    let buffer = bench.buffer(&[]);
    let td = queue(&bench, slot, buffer);
    inbound(
        &probe,
        [
            Response::Error,
            Response::Error,
            Response::Data((1..=8).collect()),
        ],
    );
    bench.doorbell(slot, IN);
    assert_eq!(
        run(&bench, 4).iter().map(summary).collect::<Vec<_>>(),
        [(td.as_u64(), 0, CompletionCode::Success)]
    );
    // The count was reloaded by the success: three more errors halt it.
    let next = queue(&bench, slot, buffer);
    inbound(&probe, [Response::Error, Response::Error, Response::Error]);
    bench.doorbell(slot, IN);
    assert_eq!(
        run(&bench, 4).iter().map(summary).collect::<Vec<_>>(),
        [(next.as_u64(), 8, CompletionCode::UsbTransactionError)]
    );
    assert_eq!(state(&bench, slot, IN), EndpointState::Halted);
}

#[test]
fn a_device_that_sends_more_than_the_td_holds_babbles() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    inbound(&probe, [Response::Data(alloc::vec![0; 16])]);
    let buffer = bench.buffer(&[]);
    let td = queue(&bench, slot, buffer);
    bench.doorbell(slot, IN);
    assert_eq!(
        run(&bench, 4).iter().map(summary).collect::<Vec<_>>(),
        [(td.as_u64(), 8, CompletionCode::BabbleDetectedError)]
    );
    assert_eq!(state(&bench, slot, IN), EndpointState::Halted);
}

#[test]
fn a_device_that_is_gone_fails_the_transfer_like_a_transaction_error() {
    let (bench, _probe, slot) = rig(&SimConfig::default());
    let td = queue(&bench, slot, bench.buffer(&[]));
    bench.doorbell(slot, IN);
    assert!(run(&bench, 4).is_empty());
    bench.hc.detach(1).expect("the device");
    let events: Vec<_> = run(&bench, 8).iter().map(summary).collect();
    assert!(events.contains(&(td.as_u64(), 8, CompletionCode::UsbTransactionError)));
}

#[test]
fn an_out_endpoint_sends_its_data_a_packet_at_a_time() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    let bytes: Vec<u8> = (1..=12).collect();
    let buffer = bench.buffer(&bytes);
    let td = bench.push(
        slot,
        OUT,
        guest::normal(buffer.as_u64(), 12).with_interrupt_on_completion(true),
    );
    bench.doorbell(slot, OUT);
    assert_eq!(
        run(&bench, 4).iter().map(summary).collect::<Vec<_>>(),
        [(td.as_u64(), 0, CompletionCode::Success)]
    );
    assert_eq!(
        *probe.outbound.lock().expect("the probe"),
        [(2, bytes[..8].to_vec()), (2, bytes[8..].to_vec())]
    );
}

#[test]
fn no_op_and_zero_length_trbs_complete_and_other_types_are_a_trb_error() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    inbound(&probe, [Response::Data(Vec::new())]);
    let no_op = bench.push(
        slot,
        IN,
        guest::transfer_no_op().with_interrupt_on_completion(true),
    );
    let empty = bench.push(
        slot,
        IN,
        guest::normal(bench.buffer(&[]).as_u64(), 0).with_interrupt_on_completion(true),
    );
    let bad = bench.push(slot, IN, guest::enable_slot());
    bench.doorbell(slot, IN);
    assert_eq!(
        run(&bench, 6).iter().map(summary).collect::<Vec<_>>(),
        [
            (no_op.as_u64(), 0, CompletionCode::Success),
            (empty.as_u64(), 0, CompletionCode::Success),
            (bad.as_u64(), 0, CompletionCode::TrbError),
        ]
    );
    assert_eq!(state(&bench, slot, IN), EndpointState::Error);
}

#[test]
fn the_ring_wraps_through_its_link_trb_and_a_link_with_ioc_is_reported() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    let buffer = bench.buffer(&[]);
    let (start, _) = bench.ring(slot, IN);
    let link = Iova::new(start.as_u64() + 63 * 16);
    // 63 TRBs fill a ring of 64, so the 64th TD is the first after the wrap.
    for round in 0..200_u8 {
        if round == 63 {
            // The Link TRB is written with the TD that follows it.
            let td = queue(&bench, slot, buffer);
            let written = bench.memory.read_trb(link).expect("the Link TRB");
            let patched = LinkTrb::from_trb(written).with_interrupt_on_completion(true);
            bench
                .memory
                .publish_trb(link, patched.into_trb())
                .expect("ring memory");
            inbound(&probe, [Response::Data(alloc::vec![round; 8])]);
            bench.doorbell(slot, IN);
            assert_eq!(
                run(&bench, 4).iter().map(summary).collect::<Vec<_>>(),
                [
                    (link.as_u64(), 0, CompletionCode::Success),
                    (td.as_u64(), 0, CompletionCode::Success),
                ]
            );
            continue;
        }
        let td = queue(&bench, slot, buffer);
        inbound(&probe, [Response::Data(alloc::vec![round; 8])]);
        bench.doorbell(slot, IN);
        assert_eq!(
            run(&bench, 4).iter().map(summary).collect::<Vec<_>>(),
            [(td.as_u64(), 0, CompletionCode::Success)],
            "round {round}"
        );
        assert_eq!(bench.contents(buffer, 8), [round; 8]);
    }
}

#[test]
fn trbs_read_ahead_are_not_seen_changed_until_the_endpoint_is_stopped() {
    for (depth, seen_at_once) in [(0, true), (4, false)] {
        let config = SimConfig {
            knobs: SimKnobs {
                read_ahead: depth,
                ..SimKnobs::default()
            },
            ..SimConfig::default()
        };
        let (bench, probe, slot) = rig(&config);
        let (first, second, edited) = (bench.buffer(&[]), bench.buffer(&[]), bench.buffer(&[]));
        let one = queue(&bench, slot, first);
        let two = queue(&bench, slot, second);
        bench.doorbell(slot, IN);
        assert!(run(&bench, 4).is_empty());
        // Software edits a TRB the endpoint was not stopped for.
        bench
            .memory
            .publish_trb(
                two,
                guest::normal(edited.as_u64(), 8)
                    .with_interrupt_on_completion(true)
                    .into_trb()
                    .with_cycle_bit(true),
            )
            .expect("ring memory");
        inbound(
            &probe,
            [
                Response::Data(alloc::vec![1; 8]),
                Response::Data(alloc::vec![2; 8]),
            ],
        );
        let events: Vec<_> = run(&bench, 8).iter().map(summary).collect();
        assert_eq!(
            events,
            [
                (one.as_u64(), 0, CompletionCode::Success),
                (two.as_u64(), 0, CompletionCode::Success)
            ]
        );
        let (old, new) = (bench.contents(second, 8), bench.contents(edited, 8));
        assert_eq!(new == [2; 8], seen_at_once, "depth {depth}");
        assert_eq!(old == [2; 8], !seen_at_once, "depth {depth}");
    }
}

#[test]
fn stopping_an_endpoint_forgets_what_it_read_ahead() {
    let config = SimConfig {
        knobs: SimKnobs {
            read_ahead: 4,
            ..SimKnobs::default()
        },
        ..SimConfig::default()
    };
    let (bench, probe, slot) = rig(&config);
    let (first, second, edited) = (bench.buffer(&[]), bench.buffer(&[]), bench.buffer(&[]));
    let one = queue(&bench, slot, first);
    let two = queue(&bench, slot, second);
    bench.doorbell(slot, IN);
    assert!(run(&bench, 4).is_empty());
    let events = bench.command_all(guest::stop_endpoint(slot, IN));
    assert_eq!(events.len(), 2);
    bench
        .memory
        .publish_trb(
            two,
            guest::normal(edited.as_u64(), 8)
                .with_interrupt_on_completion(true)
                .into_trb()
                .with_cycle_bit(true),
        )
        .expect("ring memory");
    bench.command(guest::set_tr_dequeue_pointer(slot, IN, one, true));
    inbound(
        &probe,
        [
            Response::Data(alloc::vec![1; 8]),
            Response::Data(alloc::vec![2; 8]),
        ],
    );
    bench.doorbell(slot, IN);
    assert_eq!(run(&bench, 8).len(), 2);
    assert_eq!(bench.contents(edited, 8), [2; 8]);
    assert_eq!(bench.contents(second, 8), [0; 8]);
}

#[test]
fn stopping_a_td_in_progress_says_which_trb_and_how_much_is_left() {
    let (bench, probe, slot) = rig(&SimConfig::default());
    let buffer = bench.buffer(&[]);
    let td = bench.push(
        slot,
        IN,
        guest::normal(buffer.as_u64(), 16).with_interrupt_on_completion(true),
    );
    inbound(&probe, [Response::Data(alloc::vec![7; 8])]);
    bench.doorbell(slot, IN);
    assert!(run(&bench, 6).is_empty());
    let events = bench.command_all(guest::stop_endpoint(slot, IN));
    let transfer = events[0]
        .view::<TransferEventTrb>()
        .expect("a Transfer Event");
    assert_eq!(
        summary(&transfer),
        (td.as_u64(), 8, CompletionCode::Stopped)
    );
    assert_eq!(state(&bench, slot, IN), EndpointState::Stopped);
    let output = bench.endpoint_context(slot, IN).tr_dequeue;
    assert_eq!(output.tr_dequeue_pointer().iova(), td);
    assert!(output.dequeue_cycle_state());
}

#[test]
fn stopping_a_td_that_moved_nothing_is_reported_as_the_knob_says() {
    for (style, expected) in [
        (StopStyle::Residual, (8, CompletionCode::Stopped)),
        (
            StopStyle::LengthInvalid,
            (0, CompletionCode::StoppedLengthInvalid),
        ),
    ] {
        let config = SimConfig {
            knobs: SimKnobs {
                stop_untouched: style,
                ..SimKnobs::default()
            },
            ..SimConfig::default()
        };
        let (bench, _probe, slot) = rig(&config);
        let td = queue(&bench, slot, bench.buffer(&[]));
        bench.doorbell(slot, IN);
        assert!(run(&bench, 4).is_empty());
        let events = bench.command_all(guest::stop_endpoint(slot, IN));
        let transfer = events[0]
            .view::<TransferEventTrb>()
            .expect("a Transfer Event");
        assert_eq!(summary(&transfer), (td.as_u64(), expected.0, expected.1));
    }
}
