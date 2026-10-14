//! The recorder and the equivalence, a rule or a deviation each.

use alloc::{vec, vec::Vec};

use usb::Speed;

use super::{
    DEFAULT_INTERVAL, Doorbell, Interrupt, Mark, Moderation, Read, Recorded, Recording, Relaxation,
    Rule, Settled, Snapshot, describe, equivalent,
};
use crate::{
    DmaSpace, Iova,
    layout::{
        CommandCompletionEventTrb, CompletionCode, EndpointId, EndpointState,
        PortStatusChangeEventTrb, Ptr16, ResidualLength, TransferEventTrb, Trb, TrbView,
    },
    sim::{
        SimConfig, Width,
        bench::{CONFIG, DCBAAP, HCRST, USBCMD, USBSTS, stub},
        driver::{Bare, DriverApi, Layout},
        guest,
    },
};

/// A recording host over a controller that is ready.
fn host() -> Recorded<Bare> {
    Recorded::new(Bare::new(&SimConfig::default()))
}

#[test]
fn registers_are_noted_but_for_the_bits_that_count() {
    let mut host = host();
    let layout = host.layout();
    // MFINDEX is not noted at all.
    host.wait(1_000);
    host.read(layout.runtime, Width::Dword);
    host.read(layout.operational + USBSTS, Width::Dword);
    // IMODC is not noted: only IMODI is.
    host.write(layout.runtime + 0x24, Width::Dword, 0x0007_0064);
    let read = host.read(layout.runtime + 0x24, Width::Dword);
    assert_eq!(read % 0x1_0000, 0x64);
    let noted = &host.recording().registers;
    assert_eq!(noted.len(), 2);
    assert_eq!(noted[0].offset, layout.operational + USBSTS);
    assert_eq!(
        noted[1],
        Read {
            offset: layout.runtime + 0x24,
            bytes: 4,
            value: 0x64
        }
    );
    assert_eq!(host.recording().order, [Mark::Register, Mark::Register]);
    assert_eq!(host.recording().layout, layout);
    // A device can be plugged in underneath, and the controller kept the
    // rules.
    let (device, _) = stub(Speed::Full);
    host.inner().attach(1, device).expect("a free port");
    assert!(host.inner().hc().violations().is_empty());
}

#[test]
fn events_buffers_and_interrupts_are_noted_in_the_order_they_were_observed() {
    let mut host = host();
    let first = Trb::new().with_parameter(1);
    let second = Trb::new().with_parameter(2);
    host.took_event(0, first);
    host.read_buffer(Iova::new(0x1000), &[1, 2, 3]);
    host.took_event(1, second);
    assert!(host.interrupts().is_empty());
    let recording = host.recording();
    assert_eq!(recording.events[&0], [first]);
    assert_eq!(recording.events[&1], [second]);
    assert_eq!(recording.buffers, [(0x1000, vec![1, 2, 3])]);
    assert_eq!(
        recording.order,
        [Mark::Event(0), Mark::Buffer, Mark::Event(1)]
    );
    assert_eq!(recording.taken(), [(0, first), (1, second)]);
    // A prefix keeps what was observed before its end.
    let prefix = recording.prefix(2);
    assert_eq!(prefix.events[&1], []);
    assert_eq!(prefix.buffers.len(), 1);
}

#[test]
fn an_output_context_is_noted_when_it_changes() {
    let mut host = host();
    let layout = host.layout();
    let dcbaa = host.allocate(16, 64);
    let output = host.allocate(32 * 32, 64);
    host.memory()
        .write(
            Iova::new(dcbaa.as_u64() + 8),
            &output.as_u64().to_le_bytes(),
        )
        .expect("guest memory");
    host.write(layout.operational + DCBAAP, Width::Qword, dcbaa.as_u64());
    host.write(layout.operational + CONFIG, Width::Dword, 1);
    let event = Trb::new();
    host.took_event(0, event);
    host.took_event(0, event);
    assert_eq!(host.recording().contexts.len(), 1);
    host.memory().write(output, &[9]).expect("guest memory");
    host.took_event(0, event);
    let contexts: Vec<&Snapshot> = host.recording().contexts.iter().collect();
    assert_eq!(contexts.len(), 2);
    assert_eq!((contexts[1].after, contexts[1].slot), (3, 1));
    assert_eq!(contexts[1].bytes[0], 9);
}

