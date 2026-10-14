//! The commands as a driver issues them: each through the Command Ring and the
//! doorbell, its result read from the Event Ring and the Output Device Context.

use alloc::vec::Vec;

use usb::Speed;

use crate::{
    Iova,
    layout::{
        CommandCompletionEventTrb, CompletionCode, EndpointState, EndpointType, SlotState,
        TransferEventTrb, TrbType,
    },
    sim::{
        MICROFRAME, Mmio, SimConfig, Width,
        bench::{Bench, Probe, scripted},
        device::Response,
        guest::{self, Input, endpoint_context, slot_context},
        hc::Violation,
        slot::EpState,
    },
};

/// The Completion Code of `event`.
fn code(event: &CommandCompletionEventTrb) -> CompletionCode {
    event.completion_code().known().expect("a defined code")
}

/// The state of an Output Slot Context.
fn slot_state(bench: &Bench, slot: u8) -> SlotState {
    bench
        .slot_context(slot)
        .dword3
        .slot_state()
        .known()
        .expect("a defined state")
}

/// The state of an Output Endpoint Context.
fn endpoint_state(bench: &Bench, slot: u8, dci: u8) -> EndpointState {
    bench
        .endpoint_context(slot, dci)
        .dword0
        .endpoint_state()
        .known()
        .expect("a defined state")
}

/// A started controller with a device of `speed` on root hub port `port`.
fn bench_with_device(port: u8, speed: Speed) -> (Bench, Probe) {
    let bench = Bench::standard();
    bench.start();
    let (device, probe) = scripted(speed);
    bench.hc.attach(port, device).expect("a free port");
    // The controller reports the connection.
    assert_eq!(bench.ports_reported(), [port]);
    (bench, probe)
}

/// Enables a slot, addresses it on port 1 and returns it.
fn addressed(bench: &Bench) -> u8 {
    let slot = bench.enable_slot();
    let event = bench.address(slot, 1, 0, 8, false);
    assert_eq!(code(&event), CompletionCode::Success);
    slot
}

/// Configures slot `slot` with an Interrupt IN endpoint at DCI 3 and returns
/// the ring's start.
fn configure_mouse(bench: &Bench, slot: u8) -> (Iova, bool) {
    let (ring, cycle) = bench.ring(slot, 3);
    let input = Input {
        add: alloc::vec![0, 3],
        drop: Vec::new(),
        slot: slot_context(1, 0, 3, 0),
        endpoints: alloc::vec![(
            3,
            endpoint_context(EndpointType::InterruptIn, ring, cycle, 8, 4)
        )],
    };
    let at = bench.input(&input);
    let event = bench.command(guest::configure_endpoint(slot, at, false));
    assert_eq!(code(&event), CompletionCode::Success);
    (ring, cycle)
}

#[test]
fn a_command_takes_time_and_completes_with_its_own_address() {
    let bench = Bench::standard();
    bench.start();
    let at = bench.submit(guest::no_op());
    bench.hc.advance(bench.hc.config().command - 1);
    assert!(bench.drain(0).is_empty());
    bench.hc.advance(1);
    let events = bench.drain(0);
    let event = events[0]
        .view::<CommandCompletionEventTrb>()
        .expect("a completion");
    assert_eq!(code(&event), CompletionCode::Success);
    assert_eq!(event.command_trb_pointer().iova(), at);
    assert_eq!(event.slot_id(), 0);
    assert!(bench.hc.violations().is_empty());
}

#[test]
fn commands_complete_in_ring_order_across_a_wrap_of_the_ring() {
    let bench = Bench::standard();
    bench.start();
    // The ring has 64 TRBs, 63 of them for commands: 200 wrap it three times.
    for _ in 0..200 {
        let at = bench.submit(guest::no_op());
        let events = bench.settle();
        let event = events[0]
            .view::<CommandCompletionEventTrb>()
            .expect("a completion");
        assert_eq!(event.command_trb_pointer().iova(), at);
    }
    assert!(bench.hc.violations().is_empty());
}

#[test]
fn several_commands_on_one_doorbell_complete_one_after_another() {
    let bench = Bench::standard();
    bench.start();
    let first = bench.submit(guest::no_op());
    let second = bench.submit(guest::enable_slot());
    let third = bench.submit(guest::no_op());
    let events = bench.settle();
    let pointers: Vec<_> = events
        .iter()
        .map(|event| {
            event
                .view::<CommandCompletionEventTrb>()
                .expect("a completion")
        })
        .map(|event| (event.command_trb_pointer().iova(), event.slot_id()))
        .collect();
    assert_eq!(pointers, [(first, 0), (second, 1), (third, 0)]);
}

