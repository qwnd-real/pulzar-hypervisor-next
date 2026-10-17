//! The interrupts the layer makes itself: the message the guest programmed,
//! written when the guest is due an interrupt the controller did not raise,
//! held back while a mask applies and written when it lifts.
//!
//! The controller's own interrupts, classified as they arrive, are checked
//! against the controller alone in [`transparency`](super::transparency).

use alloc::{boxed::Box, sync::Arc, vec::Vec};
use core::sync::atomic::Ordering;

use super::{
    EventReader, Mmio, SimConfig, Width,
    bench::{EHB, IE},
    driver::{DriverApi, MESSAGE},
    drivers::linux::Linux,
    shadowed::{Processors, Shadowed},
    signal::Signal,
};
use crate::{
    backend::Registers,
    config::Signalling,
    controller::{Census, events::MADE},
    interrupt::{Message, Route, Routes},
    layout::{
        CompletionCode, HostControllerEventTrb, InterrupterModeration, InterrupterTarget,
        PortStatusChangeEventTrb, Trb, TrbView,
    },
    tick::Duties,
};

/// Nanoseconds in a millisecond.
const MS: u64 = 1_000_000;

/// The secondary interrupter exercised independently of the command ring.
const SECONDARY: u16 = 1;

/// Interrupter register offsets.
const IMOD: u64 = 4;
const ERSTSZ: u64 = 8;
const ERSTBA: u64 = 16;
const ERDP: u64 = 24;

/// Starts a secondary event ring on a running controller.
fn secondary(host: &mut Shadowed, trbs: u16) -> EventReader {
    let table = host.allocate(0x1000, 0x1000);
    let pages = host.allocate(0x1000, 0x1000);
    let reader = EventReader::new(host.memory(), table, pages, &[trbs]);
    let at = registers(host);
    host.write(at + ERSTSZ, Width::Dword, u64::from(reader.size()));
    host.write(at + ERDP, Width::Qword, reader.start().as_u64());
    host.write(at + ERSTBA, Width::Qword, reader.table().as_u64());
    host.write(at + IMOD, Width::Dword, 0);
    host.write(at, Width::Dword, u64::from(IE));
    program(host, SECONDARY);
    host.mask_entry(SECONDARY, false);
    reader
}

/// The secondary interrupter's runtime registers.
fn registers(host: &Shadowed) -> u64 {
    host.layout().runtime + 0x20 * (u64::from(SECONDARY) + 1)
}

/// Its hardware moderation register, before the layer substitutes its own.
fn hardware_moderation(host: &Shadowed) -> InterrupterModeration {
    host.layer()
        .registers()
        .imod(InterrupterTarget::new(SECONDARY).expect("an interrupter"))
        .expect("a moderation register")
}

/// Whether its hardware interrupt remains asserted.
fn hardware_busy(host: &Shadowed) -> bool {
    host.layer()
        .registers()
        .erdp(InterrupterTarget::new(SECONDARY).expect("an interrupter"))
        .expect("a dequeue register")
        .event_handler_busy()
}

/// An ordinary event the guest is to see.
fn event() -> Trb {
    PortStatusChangeEventTrb::typed()
        .with_port_id(1)
        .with_completion_code(CompletionCode::Success.into())
        .into_trb()
}

/// Changes the secondary message with the entry masked, as PCI requires.
fn route(host: &Shadowed, message: Message) {
    host.mask_entry(SECONDARY, true);
    let offset = u64::from(SECONDARY) * 16;
    let now = host.now();
    let _ = host
        .layer()
        .msix_write(offset, Width::Qword, message.address, now);
    let _ = host
        .layer()
        .msix_write(offset + 8, Width::Dword, u64::from(message.data), now);
    host.hc()
        .set_msix_entry(SECONDARY, message.address, message.data);
    host.mask_entry(SECONDARY, false);
}

/// The message of entry `index` as a driver programs it: processor `index`,
/// vector `0x50 + index`.
fn programmed(index: u16) -> (u64, u32) {
    (
        0xFEE0_0000 + u64::from(index) * 0x1000,
        0x50 + u32::from(index),
    )
}