/// A Command Completion Event for the command at `at`, of slot 1.
fn completion(at: Iova) -> CommandCompletionEventTrb {
    CommandCompletionEventTrb::typed()
        .with_command_trb_pointer(Ptr16::new(at).expect("a TRB address"))
        .with_completion_code(CompletionCode::Success.into())
        .with_slot_id(1)
}

#[test]
fn a_completion_notes_the_contexts_its_command_wrote() {
    let mut host = host();
    let commands = host.allocate(4 * 16, 64);
    let input = host.allocate(0x420, 64);
    let at = |index: u64| Iova::new(commands.as_u64() + 16 * index);
    // Configure Endpoint drops DCI 4 and adds DCI 3 and the slot.
    let mut control = [0; 8];
    control[..4].copy_from_slice(&0b1_0000_u32.to_le_bytes());
    control[4..].copy_from_slice(&0b1001_u32.to_le_bytes());
    host.memory().write(input, &control).expect("guest memory");
    let written = [
        guest::stop_endpoint(1, 3),
        guest::configure_endpoint(1, input, false),
        guest::no_op(),
        guest::reset_device(1),
    ];
    for (index, command) in (0..).zip(written) {
        host.memory()
            .write(at(index), &command.to_le_bytes())
            .expect("guest memory");
        host.took_event(0, completion(at(index)).into_trb());
    }
    let settled = &host.recording().settled;
    let units =
        |settled: &Settled| -> Vec<usize> { (0..32).filter(|unit| settled.units[*unit]).collect() };
    assert_eq!(settled.len(), 3, "a No-Op settles nothing");
    assert_eq!(units(&settled[0]), [3]);
    assert_eq!(units(&settled[1]), [0, 3, 4]);
    assert_eq!(units(&settled[2]), (0..32).collect::<Vec<_>>());
    assert_eq!(
        settled
            .iter()
            .map(|settled| settled.after)
            .collect::<Vec<_>>(),
        [1, 2, 4]
    );
}

#[test]
fn writes_that_bound_moderation_and_doorbells_are_noted() {
    let mut host = host();
    let layout = host.layout();
    host.wait(1_000);
    let start = host.now();
    host.write(layout.runtime + 0x24, Width::Dword, 1000);
    host.write(layout.runtime + 0x20, Width::Dword, 0b10);
    host.write(layout.doorbells + 4, Width::Dword, 3);
    host.write(layout.operational + USBCMD, Width::Dword, u64::from(HCRST));
    let recording = host.recording();
    assert_eq!(
        recording.moderation,
        [
            Moderation {
                at: start,
                interrupter: Some(0),
                interval: 1000
            },
            Moderation {
                at: start,
                interrupter: Some(0),
                interval: 1000
            },
            Moderation {
                at: start,
                interrupter: None,
                interval: DEFAULT_INTERVAL
            },
        ]
    );
    assert_eq!(
        recording.doorbells,
        [Doorbell {
            after: 0,
            slot: 1,
            target: 3
        }]
    );
}

/// Where a [`Script`]'s register sets are: where the simulator puts them.
const LAYOUT: Layout = Layout {
    operational: 0x20,
    runtime: 0x600,
    doorbells: 0x800,
};

/// USBSTS in [`LAYOUT`].
const STATUS: u64 = 0x20 + USBSTS;

/// Interrupter 0's IMAN in [`LAYOUT`].
const IMAN: u64 = 0x600 + 0x20;

/// A recording written by hand, one observation at a time, of a slot 1 with
/// 32-byte contexts.
struct Script {
    /// What it observed so far.
    recording: Recording,
    /// The Output Device Context as it stands.
    context: Vec<u8>,
}

/// The EP State field's value for `state` (xHCI Table 6-8).
fn code(state: EndpointState) -> u8 {
    match state {
        EndpointState::Disabled => 0,
        EndpointState::Running => 1,
        EndpointState::Halted => 2,
        EndpointState::Stopped => 3,
        EndpointState::Error => 4,
        EndpointState::Reserved => 5,
    }
}