#[test]
fn enable_slot_hands_out_slots_up_to_those_enabled() {
    let bench = Bench::new(&SimConfig {
        max_slots: 4,
        ..SimConfig::default()
    });
    bench.start();
    // MaxSlotsEn was set to 4 by the bench; lower it to 2 while stopped.
    bench.set_op(0, 0);
    bench.hc.advance(bench.hc.config().halt);
    bench.set_op(crate::sim::bench::CONFIG, 2);
    bench.run();
    let slots: Vec<_> = (0..3)
        .map(|_| {
            let event = bench.command(guest::enable_slot());
            (code(&event), event.slot_id())
        })
        .collect();
    assert_eq!(
        slots,
        [
            (CompletionCode::Success, 1),
            (CompletionCode::Success, 2),
            (CompletionCode::NoSlotsAvailableError, 0),
        ]
    );
}

#[test]
fn disable_slot_frees_the_slot() {
    let (bench, _) = bench_with_device(1, Speed::Full);
    let slot = addressed(&bench);
    let event = bench.command(guest::disable_slot(slot));
    assert_eq!(
        (code(&event), event.slot_id()),
        (CompletionCode::Success, slot)
    );
    assert_eq!(slot_state(&bench, slot), SlotState::DisabledEnabled);
    // A slot not enabled is refused, and the slot is handed out again.
    let event = bench.command(guest::disable_slot(slot));
    assert_eq!(code(&event), CompletionCode::SlotNotEnabledError);
    assert_eq!(bench.command(guest::enable_slot()).slot_id(), slot);
}

#[test]
fn address_device_with_bsr_stops_at_the_default_state_and_does_not_reach_the_device() {
    let (bench, probe) = bench_with_device(1, Speed::Full);
    let slot = bench.enable_slot();
    let event = bench.address(slot, 1, 0, 8, true);
    assert_eq!(code(&event), CompletionCode::Success);
    assert!(probe.requests.lock().expect("the probe").is_empty());
    assert_eq!(slot_state(&bench, slot), SlotState::Default);
    assert_eq!(bench.slot_context(slot).dword3.usb_device_address(), 0);
    // Endpoint 0 is a copy of the input, and Running.
    let (ring, cycle) = bench.ring(slot, 1);
    let endpoint = bench.endpoint_context(slot, 1);
    assert_eq!(endpoint_state(&bench, slot, 1), EndpointState::Running);
    assert_eq!(endpoint.dword1.max_packet_size(), 8);
    assert_eq!(endpoint.tr_dequeue.tr_dequeue_pointer().iova(), ring);
    assert_eq!(endpoint.tr_dequeue.dequeue_cycle_state(), cycle);
    // The Enabled state is the only one BSR may start from.
    let event = bench.address(slot, 1, 0, 8, true);
    assert_eq!(code(&event), CompletionCode::ContextStateError);
}

#[test]
fn address_device_sends_set_address_and_leaves_the_slot_addressed() {
    let (bench, probe) = bench_with_device(1, Speed::Full);
    let slot = addressed(&bench);
    assert_eq!(*probe.requests.lock().expect("the probe"), [(5, 1)]);
    assert_eq!(slot_state(&bench, slot), SlotState::Addressed);
    assert_eq!(bench.slot_context(slot).dword3.usb_device_address(), 1);
    assert_eq!(bench.slot_context(slot).dword1.root_hub_port_number(), 1);
    // The next device gets the next address.
    let (device, other) = scripted(Speed::Full);
    bench.hc.attach(2, device).expect("a free port");
    assert_eq!(bench.ports_reported(), [2]);
    let second = bench.enable_slot();
    let event = bench.address(second, 2, 0, 8, false);
    assert_eq!(code(&event), CompletionCode::Success);
    assert_eq!(*other.requests.lock().expect("the probe"), [(5, 2)]);
    assert!(bench.hc.violations().is_empty());
}

#[test]
fn address_device_waits_for_a_device_that_is_not_ready() {
    let (bench, probe) = bench_with_device(1, Speed::Full);
    let slot = bench.enable_slot();
    probe
        .script
        .lock()
        .expect("the probe")
        .extend([Response::Nak, Response::Nak, Response::Nak]);
    bench.submit_address(slot, 1, 0, 8, false);
    // The controller asks again each microframe, three times in vain.
    bench
        .hc
        .advance(bench.hc.config().device_command + 2 * MICROFRAME);
    assert!(bench.drain(0).is_empty());
    assert_eq!(probe.requests.lock().expect("the probe").len(), 3);
    bench.hc.advance(MICROFRAME);
    let events = bench.drain(0);
    let event = events[0]
        .view::<CommandCompletionEventTrb>()
        .expect("a completion");
    assert_eq!(code(&event), CompletionCode::Success);
    assert_eq!(probe.requests.lock().expect("the probe").len(), 4);
}

