//! The report of the layer that speaks for the USB mice: what became of each
//! controller found and what it counted, how many mice there are, how many
//! take events, and what became of the events injected.

use hypercall::{
    COUNTER_NAMES, ControllerPhase, INJECT_STATUSES, InjectStatus, MAX_CONTROLLERS, Takeover,
    TakeoverStage, XhciDump, XhciPresent,
};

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
    let found =
        usize::try_from(dump.found).map_or(MAX_CONTROLLERS, |found| found.min(MAX_CONTROLLERS));
    for controller in &dump.controllers[..found] {
        let function = controller.function;
        let name = format!(
            "controller at {:04x}:{:02x}:{:02x}.{} ({:04x}:{:04x})",
            function >> 16,
            function >> 8 & 0xFF,
            function >> 3 & 0x1F,
            function & 0x7,
            controller.vendor,
            controller.device
        );
        section(
            dump.header.present.contains(XhciPresent::LAYER),
            &name,
            || {
                if controller.takeover == Takeover::Left as u32 {
                    let stage = TakeoverStage::ALL
                        .into_iter()
                        .find(|stage| *stage as u32 == controller.stage)
                        .map_or("?", TakeoverStage::name);
                    row("left to the guest at", stage);
                    row("because", controller.reason());
                    return;
                }
                row("taken over as", &controller.number.to_string());
                row(
                    "phase",
                    ControllerPhase::from_number(controller.phase)
                        .map_or("?", ControllerPhase::name),
                );
                for (name, count) in COUNTER_NAMES.into_iter().zip(controller.counters) {
                    row(name, &count.to_string());
                }
            },
        );
    }
}