impl Script {
    /// Nothing observed yet.
    fn new() -> Self {
        Self {
            recording: Recording {
                layout: LAYOUT,
                ..Recording::default()
            },
            context: vec![0; 32 * 32],
        }
    }

    /// Events taken so far.
    fn taken(&self) -> usize {
        self.recording.events.values().map(Vec::len).sum()
    }

    /// The driver takes `event` off ring 0.
    fn event(mut self, event: Trb) -> Self {
        self.recording.events.entry(0).or_default().push(event);
        self.recording.order.push(Mark::Event(0));
        self
    }

    /// The Endpoint Context of DCI `dci` now shows `state` and `dequeue`.
    fn state(mut self, dci: usize, state: EndpointState, dequeue: u64) -> Self {
        self.context[32 * dci] = code(state);
        self.context[32 * dci + 8..32 * dci + 16].copy_from_slice(&dequeue.to_le_bytes());
        self.snapshot()
    }

    /// Byte `offset` of the context of DCI `dci` now holds `value`.
    fn byte(mut self, dci: usize, offset: usize, value: u8) -> Self {
        self.context[32 * dci + offset] = value;
        self.snapshot()
    }

    /// Notes the context as it stands.
    fn snapshot(mut self) -> Self {
        let after = self.taken();
        self.recording.contexts.push(Snapshot {
            after,
            slot: 1,
            bytes: self.context.clone(),
        });
        self
    }

    /// The completion just taken settled DCI `dci`.
    fn settle(mut self, dci: usize) -> Self {
        let mut units = [false; 32];
        units[dci] = true;
        let after = self.taken();
        self.recording.settled.push(Settled {
            after,
            slot: 1,
            units,
        });
        self
    }

    /// The driver rings the doorbell of DCI `dci`.
    fn doorbell(mut self, dci: u8) -> Self {
        let after = self.taken();
        self.recording.doorbells.push(Doorbell {
            after,
            slot: 1,
            target: dci,
        });
        self
    }

    /// The driver reads `value` from the Dword at `offset`.
    fn read(mut self, offset: u64, value: u64) -> Self {
        self.recording.registers.push(Read {
            offset,
            bytes: 4,
            value,
        });
        self.recording.order.push(Mark::Register);
        self
    }

    /// The driver reads `bytes` back from the buffer at `at`.
    fn buffer(mut self, at: u64, bytes: &[u8]) -> Self {
        self.recording.buffers.push((at, bytes.to_vec()));
        self.recording.order.push(Mark::Buffer);
        self
    }

    /// A message of interrupter `interrupter` reaches the guest at `at`.
    fn interrupt(mut self, interrupter: u16, at: u64) -> Self {
        let taken = self.taken();
        self.recording.interrupts.push(Interrupt {
            interrupter,
            message: true,
            at,
            taken,
        });
        self.recording.order.push(Mark::Interrupt);
        self
    }

    /// Software writes IMOD of interrupter `interrupter` at `at`.
    fn moderate(mut self, interrupter: u16, at: u64, interval: u16) -> Self {
        self.recording.moderation.push(Moderation {
            at,
            interrupter: Some(interrupter),
            interval,
        });
        self
    }

    /// What was observed.
    fn done(self) -> Recording {
        self.recording
    }
}

/// A Transfer Event of slot 1's endpoint `dci` with `code`.
fn transfer(dci: u8, code: CompletionCode) -> Trb {
    TransferEventTrb::typed()
        .with_completion_code(code.into())
        .with_endpoint_id(EndpointId::new(dci).expect("a Device Context Index"))
        .with_slot_id(1)
        .into_trb()
}

/// A Command Completion Event of slot 1.
fn done_command() -> Trb {
    CommandCompletionEventTrb::typed()
        .with_completion_code(CompletionCode::Success.into())
        .with_slot_id(1)
        .into_trb()
}

/// The rule `equivalent` says `first` and `second` break, if any.
fn broken(first: &Recording, second: &Recording, relaxations: &[Relaxation]) -> Option<Rule> {
    equivalent(first, second, relaxations)
        .err()
        .map(|difference| difference.rule)
}