/// Programs entry `index` of the table as a driver does: address, data, and
/// the mask left set.
fn program(host: &Shadowed, index: u16) {
    let (address, data) = programmed(index);
    let offset = u64::from(index) * 16;
    for (at, value) in [(0, address), (8, u64::from(data)), (12, 1)] {
        let _ = host
            .layer()
            .msix_write(offset + at, Width::Dword, value, host.hc().now());
    }
    host.hc().set_msix_entry(index, address, data);
}

/// What the guest was given since the last look, as messages.
fn messages(host: &mut Shadowed) -> Vec<(u16, u64, u32)> {
    host.interrupts()
        .into_iter()
        .filter_map(|delivery| match delivery.signal {
            Signal::Message {
                interrupter,
                address,
                data,
                ..
            } => Some((interrupter, address, data)),
            Signal::Pin { .. } => None,
        })
        .collect()
}

fn count(counter: &core::sync::atomic::AtomicU64) -> u64 {
    counter.load(Ordering::Relaxed)
}

fn census(host: &Shadowed) -> &Census {
    host.layer().census()
}

#[test]
fn the_guests_table_writes_make_the_routes() {
    let host = Shadowed::classified(&SimConfig::default());
    let routes = host.routes().expect("classified");
    let route = |interrupter, confirmed| Route {
        controller: 0,
        interrupter,
        confirmed,
    };
    // Entry 0 was programmed and unmasked; entry 1 is masked and empty.
    assert_eq!(routes.matching(0, 0x40).routes.as_slice(), [route(0, true)]);
    assert!(routes.matching(1, 0x40).routes.is_empty());
    // Programming an entry does not route it while it is masked; unmasking
    // does, to the processor it names.
    program(&host, 1);
    assert!(routes.matching(1, 0x51).routes.is_empty());
    host.mask_entry(1, false);
    assert_eq!(routes.matching(1, 0x51).routes.as_slice(), [route(1, true)]);
    assert!(routes.matching(0, 0x51).routes.is_empty());
    // Masking withdraws it again.
    host.mask_entry(1, true);
    assert!(routes.matching(1, 0x51).routes.is_empty());
    // A message that may land anywhere is a route nobody can vouch for.
    let _ = host.layer().msix_write(16, Width::Dword, 0xFEEF_F000, 0);
    host.mask_entry(1, false);
    assert_eq!(
        routes.matching(3, 0x51).routes.as_slice(),
        [route(1, false)]
    );
}

#[test]
fn a_message_the_mask_holds_back_is_written_once_when_it_lifts() {
    let mut host = Shadowed::classified(&SimConfig::default());
    program(&host, 1);
    let now = host.hc().now();
    host.layer().owe(1, now);
    assert!(messages(&mut host).is_empty());
    assert_eq!(count(&census(&host).held), 1);
    // The layer looks again while it waits.
    assert_eq!(host.layer().next_deadline(now), Some(now + 1_000_000));
    host.wait(3_000_000);
    assert!(messages(&mut host).is_empty());
    // Unmasking writes the message the guest programmed, once.
    host.mask_entry(1, false);
    let (address, data) = programmed(1);
    assert_eq!(messages(&mut host), [(1, address, data)]);
    host.wait(3_000_000);
    assert!(messages(&mut host).is_empty());
    assert_eq!(host.layer().next_deadline(host.hc().now()), None);
    // And with nothing masked, at once.
    host.layer().owe(1, host.hc().now());
    assert_eq!(messages(&mut host), [(1, address, data)]);
    assert_eq!(count(&census(&host).messages), 2);
}

#[test]
fn a_message_held_by_the_function_mask_is_written_when_the_layer_next_looks() {
    let mut host = Shadowed::classified(&SimConfig::default());
    host.mask_function(true);
    host.layer().owe(0, host.hc().now());
    assert!(messages(&mut host).is_empty());
    host.wait(5_000_000);
    assert!(messages(&mut host).is_empty());
    // Still masked, the next look is a poll away, not already past.
    let now = host.hc().now();
    assert!(host.layer().next_deadline(now).is_some_and(|due| due > now));
    host.mask_function(false);
    host.wait(2_000_000);
    assert_eq!(messages(&mut host), [(0, MESSAGE.0, MESSAGE.1)]);
    host.wait(5_000_000);
    assert!(messages(&mut host).is_empty());
}