#[test]
fn a_device_that_stalls_or_is_not_there_fails_address_device() {
    let (bench, probe) = bench_with_device(1, Speed::Full);
    probe
        .script
        .lock()
        .expect("the probe")
        .push_back(Response::Stall);
    let slot = bench.enable_slot();
    let event = bench.address(slot, 1, 0, 8, false);
    assert_eq!(code(&event), CompletionCode::UsbTransactionError);
    // The slot is in the Default state, from which another try is allowed.
    probe
        .script
        .lock()
        .expect("the probe")
        .push_back(Response::Error);
    let event = bench.address(slot, 1, 0, 8, false);
    assert_eq!(code(&event), CompletionCode::UsbTransactionError);
    let event = bench.address(slot, 1, 0, 8, false);
    assert_eq!(code(&event), CompletionCode::Success);
    // Nothing is attached to port 3.
    let other = bench.enable_slot();
    let event = bench.address(other, 3, 0, 8, false);
    assert_eq!(code(&event), CompletionCode::UsbTransactionError);
}

#[test]
fn address_device_refuses_what_is_not_valid() {
    let (bench, _) = bench_with_device(1, Speed::Full);
    // A slot not enabled.
    let event = bench.address(5, 1, 0, 8, false);
    assert_eq!(code(&event), CompletionCode::SlotNotEnabledError);
    let slot = bench.enable_slot();
    // The port does not exist.
    let event = bench.address(slot, 0, 0, 8, false);
    assert_eq!(code(&event), CompletionCode::ParameterError);
    let event = bench.address(slot, 7, 0, 8, false);
    assert_eq!(code(&event), CompletionCode::ParameterError);
    // A1 is clear.
    let (ring, cycle) = bench.ring(slot, 1);
    let mut input = Input::address(
        slot_context(1, 0, 1, 0),
        endpoint_context(EndpointType::Control, ring, cycle, 8, 0),
    );
    input.add = alloc::vec![0];
    let at = bench.input(&input);
    let event = bench.command(guest::address_device(slot, at, false));
    assert_eq!(code(&event), CompletionCode::ParameterError);
    // The endpoint is not a control endpoint.
    let input = Input::address(
        slot_context(1, 0, 1, 0),
        endpoint_context(EndpointType::BulkIn, ring, cycle, 8, 0),
    );
    let at = bench.input(&input);
    let event = bench.command(guest::address_device(slot, at, false));
    assert_eq!(code(&event), CompletionCode::ParameterError);
    // The Device Context Base Address Array entry is clear.
    let bare = bench.command(guest::enable_slot()).slot_id();
    let event = bench.address(bare, 1, 0, 8, false);
    assert_eq!(code(&event), CompletionCode::ParameterError);
    // An interrupter target the controller lacks.
    let input = Input::address(
        slot_context(1, 0, 1, 9),
        endpoint_context(EndpointType::Control, ring, cycle, 8, 0),
    );
    let at = bench.input(&input);
    let event = bench.command(guest::address_device(slot, at, false));
    assert_eq!(code(&event), CompletionCode::ParameterError);
    assert_eq!(slot_state(&bench, slot), SlotState::DisabledEnabled);
}

#[test]
fn configure_endpoint_enables_endpoints_and_configures_the_slot() {
    let (bench, _) = bench_with_device(1, Speed::Full);
    let slot = addressed(&bench);
    let (ring, cycle) = configure_mouse(&bench, slot);
    assert_eq!(slot_state(&bench, slot), SlotState::Configured);
    assert_eq!(bench.slot_context(slot).dword0.context_entries(), 3);
    let endpoint = bench.endpoint_context(slot, 3);
    assert_eq!(endpoint_state(&bench, slot, 3), EndpointState::Running);
    assert_eq!(endpoint.dword1.max_packet_size(), 8);
    assert_eq!(endpoint.tr_dequeue.tr_dequeue_pointer().iova(), ring);
    assert_eq!(endpoint.tr_dequeue.dequeue_cycle_state(), cycle);
    // Endpoint 0 is still there.
    assert_eq!(endpoint_state(&bench, slot, 1), EndpointState::Running);
}

