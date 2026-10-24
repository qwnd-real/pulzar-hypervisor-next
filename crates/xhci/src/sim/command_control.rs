//! Guest command control and bounded recovery of the layer's hidden work,
//! including delayed completions and Stop requests racing hidden commands.

use alloc::vec::Vec;
use core::sync::atomic::Ordering;

use super::{
    EventReader, Mmio, SimConfig, Width,
    bench::{CONFIG, CRCR, CRS, CSS, DCBAAP, EHB, HCRST, IE, INTE, LHCRST, RUN, USBCMD, USBSTS},
    driver::DriverApi,
    guest,
    producer::Producer,
    shadowed::{Shadowed, TestArena},
};
use crate::{
    Iova,
    backend::Registers,
    controller::{Phase, events::MADE},
    layout::{
        CommandCompletionEventTrb, CommandRingControl, CommandRingControlWrite, CompletionCode,
        EventRingDequeuePointer, HostControllerEventTrb, InterrupterTarget,
        PortStatusChangeEventTrb, Trb, TrbView, UsbCommand, UsbStatus, UsbStatusClear,
    },
    mmio::Commit,
    tick::Duties,
};

/// Long enough for the test's queued commands to finish.
const SETTLE: u64 = 1_000_000;

/// One page of command or event TRBs.
const PAGE: u64 = 4096;

/// The number of TRBs in each test ring.
const TRBS: u16 = 256;

/// The bounded wait for one hidden command or its outstanding Stop request.
const HIDDEN_TIMEOUT: u64 = 1_000_000_000;

/// A controller behind the layer with guest command and event rings.
struct Commands {
    /// The controller and the layer through which the guest reaches it.
    host: Shadowed,
    /// The guest's command producer.
    ring: Producer,
    /// The guest's completion consumer.
    events: EventReader,
}

#[test]
fn continuation_failure_retains_dma_and_an_already_delivered_guest_interrupt() {
    let mut commands = Commands::scheduled(SETTLE);
    let host = &mut commands.host;
    let now = host.now();
    let outstanding = host.layer().with_arena(TestArena::outstanding);
    assert!(outstanding > 0);
    let _ = host.interrupts();
    host.layer().owe(0, now);
    host.layer().with_arena(|_| {
        assert!(
            host.layer()
                .arrived(host.memory(), InterrupterTarget::default(), now)
                .contended
        );
    });
    let clock = host.clock().expect("a scheduled controller").clone();
    clock.accept_deadlines(false);
    host.keep_time(now);
    assert_eq!(host.layer().phase(), Phase::FailStopped);
    assert!(!host.layer().registers().usbcmd().run_stop());
    assert_eq!(host.layer().with_arena(TestArena::outstanding), outstanding);
    assert_eq!(host.interrupts().len(), 1);
    assert_eq!(host.layer().standing(now), crate::tick::Standing::default());
    assert_eq!(clock.deadline(), None);
    host.wait(SETTLE);
    assert_eq!(host.layer().with_arena(TestArena::outstanding), outstanding);
    assert_eq!(host.layer().phase(), Phase::FailStopped);
}

#[test]
fn scheduler_fail_stop_does_not_stop_a_controller_returned_to_native_operation() {
    let mut host = Shadowed::scheduled(&SimConfig::default());
    let command = host.layout().operational + USBCMD;
    host.write(command, Width::Dword, u64::from(RUN));
    assert_eq!(host.layer().phase(), Phase::Legacy);
    host.layer().fail_stop(host.memory(), host.now());
    assert_eq!(host.layer().phase(), Phase::Legacy);
    assert!(host.layer().registers().usbcmd().run_stop());
}

#[test]
fn startup_reconciliation_failure_keeps_the_controller_fail_stopped() {
    let config = SimConfig::default();
    let mut host = Shadowed::new(&config);
    let layout = host.layout();
    let commands = host.allocate(PAGE, PAGE);
    let mut producer = Producer::new(host.memory(), commands, &[TRBS]);
    producer.push(host.memory(), guest::no_op());
    let (start, cycle) = producer.start();
    host.write(
        layout.operational + CRCR,
        Width::Qword,
        start.as_u64() + u64::from(cycle),
    );
    let table = host.allocate(PAGE, PAGE);
    let interrupter = layout.runtime + 0x20;
    // Programming the base before ERSTSZ leaves the shadow missing.
    // Its zeroed first entry becomes unusable only at reconciliation.
    host.write(interrupter + 16, Width::Qword, table.as_u64());
    host.write(interrupter + 8, Width::Dword, 1);
    assert_eq!(host.layer().phase(), Phase::Configuring);

    let command = layout.operational + USBCMD;
    assert_eq!(
        host.layer().write(
            host.memory(),
            command,
            Width::Dword,
            u64::from(RUN),
            host.now()
        ),
        Commit::Done,
    );
    assert_eq!(host.layer().phase(), Phase::FailStopped);
    assert!(!host.layer().registers().usbcmd().run_stop());
    assert_eq!(host.layer().census().fail_stops.load(Ordering::Relaxed), 1);
    assert_eq!(host.layer().census().commands.load(Ordering::Relaxed), 0);
    assert_eq!(host.layer().census().forwarded.load(Ordering::Relaxed), 0);
    assert_eq!(host.layer().census().hidden.load(Ordering::Relaxed), 0);

    // Further Run and doorbell requests complete as MMIO writes, not
    // as successful commands: the failed controller stays stopped.
    host.write(command, Width::Dword, u64::from(RUN));
    host.write(layout.doorbells, Width::Dword, 0);
    host.wait(SETTLE);
    let status = UsbStatus::from_bits(
        u32::try_from(host.read(layout.operational + USBSTS, Width::Dword))
            .expect("a status Dword"),
    );
    assert!(status.hc_halted() && status.host_controller_error());
    let command = UsbCommand::from_bits(
        u32::try_from(host.read(command, Width::Dword)).expect("a command Dword"),
    );
    assert!(!command.run_stop());
    assert_eq!(host.layer().phase(), Phase::FailStopped);
    assert_eq!(host.layer().census().commands.load(Ordering::Relaxed), 0);
    assert_eq!(host.layer().census().forwarded.load(Ordering::Relaxed), 0);
    assert_eq!(host.layer().census().hidden.load(Ordering::Relaxed), 0);
    assert!(host.interrupts().is_empty());
}

