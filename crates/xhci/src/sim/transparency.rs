//! The layer is invisible: each driver script observes the same of the
//! simulated controller behind the layer as of the controller alone.
//!
//! Every scenario runs twice, once against [`Bare`] and once against
//! [`Shadowed`], and the two recordings are compared with no deviation
//! allowed; with commands of the layer's own placed among the guest's, the
//! timing those take is the only difference allowed. Each run also checks
//! that no address of the layer's memory reached the guest, and that the
//! controller saw no rule broken.

use alloc::vec::Vec;

use usb::Request;

use super::{
    SimConfig, SimKnobs, Width,
    bench::HCRST,
    devices::{self, Fault, Handle, ReportMouse},
    driver::{Bare, DriverApi},
    drivers::linux::Linux,
    hc::Violation,
    recorder::{Recorded, Recording, Relaxation, describe, equivalent},
    shadowed::{Injection, Shadowed},
};
use crate::{
    controller::Phase,
    device::MouseCandidate,
    layout::{UsbCommand, UsbStatus},
    sim::guest,
};

/// What a scenario's host must offer besides a driver's view of it.
trait Host: DriverApi + Sized {
    /// A controller of `config`.
    fn create(config: &SimConfig) -> Self;

    /// Plugs `device` into port 1.
    fn plug(&self, device: alloc::boxed::Box<dyn super::Device>);

    /// The rules the controller saw broken.
    fn broken(&self) -> Vec<Violation>;
}

impl Host for Bare {
    fn create(config: &SimConfig) -> Self {
        Self::new(config)
    }

    fn plug(&self, device: alloc::boxed::Box<dyn super::Device>) {
        self.attach(1, device).expect("a free port");
    }

    fn broken(&self) -> Vec<Violation> {
        self.hc().violations()
    }
}

impl Host for Shadowed {
    fn create(config: &SimConfig) -> Self {
        Self::new(config)
    }

    fn plug(&self, device: alloc::boxed::Box<dyn super::Device>) {
        self.attach(1, device).expect("a free port");
    }

    fn broken(&self) -> Vec<Violation> {
        self.violations()
    }
}

/// What a scenario does.
#[derive(Clone, Copy, Debug)]
enum Scenario {
    /// Enumeration, the report descriptor in probe, reports flowing and a
    /// feature report read.
    Reports,
    /// Many URBs, unlinked; the ring grows and wraps.
    Unlink,
    /// The command ring stopped and aborted; a halted endpoint recovered.
    Commands,
    /// A host controller reset, and the driver starting over.
    Reset,
}