#[test]
fn a_function_that_does_not_signal_by_msix_is_given_nothing_made() {
    let mut host = Shadowed::classified(&SimConfig::default());
    for signalling in [Signalling::Pin, Signalling::Msi] {
        host.signal_by(signalling);
        host.layer().owe(0, host.hc().now());
        assert!(messages(&mut host).is_empty());
    }
    assert_eq!(count(&census(&host).unsupported), 2);
    assert_eq!(count(&census(&host).held), 0);
    // Nothing waits for it to change back.
    host.signal_by(Signalling::MsiX);
    host.wait(5_000_000);
    assert!(messages(&mut host).is_empty());
}

#[test]
fn an_interrupter_the_table_does_not_have_is_given_nothing() {
    let mut host = Shadowed::classified(&SimConfig::default());
    host.layer().owe(9, host.hc().now());
    assert!(messages(&mut host).is_empty());
    assert_eq!(count(&census(&host).unsupported), 1);
}

#[test]
fn a_message_in_any_other_format_is_still_the_guests_to_write() {
    // The layer writes what the guest programmed and does not judge it: the
    // sink is where a message that places nobody is refused.
    let mut host = Shadowed::classified(&SimConfig::default());
    let _ = host
        .layer()
        .msix_write(16 + 8, Width::Dword, 0x0000_0151, 0);
    let _ = host.layer().msix_write(16, Width::Dword, 0xFEE0_0004, 0);
    host.mask_entry(1, false);
    host.layer().owe(1, host.hc().now());
    assert_eq!(messages(&mut host), [(1, 0xFEE0_0004, 0x151)]);
    assert_eq!(
        Message {
            address: 0xFEE0_0004,
            data: 0x151
        }
        .target(&super::shadowed::Processors)
        .map(|target| target.confirmed),
        Some(false)
    );
}

#[test]
fn a_full_deferred_queue_holds_hardware_busy_until_the_guest_makes_room() {
    let mut linux =
        Linux::new(Shadowed::scheduled(&SimConfig::default())).expect("a started controller");
    let host = linux.api_mut();
    let mut reader = secondary(host, 16);
    for _ in 0..20 + MADE {
        host.hc().inject_event(SECONDARY, event(), true);
    }
    host.wait(1);
    assert!(hardware_busy(host));
    assert_eq!(count(&census(host).full), 1);
    let _ = host.interrupts();
    let suppressed = host.suppressed();
    host.wait(20 * MS);
    assert!(hardware_busy(host));
    assert!(host.interrupts().is_empty());
    assert_eq!(host.suppressed(), suppressed);
    let read = reader.read(host.memory(), usize::MAX);
    assert_eq!(read.len(), 16);
    host.write(
        registers(host) + ERDP,
        Width::Qword,
        reader.dequeue().as_u64() + EHB,
    );
    assert!(!hardware_busy(host));
    assert!(!reader.read(host.memory(), usize::MAX).is_empty());
    assert_eq!(count(&census(host).fail_stops), 0);
    assert!(host.violations().is_empty(), "{:?}", host.violations());
}

#[test]
fn a_delayed_hardware_assertion_releases_an_empty_shadow_ring() {
    let mut linux =
        Linux::new(Shadowed::scheduled(&SimConfig::default())).expect("a started controller");
    let host = linux.api_mut();
    let mut reader = secondary(host, 16);
    host.hc().inject_event(SECONDARY, event(), true);
    host.wait(1);
    assert_eq!(reader.read(host.memory(), usize::MAX).len(), 1);
    host.write(
        registers(host) + ERDP,
        Width::Qword,
        reader.dequeue().as_u64() + EHB,
    );
    let _ = host.interrupts();
    let moved = count(&census(host).forwarded);
    let suppressed = host.suppressed();
    host.hc().inject_delayed_interrupt(SECONDARY);
    assert!(hardware_busy(host));
    host.wait(1);
    assert!(!hardware_busy(host));
    assert_eq!(count(&census(host).forwarded), moved);
    assert_eq!(host.suppressed(), suppressed + 1);
    assert!(host.interrupts().is_empty());
    host.hc().inject_event(SECONDARY, event(), true);
    host.wait(1);
    assert_eq!(reader.read(host.memory(), usize::MAX).len(), 1);
    assert_eq!(host.interrupts().len(), 1);
    assert!(!hardware_busy(host));
}