#[test]
fn a_refused_restore_latches_sre_until_acknowledged_saved_or_reset() {
    let config = SimConfig::default();
    let mut host = Shadowed::new(&config);
    let command = host.layout().operational + USBCMD;
    let status = host.layout().operational + USBSTS;
    let acknowledge = u64::from(
        UsbStatusClear::new()
            .with_save_restore_error(true)
            .into_bits(),
    );
    for clear in [None, Some(CSS), Some(HCRST), Some(LHCRST)] {
        host.write(command, Width::Dword, u64::from(CRS | INTE));
        let failed = save_restore_status(&mut host);
        assert!(failed.hc_halted() && failed.save_restore_error());
        assert!(!failed.restore_state_status());
        let physical = UsbStatus::from_bits(
            u32::try_from(host.hc().read(status, Width::Dword)).expect("a Dword"),
        );
        assert!(!physical.restore_state_status());
        assert!(!physical.save_restore_error());
        let written = UsbCommand::from_bits(
            u32::try_from(host.read(command, Width::Dword)).expect("a Dword"),
        );
        assert!(written.interrupter_enable());
        assert!(!written.controller_restore_state());
        host.write(command, Width::Dword, 0);
        host.write(status, Width::Dword, 0);
        host.wait(config.save_restore);
        assert!(save_restore_status(&mut host).save_restore_error());

        if let Some(clear) = clear {
            host.write(command, Width::Dword, u64::from(clear));
            if clear == CSS {
                assert!(save_restore_status(&mut host).save_state_status());
            }
        } else {
            host.write(status, Width::Dword, acknowledge);
        }
        assert!(!save_restore_status(&mut host).save_restore_error());
        host.wait(
            config
                .save_restore
                .max(config.reset)
                .max(config.light_reset),
        );
        assert!(!save_restore_status(&mut host).save_restore_error());
    }
    assert!(host.violations().is_empty());
}

#[test]
fn ignored_save_restore_requests_do_not_change_sre_or_stop_commands() {
    let mut commands = Commands::new(true);
    let command = commands.host.layout().operational + USBCMD;
    commands
        .host
        .write(command, Width::Dword, u64::from(RUN | CRS | INTE));
    assert!(!save_restore_status(&mut commands.host).save_restore_error());

    commands.host.write(command, Width::Dword, u64::from(INTE));
    commands.host.wait(SETTLE);
    assert!(save_restore_status(&mut commands.host).hc_halted());
    // Even on a halted controller, CRS together with R/S must be ignored.
    commands
        .host
        .write(command, Width::Dword, u64::from(RUN | CRS | INTE));
    assert!(!save_restore_status(&mut commands.host).save_restore_error());
    commands.host.write(command, Width::Dword, u64::from(INTE));
    commands.host.wait(SETTLE);
    commands
        .host
        .write(command, Width::Dword, u64::from(CRS | INTE));
    assert!(save_restore_status(&mut commands.host).save_restore_error());
    commands
        .host
        .write(command, Width::Dword, u64::from(RUN | CSS | INTE));
    let started = save_restore_status(&mut commands.host);
    assert!(started.save_restore_error());
    assert!(!started.save_state_status());
    for ignored in [CSS, CRS] {
        commands
            .host
            .write(command, Width::Dword, u64::from(RUN | ignored | INTE));
        let status = save_restore_status(&mut commands.host);
        assert!(status.save_restore_error());
        assert!(!status.save_state_status() && !status.restore_state_status());
        assert!(!status.hc_halted());
    }
    let at = commands.submit(guest::no_op());
    commands.host.wait(SETTLE);
    let events = commands.drain();
    assert_eq!(events.len(), 1);
    assert_completion(events[0], at, CompletionCode::Success);
    commands.clean();
}

#[test]
fn legacy_restore_reaches_the_physical_controller() {
    let config = SimConfig::default();
    for start in [RUN, RUN | CRS] {
        let mut host = Shadowed::new(&config);
        let command = host.layout().operational + USBCMD;
        host.write(command, Width::Dword, u64::from(start));
        assert_eq!(host.layer().phase(), Phase::Legacy);
        let running = save_restore_status(&mut host);
        assert!(!running.restore_state_status() && !running.save_restore_error());
        host.write(command, Width::Dword, 0);
        host.wait(config.halt);
        assert!(save_restore_status(&mut host).hc_halted());
        host.write(command, Width::Dword, u64::from(CRS));
        assert!(save_restore_status(&mut host).restore_state_status());
        host.wait(config.save_restore);
        let restored = save_restore_status(&mut host);
        assert!(!restored.restore_state_status() && !restored.save_restore_error());
        assert!(host.violations().is_empty());
    }
}

