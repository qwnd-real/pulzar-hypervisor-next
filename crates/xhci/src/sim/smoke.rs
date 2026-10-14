//! The baseline smoke suite: the Linux-style driver script against the bare
//! simulator, each scenario checked against what the specification says should
//! happen and recorded for comparison.
//!
//! Four scenarios stand in for the full corpus, which is still to be written:
//! enumeration and the report flow; unlinking and ring growth; stopping and
//! aborting the command ring and recovering a halted endpoint; and a host
//! controller reset. A fifth runs a halt and its recovery under each way the
//! controller may write endpoint state, which the equivalence must accept.

use alloc::vec::Vec;

use usb::Request;

use super::{
    SimConfig, SimKnobs,
    config::{DequeueWrite, StateWrite},
    devices::{self, Fault, Handle, MOUSE_REPORT, ReportMouse},
    driver::{Bare, DriverApi},
    drivers::linux::{Hid, INTERRUPT, Linux},
    recorder::{Difference, Read, Recorded, Recording, Relaxation, Rule, describe, equivalent},
};
use crate::layout::{CompletionCode, TrbType};

/// The driver, on a controller with the mouse on port 1.
type Host = Linux<Recorded<Bare>>;

/// A controller with the mouse plugged in, and a driver started on it.
fn host() -> (Host, Handle) {
    host_with(&SimConfig::default())
}

/// A controller of `config` with the mouse plugged in, and a driver started
/// on it.
fn host_with(config: &SimConfig) -> (Host, Handle) {
    let bare = Bare::new(config);
    let (device, handle) = devices::scripted(ReportMouse::new());
    bare.attach(1, device).expect("a free port");
    (
        Linux::new(Recorded::new(bare)).expect("a started driver"),
        handle,
    )
}

/// Runs the driver until it has `count` more reports.
fn collect(linux: &mut Host, hid: &mut Hid, count: usize) -> Vec<Vec<u8>> {
    let mut reports = Vec::new();
    for _ in 0..(count + 8) * 20 {
        if reports.len() >= count {
            break;
        }
        linux.api_mut().wait(1_000_000);
        reports.extend(linux.reports(hid));
    }
    reports
}

/// The reports of the mouse, one for each of `count` positions.
fn sent(handle: &Handle, count: i16) -> Vec<Vec<u8>> {
    (0..count)
        .map(|step| {
            let report = ReportMouse::report(1, step, -step, 1, -1);
            handle.send(&report);
            report
        })
        .collect()
}

/// What kind of event each event of the Primary Event Ring was: P(ort),
/// C(ommand) or T(ransfer).
fn kinds(recording: &Recording) -> Vec<char> {
    recording.events[&0]
        .iter()
        .map(|event| match event.trb_type().known() {
            Some(TrbType::PortStatusChangeEvent) => 'P',
            Some(TrbType::CommandCompletionEvent) => 'C',
            Some(TrbType::TransferEvent) => 'T',
            other => panic!("an unexpected event {other:?}"),
        })
        .collect()
}

/// The `n`th position of `kind` in `kinds`.
fn nth(kinds: &[char], kind: char, n: usize) -> usize {
    kinds
        .iter()
        .enumerate()
        .filter(|(_, found)| **found == kind)
        .nth(n)
        .expect("that many events")
        .0
}

/// Enumeration, the report descriptor in probe, and reports flowing.
fn enumerate_and_read() -> (Recording, Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let (mut linux, handle) = host();
    let mut hid = linux.enumerate(1).expect("an enumerated device");
    assert_eq!(hid.report_descriptor, MOUSE_REPORT);
    for _ in 0..4 {
        linux.submit(&mut hid);
    }
    let expected = sent(&handle, 5);
    let got = collect(&mut linux, &mut hid, 5);
    let observed = handle.observed();
    assert_eq!(observed.configuration, 1);
    assert_ne!(observed.address, 0);
    assert_eq!(observed.delivered, 5);
    // The Resolution Multipliers were written.
    let features = linux
        .control(&mut hid, 0xA1, 1, 0x0300, 0, 2, &[])
        .expect("the feature report");
    assert_eq!(features, [1, 1]);
    assert!(linux.api().inner().hc().violations().is_empty());
    let recording = linux.api().recording().clone();
    (recording, expected, got)
}