#[test]
fn deferred_queue_exhaustion_preserves_every_guest_event_in_order() {
    const BURST: u8 = 100;

    let mut linux =
        Linux::new(Shadowed::scheduled(&SimConfig::default())).expect("a started controller");
    let host = linux.api_mut();
    let mut reader = secondary(host, 16);
    for id in 1..=BURST {
        let event = PortStatusChangeEventTrb::typed()
            .with_port_id(id)
            .with_completion_code(CompletionCode::Success.into());
        host.hc().inject_event(SECONDARY, event.into_trb(), true);
    }
    host.wait(20 * MS);
    assert!(hardware_busy(host));
    assert_eq!(count(&census(host).fail_stops), 0);
    let mut seen = Vec::new();
    for _ in 0..BURST {
        seen.extend(
            reader
                .read(host.memory(), usize::MAX)
                .into_iter()
                .filter_map(|event| {
                    event
                        .view::<PortStatusChangeEventTrb>()
                        .map(|port| port.port_id())
                }),
        );
        host.write(
            registers(host) + ERDP,
            Width::Qword,
            reader.dequeue().as_u64() + EHB,
        );
        if seen.len() == usize::from(BURST) {
            break;
        }
        host.wait(MS);
    }
    assert_eq!(seen, (1..=BURST).collect::<Vec<_>>());
    assert!(!hardware_busy(host));
    assert_eq!(count(&census(host).fail_stops), 0);
    assert!(host.violations().is_empty(), "{:?}", host.violations());
}

#[test]
fn route_changes_preserve_the_hardware_moderation_window() {
    let mut linux =
        Linux::new(Shadowed::scheduled(&SimConfig::default())).expect("a started controller");
    let host = linux.api_mut();
    let _ = secondary(host, 16);
    let moderation = InterrupterModeration::new()
        .with_interrupt_moderation_interval(4000)
        .with_interrupt_moderation_counter(4000);
    host.write(
        registers(host) + IMOD,
        Width::Dword,
        u64::from(moderation.into_bits()),
    );
    assert_eq!(
        hardware_moderation(host).into_bits(),
        moderation.into_bits()
    );
    let (address, data) = programmed(SECONDARY);
    for message in [
        Message {
            address: address + 4,
            data,
        },
        Message {
            address,
            data: data + 0x100,
        },
        Message {
            address: 0xFEEF_F000,
            data,
        },
    ] {
        route(host, message);
        assert_eq!(
            hardware_moderation(host).into_bits(),
            moderation.into_bits()
        );
        route(host, Message { address, data });
        assert_eq!(
            hardware_moderation(host).into_bits(),
            moderation.into_bits()
        );
    }
}

#[test]
fn late_route_binding_preserves_the_remaining_counter() {
    for confirmed in [true, false] {
        let mut linux =
            Linux::new(Shadowed::new(&SimConfig::default())).expect("a started controller");
        let host = linux.api_mut();
        let _ = secondary(host, 16);
        if !confirmed {
            let (address, data) = programmed(SECONDARY);
            route(
                host,
                Message {
                    address: address + 4,
                    data,
                },
            );
        }
        let moderation = InterrupterModeration::new()
            .with_interrupt_moderation_interval(4000)
            .with_interrupt_moderation_counter(4000);
        host.write(
            registers(host) + IMOD,
            Width::Dword,
            u64::from(moderation.into_bits()),
        );
        host.wait(MS / 4);
        let before = hardware_moderation(host);
        assert_eq!(before.interrupt_moderation_counter(), 3000);
        host.layer()
            .bind_routes(Arc::new(Routes::new(Box::new(Processors))), 0);
        assert_eq!(hardware_moderation(host).into_bits(), before.into_bits());
    }
}

#[test]
fn changing_the_signalling_mechanism_preserves_hardware_moderation() {
    let mut linux =
        Linux::new(Shadowed::scheduled(&SimConfig::default())).expect("a started controller");
    let host = linux.api_mut();
    let _ = secondary(host, 16);
    let moderation = InterrupterModeration::new()
        .with_interrupt_moderation_interval(4000)
        .with_interrupt_moderation_counter(4000);
    host.write(
        registers(host) + IMOD,
        Width::Dword,
        u64::from(moderation.into_bits()),
    );
    for signalling in [Signalling::Pin, Signalling::Msi] {
        host.signal_by(signalling);
        host.layer()
            .tick(host.memory(), host.now(), Duties::WATCHDOG);
        assert_eq!(
            hardware_moderation(host).into_bits(),
            moderation.into_bits()
        );
        host.signal_by(Signalling::MsiX);
        host.layer()
            .tick(host.memory(), host.now(), Duties::WATCHDOG);
        assert_eq!(
            hardware_moderation(host).into_bits(),
            moderation.into_bits()
        );
    }
}