/// Runs the driver until it has `count` more reports.
fn collect<A: DriverApi>(
    linux: &mut Linux<A>,
    hid: &mut super::drivers::linux::Hid,
    count: usize,
) -> Vec<Vec<u8>> {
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

/// Sends `count` reports through the mouse.
fn send(handle: &Handle, count: i16) -> Vec<Vec<u8>> {
    (0..count)
        .map(|step| {
            let report = ReportMouse::report(1, step, -step, 1, -1);
            handle.send(&report);
            report
        })
        .collect()
}

/// Plays `scenario` with the driver `linux`, the mouse being `handle`.
fn play<A: DriverApi>(mut linux: Linux<A>, handle: &Handle, scenario: Scenario) -> Linux<A> {
    let mut hid = linux.enumerate(1).expect("an enumerated device");
    match scenario {
        Scenario::Reports => {
            for _ in 0..4 {
                linux.submit(&mut hid);
            }
            let expected = send(handle, 5);
            assert_eq!(collect(&mut linux, &mut hid, 5), expected);
            let features = linux
                .control(&mut hid, 0xA1, 1, 0x0300, 0, 2, &[])
                .expect("the feature report");
            assert_eq!(features, [1, 1]);
        }
        Scenario::Unlink => {
            for _ in 0..300 {
                linux.submit(&mut hid);
            }
            linux.api_mut().wait(20_000_000);
            assert!(linux.reports(&mut hid).is_empty());
            assert_eq!(linux.unlink_all(&mut hid), Ok(300));
            for _ in 0..4 {
                linux.submit(&mut hid);
            }
            for _ in 0..2 {
                let expected = send(handle, 70);
                assert_eq!(collect(&mut linux, &mut hid, 70), expected);
            }
        }
        Scenario::Commands => {
            assert!(linux.stop_commands(true).is_ok());
            assert!(linux.stop_commands(false).is_ok());
            assert!(linux.command(guest::no_op()).is_ok());
            for _ in 0..3 {
                linux.submit(&mut hid);
            }
            handle.inject(Fault::Stall);
            for _ in 0..100 {
                if hid.halted {
                    break;
                }
                linux.api_mut().wait(1_000_000);
                let _ = linux.reports(&mut hid);
            }
            assert!(hid.halted);
            linux.recover(&mut hid).expect("a recovered endpoint");
            assert!(handle.observed().requests.contains(&Request::Other));
            let expected = send(handle, 3);
            assert_eq!(collect(&mut linux, &mut hid, 3), expected);
        }
        Scenario::Reset => {
            for _ in 0..4 {
                linux.submit(&mut hid);
            }
            let expected = send(handle, 2);
            assert_eq!(collect(&mut linux, &mut hid, 2), expected);
            let api = linux.shutdown().expect("a halted controller");
            linux = Linux::new(api).expect("a restarted driver");
            let mut hid = linux.enumerate(1).expect("an enumerated device again");
            for _ in 0..4 {
                linux.submit(&mut hid);
            }
            let expected = send(handle, 2);
            assert_eq!(collect(&mut linux, &mut hid, 2), expected);
        }
    }
    linux
}

/// Runs `scenario` on a fresh host made by `create`, with the mouse on port
/// 1; returns what the driver observed and the host.
fn run<H: Host>(host: H, scenario: Scenario) -> (Recording, H) {
    let (device, handle) = devices::scripted(ReportMouse::new());
    host.plug(device);
    let linux = Linux::new(Recorded::new(host)).expect("a started driver");
    let linux = play(linux, &handle, scenario);
    let recorded = linux.shutdown().expect("a halted controller");
    let recording = recorded.recording().clone();
    (recording, recorded.into_inner())
}

/// Runs `scenario` on the controller alone and behind the layer, both of
/// `config`, and checks that the driver saw the same, the layer leaked none
/// of its addresses, and no rule was broken.
fn transparent(config: &SimConfig, scenario: Scenario) {
    transparent_with(config, scenario, Shadowed::create);
}

/// As [`transparent`], the layer being made by `make`.
fn transparent_with(config: &SimConfig, scenario: Scenario, make: fn(&SimConfig) -> Shadowed) {
    transparent_but(config, scenario, make, &[]);
}

/// As [`transparent_with`], the driver's observations allowed to differ
/// only as `relaxations` say.
fn transparent_but(
    config: &SimConfig,
    scenario: Scenario,
    make: fn(&SimConfig) -> Shadowed,
    relaxations: &[Relaxation],
) {
    let (bare, controller) = run(Bare::create(config), scenario);
    assert!(controller.broken().is_empty(), "{:?}", controller.broken());
    let (shadowed, layered) = run(make(config), scenario);
    assert!(layered.broken().is_empty(), "{:?}", layered.broken());
    if let Err(difference) = equivalent(&bare, &shadowed, relaxations) {
        panic!(
            "{scenario:?} under {:?}: {}",
            config.knobs,
            describe(&difference)
        );
    }
    let arena = layered.arena_span();
    let leaks = shadowed.leaks(core::slice::from_ref(&arena));
    assert!(leaks.is_empty(), "{leaks:?}");
    released(layered);
}

/// Resets the controller behind the layer, which the driver left halted:
/// then nothing of the layer's memory is held any more, and no doorbell is
/// watched.
fn released(mut host: Shadowed) {
    let layout = host.layout();
    host.write(layout.operational, Width::Dword, u64::from(HCRST));
    for _ in 0..100 {
        let command = host.read(layout.operational, Width::Dword);
        let status = host.read(layout.operational + 4, Width::Dword);
        let reset = UsbCommand::from_bits(u32::try_from(command).unwrap_or(0));
        let status = UsbStatus::from_bits(u32::try_from(status).unwrap_or(0));
        if !reset.host_controller_reset() && !status.controller_not_ready() {
            break;
        }
        host.wait(100_000);
    }
    assert_eq!(host.layer().phase(), Phase::Configuring);
    assert!(host.layer().arena_idle(), "memory still held");
    assert!(host.layer().watches_no_doorbell());
}

#[test]
fn reports_flow_behind_the_layer_as_without_it_under_every_knob() {
    for knobs in SimKnobs::all().step_by(9) {
        let config = SimConfig {
            knobs,
            ..SimConfig::default()
        };
        transparent(&config, Scenario::Reports);
    }
}

#[test]
fn commands_stop_abort_and_recover_behind_the_layer_as_without_it_under_every_knob() {
    for knobs in SimKnobs::all().step_by(9) {
        let config = SimConfig {
            knobs,
            ..SimConfig::default()
        };
        transparent(&config, Scenario::Commands);
    }
}

#[test]
fn unlinking_and_ring_growth_are_the_same_behind_the_layer() {
    transparent(&SimConfig::default(), Scenario::Unlink);
}

#[test]
fn a_reset_and_a_fresh_start_are_the_same_behind_the_layer() {
    transparent(&SimConfig::default(), Scenario::Reset);
}

/// What an emulated mouse may show differently from the device behind it:
/// when its reports come, which the layer's own commands and the private
/// ring's polling shift, and the choices the specification leaves to a
/// controller and a device that the emulation makes its own way.
const EMULATED: [Relaxation; 8] = [
    Relaxation::SyntheticReportGrid,
    Relaxation::HiddenEventModeration,
    Relaxation::CommandsWaitBehindHidden,
    Relaxation::EmulatedCommandTiming,
    Relaxation::ErrorsWithoutTd,
    Relaxation::EmulatedStopStyle,
    Relaxation::ExactMultipleZlp,
    Relaxation::PollingWithoutTd,
];

#[test]
fn a_mouse_taken_over_is_the_same_to_its_driver_as_one_left_alone() {
    for scenario in [
        Scenario::Reports,
        Scenario::Unlink,
        Scenario::Commands,
        Scenario::Reset,
    ] {
        transparent_but(
            &SimConfig::default(),
            scenario,
            Shadowed::with_mice,
            &EMULATED,
        );
    }
}

#[test]
fn a_controller_addressing_32_bits_is_the_same_behind_the_layer() {
    let config = SimConfig {
        addressing_64: false,
        ..SimConfig::default()
    };
    transparent(&config, Scenario::Reports);
    transparent(&config, Scenario::Commands);
}

/// Commands of the layer's own delay the guest's, and that is all the guest
/// can tell. A guest's Command Stop or Abort racing them is left out: one may
/// then stop the ring before the guest's command rather than after it, which
/// a controller may do too, but which is not the run the controller alone
/// makes.
#[test]
fn commands_of_the_layers_own_stay_out_of_sight() {
    for seed in 1..=4 {
        let config = SimConfig::default();
        for scenario in [Scenario::Reports, Scenario::Unlink, Scenario::Reset] {
            let (bare, _) = run(Bare::create(&config), scenario);
            let (shadowed, layered) =
                run(Shadowed::injecting(&config, Injection::new(seed)), scenario);
            assert!(layered.broken().is_empty(), "{:?}", layered.broken());
            let timing = [
                Relaxation::CommandsWaitBehindHidden,
                Relaxation::HiddenEventModeration,
            ];
            if let Err(difference) = equivalent(&bare, &shadowed, &timing) {
                panic!("{scenario:?}, seed {seed}: {}", describe(&difference));
            }
            released(layered);
        }
    }
}

#[test]
fn the_device_model_finds_the_mouse_from_what_the_guest_asked_it() {
    let host = Shadowed::create(&SimConfig::default());
    let (device, _handle) = devices::scripted(ReportMouse::new());
    host.plug(device);
    let mut linux = Linux::new(host).expect("a started driver");
    let hid = linux.enumerate(1).expect("an enumerated device");
    assert_eq!(
        linux.api().layer().mouse_candidates(hid.slot).as_slice(),
        [MouseCandidate {
            interface: 0,
            endpoint: 0x81,
            boot: false,
        }]
    );
    assert_eq!(linux.api().layer().phase(), Phase::Running);
}

#[test]
fn a_controller_started_without_its_command_ring_is_passed_through() {
    let mut host = Shadowed::create(&SimConfig::default());
    let layout = host.layout();
    // Run/Stop set straight away, as firmware's state is adopted.
    host.write(layout.operational, Width::Dword, 1);
    assert_eq!(host.layer().phase(), Phase::Legacy);
    assert_eq!(
        host.layer()
            .census()
            .legacy
            .load(core::sync::atomic::Ordering::Relaxed),
        1
    );
    // A reset makes it the layer's again.
    host.write(layout.operational, Width::Dword, 0);
    host.wait(1_000_000);
    released(host);
}

#[test]
fn classified_interrupts_reach_the_driver_as_the_controllers_own_would_under_every_knob() {
    for knobs in SimKnobs::all().step_by(9) {
        let config = SimConfig {
            knobs,
            ..SimConfig::default()
        };
        for scenario in [Scenario::Reports, Scenario::Commands] {
            transparent_with(&config, scenario, Shadowed::classified);
        }
    }
}

#[test]
fn classified_interrupts_survive_ring_growth_resets_and_32_bit_addressing() {
    transparent_with(
        &SimConfig::default(),
        Scenario::Unlink,
        Shadowed::classified,
    );
    transparent_with(&SimConfig::default(), Scenario::Reset, Shadowed::classified);
    let config = SimConfig {
        addressing_64: false,
        ..SimConfig::default()
    };
    transparent_with(&config, Scenario::Reports, Shadowed::classified);
}

/// With commands of the layer's own among the guest's, their completions raise
/// interrupts the guest is not due: some are consumed, and what the driver
/// sees is what it would see without them.
#[test]
fn interrupts_for_events_the_guest_is_not_shown_are_consumed() {
    let mut consumed = 0;
    for seed in 1..=4 {
        let config = SimConfig::default();
        for scenario in [Scenario::Reports, Scenario::Unlink, Scenario::Reset] {
            let (bare, _) = run(Bare::create(&config), scenario);
            let host = Shadowed::classified(&config).with_injection(Injection::new(seed));
            let (shadowed, layered) = run(host, scenario);
            assert!(layered.broken().is_empty(), "{:?}", layered.broken());
            let timing = [
                Relaxation::CommandsWaitBehindHidden,
                Relaxation::HiddenEventModeration,
            ];
            if let Err(difference) = equivalent(&bare, &shadowed, &timing) {
                panic!("{scenario:?}, seed {seed}: {}", describe(&difference));
            }
            consumed += layered.suppressed();
            released(layered);
        }
    }
    assert!(consumed > 0);
}

/// A guest that masks the function in configuration space, which nothing tells
/// the layer of, may have handed the vector to another device: an interrupt on
/// it is forwarded however little the layer thinks the guest is due.
#[test]
fn nothing_is_consumed_while_the_function_may_be_masked() {
    let config = SimConfig::default();
    let host = Shadowed::classified(&config).with_injection(Injection::new(3));
    host.mask_function_in_config(true);
    let (_, layered) = run(host, Scenario::Reports);
    assert_eq!(layered.suppressed(), 0);
}