#[test]
fn enumeration_probes_the_report_descriptor_and_reports_flow() {
    let (recording, expected, got) = enumerate_and_read();
    assert_eq!(got, expected);
    // Configure Endpoint (the 4th command) completes before the device is set
    // to its configuration (the 5th control transfer).
    let kinds = kinds(&recording);
    assert!(nth(&kinds, 'C', 3) < nth(&kinds, 'T', 4));
    // The guest was interrupted, and read every report it was given.
    assert!(!recording.interrupts.is_empty());
    // Six descriptor and feature reads, five reports and the feature report
    // read back.
    assert_eq!(recording.buffers.len(), 6 + 5 + 1);
    let arena = 0xDEAD_0000_0000..0xDEAD_0001_0000;
    assert!(recording.leaks(core::slice::from_ref(&arena)).is_empty());
}

#[test]
fn two_runs_of_a_script_are_equivalent_and_the_first_difference_names_its_rule() {
    let (first, ..) = enumerate_and_read();
    let (second, ..) = enumerate_and_read();
    equivalent(&first, &second, &[]).expect("a deterministic run");
    equivalent(&first, &second, &Relaxation::ALL).expect("and under every deviation");
    let mut other = second.clone();
    other.interrupts.pop();
    let difference = equivalent(&first, &other, &[]).expect_err("a missing interrupt");
    assert_eq!(difference.rule, Rule::Interrupts);
    let mut other = second.clone();
    other.buffers[3].1.push(0);
    let Difference { rule, index, .. } =
        equivalent(&first, &other, &[]).expect_err("a changed buffer");
    assert_eq!((rule, index), (Rule::Buffers, 3));
    assert!(describe(&equivalent(&first, &other, &[]).unwrap_err()).contains("Buffers"));
    // Values that equal an arena address are found wherever they were seen.
    let mut leaked = first.clone();
    leaked.registers.push(Read {
        offset: 0,
        bytes: 8,
        value: 0xDEAD_0000_0010,
    });
    let arena = 0xDEAD_0000_0000..0xDEAD_0001_0000;
    let leaks = leaked.leaks(core::slice::from_ref(&arena));
    assert_eq!(leaks.len(), 1);
    assert_eq!(leaks[0].rule, Rule::Registers);
}

#[test]
fn unlinking_turns_tds_into_no_ops_and_the_ring_grows_and_wraps() {
    let (mut linux, handle) = host();
    let mut hid = linux.enumerate(1).expect("an enumerated device");
    // More URBs than a ring of one segment holds: it grows.
    for _ in 0..300 {
        linux.submit(&mut hid);
    }
    assert!(hid.interrupt_segments() >= 2);
    linux.api_mut().wait(20_000_000);
    assert!(linux.reports(&mut hid).is_empty());
    assert_eq!(linux.unlink_all(&mut hid), Ok(300));
    assert_eq!(hid.in_flight(), 0);
    // The endpoint runs on past the No-Ops, and the ring wraps.
    for _ in 0..4 {
        linux.submit(&mut hid);
    }
    let mut got = 0;
    for round in 0..4_i16 {
        let expected = sent(&handle, 70);
        let reports = collect(&mut linux, &mut hid, 70);
        assert_eq!(reports, expected, "round {round}");
        got += reports.len();
    }
    assert_eq!(got, 280);
    let recording = linux.api().recording();
    let stopped = recording.events[&0].iter().any(|event| {
        event
            .view::<crate::layout::TransferEventTrb>()
            .is_some_and(|event| {
                matches!(
                    event.completion_code().known(),
                    Some(CompletionCode::Stopped | CompletionCode::StoppedLengthInvalid)
                )
            })
    });
    assert!(stopped);
    assert!(linux.api().inner().hc().violations().is_empty());
}

#[test]
fn the_command_ring_is_stopped_and_aborted_and_a_halted_endpoint_recovers() {
    let (mut linux, handle) = host();
    let mut hid = linux.enumerate(1).expect("an enumerated device");
    // Command Abort: the command in execution is aborted, the ring says so.
    assert_eq!(
        linux.stop_commands(true),
        Ok(alloc::vec![
            CompletionCode::CommandAborted,
            CompletionCode::CommandRingStopped
        ])
    );
    // Command Stop: the command in execution finishes first.
    assert_eq!(
        linux.stop_commands(false),
        Ok(alloc::vec![
            CompletionCode::Success,
            CompletionCode::CommandRingStopped
        ])
    );
    // The ring was left idle, and the next command starts it again.
    let event = linux
        .command(crate::sim::guest::no_op())
        .expect("a completion");
    assert_eq!(
        event.completion_code().known(),
        Some(CompletionCode::Success)
    );
    // The endpoint stalls, is reset, and goes on.
    for _ in 0..3 {
        linux.submit(&mut hid);
    }
    handle.inject(Fault::Stall);
    let mut steps = 0;
    while !hid.halted && steps < 100 {
        linux.api_mut().wait(1_000_000);
        let _ = linux.reports(&mut hid);
        steps += 1;
    }
    assert!(hid.halted);
    linux.recover(&mut hid).expect("a recovered endpoint");
    assert!(!handle.observed().halted);
    assert!(handle.observed().requests.contains(&Request::Other));
    let expected = sent(&handle, 3);
    assert_eq!(collect(&mut linux, &mut hid, 3), expected);
    assert!(linux.api().inner().hc().violations().is_empty());
}