#[test]
fn physical_event_rings_respect_segment_limits_through_growth_and_backpressure() {
    const LARGE_SEGMENT: u16 = 4096;
    const SEGMENT_BYTES: u64 = 65_536;
    for (erst_max_log2, initial, grow, expected_segments) in [
        (0, LARGE_SEGMENT, false, 1),
        (1, LARGE_SEGMENT, true, 2),
        (1, 16, true, 1),
    ] {
        let config = SimConfig {
            erst_max_log2,
            scratchpad_buffers: 0,
            ..SimConfig::default()
        };
        let mut commands = Commands::start(Shadowed::new(&config));
        let command = commands.host.layout().operational + USBCMD;
        let interrupter = commands.host.layout().runtime + 0x20;
        commands.host.write(command, Width::Dword, 0);
        commands.host.wait(SETTLE);
        assert!(save_restore_status(&mut commands.host).hc_halted());
        let table = commands.host.allocate(PAGE, PAGE);
        let pages = commands.host.allocate(4 * SEGMENT_BYTES, SEGMENT_BYTES);
        commands.events = EventReader::new(commands.host.memory(), table, pages, &[initial]);
        commands.host.write(interrupter + 8, Width::Dword, 1);
        commands.host.write(
            interrupter + 24,
            Width::Qword,
            commands.events.start().as_u64(),
        );
        commands.host.write(
            interrupter + 16,
            Width::Qword,
            commands.events.table().as_u64(),
        );
        commands
            .host
            .write(command, Width::Dword, u64::from(RUN | INTE));
        assert_eq!(
            commands.host.hc().read(interrupter + 8, Width::Dword),
            expected_segments
        );
        if grow {
            let size = commands
                .events
                .grow(commands.host.memory(), LARGE_SEGMENT)
                .expect("room to grow");
            commands
                .host
                .write(interrupter + 8, Width::Dword, u64::from(size));
            assert_eq!(commands.host.hc().read(interrupter + 8, Width::Dword), 2);
            let held = commands
                .host
                .layer()
                .with_arena(super::shadowed::TestArena::outstanding);
            for _ in 0..20 {
                commands
                    .host
                    .write(interrupter + 8, Width::Dword, u64::from(size));
            }
            assert_eq!(
                commands
                    .host
                    .layer()
                    .with_arena(super::shadowed::TestArena::outstanding),
                held
            );
        }
        let expected: Vec<_> = (0..10_000)
            .map(|index| {
                PortStatusChangeEventTrb::typed()
                    .with_port_id(u8::try_from(index % 4 + 1).expect("a port"))
                    .with_completion_code(CompletionCode::Success.into())
                    .into_trb()
            })
            .collect();
        for &event in &expected {
            commands.host.hc().inject_event(0, event, true);
        }
        assert!(commands.host.hc().event_ring_full(0));
        assert!(commands.host.hc().events_waiting(0) > 0);
        let mut received = Vec::new();
        for _ in 0..200 {
            commands.host.wait(SETTLE);
            received.extend(
                commands
                    .drain_events()
                    .into_iter()
                    .filter(|event| event.view::<PortStatusChangeEventTrb>().is_some())
                    .map(|event| event.with_cycle_bit(false)),
            );
            if received.len() == expected.len() {
                break;
            }
        }
        assert_eq!(received, expected);
        assert_eq!(commands.host.hc().events_waiting(0), 0);
        assert!(commands.host.hc().read(interrupter + 8, Width::Dword) <= 1 << erst_max_log2);
        commands.no_failures();
        commands.clean();
    }
}

#[test]
fn immediate_command_stops_survive_full_and_stalled_event_rings() {
    for abort in [false, true] {
        for backlog in [0, 1, MADE] {
            let mut commands = Commands::new(true);
            let submitted = commands.fill_guest_events();
            let stopped_at = Iova::new(
                submitted.last().expect("a completed command").as_u64() + PAGE / u64::from(TRBS),
            );
            commands.backlog(backlog);
            let request = CommandRingControlWrite::new()
                .with_command_stop(!abort)
                .with_command_abort(abort);
            commands.write(Width::Dword, request.into_bits());
            assert_eq!(commands.guest_running(), backlog == MADE);
            // Repeated control writes must not create duplicate replies.
            commands.write(Width::Qword, request.into_bits());
            let mut events = commands.drain_events();
            for _ in 0..3 {
                events.extend(commands.drain_events());
            }
            let replies: Vec<_> = events
                .iter()
                .filter_map(|event| event.view::<CommandCompletionEventTrb>())
                .collect();
            assert_eq!(replies.len(), submitted.len() + 1);
            for (event, at) in replies.iter().zip(submitted) {
                assert_completion(*event, at, CompletionCode::Success);
            }
            assert_completion(
                *replies.last().expect("the stop reply"),
                stopped_at,
                CompletionCode::CommandRingStopped,
            );
            assert_eq!(
                events
                    .iter()
                    .filter(|event| event.view::<PortStatusChangeEventTrb>().is_some())
                    .count(),
                backlog
            );
            assert_eq!(
                events
                    .iter()
                    .filter(|event| event.view::<HostControllerEventTrb>().is_some())
                    .count(),
                1
            );
            assert!(!commands.guest_running());
            let next = commands.submit(guest::no_op());
            commands.host.wait(SETTLE);
            let replies = commands.drain();
            assert_eq!(replies.len(), 1);
            assert_completion(replies[0], next, CompletionCode::Success);
            assert!(commands.drain_events().is_empty());
            commands.no_failures();
            commands.clean();
        }
    }
}

#[test]
fn a_stop_waiting_for_event_storage_holds_guest_copies_but_retires_hidden_work() {
    let mut commands = Commands::new(true);
    commands.fill_guest_events();
    commands.backlog(MADE);
    for abort in [false, true, false] {
        commands.write(
            Width::Qword,
            CommandRingControlWrite::new()
                .with_command_stop(!abort)
                .with_command_abort(abort)
                .into_bits(),
        );
    }
    assert!(commands.guest_running());
    let next = commands
        .ring
        .push(commands.host.memory(), guest::enable_slot());
    let unused = commands.host.allocate(PAGE, PAGE);
    commands.write(Width::Qword, unused.as_u64() + 1);
    let copied = commands
        .host
        .layer()
        .census()
        .commands
        .load(Ordering::Relaxed);
    commands.inject(1);
    commands.host.wait(HIDDEN_TIMEOUT + SETTLE);
    assert_eq!(
        commands
            .host
            .layer()
            .census()
            .commands
            .load(Ordering::Relaxed),
        copied
    );
    assert_eq!(commands.deadline(), None);
    commands.no_failures();
    commands.drain_events();
    let events: Vec<_> = commands
        .drain_events()
        .iter()
        .filter_map(|event| event.view::<CommandCompletionEventTrb>())
        .collect();
    assert_eq!(events.len(), 1);
    assert_completion(events[0], next, CompletionCode::CommandRingStopped);
    commands.doorbell();
    commands.host.wait(SETTLE);
    let events = commands.drain();
    assert_eq!(events.len(), 1);
    assert_completion(events[0], next, CompletionCode::Success);
    commands.clean();
}