/// A stall of DCI 3 that Reset Endpoint recovers, the halt seen at once.
fn stalled_at_once() -> Recording {
    Script::new()
        .state(3, EndpointState::Running, 0)
        .event(transfer(3, CompletionCode::StallError))
        .state(3, EndpointState::Halted, 0x1010)
        .event(transfer(4, CompletionCode::Success))
        .event(done_command())
        .state(3, EndpointState::Stopped, 0x1010)
        .settle(3)
        .done()
}

#[test]
fn an_endpoint_state_may_lag_its_events_until_a_command_settles_it() {
    let reference = stalled_at_once();
    // The halt written an event late, or never before the reset (xHCI
    // §4.8.3).
    let late = Script::new()
        .state(3, EndpointState::Running, 0)
        .event(transfer(3, CompletionCode::StallError))
        .event(transfer(4, CompletionCode::Success))
        .state(3, EndpointState::Halted, 0x1010)
        .event(done_command())
        .state(3, EndpointState::Stopped, 0x1010)
        .settle(3)
        .done();
    let skipped = Script::new()
        .state(3, EndpointState::Running, 0)
        .event(transfer(3, CompletionCode::StallError))
        .event(transfer(4, CompletionCode::Success))
        .event(done_command())
        .state(3, EndpointState::Stopped, 0x1010)
        .settle(3)
        .done();
    equivalent(&reference, &late, &[]).expect("a lagging halt");
    equivalent(&skipped, &reference, &[]).expect("a halt never written");
    // A halt that stored another dequeue pointer is not the same halt.
    let elsewhere = Script::new()
        .state(3, EndpointState::Running, 0)
        .event(transfer(3, CompletionCode::StallError))
        .state(3, EndpointState::Halted, 0x2020)
        .event(transfer(4, CompletionCode::Success))
        .event(done_command())
        .state(3, EndpointState::Stopped, 0x1010)
        .settle(3)
        .done();
    let difference = equivalent(&reference, &elsewhere, &[]).expect_err("another halt");
    assert_eq!(difference.rule, Rule::Contexts);
    assert!(describe(&difference).contains("slot 1 context 3"));
}

#[test]
fn a_context_a_command_settled_is_current_when_its_completion_is_taken() {
    let reference = stalled_at_once();
    // The reset's Stopped shown only after its completion.
    let behind = Script::new()
        .state(3, EndpointState::Running, 0)
        .event(transfer(3, CompletionCode::StallError))
        .state(3, EndpointState::Halted, 0x1010)
        .event(transfer(4, CompletionCode::Success))
        .event(done_command())
        .settle(3)
        .event(transfer(4, CompletionCode::Success))
        .state(3, EndpointState::Stopped, 0x1010)
        .done();
    let reference = Script {
        recording: reference,
        context: Vec::new(),
    }
    .event(transfer(4, CompletionCode::Success))
    .done();
    assert_eq!(broken(&reference, &behind, &[]), Some(Rule::Contexts));
}

#[test]
fn a_state_no_event_implies_must_be_gone_through_by_both_runs() {
    let reference = stalled_at_once();
    // Disabled for a moment: no event says so.
    let wandering = Script::new()
        .state(3, EndpointState::Running, 0)
        .event(transfer(3, CompletionCode::StallError))
        .state(3, EndpointState::Disabled, 0)
        .state(3, EndpointState::Halted, 0x1010)
        .event(transfer(4, CompletionCode::Success))
        .event(done_command())
        .state(3, EndpointState::Stopped, 0x1010)
        .settle(3)
        .done();
    assert_eq!(broken(&reference, &wandering, &[]), Some(Rule::Contexts));
    // Nor may a field besides EP State change.
    let changed = Script::new()
        .state(3, EndpointState::Running, 0)
        .byte(3, 4, 0x26)
        .event(transfer(3, CompletionCode::StallError))
        .state(3, EndpointState::Halted, 0x1010)
        .event(transfer(4, CompletionCode::Success))
        .event(done_command())
        .state(3, EndpointState::Stopped, 0x1010)
        .settle(3)
        .done();
    assert_eq!(broken(&reference, &changed, &[]), Some(Rule::Contexts));
}