#[test]
fn masking_an_unconfirmed_route_preserves_a_hidden_interrupts_hardware_window() {
    let mut linux =
        Linux::new(Shadowed::scheduled(&SimConfig::default())).expect("a started controller");
    let host = linux.api_mut();
    let _ = secondary(host, 16);
    let (address, data) = programmed(SECONDARY);
    route(
        host,
        Message {
            address: address + 4,
            data,
        },
    );
    host.write(registers(host) + IMOD, Width::Dword, 4000);
    let hidden = HostControllerEventTrb::typed()
        .with_completion_code(CompletionCode::EventRingFullError.into())
        .into_trb();
    let now = host.now();
    host.hc().inject_event(SECONDARY, hidden, true);
    host.wait(1);
    assert_eq!(host.interrupts().len(), 1);
    let before = hardware_moderation(host);
    assert!(before.interrupt_moderation_counter() > 0);
    host.mask_entry(SECONDARY, true);
    host.mask_entry(SECONDARY, false);
    assert_eq!(hardware_moderation(host).into_bits(), before.into_bits());
    host.hc().inject_event(SECONDARY, hidden, true);
    host.wait(MS - 2);
    assert!(host.interrupts().is_empty());
    host.wait(1);
    let delivered = host.interrupts();
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].at, now + MS);
}

#[test]
fn unconfirmed_hardware_arrivals_observe_the_virtual_delivery_window() {
    let mut linux =
        Linux::new(Shadowed::scheduled(&SimConfig::default())).expect("a started controller");
    let host = linux.api_mut();
    let mut reader = secondary(host, 16);
    let (address, data) = programmed(SECONDARY);
    route(
        host,
        Message {
            address: address + 4,
            data,
        },
    );
    host.write(registers(host) + IMOD, Width::Dword, 4000);
    // Hardware's counter can outlast the guest's after a hidden event. A
    // sweep delivers the guest interrupt first and loads the shared window.
    let delayed = InterrupterModeration::new()
        .with_interrupt_moderation_interval(4000)
        .with_interrupt_moderation_counter(8000);
    host.hc().write(
        registers(host) + IMOD,
        Width::Dword,
        u64::from(delayed.into_bits()),
    );
    host.hc().inject_event(SECONDARY, event(), true);
    let now = host.now();
    host.layer().tick(host.memory(), now, Duties::SWEEP);
    assert_eq!(host.interrupts().len(), 1);
    assert_eq!(
        hardware_moderation(host).interrupt_moderation_counter(),
        4000
    );
    assert_eq!(reader.read(host.memory(), usize::MAX).len(), 1);
    host.write(
        registers(host) + ERDP,
        Width::Qword,
        reader.dequeue().as_u64() + EHB,
    );
    host.hc().inject_event(SECONDARY, event(), true);
    host.wait(MS - 1);
    assert!(host.interrupts().is_empty());
    host.wait(1);
    let delivered = host.interrupts();
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].at, now + MS);
    assert_eq!(reader.read(host.memory(), usize::MAX).len(), 1);
}

#[test]
fn a_confirmed_moderated_event_is_delivered_by_the_scheduled_deadline() {
    let mut linux =
        Linux::new(Shadowed::scheduled(&SimConfig::default())).expect("a started controller");
    let host = linux.api_mut();
    let mut reader = secondary(host, 16);
    let moderation = InterrupterModeration::new()
        .with_interrupt_moderation_interval(4000)
        .with_interrupt_moderation_counter(4000);
    host.write(
        registers(host) + IMOD,
        Width::Dword,
        u64::from(moderation.into_bits()),
    );
    let now = host.now();
    host.hc().inject_event(SECONDARY, event(), true);
    // The event reaches the guest before hardware can interrupt, making
    // the virtual deadline responsible for the guest's notification.
    host.layer().tick(host.memory(), now, Duties::SWEEP);
    host.wait(MS - 1);
    assert!(host.interrupts().is_empty());
    assert_eq!(reader.read(host.memory(), usize::MAX).len(), 1);
    host.wait(1);
    let delivered = host.interrupts();
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].at, now + MS);
}