#[test]
fn configure_endpoint_drops_reconfigures_and_deconfigures() {
    let (bench, _) = bench_with_device(1, Speed::Full);
    let slot = addressed(&bench);
    let (ring, cycle) = configure_mouse(&bench, slot);
    // Drop and add again with a new packet size.
    let input = Input {
        add: alloc::vec![0, 3],
        drop: alloc::vec![3],
        slot: slot_context(1, 0, 3, 0),
        endpoints: alloc::vec![(
            3,
            endpoint_context(EndpointType::InterruptIn, ring, cycle, 16, 4)
        )],
    };
    let at = bench.input(&input);
    let event = bench.command(guest::configure_endpoint(slot, at, false));
    assert_eq!(code(&event), CompletionCode::Success);
    assert_eq!(bench.endpoint_context(slot, 3).dword1.max_packet_size(), 16);
    // Adding an endpoint that is enabled, without dropping it, is undefined.
    let input = Input {
        add: alloc::vec![0, 3],
        drop: Vec::new(),
        slot: slot_context(1, 0, 3, 0),
        endpoints: alloc::vec![(
            3,
            endpoint_context(EndpointType::InterruptIn, ring, cycle, 8, 4)
        )],
    };
    let at = bench.input(&input);
    let event = bench.command(guest::configure_endpoint(slot, at, false));
    assert_eq!(code(&event), CompletionCode::Success);
    assert_eq!(
        bench.hc.violations(),
        [Violation::AddWithoutDrop { slot, dci: 3 }]
    );
    // Dropping the only endpoint leaves the slot Addressed.
    let input = Input {
        add: alloc::vec![0],
        drop: alloc::vec![3],
        slot: slot_context(1, 0, 1, 0),
        endpoints: Vec::new(),
    };
    let at = bench.input(&input);
    let event = bench.command(guest::configure_endpoint(slot, at, false));
    assert_eq!(code(&event), CompletionCode::Success);
    assert_eq!(endpoint_state(&bench, slot, 3), EndpointState::Disabled);
    assert_eq!(slot_state(&bench, slot), SlotState::Addressed);
    assert_eq!(bench.slot_context(slot).dword0.context_entries(), 1);
    // Deconfigure drops everything and ignores the Input Context.
    configure_mouse_again(&bench, slot);
    assert_eq!(slot_state(&bench, slot), SlotState::Configured);
    let event = bench.command(guest::configure_endpoint(slot, Iova::new(0), true));
    assert_eq!(code(&event), CompletionCode::Success);
    assert_eq!(endpoint_state(&bench, slot, 3), EndpointState::Disabled);
    assert_eq!(slot_state(&bench, slot), SlotState::Addressed);
    assert_eq!(endpoint_state(&bench, slot, 1), EndpointState::Running);
}

/// Configures the Interrupt IN endpoint of a slot that has none.
fn configure_mouse_again(bench: &Bench, slot: u8) {
    configure_mouse(bench, slot);
}

#[test]
fn configure_endpoint_refuses_what_is_not_valid_and_changes_nothing() {
    let (bench, _) = bench_with_device(1, Speed::Full);
    let slot = bench.enable_slot();
    // The slot is not addressed yet.
    let (ring, cycle) = bench.ring(slot, 3);
    let mouse = endpoint_context(EndpointType::InterruptIn, ring, cycle, 8, 4);
    let input = Input {
        add: alloc::vec![0, 3],
        drop: Vec::new(),
        slot: slot_context(1, 0, 3, 0),
        endpoints: alloc::vec![(3, mouse)],
    };
    let at = bench.input(&input);
    let event = bench.command(guest::configure_endpoint(slot, at, false));
    assert_eq!(code(&event), CompletionCode::ContextStateError);
    let event = bench.command(guest::configure_endpoint(9, at, false));
    assert_eq!(code(&event), CompletionCode::SlotNotEnabledError);
    let event = bench.address(slot, 1, 0, 8, false);
    assert_eq!(code(&event), CompletionCode::Success);
    // A1 is set; an endpoint lies beyond Context Entries.
    let mut bad = input.clone();
    bad.add = alloc::vec![0, 1, 3];
    let at = bench.input(&bad);
    let event = bench.command(guest::configure_endpoint(slot, at, false));
    assert_eq!(code(&event), CompletionCode::ParameterError);
    let mut bad = input.clone();
    bad.slot = slot_context(1, 0, 2, 0);
    let at = bench.input(&bad);
    let event = bench.command(guest::configure_endpoint(slot, at, false));
    assert_eq!(code(&event), CompletionCode::ParameterError);
    assert_eq!(slot_state(&bench, slot), SlotState::Addressed);
    assert_eq!(endpoint_state(&bench, slot, 3), EndpointState::Disabled);
}