#[test]
fn the_tr_dequeue_pointer_counts_only_while_the_endpoint_is_stopped_or_halted() {
    let running = |dequeue: u64| {
        Script::new()
            .state(3, EndpointState::Running, dequeue)
            .event(transfer(3, CompletionCode::Success))
            .done()
    };
    equivalent(&running(0x1000), &running(0x2000), &[]).expect("undefined while Running");
    let stopped = |dequeue: u64| {
        Script::new()
            .state(3, EndpointState::Running, 0)
            .event(done_command())
            .state(3, EndpointState::Stopped, dequeue)
            .settle(3)
            .done()
    };
    assert_eq!(
        broken(&stopped(0x1000), &stopped(0x2000), &[]),
        Some(Rule::Contexts)
    );
}

#[test]
fn a_doorbell_implies_running_and_a_run_may_end_behind() {
    // Stopped, restarted by the doorbell, stopped by a command.
    let restarted = |shown: bool| {
        let script = Script::new()
            .event(done_command())
            .state(3, EndpointState::Stopped, 0x1000)
            .settle(3)
            .doorbell(3)
            .event(transfer(4, CompletionCode::Success));
        let script = if shown {
            script.state(3, EndpointState::Running, 0x1000)
        } else {
            script
        };
        script
            .event(done_command())
            .state(3, EndpointState::Stopped, 0x1040)
            .settle(3)
            .done()
    };
    equivalent(&restarted(true), &restarted(false), &[]).expect("Running implied");
    let mut unrung = restarted(false);
    unrung.doorbells.clear();
    let mut rung_unseen = restarted(true);
    rung_unseen.doorbells.clear();
    assert_eq!(broken(&rung_unseen, &unrung, &[]), Some(Rule::Contexts));
    // At the end of a run, no command having settled it, a context may not
    // have caught up.
    let ahead = Script::new()
        .state(3, EndpointState::Running, 0)
        .event(transfer(3, CompletionCode::Success))
        .state(3, EndpointState::Disabled, 0)
        .done();
    let behind = Script::new()
        .state(3, EndpointState::Running, 0)
        .event(transfer(3, CompletionCode::Success))
        .done();
    equivalent(&ahead, &behind, &[]).expect("a run behind at its end");
    equivalent(&behind, &ahead, &[]).expect("either way");
    // But not one gone elsewhere.
    let astray = Script::new()
        .state(3, EndpointState::Running, 0)
        .event(transfer(3, CompletionCode::Success))
        .state(3, EndpointState::Stopped, 0x1000)
        .done();
    assert_eq!(broken(&ahead, &astray, &[]), Some(Rule::Contexts));
}

/// A Port Status Change Event of `port`.
fn port(port: u8) -> Trb {
    PortStatusChangeEventTrb::typed()
        .with_port_id(port)
        .with_completion_code(CompletionCode::Success.into())
        .into_trb()
}

#[test]
fn events_of_independent_sources_interleave_differently_only_under_a_timing_deviation() {
    let ordered = |events: &[Trb]| {
        events
            .iter()
            .fold(Script::new(), |script, event| script.event(*event))
            .done()
    };
    let first = ordered(&[port(1), done_command(), port(2)]);
    let second = ordered(&[done_command(), port(1), port(2)]);
    assert_eq!(broken(&first, &second, &[]), Some(Rule::Events));
    for relaxation in Relaxation::ALL {
        assert_eq!(
            equivalent(&first, &second, &[relaxation]).is_ok(),
            relaxation.is_timing(),
            "{relaxation:?}"
        );
    }
    // Two ports are two sources.
    let ports = ordered(&[port(1), port(2)]);
    let swapped = ordered(&[port(2), port(1)]);
    assert_eq!(broken(&ports, &swapped, &[]), Some(Rule::Events));
    equivalent(&ports, &swapped, &[Relaxation::CappedShadowRing]).expect("two sources");
    // What each source posted is still compared.
    let failed = CommandCompletionEventTrb::from_trb(done_command())
        .with_completion_code(CompletionCode::ParameterError.into());
    let other = ordered(&[port(1), failed.into_trb(), port(2)]);
    assert_eq!(
        broken(&first, &other, &[Relaxation::HiddenEventModeration]),
        Some(Rule::Events)
    );
}