#[test]
fn a_shared_confirmed_vector_preserves_the_moderation_window() {
    let mut linux =
        Linux::new(Shadowed::scheduled(&SimConfig::default())).expect("a started controller");
    let host = linux.api_mut();
    let mut reader = secondary(host, 16);
    // The idle primary matches the arrival without asserting an interrupt,
    // so the classifier must forward this shared vector.
    route(
        host,
        Message {
            address: MESSAGE.0,
            data: MESSAGE.1,
        },
    );
    let moderation = InterrupterModeration::new()
        .with_interrupt_moderation_interval(4000)
        .with_interrupt_moderation_counter(4000);
    host.write(
        registers(host) + IMOD,
        Width::Dword,
        u64::from(moderation.into_bits()),
    );
    let now = host.now();
    host.hc().inject_event(SECONDARY, event(), true);
    host.wait(MS - 1);
    assert!(host.interrupts().is_empty());
    host.wait(1);
    let delivered = host.interrupts();
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].at, now + MS);
    assert_eq!(reader.read(host.memory(), usize::MAX).len(), 1);
}

#[test]
fn a_delayed_arrival_sets_one_window_from_the_guests_interrupt() {
    let mut linux =
        Linux::new(Shadowed::scheduled(&SimConfig::default())).expect("a started controller");
    let host = linux.api_mut();
    let mut reader = secondary(host, 16);
    host.write(registers(host) + IMOD, Width::Dword, 4000);
    host.hc().inject_event(SECONDARY, event(), true);
    // Hardware asserted before another processor finally classifies it.
    host.hc().advance(MS / 4);
    host.wait(1);
    assert_eq!(host.interrupts().len(), 1);
    assert_eq!(reader.read(host.memory(), usize::MAX).len(), 1);
    let first = host.now();
    host.write(
        registers(host) + ERDP,
        Width::Qword,
        reader.dequeue().as_u64() + EHB,
    );
    host.hc().inject_event(SECONDARY, event(), true);
    host.wait(MS - 1);
    assert!(host.interrupts().is_empty());
    host.wait(1);
    let delivered = host.interrupts();
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].at, first + MS);
    assert_eq!(reader.read(host.memory(), usize::MAX).len(), 1);
}

#[test]
fn a_stalled_guest_ring_deasserts_the_pin_while_hardware_stays_busy() {
    let mut linux = Linux::new(Shadowed::new(&SimConfig::default())).expect("a started controller");
    let host = linux.api_mut();
    host.signal_by(Signalling::Pin);
    host.hc().use_pin();
    host.layer()
        .tick(host.memory(), host.now(), Duties::WATCHDOG);
    let primary = InterrupterTarget::default();
    let imod = host.layout().runtime + 0x20 + IMOD;
    host.write(imod, Width::Dword, 0);
    let _ = host.hc().take_deliveries();
    // The primary guest ring holds 256 entries. The extra events remain
    // behind its full-ring notification and must not keep the pin asserted.
    for _ in 0..300 {
        host.hc().inject_event(0, event(), true);
    }
    for _ in 0..4 {
        host.layer().tick(host.memory(), host.now(), Duties::SWEEP);
    }
    assert_eq!(count(&census(host).full), 1);
    assert!(
        host.layer()
            .registers()
            .erdp(primary)
            .unwrap()
            .event_handler_busy()
    );
    assert!(
        !host
            .layer()
            .registers()
            .iman(primary)
            .unwrap()
            .interrupt_pending()
    );
    let pin = host.hc().take_deliveries();
    assert!(
        pin.iter()
            .any(|delivery| delivery.signal == Signal::Pin { asserted: true })
    );
    assert_eq!(
        pin.last().map(|delivery| delivery.signal),
        Some(Signal::Pin { asserted: false })
    );
    host.hc().advance(20 * MS);
    host.layer().tick(host.memory(), host.now(), Duties::SWEEP);
    assert!(host.hc().take_deliveries().is_empty());
    assert!(
        host.layer()
            .registers()
            .erdp(primary)
            .unwrap()
            .event_handler_busy()
    );
    assert_eq!(count(&census(host).fail_stops), 0);
}