#[test]
fn reset_discards_a_stop_waiting_for_event_storage() {
    let mut commands = Commands::new(true);
    commands.fill_guest_events();
    commands.backlog(MADE);
    commands.write(
        Width::Qword,
        CommandRingControlWrite::new()
            .with_command_stop(true)
            .into_bits(),
    );
    assert!(commands.guest_running());
    let mut host = commands.host;
    let command = host.layout().operational + USBCMD;
    host.write(command, Width::Dword, 0);
    host.wait(SETTLE);
    assert_eq!(host.layer().phase(), Phase::FailStopped);
    assert!(save_restore_status(&mut host).host_controller_error());
    host.write(command, Width::Dword, u64::from(HCRST));
    host.wait(SimConfig::default().reset);
    let mut commands = Commands::start(host);
    let next = commands.submit(guest::no_op());
    commands.host.wait(SETTLE);
    let events = commands.drain();
    assert_eq!(events.len(), 1);
    assert_completion(events[0], next, CompletionCode::Success);
    assert!(!save_restore_status(&mut commands.host).host_controller_error());
    commands.clean();
}

#[test]
fn a_halt_retains_the_stop_reply_after_a_withheld_hardware_acknowledgment() {
    let mut commands = Commands::new(true);
    commands.fill_guest_events();
    commands.submit(guest::no_op());
    commands
        .host
        .hc()
        .withhold_next_command_completion(CompletionCode::CommandRingStopped);
    commands.write(
        Width::Qword,
        CommandRingControlWrite::new()
            .with_command_stop(true)
            .into_bits(),
    );
    commands.host.wait(SETTLE);
    assert!(
        commands
            .host
            .hc()
            .take_withheld_command_completion()
            .is_some()
    );
    let command = commands.host.layout().operational + USBCMD;
    commands.host.write(command, Width::Dword, 0);
    commands.host.wait(SETTLE);
    assert_eq!(commands.host.layer().phase(), Phase::Halted);
    let mut drained = commands.drain_events();
    drained.extend(commands.drain_events());
    let events: Vec<_> = drained
        .iter()
        .filter_map(|event| event.view::<CommandCompletionEventTrb>())
        .collect();
    assert_eq!(events.len(), usize::from(TRBS) + 1);
    assert_eq!(
        events
            .iter()
            .filter(
                |event| event.completion_code().known() == Some(CompletionCode::CommandRingStopped)
            )
            .count(),
        1
    );
    assert_eq!(
        events
            .last()
            .expect("the stop reply")
            .completion_code()
            .known(),
        Some(CompletionCode::CommandRingStopped)
    );
    assert!(commands.drain().is_empty());
    commands.no_failures();
    assert!(commands.host.violations().is_empty());
}

#[test]
fn a_pending_command_stop_gets_space_before_unrelated_shadow_events() {
    let mut commands = Commands::new(true);
    commands.fill_guest_events();
    commands.backlog(MADE * 2);
    commands.write(
        Width::Qword,
        CommandRingControlWrite::new()
            .with_command_stop(true)
            .into_bits(),
    );
    assert!(commands.guest_running());
    assert_eq!(commands.events.read(commands.host.memory(), 8).len(), 8);
    commands.host.write(
        commands.host.layout().runtime + 0x38,
        Width::Qword,
        commands.events.dequeue().as_u64() + EHB,
    );
    assert!(!commands.guest_running());
    let mut received = Vec::new();
    for _ in 0..4 {
        received.extend(commands.drain_events());
    }
    let stopped: Vec<_> = received
        .iter()
        .filter_map(|event| event.view::<CommandCompletionEventTrb>())
        .filter(|event| event.completion_code().known() == Some(CompletionCode::CommandRingStopped))
        .collect();
    assert_eq!(stopped.len(), 1);
    commands.no_failures();
    commands.clean();
}

#[test]
fn a_blocked_secondary_ring_does_not_delay_stops_on_a_writable_primary() {
    let mut commands = Commands::new(true);
    let table = commands.host.allocate(PAGE, PAGE);
    let pages = commands.host.allocate(PAGE, PAGE);
    let secondary = EventReader::new(commands.host.memory(), table, pages, &[16]);
    let interrupter = commands.host.layout().runtime + 0x40;
    commands.host.write(interrupter + 8, Width::Dword, 1);
    commands
        .host
        .write(interrupter + 24, Width::Qword, secondary.start().as_u64());
    commands
        .host
        .write(interrupter + 16, Width::Qword, secondary.table().as_u64());
    let physical_start =
        EventRingDequeuePointer::from_bits(commands.host.hc().read(interrupter + 24, Width::Qword))
            .event_ring_dequeue_pointer()
            .iova();
    for _ in 0..15 + MADE {
        commands.host.hc().inject_event(
            1,
            PortStatusChangeEventTrb::typed()
                .with_port_id(1)
                .with_completion_code(CompletionCode::Success.into())
                .into_trb(),
            true,
        );
    }
    commands.host.wait(SETTLE);
    let physical_end =
        EventRingDequeuePointer::from_bits(commands.host.hc().read(interrupter + 24, Width::Qword))
            .event_ring_dequeue_pointer()
            .iova();
    assert_eq!(
        physical_end.as_u64() - physical_start.as_u64(),
        u64::try_from(15 + MADE).expect("the bounded event count") * PAGE / u64::from(TRBS)
    );
    assert_eq!(
        commands
            .host
            .layer()
            .census()
            .forwarded
            .load(Ordering::Relaxed),
        15
    );
    // Leave the secondary's full ring and all its deferred entries untouched.
    for abort in [false, true, false, true] {
        commands.doorbell();
        assert!(commands.guest_running());
        commands.write(
            Width::Qword,
            CommandRingControlWrite::new()
                .with_command_stop(!abort)
                .with_command_abort(abort)
                .into_bits(),
        );
        assert!(!commands.guest_running());
        let replies = commands.drain();
        assert_eq!(replies.len(), 1);
        assert_completion(
            replies[0],
            commands.ring.start().0,
            CompletionCode::CommandRingStopped,
        );
    }
    commands.no_failures();
    commands.clean();
}

