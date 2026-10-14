//! The interrupts the layer makes itself: the message the guest programmed,
//! written when the guest is due an interrupt the controller did not raise,
//! held back while a mask applies and written when it lifts.
//!
//! The controller's own interrupts, classified as they arrive, are checked
//! against the controller alone in [`transparency`](super::transparency).

use alloc::vec::Vec;
use core::sync::atomic::Ordering;

use super::{
    SimConfig, Width,
    driver::{DriverApi, MESSAGE},
    shadowed::Shadowed,
    signal::Signal,
};
use crate::{
    config::Signalling,
    controller::Census,
    interrupt::{Message, Route},
};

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
