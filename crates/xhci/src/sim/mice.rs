//! Mice behind the layer: the interrupt IN endpoint of the simulator's
//! mouse taken over, and the reports the guest's driver reads built by the
//! layer from the device's own and from movement injected.

use alloc::vec::Vec;

use usb::hid::{Buttons, Motion};

use super::{
    SimConfig,
    devices::{self, Handle, ReportMouse},
    driver::DriverApi,
    drivers::linux::{Hid, Linux},
    recorder::Recorded,
    shadowed::Shadowed,
};
use crate::mouse::target::Injection;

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
    let mut injected_into = 0;
    registry.each(|target| {
        target.inject(&injected).expect("room");
        injected_into += 1;
    });
    assert_eq!(injected_into, 1);
    let reports = collect(&mut linux, &mut hid, 1);
    // The device's button 1 is still held, and the injected button 2 with
    // it; the movement is reported once.
    assert_eq!(reports, [ReportMouse::report(0b11, 40, -3, 0, 0)]);
    assert!(collect(&mut linux, &mut hid, 1).is_empty());
    clean(&linux);
}