#[test]
fn a_host_controller_reset_forgets_everything_and_the_driver_starts_again() {
    let (mut linux, handle) = host();
    let mut hid = linux.enumerate(1).expect("an enumerated device");
    for _ in 0..4 {
        linux.submit(&mut hid);
    }
    let expected = sent(&handle, 2);
    assert_eq!(collect(&mut linux, &mut hid, 2), expected);
    // The driver stops the controller and starts it over: Linux::new resets
    // it first.
    let bare = linux.shutdown().expect("a halted controller");
    let mut linux = Linux::new(bare).expect("a restarted driver");
    let mut hid = linux.enumerate(1).expect("an enumerated device again");
    for _ in 0..4 {
        linux.submit(&mut hid);
    }
    let expected = sent(&handle, 2);
    assert_eq!(collect(&mut linux, &mut hid, 2), expected);
    assert_eq!(hid.slot, 1);
    assert!(handle.observed().resets >= 1);
    assert!(linux.api().inner().hc().violations().is_empty());
}

/// The mouse's interrupt endpoint stalls and is recovered, on a controller with
/// `knobs`; what the driver observed.
fn stall_and_recover(knobs: SimKnobs) -> Recording {
    let config = SimConfig {
        knobs,
        ..SimConfig::default()
    };
    let (mut linux, handle) = host_with(&config);
    let mut hid = linux.enumerate(1).expect("an enumerated device");
    for _ in 0..3 {
        linux.submit(&mut hid);
    }
    let expected = sent(&handle, 2);
    assert_eq!(collect(&mut linux, &mut hid, 2), expected);
    handle.inject(Fault::Stall);
    let mut steps = 0;
    while !hid.halted && steps < 100 {
        linux.api_mut().wait(1_000_000);
        let _ = linux.reports(&mut hid);
        steps += 1;
    }
    assert!(hid.halted);
    linux.recover(&mut hid).expect("a recovered endpoint");
    let expected = sent(&handle, 3);
    assert_eq!(collect(&mut linux, &mut hid, 3), expected);
    assert!(linux.api().inner().hc().violations().is_empty());
    linux.api().recording().clone()
}

#[test]
fn runs_that_differ_only_in_when_endpoint_state_is_written_are_equivalent() {
    let reference = stall_and_recover(SimKnobs::default());
    let mut contexts_differed = false;
    for knobs in [
        SimKnobs {
            state_write: StateWrite::AfterEvent,
            ..SimKnobs::default()
        },
        SimKnobs {
            state_write: StateWrite::NextCompletion,
            ..SimKnobs::default()
        },
        SimKnobs {
            dequeue_write: DequeueWrite::EveryTd,
            state_write: StateWrite::NextCompletion,
            ..SimKnobs::default()
        },
    ] {
        let run = stall_and_recover(knobs);
        contexts_differed |= run.contexts != reference.contexts;
        for (first, second) in [(&reference, &run), (&run, &reference)] {
            if let Err(difference) = equivalent(first, second, &[]) {
                panic!("{knobs:?}: {}", describe(&difference));
            }
        }
    }
    assert!(contexts_differed, "the knobs changed what the driver saw");
    // A context a command settled is still compared: the last one the driver
    // saw the interrupt endpoint settled in, made Disabled.
    let mut changed = reference.clone();
    let settled = changed
        .settled
        .iter()
        .rev()
        .find(|settled| settled.units[usize::from(INTERRUPT)])
        .expect("a settled interrupt endpoint")
        .after;
    let snapshot = changed
        .contexts
        .iter_mut()
        .rev()
        .find(|snapshot| snapshot.after <= settled)
        .expect("a context");
    let stride = snapshot.bytes.len() / 32;
    snapshot.bytes[stride * usize::from(INTERRUPT)] = 0;
    let difference = equivalent(&reference, &changed, &[]).expect_err("a changed context");
    assert_eq!(difference.rule, Rule::Contexts);
}