#[test]
fn configure_endpoint_runs_out_of_resources_and_bandwidth() {
    let bench = Bench::new(&SimConfig {
        resources: 2,
        bandwidth: 100,
        ..SimConfig::default()
    });
    bench.start();
    let (device, _) = scripted(Speed::Full);
    bench.hc.attach(1, device).expect("a free port");
    assert_eq!(bench.ports_reported(), [1]);
    let slot = addressed(&bench);
    let (ring, cycle) = bench.ring(slot, 3);
    let add = |size| {
        let input = Input {
            add: alloc::vec![0, 3, 4],
            drop: Vec::new(),
            slot: slot_context(1, 0, 4, 0),
            endpoints: alloc::vec![
                (
                    3,
                    endpoint_context(EndpointType::InterruptIn, ring, cycle, size, 4)
                ),
                (
                    4,
                    endpoint_context(EndpointType::BulkIn, ring, cycle, 64, 0)
                ),
            ],
        };
        bench.input(&input)
    };
    // Endpoint 0 holds one of the two resources.
    let at = add(8);
    let event = bench.command(guest::configure_endpoint(slot, at, false));
    assert_eq!(code(&event), CompletionCode::ResourceError);
    // One endpoint fits in resources and not in bandwidth.
    let input = Input {
        add: alloc::vec![0, 3],
        drop: Vec::new(),
        slot: slot_context(1, 0, 3, 0),
        endpoints: alloc::vec![(
            3,
            endpoint_context(EndpointType::InterruptIn, ring, cycle, 200, 4)
        )],
    };
    let at = bench.input(&input);
    let event = bench.command(guest::configure_endpoint(slot, at, false));
    assert_eq!(code(&event), CompletionCode::BandwidthError);
    assert_eq!(slot_state(&bench, slot), SlotState::Addressed);
    assert_eq!(endpoint_state(&bench, slot, 3), EndpointState::Disabled);
}

#[test]
fn evaluate_context_updates_the_packet_size_and_the_slot() {
    let (bench, _) = bench_with_device(1, Speed::Full);
    let slot = addressed(&bench);
    let (ring, cycle) = bench.ring(slot, 1);
    let mut context = slot_context(1, 0, 1, 2);
    context.dword1 = context.dword1.with_max_exit_latency(77);
    let input = Input {
        add: alloc::vec![0, 1],
        drop: Vec::new(),
        slot: context,
        endpoints: alloc::vec![(
            1,
            endpoint_context(EndpointType::Control, ring, cycle, 64, 0)
        )],
    };
    let at = bench.input(&input);
    let event = bench.command(guest::evaluate_context(slot, at));
    assert_eq!(code(&event), CompletionCode::Success);
    assert_eq!(bench.endpoint_context(slot, 1).dword1.max_packet_size(), 64);
    let output = bench.slot_context(slot);
    assert_eq!(output.dword1.max_exit_latency(), 77);
    assert_eq!(output.dword2.interrupter_target().get(), 2);
    // Everything else about the slot stays.
    assert_eq!(output.dword3.usb_device_address(), 1);
    assert_eq!(bench.slot_context(slot).dword1.root_hub_port_number(), 1);
    // An interrupter target the controller lacks, and a Drop flag, are refused,
    // and nothing changes.
    let mut context = slot_context(1, 0, 1, 40);
    context.dword1 = context.dword1.with_max_exit_latency(5);
    let input = Input {
        add: alloc::vec![0],
        drop: Vec::new(),
        slot: context,
        endpoints: Vec::new(),
    };
    let at = bench.input(&input);
    let event = bench.command(guest::evaluate_context(slot, at));
    assert_eq!(code(&event), CompletionCode::ParameterError);
    let input = Input {
        add: alloc::vec![0],
        drop: alloc::vec![5],
        slot: slot_context(1, 0, 1, 0),
        endpoints: Vec::new(),
    };
    let at = bench.input(&input);
    let event = bench.command(guest::evaluate_context(slot, at));
    assert_eq!(code(&event), CompletionCode::ParameterError);
    assert_eq!(bench.slot_context(slot).dword1.max_exit_latency(), 77);
    // The slot must have a device.
    let bare = bench.enable_slot();
    let event = bench.command(guest::evaluate_context(bare, at));
    assert_eq!(code(&event), CompletionCode::ContextStateError);
}

#[test]
fn stop_endpoint_stops_an_idle_ring_with_a_forced_event_before_the_completion() {
    let (bench, _) = bench_with_device(1, Speed::Full);
    let slot = addressed(&bench);
    let (ring, cycle) = configure_mouse(&bench, slot);
    let at = bench.submit(guest::stop_endpoint(slot, 3));
    let events = bench.settle();
    assert_eq!(events.len(), 2);
    // The Stopped Transfer Event comes first: Stopped - Length Invalid, at the
    // Dequeue Pointer, with no length (xHCI §4.6.9, Table 4-2).
    let stopped = events[0]
        .view::<TransferEventTrb>()
        .expect("a Transfer Event");
    assert_eq!(
        stopped.completion_code().known(),
        Some(CompletionCode::StoppedLengthInvalid)
    );
    assert_eq!(stopped.trb_pointer(), ring.as_u64());
    assert_eq!((stopped.slot_id(), stopped.endpoint_id().get()), (slot, 3));
    assert_eq!(stopped.trb_transfer_length().get(), 0);
    assert!(!stopped.event_data());
    let done = events[1]
        .view::<CommandCompletionEventTrb>()
        .expect("a completion");
    assert_eq!(code(&done), CompletionCode::Success);
    assert_eq!(done.command_trb_pointer().iova(), at);
    // The Output Endpoint Context has the state, the pointer and the cycle.
    assert_eq!(endpoint_state(&bench, slot, 3), EndpointState::Stopped);
    let endpoint = bench.endpoint_context(slot, 3);
    assert_eq!(endpoint.tr_dequeue.tr_dequeue_pointer().iova(), ring);
    assert_eq!(endpoint.tr_dequeue.dequeue_cycle_state(), cycle);
}