#[test]
fn repeated_stops_during_a_hardware_stop_do_not_stop_the_next_command_ring() {
    let mut commands = Commands::new(true);
    commands.fill_guest_events();
    commands.submit(guest::no_op());
    commands
        .host
        .hc()
        .withhold_next_command_completion(CompletionCode::CommandRingStopped);
    commands.write(
        Width::Qword,
        CommandRingControlWrite::new()
            .with_command_stop(true)
            .into_bits(),
    );
    commands.backlog(MADE);
    assert!(commands.guest_running());
    commands.write(
        Width::Qword,
        CommandRingControlWrite::new()
            .with_command_abort(true)
            .into_bits(),
    );
    let (target, stopped) = commands
        .host
        .hc()
        .take_withheld_command_completion()
        .expect("the hardware stop acknowledgment");
    commands.host.hc().inject_event(target, stopped, true);
    let mut received = Vec::new();
    for _ in 0..4 {
        received.extend(commands.drain_events());
    }
    assert_eq!(
        received
            .iter()
            .filter_map(|event| event.view::<CommandCompletionEventTrb>())
            .filter(
                |event| event.completion_code().known() == Some(CompletionCode::CommandRingStopped)
            )
            .count(),
        1
    );
    assert!(!commands.guest_running());
    let next = commands.submit(guest::no_op());
    commands.host.wait(SETTLE);
    let replies = commands.drain();
    assert_eq!(replies.len(), 1);
    assert_completion(replies[0], next, CompletionCode::Success);
    commands.no_failures();
    commands.clean();
}

#[test]
fn low_only_stop_and_abort_take_effect_and_preserve_the_cursor() {
    for addressing_64 in [true, false] {
        for abort in [false, true] {
            let mut commands = Commands::new(addressing_64);
            let second = commands.stop(abort, Width::Dword);
            commands.resume(second, abort);
        }
    }
}

#[test]
fn qword_stop_and_abort_take_effect_and_preserve_the_cursor() {
    for addressing_64 in [true, false] {
        for abort in [false, true] {
            let mut commands = Commands::new(addressing_64);
            let second = commands.stop(abort, Width::Qword);
            commands.resume(second, abort);
        }
    }
}

#[test]
fn a_control_high_dword_after_stopping_does_not_rebase_the_ring() {
    for addressing_64 in [true, false] {
        for abort in [false, true] {
            let mut commands = Commands::new(addressing_64);
            let second = commands.stop(abort, Width::Dword);
            commands.high();
            commands.resume(second, abort);
        }
    }
}

#[test]
fn a_control_high_dword_after_restarting_does_not_repeat_stop_or_abort() {
    for addressing_64 in [true, false] {
        for abort in [false, true] {
            let mut commands = Commands::new(addressing_64);
            let second = commands.stop(abort, Width::Dword);
            commands.doorbell();
            commands.high();
            commands.host.wait(SETTLE);
            let events = commands.drain();
            assert_eq!(events.len(), 1, "{events:?}");
            assert_completion(events[0], second, CompletionCode::Success);
            commands.clean();
        }
    }
}

#[test]
fn a_new_pointer_write_replaces_an_unpaired_control_low_dword() {
    for width in [Width::Dword, Width::Qword] {
        let mut commands = Commands::new(true);
        commands.stop(true, Width::Dword);
        let base = commands.host.allocate(PAGE, PAGE);
        commands.ring = Producer::new(commands.host.memory(), base, &[TRBS]);
        let (start, cycle) = commands.ring.start();
        commands.write(width, start.as_u64() + u64::from(cycle));
        // A high-only write after the Qword must retain its new low half;
        // after the Dword it completes the new pointer's pair.
        commands.high();
        let at = commands.submit(guest::enable_slot());
        commands.host.wait(SETTLE);
        let events = commands.drain();
        assert_eq!(events.len(), 1, "{events:?}");
        assert_completion(events[0], at, CompletionCode::Success);
        assert_eq!(events[0].slot_id(), 1);
        commands.clean();
    }
}

#[test]
fn a_hidden_command_arms_its_timeout_without_an_unrelated_timer() {
    let mut commands = Commands::scheduled(4 * HIDDEN_TIMEOUT);
    let start = commands.host.now();
    commands.inject(1);
    commands.wakes_by(start + HIDDEN_TIMEOUT);

    commands.host.wait(HIDDEN_TIMEOUT - 1);
    commands.no_failures();
    commands.host.wait(1);
    commands.failed_once();
    commands.host.wait(2 * HIDDEN_TIMEOUT);
    commands.failed_once();
}

#[test]
fn repeated_pumping_does_not_extend_the_current_hidden_commands_budget() {
    let mut commands = Commands::scheduled(4 * HIDDEN_TIMEOUT);
    let start = commands.host.now();
    commands.inject(1);
    for _ in 0..3 {
        commands.host.wait(HIDDEN_TIMEOUT / 4);
        commands.inject(1);
        commands.wakes_by(start + HIDDEN_TIMEOUT);
        commands.no_failures();
    }
    commands.host.wait(HIDDEN_TIMEOUT / 4);
    commands.failed_once();
}

#[test]
fn a_new_hidden_head_receives_a_fresh_timeout() {
    let duration = 3 * HIDDEN_TIMEOUT / 4;
    let mut commands = Commands::scheduled(duration);
    let start = commands.host.now();
    commands.inject(2);
    commands.wakes_by(start + HIDDEN_TIMEOUT);

    commands.host.wait(duration);
    commands.wakes_by(start + duration + HIDDEN_TIMEOUT);
    commands.host.wait(HIDDEN_TIMEOUT - duration);
    commands.no_failures();
    commands.host.wait(2 * duration - HIDDEN_TIMEOUT);
    assert_eq!(commands.deadline(), None);
    assert!(commands.drain().is_empty());
    commands.no_failures();
    commands.clean();
}

#[test]
fn guest_work_ahead_of_a_hidden_command_does_not_start_its_timeout() {
    let duration = 3 * HIDDEN_TIMEOUT / 4;
    let mut commands = Commands::scheduled(duration);
    let first = commands.submit(guest::enable_slot());
    commands.inject(1);
    assert_eq!(commands.deadline(), None);

    commands.host.wait(duration);
    commands.wakes_by(commands.host.now() + HIDDEN_TIMEOUT);
    let events = commands.drain();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_completion(events[0], first, CompletionCode::Success);
    assert_eq!(events[0].slot_id(), 1);
    commands.host.wait(duration);
    assert_eq!(commands.deadline(), None);
    assert!(commands.drain().is_empty());
    commands.no_failures();
    commands.clean();
}

