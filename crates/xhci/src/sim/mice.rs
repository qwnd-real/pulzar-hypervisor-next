//! Mice behind the layer: the interrupt IN endpoint of the simulator's
//! mouse taken over, and the reports the guest's driver reads built by the
//! layer from the device's own and from movement injected.

use alloc::vec::Vec;
use core::sync::atomic::Ordering;

use usb::hid::{Buttons, Motion};

use super::{
    Mmio, SimConfig, Width,
    bench::{CONFIG, CRCR, CRS, CSS, DCBAAP, HCRST, INTE, RUN, USBCMD, USBSTS},
    devices::{self, Handle, ReportMouse, ScriptedDevice},
    driver::DriverApi,
    drivers::linux::{Hid, INTERRUPT, Linux},
    guest,
    recorder::Recorded,
    shadowed::{Shadowed, TestArena},
};
use crate::{
    DmaSpace, Iova,
    controller::events::MADE,
    layout::{
        CommandCompletionEventTrb, CommandRingControlWrite, CompletionCode, EndpointId,
        PortStatusChangeEventTrb, TransferEventTrb, TrbType, TrbView, UsbStatus,
    },
    mouse::{
        api::Status,
        target::{Injection, TargetId},
    },
    tick::Duties,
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

/// An enumerated mouse whose hidden Stop completed without its Transfer Event.
fn stopping() -> (Host, Handle, Hid) {
    let (mut linux, handle) = host();
    linux.api().inner().hc().withhold_next_stop_event();
    let hid = linux.enumerate(1).expect("an enumerated device");
    assert_eq!(attached(&linux), 0);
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
fn physical_polling_resumes_after_the_guest_drains_button_backpressure() {
    let (mut linux, handle, mut hid) = polling();
    let expected: Vec<_> = (0..300)
        .map(|index| ReportMouse::report(u8::from(index % 2 != 0), 1, 0, 0, 0))
        .collect();
    for report in &expected {
        handle.send(report);
    }
    for _ in 0..5000 {
        linux.api_mut().wait(1_000_000);
    }
    let count = u32::try_from(expected.len()).expect("the bounded report sequence");
    assert!(handle.observed().delivered < count);
    assert_eq!(collect(&mut linux, &mut hid, expected.len()), expected);
    assert_eq!(handle.observed().delivered, count);
    assert!(collect(&mut linux, &mut hid, 1).is_empty());
    let next = sent(&handle, 1);
    assert_eq!(collect(&mut linux, &mut hid, 1), next);
    clean(&linux);
}

#[test]
fn physical_polling_resumes_after_the_guest_drains_forwarded_reports() {
    let features = ReportMouse::new();
    let mut descriptors = features.descriptors().clone();
    descriptors.report = usb::hid::corpus::C12_VENDOR_BEFORE_MOUSE.to_vec();
    let length = u16::try_from(descriptors.report.len())
        .expect("a bounded report descriptor")
        .to_le_bytes();
    // wDescriptorLength is at byte 7 of the HID descriptor, which follows
    // the nine-byte Configuration and Interface descriptors.
    descriptors.hid[7..9].copy_from_slice(&length);
    descriptors.configuration[25..27].copy_from_slice(&length);
    let shadowed = Shadowed::with_mice(&SimConfig::default());
    let (device, handle) = devices::scripted(CompanionMouse {
        descriptors,
        features,
        speed: usb::Speed::Full,
    });
    shadowed.attach(1, device).expect("a free port");
    let mut linux = Linux::new(Recorded::new(shadowed)).expect("a started driver");
    let mut hid = linux.enumerate(1).expect("an enumerated device");
    for _ in 0..4 {
        linux.submit(&mut hid);
    }
    assert_eq!(attached(&linux), 1);
    // Report 2's four vendor bytes must be forwarded intact, in order.
    let expected: Vec<_> = (0..40)
        .map(|index| alloc::vec![2, index, 1, 2, 3])
        .collect();
    for report in &expected {
        handle.send(report);
    }
    for _ in 0..1000 {
        linux.api_mut().wait(1_000_000);
    }
    let count = u32::try_from(expected.len()).expect("the bounded report sequence");
    assert!(handle.observed().delivered < count);
    assert_eq!(collect(&mut linux, &mut hid, expected.len()), expected);
    assert_eq!(handle.observed().delivered, count);
    assert!(collect(&mut linux, &mut hid, 1).is_empty());
    let next = [2, 40, 1, 2, 3];
    handle.send(&next);
    assert_eq!(collect(&mut linux, &mut hid, 1), [next.to_vec()]);
    let movement = [1, 1, 0];
    handle.send(&movement);
    assert_eq!(collect(&mut linux, &mut hid, 1), [movement.to_vec()]);
    clean(&linux);
    released(linux);
}

/// A mouse sharing its interrupt endpoint with a vendor report collection.
struct CompanionMouse {
    /// The shared interface and its report descriptor.
    descriptors: devices::Descriptors,
    /// The feature reports that the driver model probes unconditionally.
    features: ReportMouse,
    /// The bus speed used by the interrupt endpoint.
    speed: usb::Speed,
}

impl ScriptedDevice for CompanionMouse {
    fn speed(&self) -> usb::Speed {
        self.speed
    }

    fn descriptors(&self) -> &devices::Descriptors {
        &self.descriptors
    }

    fn get_feature(&self, id: u8) -> Option<Vec<u8>> {
        self.features.get_feature(id)
    }

    fn set_feature(&mut self, id: u8, data: &[u8]) -> bool {
        self.features.set_feature(id, data)
    }

    fn reset(&mut self) {
        self.features.reset();
    }
}

/// A high-speed mouse with a vendor input report of `bytes` wire bytes.
fn large_companion(bytes: u16) -> CompanionMouse {
    let features = ReportMouse::new();
    let mut descriptors = features.descriptors().clone();
    descriptors.report = usb::hid::corpus::C11_MOUSE_AND_KEYBOARD.to_vec();
    // A vendor collection with Report ID 3 and byte-sized fields. Report
    // Count excludes the ID byte on the wire.
    descriptors.report.extend_from_slice(&[
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x03, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75,
        0x08, 0x96,
    ]);
    descriptors
        .report
        .extend_from_slice(&(bytes - 1).to_le_bytes());
    descriptors
        .report
        .extend_from_slice(&[0x09, 0x02, 0x81, 0x02, 0xC0]);
    let length = u16::try_from(descriptors.report.len())
        .expect("a bounded report descriptor")
        .to_le_bytes();
    descriptors.hid[7..9].copy_from_slice(&length);
    descriptors.configuration[25..27].copy_from_slice(&length);
    descriptors.configuration[31..33].copy_from_slice(&bytes.to_le_bytes());
    descriptors.configuration[33] = 4;
    descriptors.device[7] = 64;
    CompanionMouse {
        descriptors,
        features,
        speed: usb::Speed::High,
    }
}

#[test]
fn large_companion_reports_survive_backpressure_and_reset() {
    for bytes in [128, 1024] {
        let shadowed = Shadowed::with_mice(&SimConfig::default());
        let (device, handle) = devices::scripted(large_companion(bytes));
        shadowed.attach(1, device).expect("a free port");
        let mut linux = Linux::new(Recorded::new(shadowed)).expect("a started driver");
        // More lifetimes than available endpoints exercise storage recycling.
        for _ in 0..10 {
            let mut hid = linux.enumerate(1).expect("an enumerated device");
            for _ in 0..4 {
                linux.submit(&mut hid);
            }
            assert_eq!(attached(&linux), 1);
            let movement = [1, 0, 1, 0];
            handle.send(&movement);
            assert_eq!(collect(&mut linux, &mut hid, 1), [movement.to_vec()]);
            let before = handle.observed().delivered;
            let expected: Vec<_> = (0_u8..40)
                .map(|index| {
                    let mut report: Vec<_> = (0..bytes)
                        .map(|offset| offset.to_le_bytes()[0].wrapping_add(index))
                        .collect();
                    report[0] = 3;
                    report
                })
                .collect();
            for report in &expected {
                handle.send(report);
            }
            for _ in 0..1000 {
                linux.api_mut().wait(1_000_000);
            }
            assert!(handle.observed().delivered - before < 40);
            assert_eq!(collect(&mut linux, &mut hid, expected.len()), expected);
            assert_eq!(handle.observed().delivered - before, 40);
            assert!(collect(&mut linux, &mut hid, 1).is_empty());
            handle.send(&expected[0]);
            handle.send(&movement);
            assert_eq!(
                collect(&mut linux, &mut hid, 2),
                [expected[0].clone(), movement.to_vec()]
            );
            clean(&linux);
            let mut host = linux.shutdown().expect("a halted controller");
            let command = host.layout().operational + USBCMD;
            host.write(command, Width::Dword, u64::from(HCRST));
            host.wait(SimConfig::default().reset);
            assert!(host.inner().layer().arena_idle());
            linux = Linux::new(host).expect("a restarted driver");
        }
        released(linux);
    }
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
fn a_refused_restore_recovers_mouse_and_command_traffic_after_reset() {
    for lost_registers in [false, true] {
        let (mut linux, handle, mut hid) = polling();
        let expected = sent(&handle, 3);
        assert_eq!(collect(&mut linux, &mut hid, 3), expected);
        let before = targets(&linux);
        let mut api = linux.shutdown().expect("a halted controller");
        let layout = api.layout();
        let command = layout.operational + USBCMD;
        let status = layout.operational + USBSTS;
        let interrupter = layout.runtime + 0x20;
        // The driver saves the halted register image and rewrites it before
        // CRS, including the ring pointers that rebuild the layer's rings.
        let registers = [
            (layout.operational + DCBAAP, Width::Qword),
            (layout.operational + CONFIG, Width::Dword),
            (interrupter + 0x08, Width::Dword),
            (interrupter + 0x10, Width::Qword),
            (interrupter + 0x18, Width::Qword),
            (interrupter, Width::Dword),
            (interrupter + 0x04, Width::Dword),
        ]
        .map(|(at, width)| (at, width, api.read(at, width)));
        api.write(command, Width::Dword, u64::from(CSS));
        api.wait(SimConfig::default().save_restore);
        let saved =
            UsbStatus::from_bits(u32::try_from(api.read(status, Width::Dword)).expect("a Dword"));
        assert!(!saved.save_state_status() && !saved.save_restore_error());
        if lost_registers {
            api.write(command, Width::Dword, u64::from(HCRST));
            api.wait(SimConfig::default().reset);
        }
        for (at, width, value) in registers {
            api.write(at, width, value);
        }
        api.write(command, Width::Dword, u64::from(CRS));
        let failed =
            UsbStatus::from_bits(u32::try_from(api.read(status, Width::Dword)).expect("a Dword"));
        assert!(failed.save_restore_error() && failed.hc_halted());
        assert!(!failed.restore_state_status());
        let physical = UsbStatus::from_bits(
            u32::try_from(api.inner().hc().read(status, Width::Dword)).expect("a Dword"),
        );
        assert!(!physical.restore_state_status());

        let mut linux = Linux::new(api).expect("reset recovery after SRE");
        assert!(!linux.status().save_restore_error());
        assert!(linux.command(guest::no_op()).is_ok());
        let mut hid = linux.enumerate(1).expect("the mouse enumerated again");
        for _ in 0..4 {
            linux.submit(&mut hid);
        }
        let expected = sent(&handle, 5);
        assert_eq!(collect(&mut linux, &mut hid, 5), expected);
        assert_eq!(attached(&linux), 1);
        assert_ne!(targets(&linux), before);
        let registry = linux.api().inner().mice().expect("mice taken over");
        assert_eq!(
            registry.inject(before[0].index, before[0].generation, &Injection::default()),
            Status::StaleGeneration
        );
        assert!(linux.command(guest::no_op()).is_ok());
        clean(&linux);
        released(linux);
    }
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

#[test]
fn a_missing_stop_event_recovers_once_and_disables_takeover_across_resets() {
    let (mut linux, handle, mut hid) = stopping();
    let _missing = linux
        .api()
        .inner()
        .hc()
        .take_withheld_stop_event()
        .expect("the hidden Stop event");
    for _ in 0..4 {
        linux.submit(&mut hid);
    }
    linux.api_mut().wait(100_000_000);
    assert!(!linux.status().host_controller_error());
    assert_eq!(attached(&linux), 0);
    linux.api_mut().wait(500_000_000);
    assert!(linux.status().host_controller_error());
    linux.api_mut().wait(1_000_000_000);
    assert_eq!(
        linux
            .api()
            .inner()
            .layer()
            .census()
            .fail_stops
            .load(Ordering::Relaxed),
        1
    );
    for _ in 0..2 {
        let api = linux.shutdown().expect("a halted controller");
        linux = Linux::new(api).expect("a reset controller");
        hid = linux.enumerate(1).expect("the mouse enumerated again");
        for _ in 0..4 {
            linux.submit(&mut hid);
        }
        let expected = sent(&handle, 2);
        assert_eq!(collect(&mut linux, &mut hid, 2), expected);
        assert_eq!(attached(&linux), 0);
        assert_eq!(
            linux
                .api()
                .inner()
                .layer()
                .census()
                .fail_stops
                .load(Ordering::Relaxed),
            1
        );
    }
    clean(&linux);
}

#[test]
fn unresolved_rehoming_keeps_dma_memory_until_reset_and_disables_takeover() {
    for aborted in [false, true] {
        let (mut linux, handle, _) = stopping();
        let shadowed = linux.api().inner();
        let (target, stopped) = shadowed
            .hc()
            .take_withheld_stop_event()
            .expect("the hidden Stop event");
        shadowed.hc().inject_event(target, stopped, true);
        shadowed
            .layer()
            .tick(linux.api().memory(), linux.api().now(), Duties::SWEEP);
        shadowed
            .hc()
            .withhold_next_command_completion(CompletionCode::Success);
        let held = shadowed.layer().with_arena(TestArena::outstanding);
        linux.api_mut().wait(1_000_000);
        let shadowed = linux.api().inner();
        let (target, event) = shadowed
            .hc()
            .take_withheld_command_completion()
            .expect("the hidden rehome completion");
        let completion = CommandCompletionEventTrb::from_trb(event);
        let command = linux
            .api()
            .memory()
            .read_trb(completion.command_trb_pointer().iova())
            .expect("the completed command");
        assert_eq!(
            command.trb_type().known(),
            Some(TrbType::SetTrDequeuePointerCommand)
        );
        assert_eq!(attached(&linux), 0);
        if aborted {
            // Hardware already installed the private ring. An abort report
            // cannot prove that its device-side effects were rolled back.
            let aborted = completion.with_completion_code(CompletionCode::CommandAborted.into());
            shadowed.hc().inject_event(target, aborted.into_trb(), true);
            linux.api_mut().wait(1_000_000);
        } else {
            linux.api_mut().wait(1_000_000_000);
        }
        assert!(linux.status().host_controller_error());
        linux.api_mut().wait(2_000_000_000);
        let layer = linux.api().inner().layer();
        assert_eq!(
            layer.census().timeouts.load(Ordering::Relaxed),
            u64::from(!aborted)
        );
        assert_eq!(layer.census().fail_stops.load(Ordering::Relaxed), 1);
        assert_eq!(layer.with_arena(TestArena::outstanding), held);
        assert!(!layer.arena_idle());
        assert!(layer.watches_no_doorbell());
        let layout = linux.api().layout();
        linux
            .api_mut()
            .write(layout.operational + USBCMD, Width::Dword, u64::from(HCRST));
        assert_eq!(
            linux
                .api()
                .inner()
                .layer()
                .with_arena(TestArena::outstanding),
            held
        );
        linux.api_mut().wait(1_000_000);
        assert!(linux.api().inner().layer().arena_idle());

        for _ in 0..2 {
            let api = linux.shutdown().expect("a halted controller");
            linux = Linux::new(api).expect("a reset controller");
            let mut hid = linux.enumerate(1).expect("the mouse enumerated again");
            for _ in 0..4 {
                linux.submit(&mut hid);
            }
            let expected = sent(&handle, 2);
            assert_eq!(collect(&mut linux, &mut hid, 2), expected);
            assert_eq!(attached(&linux), 0);
            assert_eq!(
                linux
                    .api()
                    .inner()
                    .layer()
                    .census()
                    .fail_stops
                    .load(Ordering::Relaxed),
                1
            );
        }
        clean(&linux);
    }
}

#[test]
fn a_delayed_stop_event_keeps_takeover_waiting_and_then_completes_it() {
    let (mut linux, handle, mut hid) = stopping();
    let (target, stopped) = linux
        .api()
        .inner()
        .hc()
        .take_withheld_stop_event()
        .expect("the hidden Stop event");
    for _ in 0..4 {
        linux.submit(&mut hid);
    }
    linux.api_mut().wait(100_000_000);
    assert_eq!(attached(&linux), 0);
    linux.api().inner().hc().inject_event(target, stopped, true);
    linux.api_mut().wait(1_000_000);
    assert_eq!(attached(&linux), 1);
    let expected = sent(&handle, 2);
    assert_eq!(collect(&mut linux, &mut hid, 2), expected);
    clean(&linux);
}

#[test]
fn takeover_and_private_reports_progress_while_guest_event_queues_are_full() {
    // The Linux fixture uses a 256-entry primary event ring.
    const EVENT_TRBS: usize = 256;

    for backlog in [0, MADE] {
        let (mut linux, handle, mut hid) = stopping();
        let (target, stopped) = linux
            .api()
            .inner()
            .hc()
            .take_withheld_stop_event()
            .expect("the hidden Stop event");
        for _ in 0..4 {
            linux.submit(&mut hid);
        }
        let event = PortStatusChangeEventTrb::typed()
            .with_port_id(1)
            .with_completion_code(CompletionCode::Success.into());
        for _ in 0..EVENT_TRBS - 1 + backlog {
            linux
                .api()
                .inner()
                .hc()
                .inject_event(0, event.into_trb(), true);
        }
        linux.api_mut().wait(1_000_000);
        linux.api().inner().hc().inject_event(target, stopped, true);
        linux.api_mut().wait(1_000_000);
        assert_eq!(attached(&linux), 1);
        let hidden = linux
            .api()
            .inner()
            .layer()
            .census()
            .hidden
            .load(Ordering::Relaxed);
        let expected = sent(&handle, 1);
        linux.api_mut().wait(10_000_000);
        assert!(
            linux
                .api()
                .inner()
                .layer()
                .census()
                .hidden
                .load(Ordering::Relaxed)
                > hidden
        );
        assert!(!linux.status().host_controller_error());
        assert_eq!(
            linux
                .api()
                .inner()
                .layer()
                .census()
                .full
                .load(Ordering::Relaxed),
            1
        );
        assert_eq!(collect(&mut linux, &mut hid, 1), expected);
        assert_eq!(
            linux
                .api()
                .inner()
                .layer()
                .census()
                .timeouts
                .load(Ordering::Relaxed),
            0
        );
        clean(&linux);
    }
}

#[test]
fn a_stalled_guest_holding_back_hidden_events_is_waited_for() {
    // The Linux fixture uses a 256-entry primary event ring.
    const EVENT_TRBS: usize = 256;

    let (mut linux, handle, mut hid) = stopping();
    let (target, stopped) = linux
        .api()
        .inner()
        .hc()
        .take_withheld_stop_event()
        .expect("the hidden Stop event");
    for _ in 0..4 {
        linux.submit(&mut hid);
    }
    // More events than the guest's ring and the layer's queue hold together,
    // so the shadow ring is no longer read and the Stop event lies behind
    // events only the guest can make room for.
    let event = PortStatusChangeEventTrb::typed()
        .with_port_id(1)
        .with_completion_code(CompletionCode::Success.into());
    for _ in 0..EVENT_TRBS + MADE + 8 {
        linux
            .api()
            .inner()
            .hc()
            .inject_event(0, event.into_trb(), true);
    }
    linux.api().inner().hc().inject_event(target, stopped, true);
    // The guest reads nothing for three seconds.
    linux.api_mut().wait(3_000_000_000);
    let census = |linux: &Host| {
        let layer = linux.api().inner().layer();
        (
            layer.census().timeouts.load(Ordering::Relaxed),
            layer.census().fail_stops.load(Ordering::Relaxed),
        )
    };
    assert_eq!(census(&linux), (0, 0));
    assert!(!linux.status().host_controller_error());
    // Once it reads again, the Stop event is reached and the takeover ends.
    for _ in 0..64 {
        linux.poll();
        linux.api_mut().wait(1_000_000);
    }
    assert_eq!(attached(&linux), 1);
    let expected = sent(&handle, 2);
    assert_eq!(collect(&mut linux, &mut hid, 2), expected);
    assert_eq!(census(&linux), (0, 0));
    clean(&linux);
}

#[test]
fn a_guest_stop_waits_for_room_for_both_of_its_events() {
    const EVENT_TRBS: usize = 256;

    let (mut linux, _handle, hid) = polling();
    assert_eq!(attached(&linux), 1);
    let last = linux.api().recording().events[&0]
        .iter()
        .filter_map(|event| event.view::<CommandCompletionEventTrb>())
        .next_back()
        .expect("enumeration commands completed")
        .command_trb_pointer()
        .iova();
    let command = last.checked_add(16).expect("the next command");
    let pending = PortStatusChangeEventTrb::typed()
        .with_port_id(1)
        .with_completion_code(CompletionCode::Success.into());
    for _ in 0..EVENT_TRBS - 1 + MADE - 1 {
        linux
            .api()
            .inner()
            .hc()
            .inject_event(0, pending.into_trb(), true);
    }
    linux.api_mut().wait(1_000_000);
    linux
        .api()
        .memory()
        .publish_trb(
            command,
            guest::stop_endpoint(hid.slot, INTERRUPT).with_cycle_bit(true),
        )
        .unwrap();
    let doorbell = linux.api().layout().doorbells;
    linux.api_mut().write(doorbell, Width::Dword, 0);
    linux.api_mut().wait(1_000_000);
    assert!(!linux.status().host_controller_error());
    let before = linux.api().recording().events[&0].len();
    for _ in 0..3 {
        linux.poll();
        linux.api_mut().wait(1_000_000);
    }
    let events = &linux.api().recording().events[&0][before..];
    let stopped = events
        .iter()
        .position(|event| {
            event.view::<TransferEventTrb>().is_some_and(|event| {
                event.slot_id() == hid.slot
                    && event.endpoint_id().get() == INTERRUPT
                    && matches!(
                        event.completion_code().known(),
                        Some(CompletionCode::Stopped | CompletionCode::StoppedLengthInvalid)
                    )
            })
        })
        .expect("the guest's Stop Transfer Event");
    let completed: Vec<_> = events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| {
            event
                .view::<CommandCompletionEventTrb>()
                .filter(|event| event.command_trb_pointer().iova() == command)
                .map(|event| (index, event.completion_code().known()))
        })
        .collect();
    assert_eq!(completed, [(stopped + 1, Some(CompletionCode::Success))]);
    assert!(!linux.status().host_controller_error());
    clean(&linux);
}

#[test]
fn old_guest_completions_pass_while_rehoming_and_after_takeover() {
    let (mut linux, _handle, hid) = stopping();
    let (target, stopped) = linux
        .api()
        .inner()
        .hc()
        .take_withheld_stop_event()
        .expect("the hidden Stop event");
    let pointer = linux.api_mut().allocate(0x1000, 0x1000);
    let old = TransferEventTrb::typed()
        .with_slot_id(hid.slot)
        .with_endpoint_id(EndpointId::new(INTERRUPT).unwrap())
        .with_trb_pointer(pointer.as_u64())
        .with_completion_code(CompletionCode::Success.into());
    let shadowed = linux.api().inner();
    shadowed.hc().inject_event(target, stopped, true);
    shadowed
        .layer()
        .tick(linux.api().memory(), linux.api().now(), Duties::SWEEP);
    // The rehome command is queued but has not had hardware execution time.
    assert_eq!(attached(&linux), 0);
    shadowed.hc().inject_event(target, old.into_trb(), true);
    shadowed
        .layer()
        .tick(linux.api().memory(), linux.api().now(), Duties::SWEEP);
    linux.poll();
    linux.api_mut().wait(1_000_000);
    assert_eq!(attached(&linux), 1);
    for later in [old, old.with_event_data(true)] {
        linux
            .api()
            .inner()
            .hc()
            .inject_event(target, later.into_trb(), true);
    }
    linux.api_mut().wait(1_000_000);
    linux.poll();
    let seen: Vec<_> = linux.api().recording().events[&target]
        .iter()
        .filter_map(|event| event.view::<TransferEventTrb>())
        .filter(|event| event.trb_pointer() == pointer.as_u64())
        .map(|event| event.event_data())
        .collect();
    assert_eq!(seen, [false, false, true]);
    assert!(!linux.status().host_controller_error());
    clean(&linux);
}

#[test]
fn a_stop_event_that_gives_back_the_endpoint_resumes_held_guest_commands() {
    let (mut linux, _handle, hid) = stopping();
    let (target, stopped) = linux
        .api()
        .inner()
        .hc()
        .take_withheld_stop_event()
        .expect("the hidden Stop event");
    let last = linux.api().recording().events[&0]
        .iter()
        .filter_map(|event| event.view::<CommandCompletionEventTrb>())
        .next_back()
        .expect("enumeration commands completed")
        .command_trb_pointer()
        .iova();
    let first = Iova::new(last.as_u64() + 16);
    let second = Iova::new(first.as_u64() + 16);
    for (at, command) in [
        (first, guest::stop_endpoint(hid.slot, INTERRUPT)),
        (second, guest::no_op()),
    ] {
        linux
            .api()
            .memory()
            .publish_trb(at, command.with_cycle_bit(true))
            .unwrap();
    }
    let doorbell = linux.api().layout().doorbells;
    linux.api_mut().write(doorbell, Width::Dword, 0);
    linux.api_mut().wait(1_000_000);
    // A partial transfer cannot be rehomed; the endpoint resumes from its
    // saved hardware state before the guest's own Stop is copied.
    let stopped = TransferEventTrb::from_trb(stopped)
        .with_completion_code(CompletionCode::StoppedShortPacket.into());
    linux.api().inner().hc().advance(500_000_000);
    linux
        .api()
        .inner()
        .hc()
        .inject_event(target, stopped.into_trb(), true);
    let shadowed = linux.api().inner();
    shadowed
        .layer()
        .tick(linux.api().memory(), linux.api().now(), Duties::TIMERS);
    linux.api_mut().wait(1_000_000);
    linux.poll();
    let completed: Vec<_> = linux.api().recording().events[&0]
        .iter()
        .filter_map(|event| event.view::<CommandCompletionEventTrb>())
        .filter(|event| [first, second].contains(&event.command_trb_pointer().iova()))
        .map(|event| {
            (
                event.command_trb_pointer().iova(),
                event.completion_code().known(),
            )
        })
        .collect();
    assert_eq!(
        completed,
        [
            (first, Some(CompletionCode::Success)),
            (second, Some(CompletionCode::Success))
        ]
    );
    clean(&linux);
}