#[test]
fn stop_endpoint_needs_a_running_endpoint() {
    let (bench, _) = bench_with_device(1, Speed::Full);
    let slot = addressed(&bench);
    configure_mouse(&bench, slot);
    let event = bench.command(guest::stop_endpoint(slot, 4));
    assert_eq!(code(&event), CompletionCode::ContextStateError);
    let event = bench.command(guest::stop_endpoint(9, 3));
    assert_eq!(code(&event), CompletionCode::SlotNotEnabledError);
    // A second stop finds it stopped; one that halted or errored gives no
    // Stopped Transfer Event (xHCI §4.6.9).
    assert_eq!(bench.command_all(guest::stop_endpoint(slot, 3)).len(), 2);
    let event = bench.command(guest::stop_endpoint(slot, 3));
    assert_eq!(code(&event), CompletionCode::ContextStateError);
    bench.hc.inject_endpoint_state(slot, 3, EpState::Halted);
    let event = bench.command(guest::stop_endpoint(slot, 3));
    assert_eq!(code(&event), CompletionCode::ContextStateError);
}

#[test]
fn set_tr_dequeue_pointer_moves_a_stopped_or_errored_endpoint() {
    let (bench, _) = bench_with_device(1, Speed::Full);
    let slot = addressed(&bench);
    let (ring, cycle) = configure_mouse(&bench, slot);
    let to = Iova::new(ring.as_u64() + 5 * 16);
    // A running endpoint is refused.
    let event = bench.command(guest::set_tr_dequeue_pointer(slot, 3, to, !cycle));
    assert_eq!(code(&event), CompletionCode::ContextStateError);
    bench.command_all(guest::stop_endpoint(slot, 3));
    let event = bench.command(guest::set_tr_dequeue_pointer(slot, 3, to, !cycle));
    assert_eq!(code(&event), CompletionCode::Success);
    let endpoint = bench.endpoint_context(slot, 3);
    assert_eq!(endpoint.tr_dequeue.tr_dequeue_pointer().iova(), to);
    assert_eq!(endpoint.tr_dequeue.dequeue_cycle_state(), !cycle);
    // The state stays Stopped; an endpoint in error is moved too.
    assert_eq!(endpoint_state(&bench, slot, 3), EndpointState::Stopped);
    bench.hc.inject_endpoint_state(slot, 3, EpState::Error);
    let event = bench.command(guest::set_tr_dequeue_pointer(slot, 3, ring, cycle));
    assert_eq!(code(&event), CompletionCode::Success);
    // And it is Stopped from then on (xHCI §4.8.3).
    assert_eq!(endpoint_state(&bench, slot, 3), EndpointState::Stopped);
    let event = bench.command(guest::set_tr_dequeue_pointer(slot, 3, to, !cycle));
    assert_eq!(code(&event), CompletionCode::Success);
    // A halted one is not.
    bench.hc.inject_endpoint_state(slot, 3, EpState::Halted);
    let event = bench.command(guest::set_tr_dequeue_pointer(slot, 3, ring, cycle));
    assert_eq!(code(&event), CompletionCode::ContextStateError);
}

#[test]
fn reset_endpoint_recovers_only_a_halted_endpoint() {
    let (bench, _) = bench_with_device(1, Speed::Full);
    let slot = addressed(&bench);
    configure_mouse(&bench, slot);
    let event = bench.command(guest::reset_endpoint(slot, 3, false));
    assert_eq!(code(&event), CompletionCode::ContextStateError);
    bench.hc.inject_endpoint_state(slot, 3, EpState::Halted);
    assert_eq!(endpoint_state(&bench, slot, 3), EndpointState::Halted);
    let event = bench.command(guest::reset_endpoint(slot, 3, true));
    assert_eq!(code(&event), CompletionCode::Success);
    assert_eq!(endpoint_state(&bench, slot, 3), EndpointState::Stopped);
    // An endpoint in error is not a halted one.
    bench.hc.inject_endpoint_state(slot, 3, EpState::Error);
    let event = bench.command(guest::reset_endpoint(slot, 3, false));
    assert_eq!(code(&event), CompletionCode::ContextStateError);
    let event = bench.command(guest::reset_endpoint(slot, 20, false));
    assert_eq!(code(&event), CompletionCode::ContextStateError);
}