#[test]
fn a_stop_event_may_follow_either_style_where_the_layer_emulates_it() {
    let stopped = |code: CompletionCode, residual: u32| {
        let event = TransferEventTrb::from_trb(transfer(3, code))
            .with_trb_transfer_length(ResidualLength::new(residual).expect("24 bits"));
        Script::new().event(event.into_trb()).done()
    };
    let residual = stopped(CompletionCode::Stopped, 8);
    let invalid = stopped(CompletionCode::StoppedLengthInvalid, 0);
    assert_eq!(broken(&residual, &invalid, &[]), Some(Rule::Events));
    equivalent(&residual, &invalid, &[Relaxation::EmulatedStopStyle]).expect("either style");
    let success = stopped(CompletionCode::Success, 8);
    assert_eq!(
        broken(&residual, &success, &[Relaxation::EmulatedStopStyle]),
        Some(Rule::Events)
    );
}

/// USBSTS with HCH set and `bits`, as read.
const fn usbsts(bits: u64) -> u64 {
    1 + bits
}

#[test]
fn save_and_restore_status_is_not_compared_and_sre_ends_the_comparison_without_save_and_restore() {
    let first = Script::new()
        .read(STATUS, usbsts(0))
        .read(0x400, 5)
        .event(port(1))
        .read(0x400, 5)
        .done();
    // SSS seen, then the restore failed; after that, anything.
    let second = Script::new()
        .read(STATUS, usbsts(0b1_0000_0000))
        .read(STATUS, usbsts(0b100_0000_0000))
        .event(port(1))
        .read(0x400, 9)
        .done();
    assert_eq!(broken(&first, &second, &[]), Some(Rule::Registers));
    equivalent(&first, &second, &[Relaxation::SaveRestore]).expect("cut at SRE");
    // Without SRE, the runs are compared to their ends.
    let mut whole = second.clone();
    whole.registers[1].value = usbsts(0);
    assert_eq!(
        broken(&first, &whole, &[Relaxation::SaveRestore]),
        Some(Rule::Registers)
    );
    // And where both runs show SRE, they agree on it: no cut there either.
    let mut failed = first.clone();
    failed.registers[1] = Read {
        offset: STATUS,
        bytes: 4,
        value: usbsts(0b100_0000_0000),
    };
    assert_eq!(
        broken(&failed, &second, &[Relaxation::SaveRestore]),
        Some(Rule::Registers)
    );
}

#[test]
fn an_inconsistency_the_layer_shows_as_hce_ends_the_comparison() {
    let first = Script::new()
        .event(port(1))
        .read(STATUS, usbsts(0))
        .event(port(2))
        .done();
    let second = Script::new()
        .event(port(1))
        .read(STATUS, usbsts(0b1_0000_0000_0000))
        .event(port(3))
        .done();
    assert_eq!(broken(&first, &second, &[]), Some(Rule::Events));
    equivalent(&first, &second, &[Relaxation::LayerInconsistency]).expect("cut at HCE");
    // What came before is still compared.
    let mut earlier = second.clone();
    earlier.events.get_mut(&0).expect("a ring")[0] = port(4);
    assert_eq!(
        broken(&first, &earlier, &[Relaxation::LayerInconsistency]),
        Some(Rule::Events)
    );
}

#[test]
fn under_a_timing_deviation_registers_are_compared_as_the_values_each_went_through() {
    let timing = [Relaxation::EmulatedCommandTiming];
    let iman = IMAN;
    let first = Script::new()
        .read(STATUS, usbsts(0b1000))
        .read(iman, 0b11)
        .read(STATUS, usbsts(0))
        .read(0x400, 7)
        .done();
    let second = Script::new()
        .read(0x400, 7)
        .read(STATUS, usbsts(0))
        .read(iman, 0b10)
        .read(0x400, 7)
        .done();
    assert_eq!(broken(&first, &second, &[]), Some(Rule::Registers));
    equivalent(&first, &second, &timing).expect("EINT and IP follow the interrupts");
    let other = Script::new()
        .read(0x400, 7)
        .read(0x400, 8)
        .read(STATUS, usbsts(0))
        .read(iman, 0b10)
        .done();
    assert_eq!(broken(&first, &other, &timing), Some(Rule::Registers));
}