#[test]
fn a_pending_hidden_completion_prevents_a_false_timeout_and_guest_replay() {
    let duration = 3 * HIDDEN_TIMEOUT / 4;
    let mut commands = Commands::scheduled(duration);
    commands.inject(1);
    let first = commands.submit(guest::enable_slot());

    // The hidden command has finished, but the layer has not observed its
    // completion. The following guest command is already executing.
    commands.host.hc().advance(HIDDEN_TIMEOUT);
    commands
        .host
        .layer()
        .tick(commands.host.memory(), commands.host.now(), Duties::TIMERS);
    assert_eq!(commands.deadline(), None);
    commands.no_failures();
    commands.clean();

    commands.host.wait(2 * duration - HIDDEN_TIMEOUT);
    let events = commands.drain();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_completion(events[0], first, CompletionCode::Success);
    assert_eq!(events[0].slot_id(), 1);
    let second = commands.submit(guest::enable_slot());
    commands.host.wait(duration);
    let events = commands.drain();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_completion(events[0], second, CompletionCode::Success);
    assert_eq!(events[0].slot_id(), 2);
    commands.no_failures();
    commands.clean();
}

#[test]
fn guest_stop_and_abort_cannot_leave_hidden_work_waiting_forever() {
    for abort in [false, true] {
        let mut commands = Commands::scheduled(4 * HIDDEN_TIMEOUT);
        let start = commands.host.now();
        commands.inject(1);
        commands.submit(guest::enable_slot());
        let request = CommandRingControlWrite::new()
            .with_command_stop(!abort)
            .with_command_abort(abort);
        commands.write(Width::Qword, request.into_bits());
        commands.wakes_by(start + HIDDEN_TIMEOUT);
        commands.host.wait(HIDDEN_TIMEOUT);
        commands.failed_once();
        commands.host.wait(HIDDEN_TIMEOUT);
        commands.failed_once();
    }
}

#[test]
fn guest_ring_stop_without_guest_work_preserves_the_hidden_timeout() {
    for abort in [false, true] {
        let mut commands = Commands::scheduled(4 * HIDDEN_TIMEOUT);
        let start = commands.host.now();
        commands.inject(1);
        let request = CommandRingControlWrite::new()
            .with_command_stop(!abort)
            .with_command_abort(abort);
        commands.write(Width::Qword, request.into_bits());
        let events = commands.drain();
        assert_eq!(events.len(), 1, "{events:?}");
        assert_completion(
            events[0],
            commands.ring.start().0,
            CompletionCode::CommandRingStopped,
        );
        commands.wakes_by(start + HIDDEN_TIMEOUT);
        commands.host.wait(HIDDEN_TIMEOUT);
        commands.failed_once();
    }
}

#[test]
fn a_stop_deadline_survives_the_hidden_completion_until_acknowledged() {
    for deliver in [false, true] {
        let duration = 3 * HIDDEN_TIMEOUT / 4;
        let mut commands = Commands::scheduled(duration);
        let start = commands.host.now();
        commands.inject(1);
        let guest = commands.submit(guest::enable_slot());
        commands
            .host
            .hc()
            .withhold_next_command_completion(CompletionCode::CommandRingStopped);
        commands.write(
            Width::Qword,
            CommandRingControlWrite::new()
                .with_command_stop(true)
                .into_bits(),
        );
        commands.host.wait(duration);
        let (target, stopped) = commands
            .host
            .hc()
            .take_withheld_command_completion()
            .expect("the ring stopped after the hidden command completed");
        commands.wakes_by(start + HIDDEN_TIMEOUT);
        commands.no_failures();
        assert!(commands.drain().is_empty());
        commands.host.wait(HIDDEN_TIMEOUT - duration - 1);
        commands.no_failures();
        if deliver {
            commands.host.hc().inject_event(target, stopped, true);
        }
        commands.host.wait(1);
        if deliver {
            assert_eq!(commands.deadline(), None);
            commands.no_failures();
            let events = commands.drain();
            assert_eq!(events.len(), 1, "{events:?}");
            assert_completion(events[0], guest, CompletionCode::CommandRingStopped);
            commands.doorbell();
            // The abandoned copy runs as a No Op before the guest's command.
            commands.host.wait(2 * duration);
            let events = commands.drain();
            assert_eq!(events.len(), 1, "{events:?}");
            assert_completion(events[0], guest, CompletionCode::Success);
            assert_eq!(events[0].slot_id(), 1);
            commands.no_failures();
            commands.clean();
        } else {
            commands.failed_once();
            commands.host.hc().inject_event(target, stopped, true);
            commands.host.wait(HIDDEN_TIMEOUT);
            commands.failed_once();
        }
    }
}

#[test]
fn a_stop_for_guest_work_alone_does_not_acquire_a_hidden_timeout() {
    let mut commands = Commands::scheduled(2 * HIDDEN_TIMEOUT);
    let first = commands.submit(guest::enable_slot());
    let second = commands.submit(guest::no_op());
    commands.write(
        Width::Qword,
        CommandRingControlWrite::new()
            .with_command_stop(true)
            .into_bits(),
    );
    assert_eq!(commands.deadline(), None);
    commands.host.wait(HIDDEN_TIMEOUT);
    commands.no_failures();
    assert_eq!(commands.deadline(), None);
    commands.host.wait(HIDDEN_TIMEOUT);
    let events = commands.drain();
    assert_eq!(events.len(), 2, "{events:?}");
    assert_completion(events[0], first, CompletionCode::Success);
    assert_completion(events[1], second, CompletionCode::CommandRingStopped);
    commands.no_failures();
    commands.clean();
}