#[test]
fn reset_device_returns_the_slot_to_the_default_state() {
    let (bench, probe) = bench_with_device(1, Speed::Full);
    let slot = addressed(&bench);
    configure_mouse(&bench, slot);
    let before = bench.endpoint_context(slot, 1);
    let event = bench.command(guest::reset_device(slot));
    assert_eq!(code(&event), CompletionCode::Success);
    assert_eq!(slot_state(&bench, slot), SlotState::Default);
    let output = bench.slot_context(slot);
    assert_eq!(output.dword0.context_entries(), 1);
    assert_eq!(output.dword3.usb_device_address(), 0);
    assert_eq!(output.dword1.root_hub_port_number(), 1);
    assert_eq!(endpoint_state(&bench, slot, 3), EndpointState::Disabled);
    // Endpoint 0 keeps its packet size, type and ring, and runs.
    let after = bench.endpoint_context(slot, 1);
    assert_eq!(endpoint_state(&bench, slot, 1), EndpointState::Running);
    assert_eq!(
        after.dword1.max_packet_size(),
        before.dword1.max_packet_size()
    );
    assert_eq!(after.dword1.endpoint_type(), EndpointType::Control);
    assert_eq!(after.tr_dequeue, before.tr_dequeue);
    // Addressed again, from the Default state.
    let event = bench.address(slot, 1, 0, 8, false);
    assert_eq!(code(&event), CompletionCode::Success);
    assert_eq!(probe.requests.lock().expect("the probe").len(), 2);
    // A slot that is not Addressed or Configured is refused.
    let bare = bench.enable_slot();
    let event = bench.command(guest::reset_device(bare));
    assert_eq!(code(&event), CompletionCode::ContextStateError);
}

#[test]
fn doorbells_start_stopped_endpoints_and_disabled_ones_get_an_error() {
    let (bench, _) = bench_with_device(1, Speed::Full);
    let slot = addressed(&bench);
    configure_mouse(&bench, slot);
    let doorbell = |slot: u8, target: u32| {
        bench.hc.write(
            bench.doorbells + 4 * u64::from(slot),
            Width::Dword,
            u64::from(target),
        );
    };
    bench.command_all(guest::stop_endpoint(slot, 3));
    assert_eq!(endpoint_state(&bench, slot, 3), EndpointState::Stopped);
    doorbell(slot, 3);
    assert_eq!(endpoint_state(&bench, slot, 3), EndpointState::Running);
    // A halted endpoint ignores the doorbell.
    bench.hc.inject_endpoint_state(slot, 3, EpState::Halted);
    doorbell(slot, 3);
    assert_eq!(endpoint_state(&bench, slot, 3), EndpointState::Halted);
    assert!(bench.drain(0).is_empty());
    assert!(bench.hc.violations().is_empty());
    // An endpoint that is disabled, and a slot that is: an Endpoint Not
    // Enabled Error on the Primary Event Ring.
    doorbell(slot, 5);
    doorbell(8, 1);
    let events = bench.drain(0);
    let errors: Vec<_> = events
        .iter()
        .map(|event| event.view::<TransferEventTrb>().expect("a Transfer Event"))
        .map(|event| {
            (
                event.completion_code().known(),
                event.slot_id(),
                event.endpoint_id().get(),
                event.trb_pointer(),
            )
        })
        .collect();
    assert_eq!(
        errors,
        [
            (Some(CompletionCode::EndpointNotEnabledError), slot, 5, 0),
            (Some(CompletionCode::EndpointNotEnabledError), 8, 1, 0),
        ]
    );
    assert_eq!(
        bench.hc.violations(),
        [
            Violation::DoorbellDisabled { slot, target: 5 },
            Violation::DoorbellDisabled { slot: 8, target: 1 },
        ]
    );
    for event in &events {
        assert_eq!(event.trb_type().known(), Some(TrbType::TransferEvent));
    }
}

#[test]
fn commands_the_controller_lacks_get_a_trb_error() {
    let bench = Bench::standard();
    bench.start();
    // Negotiate Bandwidth, with a Slot ID.
    let command = crate::layout::Trb::new()
        .with_trb_type(TrbType::NegotiateBandwidthCommand.into())
        .with_parameter(0);
    let event = bench.command(command);
    assert_eq!(code(&event), CompletionCode::TrbError);
    // A reserved TRB type.
    let command = crate::layout::Trb::new()
        .with_trb_type(crate::layout::TrbTypeCode::new(40).expect("six bits"));
    let event = bench.command(command);
    assert_eq!(code(&event), CompletionCode::TrbError);
}