#[test]
fn buffers_are_compared_in_order_or_address_by_address_under_a_timing_deviation() {
    let first = Script::new()
        .buffer(0x1000, &[1])
        .buffer(0x2000, &[2])
        .buffer(0x1000, &[3])
        .done();
    let second = Script::new()
        .buffer(0x2000, &[2])
        .buffer(0x1000, &[1])
        .buffer(0x1000, &[3])
        .done();
    assert_eq!(broken(&first, &second, &[]), Some(Rule::Buffers));
    let timing = [Relaxation::CappedShadowRing];
    equivalent(&first, &second, &timing).expect("per address");
    let swapped = Script::new()
        .buffer(0x1000, &[3])
        .buffer(0x2000, &[2])
        .buffer(0x1000, &[1])
        .done();
    assert_eq!(broken(&first, &swapped, &timing), Some(Rule::Buffers));
}

#[test]
fn interrupts_are_compared_with_their_time_and_the_events_taken_before_them() {
    let run = |at: u64, before: bool| {
        let script = Script::new();
        let script = if before {
            script.event(port(1)).interrupt(0, at)
        } else {
            script.interrupt(0, at).event(port(1))
        };
        script.done()
    };
    equivalent(&run(1_000, true), &run(1_000, true), &[]).expect("the same");
    assert_eq!(
        broken(&run(1_000, true), &run(2_000, true), &[]),
        Some(Rule::Interrupts)
    );
    assert_eq!(
        broken(&run(1_000, true), &run(1_000, false), &[]),
        Some(Rule::Interrupts)
    );
    // A timing deviation lets them come when they may.
    let timing = [Relaxation::HiddenEventModeration];
    equivalent(&run(1_000, true), &run(2_000, false), &timing).expect("timing");
}

#[test]
fn an_interrupt_sooner_than_its_moderation_interval_allows_is_a_difference_in_either_run() {
    let tick = 250;
    let interval = u64::from(DEFAULT_INTERVAL) * tick;
    let soon = Script::new()
        .interrupt(0, 1_000)
        .interrupt(1, 1_000)
        .interrupt(0, 1_000 + interval - 1)
        .done();
    let difference = equivalent(&soon, &soon, &[]).expect_err("too soon");
    assert_eq!(difference.rule, Rule::Interrupts);
    assert!(difference.place.contains("first"));
    // A timing deviation does not change that.
    assert_eq!(
        broken(&soon, &soon, &[Relaxation::HiddenEventModeration]),
        Some(Rule::Interrupts)
    );
    let spaced = Script::new()
        .interrupt(0, 1_000)
        .interrupt(0, 1_000 + interval)
        .done();
    equivalent(&spaced, &spaced, &[]).expect("an interval apart");
    // The interval in force at the first interrupt counts, and a write in
    // between lets the next come at once.
    let shorter = Script::new()
        .moderate(0, 0, 100)
        .interrupt(0, 1_000)
        .interrupt(0, 1_000 + 100 * tick)
        .moderate(0, 30_000, 4000)
        .interrupt(0, 30_001)
        .done();
    equivalent(&shorter, &shorter, &[]).expect("as IMOD says");
}

#[test]
fn spurious_interrupts_and_the_reads_answering_them_are_left_out_where_allowed() {
    let first = Script::new()
        .interrupt(0, 1_000)
        .read(STATUS, usbsts(0b1000))
        .event(port(1))
        .done();
    let second = Script::new()
        .interrupt(0, 1_000)
        .read(STATUS, usbsts(0b1000))
        .event(port(1))
        .interrupt(0, 2_000_000)
        .read(STATUS, usbsts(0))
        .done();
    assert_eq!(broken(&first, &second, &[]), Some(Rule::Registers));
    equivalent(&first, &second, &[Relaxation::SpuriousInterrupts]).expect("spurious");
    // An interrupt the driver took an event after is not spurious.
    let answered = Script {
        recording: second.clone(),
        context: Vec::new(),
    }
    .event(port(2))
    .done();
    let mut expected = first.clone();
    expected.events.get_mut(&0).expect("a ring").push(port(2));
    expected.order.push(Mark::Event(0));
    assert_eq!(
        broken(&expected, &answered, &[Relaxation::SpuriousInterrupts]),
        Some(Rule::Registers)
    );
}

