//! Mice behind the layer: the interrupt IN endpoint of the simulator's
//! mouse taken over, and the reports the guest's driver reads built by the
//! layer from the device's own and from movement injected.

use alloc::vec::Vec;

use usb::hid::{Buttons, Motion};

use super::{
    SimConfig, Width,
    bench::{CRCR, HCRST, INTE, RUN, USBCMD},
    devices::{self, Handle, ReportMouse},
    driver::DriverApi,
    drivers::linux::{Hid, INTERRUPT, Linux},
    guest,
    recorder::Recorded,
    shadowed::Shadowed,
};
use crate::{
    layout::{CommandCompletionEventTrb, CommandRingControlWrite, CompletionCode},
    mouse::{
        api::Status,
        target::{Injection, TargetId},
    },
};

/// The driver, on a controller behind the layer with the mouse on port 1.
type Host = Linux<Recorded<Shadowed>>;

/// A controller behind a layer that takes mice over, the mouse plugged in,
/// and a driver started on it.
fn host() -> (Host, Handle) {
    let shadowed = Shadowed::with_mice(&SimConfig::default());
    let (device, handle) = devices::scripted(ReportMouse::new());
    shadowed.attach(1, device).expect("a free port");
    let linux = Linux::new(Recorded::new(shadowed)).expect("a started driver");
    (linux, handle)
}

/// The driver with the mouse enumerated and four URBs queued.
fn polling() -> (Host, Handle, Hid) {
    let (mut linux, handle) = host();
    let mut hid = linux.enumerate(1).expect("an enumerated device");
    for _ in 0..4 {
        linux.submit(&mut hid);
    }
    (linux, handle, hid)
}

/// Runs the driver until it has `count` more reports, or long enough to be
/// sure no more come.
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

/// The mouse sends `count` reports, each moving by its step.
fn sent(handle: &Handle, count: i16) -> Vec<Vec<u8>> {
    (0..count)
        .map(|step| {
            let report = ReportMouse::report(1, step, -step, 1, -1);
            handle.send(&report);
            report
        })
        .collect()
}

/// How many of the mice the layer speaks for an endpoint of its own serves.
fn attached(linux: &Host) -> usize {
    let mut attached = 0;
    let registry = linux.api().inner().mice().expect("mice taken over");
    registry.each(|target| attached += usize::from(target.attached()));
    attached
}

/// Checks what every run must hold: the controller saw no rule broken, and
/// no address of the layer's memory reached the guest.
fn clean(linux: &Host) {
    let shadowed = linux.api().inner();
    assert!(
        shadowed.violations().is_empty(),
        "{:?}",
        shadowed.violations()
    );
    let arena = shadowed.arena_span();
    let leaks = linux.api().recording().leaks(core::slice::from_ref(&arena));
    assert!(leaks.is_empty(), "{leaks:?}");
}

/// The names of the mice the layer speaks for.
fn targets(linux: &Host) -> Vec<TargetId> {
    let mut ids = Vec::new();
    let registry = linux.api().inner().mice().expect("mice taken over");
    registry.each(|target| ids.push(target.id()));
    ids
}

/// Halts the controller and resets it: then the layer holds none of its
/// memory, watches no doorbell and speaks for no mouse.
fn released(linux: Host) {
    let mut host = linux.shutdown().expect("a halted controller").into_inner();
    let layout = host.layout();
    host.write(layout.operational + USBCMD, Width::Dword, u64::from(HCRST));
    for _ in 0..100 {
        host.wait(100_000);
    }
    assert!(host.layer().arena_idle(), "memory still held");
    assert!(host.layer().watches_no_doorbell());
    let mut left = 0;
    host.mice().expect("mice taken over").each(|_| left += 1);
    assert_eq!(left, 0);
}
#[test]
fn the_mouse_is_taken_over_and_its_reports_reach_the_guest_as_it_sent_them() {
    let (mut linux, handle, mut hid) = polling();
    assert_eq!(attached(&linux), 1);
    let expected = sent(&handle, 5);
    assert_eq!(collect(&mut linux, &mut hid, 5), expected);
    assert_eq!(handle.observed().delivered, 5);
    clean(&linux);
}

#[test]
fn movement_injected_reaches_the_guest_once_and_in_order() {
    let (mut linux, handle, mut hid) = polling();
    let first = sent(&handle, 1);
    assert_eq!(collect(&mut linux, &mut hid, 1), first);
    let registry = linux.api().inner().mice().expect("mice taken over");
    let injected = Injection {
        motion: Motion {
            x: 40,
            y: -3,
            ..Motion::NONE
        },
        press: Buttons::button(2).expect("a button"),
        ..Injection::default()
    };
    let (description, _) = registry.describe(0).expect("the mouse");
    assert!(description.attached);
    let id = description.id;
    assert_eq!(
        registry.inject(id.index, id.generation, &injected),
        Status::Queued
    );
    let reports = collect(&mut linux, &mut hid, 1);
    // The device's button 1 is still held, and the injected button 2 with
    // it; the movement is reported once.
    assert_eq!(reports, [ReportMouse::report(0b11, 40, -3, 0, 0)]);
    assert!(collect(&mut linux, &mut hid, 1).is_empty());
    clean(&linux);
}