#[test]
fn command_stop_waits_for_the_command_in_execution() {
    let bench = Bench::standard();
    bench.start();
    let first = bench.submit(guest::enable_slot());
    let second = bench.submit(guest::no_op());
    // Stop is written while the first command executes: it completes, the
    // ring stops after it, and the second does not run.
    bench.set_op(crate::sim::bench::CRCR, 0b10);
    let events = bench.settle();
    let pointers: Vec<_> = events
        .iter()
        .map(|event| {
            event
                .view::<CommandCompletionEventTrb>()
                .expect("a completion")
        })
        .map(|event| (event.command_trb_pointer().iova(), code(&event)))
        .collect();
    assert_eq!(
        pointers,
        [
            (first, CompletionCode::Success),
            (second, CompletionCode::CommandRingStopped),
        ]
    );
    // The doorbell restarts the ring at the Dequeue Pointer.
    bench.hc.write(bench.doorbells, Width::Dword, 0);
    let events = bench.settle();
    let event = events[0]
        .view::<CommandCompletionEventTrb>()
        .expect("a completion");
    assert_eq!(
        (event.command_trb_pointer().iova(), code(&event)),
        (second, CompletionCode::Success)
    );
    assert!(bench.hc.violations().is_empty());
}

#[test]
fn command_abort_ends_the_command_in_execution_without_its_effects() {
    let bench = Bench::standard();
    bench.start();
    let first = bench.submit(guest::enable_slot());
    let second = bench.submit(guest::no_op());
    bench.set_op(crate::sim::bench::CRCR, 0b100);
    let events = bench.settle();
    let pointers: Vec<_> = events
        .iter()
        .map(|event| {
            event
                .view::<CommandCompletionEventTrb>()
                .expect("a completion")
        })
        .map(|event| (event.command_trb_pointer().iova(), code(&event)))
        .collect();
    // Aborted, then the ring stopped at the next command (xHCI §4.6.1.2).
    assert_eq!(
        pointers,
        [
            (first, CompletionCode::CommandAborted),
            (second, CompletionCode::CommandRingStopped),
        ]
    );
    // The slot was not allocated: the next Enable Slot gets slot 1.
    bench.hc.write(bench.doorbells, Width::Dword, 0);
    let events = bench.settle();
    assert_eq!(events.len(), 1);
    let third = bench.command(guest::enable_slot());
    assert_eq!(third.slot_id(), 1);
}

#[test]
fn abort_ends_an_address_device_that_never_gets_an_answer() {
    let (bench, probe) = bench_with_device(1, Speed::Full);
    let slot = bench.enable_slot();
    probe
        .script
        .lock()
        .expect("the probe")
        .extend(core::iter::repeat_n(Response::Nak, 10_000));
    let (ring, cycle) = bench.ring(slot, 1);
    let input = Input::address(
        slot_context(1, 0, 1, 0),
        endpoint_context(EndpointType::Control, ring, cycle, 8, 0),
    );
    let at = bench.input(&input);
    let command = bench.submit(guest::address_device(slot, at, false));
    bench.hc.advance(10_000_000);
    assert!(bench.drain(0).is_empty());
    bench.set_op(crate::sim::bench::CRCR, 0b100);
    let events = bench.drain(0);
    let first = events[0]
        .view::<CommandCompletionEventTrb>()
        .expect("a completion");
    assert_eq!(
        (first.command_trb_pointer().iova(), code(&first)),
        (command, CompletionCode::CommandAborted)
    );
    let stopped = events[1]
        .view::<CommandCompletionEventTrb>()
        .expect("a completion");
    assert_eq!(code(&stopped), CompletionCode::CommandRingStopped);
    // The slot is as it was, and the device is in an unknown state (xHCI
    // §4.6.5): software must reset it.
    assert_eq!(slot_state(&bench, slot), SlotState::DisabledEnabled);
}

#[test]
fn a_host_controller_reset_forgets_the_slots_and_the_command_ring() {
    let bench = Bench::standard();
    bench.start();
    assert_eq!(bench.enable_slot(), 1);
    bench.set_op(0, 0);
    bench.hc.advance(bench.hc.config().halt);
    bench.set_op(0, crate::sim::bench::HCRST);
    bench.hc.advance(bench.hc.config().reset);
    // The registers must be programmed again; the ring starts over.
    bench.hc.advance(0);
    let bench_again = &bench;
    bench_again.start();
    assert_eq!(bench.enable_slot(), 1);
}