#[test]
fn halt_disarms_the_hidden_timer_and_restart_arms_a_fresh_one() {
    let mut commands = Commands::scheduled(4 * HIDDEN_TIMEOUT);
    commands.inject(1);
    commands.host.wait(HIDDEN_TIMEOUT / 4);
    commands.host.write(
        commands.host.layout().operational + USBCMD,
        Width::Dword,
        u64::from(INTE),
    );
    commands.host.wait(HIDDEN_TIMEOUT / 10);
    assert_eq!(commands.host.layer().phase(), Phase::Halted);
    assert_eq!(commands.deadline(), None);
    commands.no_failures();

    let restart = commands.host.now();
    commands.host.write(
        commands.host.layout().operational + USBCMD,
        Width::Dword,
        u64::from(RUN + INTE),
    );
    commands.doorbell();
    commands.wakes_by(restart + HIDDEN_TIMEOUT);
    commands.host.wait(HIDDEN_TIMEOUT / 4);
    commands.host.write(
        commands.host.layout().operational + USBCMD,
        Width::Dword,
        u64::from(INTE),
    );
    commands.host.wait(HIDDEN_TIMEOUT / 10);
    assert_eq!(commands.host.layer().phase(), Phase::Halted);
    commands.host.write(
        commands.host.layout().operational + USBCMD,
        Width::Dword,
        u64::from(HCRST),
    );
    commands.host.wait(HIDDEN_TIMEOUT);
    assert_eq!(commands.host.layer().phase(), Phase::Configuring);
    assert_eq!(commands.deadline(), None);
    commands.no_failures();
    assert!(commands.host.violations().is_empty());
}

#[test]
fn hidden_completions_progress_with_full_guest_and_deferred_event_queues() {
    for backlog in [0, 1, MADE] {
        let mut commands = Commands::scheduled(SimConfig::default().command);
        let submitted: Vec<_> = (1..TRBS).map(|_| commands.submit(guest::no_op())).collect();
        commands
            .host
            .wait(SimConfig::default().command * u64::from(TRBS));
        let pending: Vec<_> = (0..backlog)
            .map(|index| {
                PortStatusChangeEventTrb::typed()
                    .with_port_id(u8::try_from(index + 1).expect("a port ID"))
                    .with_completion_code(CompletionCode::Success.into())
                    .into_trb()
            })
            .collect();
        for event in &pending {
            commands.host.hc().inject_event(0, *event, true);
        }
        commands.host.wait(SETTLE);
        commands.inject(1);
        commands.host.wait(HIDDEN_TIMEOUT + SETTLE);
        commands.no_failures();
        assert_eq!(commands.deadline(), None);
        assert_eq!(
            commands.host.layer().census().full.load(Ordering::Relaxed),
            u64::from(backlog != 0)
        );
        let first = commands.drain_events();
        assert_eq!(first.len(), submitted.len() + usize::from(backlog != 0));
        for (event, at) in first.iter().zip(submitted) {
            assert_completion(
                event
                    .view::<CommandCompletionEventTrb>()
                    .unwrap_or_else(|| {
                        panic!("expected guest command {at:?}, backlog {backlog}, got {event:?}")
                    }),
                at,
                CompletionCode::Success,
            );
        }
        if backlog != 0 {
            assert_eq!(
                first
                    .last()
                    .and_then(|event| event.view::<HostControllerEventTrb>())
                    .expect("the guest ring's full error")
                    .completion_code()
                    .known(),
                Some(CompletionCode::EventRingFullError)
            );
        }
        let remaining: Vec<_> = commands
            .drain_events()
            .into_iter()
            .map(|event| event.with_cycle_bit(false))
            .collect();
        assert_eq!(remaining, pending);
        assert!(commands.drain_events().is_empty());
        commands.clean();
    }
}

/// Reads USBSTS through the layer.
fn save_restore_status(host: &mut Shadowed) -> UsbStatus {
    let status = host.read(host.layout().operational + USBSTS, Width::Dword);
    UsbStatus::from_bits(u32::try_from(status).expect("a Dword"))
}

impl Commands {
    /// Fills the guest ring's ordinary slots with already-classified replies.
    fn fill_guest_events(&mut self) -> Vec<Iova> {
        let submitted: Vec<_> = (1..TRBS).map(|_| self.submit(guest::no_op())).collect();
        self.host
            .wait(SimConfig::default().command * u64::from(TRBS));
        self.host
            .layer()
            .tick(self.host.memory(), self.host.now(), Duties::all());
        assert_eq!(
            self.host.layer().census().forwarded.load(Ordering::Relaxed),
            u64::from(TRBS - 1)
        );
        submitted
    }

    /// Adds `count` events that must wait behind the full guest ring.
    fn backlog(&mut self, count: usize) {
        for _ in 0..count {
            self.host.hc().inject_event(
                0,
                PortStatusChangeEventTrb::typed()
                    .with_port_id(1)
                    .with_completion_code(CompletionCode::Success.into())
                    .into_trb(),
                true,
            );
        }
        self.host.wait(SETTLE);
    }

    /// Whether CRCR still tells the guest its command ring is running.
    fn guest_running(&mut self) -> bool {
        CommandRingControl::from_bits(
            self.host
                .read(self.host.layout().operational + CRCR, Width::Qword),
        )
        .command_ring_running()
    }

    /// Starts a controller with no scratchpad buffers or attached devices.
    fn new(addressing_64: bool) -> Self {
        let config = SimConfig {
            addressing_64,
            scratchpad_buffers: 0,
            ..SimConfig::default()
        };
        Self::start(Shadowed::new(&config))
    }

    /// Starts a controller whose commands last `duration`, using real
    /// scheduling.
    fn scheduled(duration: u64) -> Self {
        let config = SimConfig {
            command: duration,
            scratchpad_buffers: 0,
            ..SimConfig::default()
        };
        Self::start(Shadowed::scheduled(&config))
    }