/// A command that releases the mouse's endpoint.
#[derive(Clone, Copy, Debug)]
enum Release {
    /// Configure Endpoint with Deconfigure.
    Deconfigure,
    /// Reset Device.
    ResetDevice,
    /// Disable Slot.
    DisableSlot,
}

#[test]
fn commands_that_release_the_endpoint_let_the_layer_go_of_it() {
    for release in [
        Release::Deconfigure,
        Release::ResetDevice,
        Release::DisableSlot,
    ] {
        let (mut linux, handle, mut hid) = polling();
        let expected = sent(&handle, 2);
        assert_eq!(collect(&mut linux, &mut hid, 2), expected);
        let command = match release {
            Release::Deconfigure => {
                let input = linux.api_mut().allocate(0x1000, 0x1000);
                guest::configure_endpoint(hid.slot, input, true)
            }
            Release::ResetDevice => guest::reset_device(hid.slot),
            Release::DisableSlot => guest::disable_slot(hid.slot),
        };
        let done = linux.command(command).expect("a completion");
        assert_eq!(
            done.completion_code().known(),
            Some(CompletionCode::Success),
            "{release:?}"
        );
        // The endpoint is the controller's again, or gone with the device.
        assert_eq!(attached(&linux), 0, "{release:?}");
        let kept = targets(&linux).len();
        let expected = usize::from(matches!(release, Release::Deconfigure));
        assert_eq!(kept, expected, "{release:?}");
        // The device is not polled any more.
        let polled = handle.observed().delivered;
        let _ = sent(&handle, 1);
        linux.api_mut().wait(30_000_000);
        assert_eq!(handle.observed().delivered, polled, "{release:?}");
        clean(&linux);
        released(linux);
    }
}

#[test]
fn a_halted_controller_stops_the_device_and_a_restart_runs_it_again() {
    let (mut linux, handle, mut hid) = polling();
    let first = sent(&handle, 1);
    assert_eq!(collect(&mut linux, &mut hid, 1), first);
    let layout = linux.api().layout();
    linux
        .api_mut()
        .write(layout.operational + USBCMD, Width::Dword, u64::from(INTE));
    for _ in 0..100 {
        if linux.status().hc_halted() {
            break;
        }
        linux.api_mut().wait(100_000);
    }
    assert!(linux.status().hc_halted());
    linux.api_mut().write(
        layout.operational + USBCMD,
        Width::Dword,
        u64::from(RUN | INTE),
    );
    let more = sent(&handle, 3);
    assert_eq!(collect(&mut linux, &mut hid, 3), more);
    clean(&linux);
    released(linux);
}

#[test]
fn a_mouse_enumerated_again_after_a_reset_has_a_new_name() {
    let (mut linux, handle, mut hid) = polling();
    let expected = sent(&handle, 1);
    assert_eq!(collect(&mut linux, &mut hid, 1), expected);
    let before = targets(&linux);
    assert_eq!(before.len(), 1);
    let api = linux.shutdown().expect("a halted controller");
    let mut linux = Linux::new(api).expect("a restarted driver");
    let mut hid = linux.enumerate(1).expect("an enumerated device again");
    for _ in 0..4 {
        linux.submit(&mut hid);
    }
    let expected = sent(&handle, 2);
    assert_eq!(collect(&mut linux, &mut hid, 2), expected);
    let after = targets(&linux);
    assert_eq!(after.len(), 1);
    assert_ne!(after, before);
    assert_eq!(attached(&linux), 1);
    // The interrupt endpoint is the one the driver configured.
    assert_eq!(INTERRUPT, 3);
    clean(&linux);
    released(linux);
}

#[test]
fn a_command_abort_written_as_two_dwords_leaves_the_command_cursor_alone() {
    let (mut linux, _handle) = host();
    let _hid = linux.enumerate(1).expect("an enumerated device");
    for _ in 0..3 {
        assert!(linux.command(guest::no_op()).is_ok());
    }
    // A 64-bit register is written low Dword first, then high (xHCI §5.1), as
    // Windows writes Command Abort: `0xC` and then `0x0`. Together they are
    // one write of CRCR, and its pointer — a ring base — is ignored for the
    // abort the write carries (xHCI §5.4.5): the ring stands where it
    // stopped.
    let layout = linux.api().layout();
    let abort = CommandRingControlWrite::new()
        .with_command_stop(true)
        .with_command_abort(true)
        .into_bits();
    linux
        .api_mut()
        .write(layout.operational + CRCR, Width::Dword, abort);
    linux
        .api_mut()
        .write(layout.operational + CRCR + 4, Width::Dword, 0);
    // The next command runs on from there.
    let event = linux.command(guest::no_op()).expect("a completion");
    assert_eq!(
        event.completion_code().known(),
        Some(CompletionCode::Success)
    );
    // Nothing that ran before ran again.
    let recording = linux.api().recording();
    let events: Vec<_> = recording.events[&0]
        .iter()
        .filter_map(|event| event.view::<CommandCompletionEventTrb>())
        .map(|completion| {
            (
                completion.completion_code().known(),
                completion.command_trb_pointer().iova(),
            )
        })
        .collect();
    let mut seen = Vec::new();
    for (code, at) in &events {
        if *code == Some(CompletionCode::CommandRingStopped) {
            continue;
        }
        assert!(
            !seen.contains(at),
            "a command at {at:?} completed twice; events: {events:?}"
        );
        seen.push(*at);
    }
    clean(&linux);
}
