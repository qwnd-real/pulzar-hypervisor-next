//! The report of the layer that speaks for the USB mice: what became of each
//! controller found and what it counted, how many mice there are, how many
//! take events, and what became of the events injected.

use hypercall::{
    COUNTER_NAMES, ControllerPhase, INJECT_STATUSES, InjectStatus, JournalEntry, JournalKind,
    MAX_CONTROLLERS, Takeover, TakeoverStage, XhciDump, XhciPresent,
};

use super::{heading, row, section};

/// A journal note as a line of text.
fn describe(note: &JournalEntry) -> String {
    let (a, value) = (note.a, note.value);
    match JournalKind::from_number(note.kind) {
        Some(JournalKind::Write) => format!("guest wrote {} = {value:#x}", register(a)),
        Some(JournalKind::Command) => {
            format!("command copied: {} parameter {value:#x}", trb(a))
        }
        Some(JournalKind::Event) => format!(
            "event to the guest: {}, code {}, parameter {value:#x}",
            trb(a / 256),
            a % 256
        ),
        Some(JournalKind::Arrival) => format!(
            "interrupt of interrupter {a} arrived: {}{}{}",
            if value & 1 == 1 {
                "guest owed it"
            } else {
                "not owed"
            },
            if value & 2 == 2 {
                ", controller busy"
            } else {
                ""
            },
            if value & 4 == 4 { "" } else { ", not shadowed" },
        ),
        Some(JournalKind::Message) => format!(
            "interrupter {a}'s message: {}",
            match value {
                1 => "written",
                2 => "held by a mask",
                _ => "function does not signal by MSI-X",
            }
        ),
        Some(JournalKind::Config) => {
            let change = [
                "unchanged",
                "signalling",
                "registers moved",
                "bus mastering lost",
                "power lost",
            ]
            .get(a as usize)
            .copied()
            .unwrap_or("?");
            format!("configuration space: {change}, BAR0 at {value:#x}")
        }
        Some(JournalKind::FailStop) => format!("controller stopped by the layer (line {a})"),
        Some(JournalKind::Reset) => "guest reset the controller".to_owned(),
        None => format!("kind {} a {a} value {value:#x}", note.kind),
    }
}

/// A register a journal note names.
fn register(code: u32) -> String {
    if code >= 0x100_0000 {
        return format!("doorbell {}", code - 0x100_0000);
    }
    if code >= 16 {
        let name = ["IMAN", "IMOD", "ERSTSZ", "ERSTBA", "ERDP"]
            .get((code % 256 - 16) as usize)
            .copied()
            .unwrap_or("?");
        return format!("{name}[{}]", code / 256);
    }
    ["?", "USBCMD", "USBSTS", "CRCR", "DCBAAP", "CONFIG"]
        .get(code as usize)
        .copied()
        .unwrap_or("?")
        .to_owned()
}

/// A TRB type by its number.
fn trb(number: u32) -> String {
    let name = match number {
        1 => "Normal",
        9 => "Enable Slot",
        10 => "Disable Slot",
        11 => "Address Device",
        12 => "Configure Endpoint",
        13 => "Evaluate Context",
        14 => "Reset Endpoint",
        15 => "Stop Endpoint",
        16 => "Set TR Dequeue Pointer",
        17 => "Reset Device",
        23 => "No Op Command",
        32 => "Transfer Event",
        33 => "Command Completion Event",
        34 => "Port Status Change Event",
        37 => "Host Controller Event",
        _ => return format!("type {number}"),
    };
    name.to_owned()
}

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
                if !controller.journal().is_empty() {
                    println!("  last things that happened, oldest first (ms since start):");
                }
                for note in controller.journal() {
                    println!(
                        "    {:>6}.{:03}  {}",
                        note.at / 1_000_000,
                        note.at / 1000 % 1000,
                        describe(note)
                    );
                }
            },
        );
    }
}