    /// Programs the guest's rings and starts its controller.
    fn start(mut host: Shadowed) -> Self {
        let layout = host.layout();
        let max_slots = host.hc().config().max_slots;
        host.write(
            layout.operational + CONFIG,
            Width::Dword,
            u64::from(max_slots),
        );
        let dcbaa = host.allocate(8 * (u64::from(max_slots) + 1), 64);
        host.write(layout.operational + DCBAAP, Width::Qword, dcbaa.as_u64());
        let base = host.allocate(PAGE, PAGE);
        let ring = Producer::new(host.memory(), base, &[TRBS]);
        let (start, cycle) = ring.start();
        host.write(
            layout.operational + CRCR,
            Width::Qword,
            start.as_u64() + u64::from(cycle),
        );
        let table = host.allocate(PAGE, PAGE);
        let pages = host.allocate(PAGE, PAGE);
        let events = EventReader::new(host.memory(), table, pages, &[TRBS]);
        let interrupter = layout.runtime + 0x20;
        host.write(interrupter + 8, Width::Dword, u64::from(events.size()));
        host.write(interrupter + 24, Width::Qword, events.start().as_u64());
        host.write(interrupter + 16, Width::Qword, events.table().as_u64());
        host.write(interrupter, Width::Dword, u64::from(IE));
        host.write(
            layout.operational + USBCMD,
            Width::Dword,
            u64::from(RUN + INTE),
        );
        assert_eq!(host.layer().phase(), Phase::Running);
        Self { host, ring, events }
    }

    /// Stops the ring while Enable Slot executes, leaving a No Op queued.
    fn stop(&mut self, abort: bool, width: Width) -> Iova {
        let first = self.submit(guest::enable_slot());
        let second = self.submit(guest::no_op());
        let request = CommandRingControlWrite::new()
            .with_command_stop(!abort)
            .with_command_abort(abort);
        self.write(width, request.into_bits());
        self.host.wait(SETTLE);
        let events = self.drain();
        assert_eq!(events.len(), 2, "{events:?}");
        assert_completion(
            events[0],
            first,
            if abort {
                CompletionCode::CommandAborted
            } else {
                CompletionCode::Success
            },
        );
        assert_completion(events[1], second, CompletionCode::CommandRingStopped);
        let crcr = self
            .host
            .read(self.host.layout().operational + CRCR, Width::Qword);
        assert!(!CommandRingControl::from_bits(crcr).command_ring_running());
        second
    }

    /// Restarts at the command after the stopped or aborted Enable Slot.
    fn resume(&mut self, second: Iova, abort: bool) {
        self.doorbell();
        self.host.wait(SETTLE);
        let events = self.drain();
        assert_eq!(events.len(), 1, "{events:?}");
        assert_completion(events[0], second, CompletionCode::Success);
        let next = self.submit(guest::enable_slot());
        self.host.wait(SETTLE);
        let events = self.drain();
        assert_eq!(events.len(), 1, "{events:?}");
        assert_completion(events[0], next, CompletionCode::Success);
        assert_eq!(events[0].slot_id(), if abort { 1 } else { 2 });
        self.clean();
    }

    /// Writes the high Dword of a control request that carries no pointer.
    fn high(&mut self) {
        self.host
            .write(self.host.layout().operational + CRCR + 4, Width::Dword, 0);
    }

    /// Writes CRCR, or just its low Dword.
    fn write(&mut self, width: Width, value: u64) {
        self.host
            .write(self.host.layout().operational + CRCR, width, value);
    }

    /// Places a command and rings its doorbell.
    fn submit(&mut self, command: Trb) -> Iova {
        let at = self.ring.push(self.host.memory(), command);
        self.doorbell();
        at
    }

    /// Rings the Host Controller doorbell.
    fn doorbell(&mut self) {
        self.host
            .write(self.host.layout().doorbells, Width::Dword, 0);
    }

    /// Queues hidden commands and lets the scheduler observe their deadline.
    fn inject(&mut self, probes: usize) {
        self.host
            .layer()
            .inject(self.host.memory(), self.host.now(), probes);
        self.doorbell();
    }

    /// The layer's earliest command or mouse deadline, without the watchdog.
    fn deadline(&self) -> Option<u64> {
        self.host.layer().standing(self.host.now()).timers
    }

    /// A timer is armed no later than `at`; packed deadlines may wake early.
    fn wakes_by(&self, at: u64) {
        let now = self.host.now();
        let deadline = self.deadline().expect("an armed timer");
        assert!(
            deadline > now && deadline <= at,
            "{now} < {deadline} <= {at}"
        );
    }

    /// No hidden-command timeout or controller failure has been recorded.
    fn no_failures(&self) {
        let census = self.host.layer().census();
        assert_eq!(census.timeouts.load(Ordering::Relaxed), 0);
        assert_eq!(census.fail_stops.load(Ordering::Relaxed), 0);
    }

    /// One timeout has stopped the controller and disarmed further recovery.
    fn failed_once(&self) {
        let census = self.host.layer().census();
        assert_eq!(self.host.layer().phase(), Phase::FailStopped);
        assert_eq!(census.timeouts.load(Ordering::Relaxed), 1);
        assert_eq!(census.fail_stops.load(Ordering::Relaxed), 1);
        assert_eq!(self.deadline(), None);
        assert!(self.host.violations().is_empty());
    }

    /// Consumes and acknowledges the guest's completions.
    fn drain(&mut self) -> Vec<CommandCompletionEventTrb> {
        self.drain_events()
            .into_iter()
            .map(|event| {
                event
                    .view::<CommandCompletionEventTrb>()
                    .expect("a command completion")
            })
            .collect()
    }

    /// Consumes and acknowledges every event, including full-ring errors.
    fn drain_events(&mut self) -> Vec<Trb> {
        let events = self.events.read(self.host.memory(), usize::from(TRBS));
        self.host.write(
            self.host.layout().runtime + 0x38,
            Width::Qword,
            self.events.dequeue().as_u64() + EHB,
        );
        events
    }

    /// The layer has kept running without violating the controller's rules.
    fn clean(&self) {
        assert_eq!(self.host.layer().phase(), Phase::Running);
        assert!(
            self.host.violations().is_empty(),
            "{:?}",
            self.host.violations()
        );
    }
}

/// A completion names exactly the expected guest command and outcome.
fn assert_completion(event: CommandCompletionEventTrb, at: Iova, code: CompletionCode) {
    assert_eq!(event.command_trb_pointer().iova(), at);
    assert_eq!(event.completion_code().known(), Some(code));
}