#[test]
fn identical_runs_are_equivalent_under_any_deviations() {
    let run = stalled_at_once();
    equivalent(&run, &run, &[]).expect("the same");
    equivalent(&run, &run, &Relaxation::ALL).expect("the same, relaxed");
}

#[test]
fn a_buffer_leaks_by_qword_only_and_register_halves_leak_as_a_pair() {
    let arena = 0xDEAD_0000_0000_u64..0xDEAD_0001_0000;
    let low = 0xDEAD_0000_0010_u64 % 0x1_0000_0000;
    let high = 0xDEAD_0000_0010_u64 / 0x1_0000_0000;
    let small = 0x10_0000..0x10_1000_u64;
    let mut buffer = Vec::new();
    let inside: u32 = 0x0010_0800;
    buffer.extend_from_slice(&inside.to_le_bytes());
    buffer.extend_from_slice(&[0; 4]);
    let recording = Script::new()
        .read(0x418, low)
        .read(0x41C, high)
        .buffer(0x1000, &buffer)
        .done();
    let leaks = recording.leaks(&[arena.clone(), small.clone()]);
    assert_eq!(leaks.len(), 2, "{leaks:?}");
    assert_eq!((leaks[0].rule, leaks[0].index), (Rule::Registers, 0));
    // The buffer's Qword is in the small arena; its first Dword alone is too,
    // but a Dword of guest data is not looked at.
    assert_eq!(
        (leaks[1].rule, leaks[1].value),
        (Rule::Buffers, 0x0010_0800)
    );
    let mut unaligned = buffer.clone();
    unaligned.rotate_right(4);
    let recording = Script::new().buffer(0x1000, &unaligned).done();
    assert!(recording.leaks(core::slice::from_ref(&small)).is_empty());
}

#[test]
fn a_command_settles_a_state_its_event_implies_and_a_closed_window_is_gone_through_in_full() {
    // Stop Endpoint: the Stopped event implies Stopped, and the completion
    // settles it; a run still Running at the completion is behind it.
    let stop = |shown: bool| {
        let script = Script::new()
            .state(3, EndpointState::Running, 0)
            .event(transfer(3, CompletionCode::Stopped))
            .event(done_command());
        let script = if shown {
            script.state(3, EndpointState::Stopped, 0x1000)
        } else {
            script
        };
        script.settle(3).done()
    };
    assert_eq!(broken(&stop(true), &stop(false), &[]), Some(Rule::Contexts));
    // Before a completion that settles the context, both runs went through
    // the same values: a run may not stop short of them.
    let wander = |wandered: bool| {
        let script = Script::new()
            .state(3, EndpointState::Running, 0)
            .event(transfer(4, CompletionCode::Success));
        let script = if wandered {
            script.state(3, EndpointState::Disabled, 0)
        } else {
            script
        };
        script
            .event(transfer(4, CompletionCode::Success))
            .state(3, EndpointState::Running, 0)
            .event(done_command())
            .settle(3)
            .done()
    };
    assert_eq!(
        broken(&wander(true), &wander(false), &[]),
        Some(Rule::Contexts)
    );
}

#[test]
fn a_settled_context_is_compared_even_where_both_windows_may_skip_its_state() {
    // Both windows imply Halted and Stopped, so either run may skip either
    // state in them; at the completion between them, the runs still agree.
    let settled = |state: EndpointState| {
        Script::new()
            .state(3, EndpointState::Running, 0)
            .event(transfer(3, CompletionCode::StallError))
            .event(transfer(3, CompletionCode::Stopped))
            .event(done_command())
            .state(3, state, 0x1000)
            .settle(3)
            .event(transfer(3, CompletionCode::StallError))
            .event(transfer(3, CompletionCode::Stopped))
            .state(3, EndpointState::Running, 0)
            .done()
    };
    let stopped = settled(EndpointState::Stopped);
    equivalent(&stopped, &stopped, &[]).expect("the same");
    assert_eq!(
        broken(&stopped, &settled(EndpointState::Halted), &[]),
        Some(Rule::Contexts)
    );
}
