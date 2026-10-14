//! The report of the layer that speaks for the USB mice: how many mice there
//! are, how many take events, and what became of the events injected.

use hypercall::{INJECT_STATUSES, InjectStatus, XhciDump, XhciPresent};

use super::{heading, row, section};

/// Prints the whole of a mouse-layer dump.
pub(super) fn report(dump: &XhciDump) {
    println!();
    heading("pulzar xhci dump", &dump.header);
    section(
        dump.header.present.contains(XhciPresent::LAYER),
        "the usb mice",
        || {
            row("capacity", &dump.capacity.to_string());
            row("mice", &dump.mice.to_string());
            row("carried by an endpoint", &dump.attached.to_string());
            row("taking events", &dump.injectable.to_string());
            for (status, count) in InjectStatus::ALL
                .into_iter()
                .zip(dump.injected.iter().take(INJECT_STATUSES))
            {
                row(status.name(), &count.to_string());
            }
        },
    );
}
