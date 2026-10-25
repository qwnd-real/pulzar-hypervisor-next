//! What the hypercalls for the USB mice read and change, in the image that has
//! the layer that speaks for them.
//!
//! In an image without it, nothing is listed, nothing takes an event, and every
//! answer says none of its sections is present.

use hypercall::{EventFlags, InjectEvent, InjectStatus, XhciDump, XhciList, XhciPresent};

/// Which sections of an answer the image can fill.
#[cfg(feature = "xhci")]
pub(crate) const PRESENT: XhciPresent = XhciPresent::LAYER;

/// Which sections of an answer the image can fill.
#[cfg(not(feature = "xhci"))]
pub(crate) const PRESENT: XhciPresent = XhciPresent::empty();

#[cfg(not(feature = "xhci"))]
pub(crate) use absent::{report, tally};
#[cfg(feature = "xhci")]
pub(crate) use layer::{report, tally};

/// Injects `event`, and answers with what became of it and into how many mice
/// it was queued.
///
/// An event that asks for something this interface does not define is refused
/// before any mouse is looked at.
pub(crate) fn inject(event: &InjectEvent) -> (InjectStatus, u32) {
    if EventFlags::from_bits(event.flags.bits()).is_none() || event.reserved != 0 {
        return (InjectStatus::BadEvent, 0);
    }
    apply(event)
}

#[cfg(not(feature = "xhci"))]
use absent::apply;
#[cfg(feature = "xhci")]
use layer::apply;

/// The answer to an image without the layer: the sections it would fill stay
/// absent.
#[cfg(not(feature = "xhci"))]
mod absent {
    use super::{InjectEvent, InjectStatus, XhciDump, XhciList, XhciPresent};

    /// Lists nothing.
    pub(crate) fn report(_list: &mut XhciList) -> XhciPresent {
        XhciPresent::empty()
    }

    /// Counts nothing.
    pub(crate) fn tally(_dump: &mut XhciDump) -> XhciPresent {
        XhciPresent::empty()
    }

    /// Injects nothing: no mouse has any place.
    pub(crate) fn apply(_event: &InjectEvent) -> (InjectStatus, u32) {
        (InjectStatus::UnknownTarget, 0)
    }
}

/// The answer to an image with the layer, read out of its registry.
#[cfg(feature = "xhci")]
mod layer {
    use core::sync::atomic::{AtomicU64, Ordering};

    use hypercall::{
        AXES, AxisExtent, CONTROLLER_COUNTERS, ControllerDump, ControllerPhase, ControllerRecord,
        DeviceFlags, DeviceRecord, EndpointRecord, Fraction, Handling, HidProtocol,
        INJECT_STATUSES, InterfaceRecord, JOURNAL_ENTRIES, JournalEntry, ListFlags,
        MAX_CONTROLLERS, MouseFlags, MouseRecord, REASON_BYTES, Signalling, Takeover,
        TakeoverStage, UNKNOWN_STATE,
    };
    use usb::{
        Protocol, TransferType,
        hid::{Axis, Buttons, Motion},
    };
    use xhci::{
        controller::{
            Census, Phase,
            describe::{self, Item},
            journal,
        },
        machine::{self, Outcome, Stage},
        mouse::{
            api::{Description, Status},
            registry::{self, TARGETS},
            target::Injection,
        },
    };

    use super::{EventFlags, InjectEvent, InjectStatus, XhciDump, XhciList, XhciPresent};

    /// How many events have been injected with each status, on every processor.
    ///
    /// The machine's rather than a processor's, like the count of hypercalls: a
    /// relaxed addition per event is nothing beside the lock the event takes.
    static INJECTED: [AtomicU64; INJECT_STATUSES] = [const { AtomicU64::new(0) }; INJECT_STATUSES];

    // The report descriptor's axes are the record's.
    const _: () = assert!(Axis::ALL.len() == AXES);

    // The controller's journal is the dump's.
    const _: () = assert!(JOURNAL_ENTRIES == journal::JOURNAL);

    // The registry's places are the list's records.
    const _: () = assert!(TARGETS == hypercall::MAX_TARGETS);

    /// Lists the controllers, what is on them and the mice in `list`, which
    /// the caller has zeroed.
    pub(crate) fn report(list: &mut XhciList) -> XhciPresent {
        controllers(list);
        let (mut from, mut count) = (0, 0);
        while let Some((description, next)) = registry::shared().describe(from) {
            from = next;
            let Some(slot) = list.mice.get_mut(count) else {
                break;
            };
            *slot = record(&description);
            count += 1;
        }
        list.count = u32::try_from(count).unwrap_or(u32::MAX);
        XhciPresent::LAYER
    }

    /// Lists the controllers taken over and what is on them in `list`.
    fn controllers(list: &mut XhciList) {
        let mut truncated = false;
        let mut counts = [0_usize; 4];
        for adopted in machine::controllers() {
            let controller = adopted.controller();
            let number = u32::from(adopted.number());
            let summary = controller.summary();
            let function = machine::records()
                .iter()
                .find(|record| record.outcome == Outcome::Taken(adopted.number()))
                .map(|record| record.function);
            if let Some(slot) = list.controllers.get_mut(counts[0]) {
                *slot = ControllerRecord {
                    number,
                    function: function.map_or(0, |function| encoded(function.address())),
                    vendor: function.map_or(0, |function| u32::from(function.vendor())),
                    device: function.map_or(0, |function| u32::from(function.device())),
                    phase: phase(summary.phase) as u32,
                    signalling: Signalling::MsiX as u32,
                    ports: u32::from(summary.ports),
                    slots: u32::from(summary.slots),
                    slots_in_use: u32::from(summary.slots_in_use),
                    interrupters: u32::from(summary.interrupters),
                    shadowed: u32::from(summary.shadowed),
                    emulated: u32::from(summary.emulated),
                };
                counts[0] += 1;
            }
            controller.describe(|item| {
                let placed = match item {
                    Item::Device(device) => list.devices.get_mut(counts[1]).map(|slot| {
                        *slot = device_record(number, &device);
                        counts[1] += 1;
                    }),
                    Item::Interface(interface) => list.interfaces.get_mut(counts[2]).map(|slot| {
                        *slot = InterfaceRecord {
                            controller: number,
                            slot: u32::from(interface.slot),
                            number: u32::from(interface.number),
                            alternate: u32::from(interface.alternate),
                            class: class(interface.class),
                            protocol: match interface.protocol {
                                None => HidProtocol::Unset,
                                Some(Protocol::Boot) => HidProtocol::Boot,
                                Some(Protocol::Report) => HidProtocol::Report,
                            } as u32,
                            endpoints: u32::from(interface.endpoints),
                            reserved: 0,
                        };
                        counts[2] += 1;
                    }),
                    Item::Endpoint(endpoint) => list.endpoints.get_mut(counts[3]).map(|slot| {
                        *slot = endpoint_record(number, &endpoint);
                        counts[3] += 1;
                    }),
                };
                truncated |= placed.is_none();
            });
        }
        let count = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
        list.controller_count = count(counts[0]);
        list.device_count = count(counts[1]);
        list.interface_count = count(counts[2]);
        list.endpoint_count = count(counts[3]);
        list.flags.set(ListFlags::TRUNCATED, truncated);
    }

    /// A PCI function's address as the records carry it.
    fn encoded(address: pci::Address) -> u32 {
        u32::from(address.segment().get()) << 16
            | u32::from(address.bus().get()) << 8
            | u32::from(address.device()) << 3
            | u32::from(address.function())
    }

    /// A class, subclass and protocol as the records carry them.
    fn class([class, sub, protocol]: [u8; 3]) -> u32 {
        u32::from(class) << 16 | u32::from(sub) << 8 | u32::from(protocol)
    }

    /// A controller's phase as the records number it.
    const fn phase(phase: Phase) -> ControllerPhase {
        match phase {
            Phase::Attached => ControllerPhase::Attached,
            Phase::Configuring => ControllerPhase::Configuring,
            Phase::Running => ControllerPhase::Running,
            Phase::Halting => ControllerPhase::Halting,
            Phase::Halted => ControllerPhase::Halted,
            Phase::Resetting => ControllerPhase::Resetting,
            Phase::FailStopped => ControllerPhase::FailStopped,
            Phase::Legacy => ControllerPhase::Legacy,
        }
    }

    /// A device of controller `number` as the list carries it.
    fn device_record(number: u32, device: &describe::Device<'_>) -> DeviceRecord {
        let mut flags = DeviceFlags::empty();
        flags.set(DeviceFlags::DESCRIBED, device.vendor.is_some());
        flags.set(DeviceFlags::CONFIGURED, device.configuration.is_some());
        let mut record = DeviceRecord {
            controller: number,
            slot: u32::from(device.slot),
            port: u32::from(device.port),
            speed: u32::from(device.speed),
            vendor: device.vendor.map_or(0, u32::from),
            product: u32::from(device.product),
            class: class(device.class),
            configuration: device.configuration.map_or(0, u32::from),
            interfaces: u32::from(device.interfaces),
            flags,
            product_index: u32::from(device.product_index),
            serial_index: u32::from(device.serial_index),
            ..DeviceRecord::ZERO
        };
        // USB bounds this name to 126 UTF-16 code units; the ABI has room
        // for their UTF-8 encoding, including replacement characters.
        if let Some(into) = record.product_name.get_mut(..device.product_name.len()) {
            into.copy_from_slice(device.product_name.as_bytes());
            record.product_name_length = u32::try_from(into.len()).unwrap_or(0);
        }
        record
    }

    #[test]
    fn a_device_record_carries_the_product_text_and_string_indices() {
        let device = describe::Device {
            slot: 1,
            port: 2,
            speed: 3,
            vendor: Some(0x1532),
            product: 1,
            product_index: 2,
            serial_index: 3,
            product_name: "Razer Viper V3 Pro",
            class: [0; 3],
            configuration: Some(1),
            interfaces: 1,
        };
        let record = device_record(4, &device);
        assert_eq!(record.product_name(), device.product_name);
        assert_eq!((record.product_index, record.serial_index), (2, 3));
        assert_eq!(record.controller, 4);
    }

    /// An endpoint of controller `number` as the list carries it.
    fn endpoint_record(number: u32, endpoint: &describe::Endpoint) -> EndpointRecord {
        EndpointRecord {
            controller: number,
            slot: u32::from(endpoint.slot),
            interface: u32::from(endpoint.interface),
            address: u32::from(endpoint.address),
            dci: u32::from(endpoint.dci),
            kind: match endpoint.kind {
                TransferType::Control => 0,
                TransferType::Isochronous => 1,
                TransferType::Bulk => 2,
                TransferType::Interrupt => 3,
            },
            interval: u32::from(endpoint.interval),
            max_packet: u32::from(endpoint.max_packet),
            state: endpoint
                .state
                .map_or(UNKNOWN_STATE, |state| u32::from(state.into_bits())),
            handling: match endpoint.handling {
                describe::Handling::Guest => Handling::Guest,
                describe::Handling::Taking => Handling::Taking,
                describe::Handling::Refused => Handling::Refused,
                describe::Handling::Emulated => Handling::Emulated,
            } as u32,
        }
    }

    /// A controller's counters, in the order the dump carries them.
    fn counters(census: &Census) -> [u64; CONTROLLER_COUNTERS] {
        let read = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        // Retired PCI counters keep their ABI positions, always zero.
        [
            read(&census.commands),
            read(&census.forwarded),
            read(&census.hidden),
            read(&census.full),
            read(&census.ignored),
            read(&census.unobserved),
            read(&census.deferred),
            read(&census.timeouts),
            0,
            read(&census.fail_stops),
            0,
            0,
            0,
            read(&census.legacy),
            read(&census.messages),
            read(&census.held),
            read(&census.unsupported),
        ]
    }

    #[test]
    fn controller_counters_preserve_the_retired_pci_slots() {
        let census = Census::default();
        for (counter, value) in [
            (&census.commands, 1),
            (&census.forwarded, 2),
            (&census.hidden, 3),
            (&census.full, 4),
            (&census.ignored, 5),
            (&census.unobserved, 6),
            (&census.deferred, 7),
            (&census.timeouts, 8),
            (&census.fail_stops, 10),
            (&census.legacy, 14),
            (&census.messages, 15),
            (&census.held, 16),
            (&census.unsupported, 17),
        ] {
            counter.store(value, Ordering::Relaxed);
        }
        assert_eq!(
            counters(&census),
            [1, 2, 3, 4, 5, 6, 7, 8, 0, 10, 0, 0, 0, 14, 15, 16, 17]
        );
    }

    /// The step of a takeover as the dump numbers it.
    const fn stage(stage: Stage) -> TakeoverStage {
        match stage {
            Stage::Registers => TakeoverStage::Registers,
            Stage::Size => TakeoverStage::Size,
            Stage::Map => TakeoverStage::Map,
            Stage::Arena => TakeoverStage::Arena,
            Stage::Halt => TakeoverStage::Halt,
            Stage::Interpose => TakeoverStage::Interpose,
        }
    }

    /// Puts what became of each controller found in `dump`.
    fn found(dump: &mut XhciDump) {
        let records = machine::records();
        dump.found = u32::try_from(records.len().min(MAX_CONTROLLERS)).unwrap_or(u32::MAX);
        for (slot, record) in dump.controllers.iter_mut().zip(records) {
            let function = record.function;
            *slot = ControllerDump {
                function: encoded(function.address()),
                vendor: u32::from(function.vendor()),
                device: u32::from(function.device()),
                ..ControllerDump::ZERO
            };
            match &record.outcome {
                Outcome::Taken(number) => {
                    slot.takeover = Takeover::Taken as u32;
                    slot.number = u32::from(*number);
                    if let Some(adopted) = machine::controllers()
                        .iter()
                        .find(|adopted| adopted.number() == *number)
                    {
                        let controller = adopted.controller();
                        slot.phase = phase(controller.phase()) as u32;
                        slot.counters = counters(controller.census());
                        let journal = controller.journal();
                        slot.journal_count = u32::try_from(journal.len()).unwrap_or(u32::MAX);
                        for (note, entry) in slot.journal.iter_mut().zip(&journal) {
                            *note = JournalEntry {
                                at: entry.at,
                                kind: entry.kind,
                                a: entry.a,
                                value: entry.value,
                            };
                        }
                    }
                }
                Outcome::Left {
                    stage: failed,
                    reason,
                } => {
                    slot.takeover = Takeover::Left as u32;
                    slot.stage = stage(*failed) as u32;
                    let bytes = reason.as_bytes();
                    let length = bytes.len().min(REASON_BYTES);
                    slot.reason[..length].copy_from_slice(&bytes[..length]);
                }
            }
        }
    }

    /// Fills `dump`, which the caller has zeroed.
    pub(crate) fn tally(dump: &mut XhciDump) -> XhciPresent {
        found(dump);
        dump.capacity = u32::try_from(TARGETS).unwrap_or(u32::MAX);
        let (mut from, mut mice, mut attached, mut injectable) = (0, 0, 0, 0);
        while let Some((description, next)) = registry::shared().describe(from) {
            from = next;
            mice += 1;
            attached += u32::from(description.attached);
            injectable += u32::from(description.injectable);
        }
        (dump.mice, dump.attached, dump.injectable) = (mice, attached, injectable);
        for (count, injected) in dump.injected.iter_mut().zip(&INJECTED) {
            *count = injected.load(Ordering::Relaxed);
        }
        XhciPresent::LAYER
    }

    /// Injects `event`, whose flags are all defined, and answers with what
    /// became of it and into how many mice it was queued.
    pub(crate) fn apply(event: &InjectEvent) -> (InjectStatus, u32) {
        let flags = event.flags;
        let injection = Injection {
            motion: Motion {
                x: i64::from(event.dx),
                y: i64::from(event.dy),
                z: 0,
                wheel: i64::from(event.wheel),
                pan: i64::from(event.hwheel),
            },
            press: Buttons::from_bits_retain(event.buttons_set),
            release: if flags.contains(EventFlags::RELEASE_ALL) {
                Buttons::all()
            } else {
                Buttons::from_bits_retain(event.buttons_clear)
            },
            raw: flags.contains(EventFlags::RAW_COUNTS),
        };
        let registry = registry::shared();
        let (status, queued) = if flags.contains(EventFlags::ALL_TARGETS) {
            match registry.inject_all(&injection) {
                0 => (InjectStatus::NotAttached, 0),
                queued => (InjectStatus::Queued, queued),
            }
        } else {
            match u16::try_from(event.place) {
                Ok(place) => {
                    let status = status(registry.inject(place, event.generation, &injection));
                    (status, usize::from(status == InjectStatus::Queued))
                }
                Err(_) => (InjectStatus::BadEvent, 0),
            }
        };
        if let Some(injected) = INJECTED.get(usize::from(status.byte())) {
            injected.fetch_add(1, Ordering::Relaxed);
        }
        // A mouse given something to report is served by the tick, which is
        // armed only for work it was told of.
        if queued != 0 {
            xhci::machine::activity();
        }
        (status, u32::try_from(queued).unwrap_or(u32::MAX))
    }

    /// What became of an event, as the interface says it.
    fn status(status: Status) -> InjectStatus {
        match status {
            Status::Queued => InjectStatus::Queued,
            Status::StaleGeneration => InjectStatus::StaleGeneration,
            Status::UnknownTarget => InjectStatus::UnknownTarget,
            Status::QueueFull => InjectStatus::QueueFull,
            Status::NotAttached => InjectStatus::NotAttached,
            Status::NotInjectable => InjectStatus::NotInjectable,
        }
    }

    /// A mouse as the list carries it.
    fn record(description: &Description) -> MouseRecord {
        let mut flags = MouseFlags::empty();
        flags.set(MouseFlags::ATTACHED, description.attached);
        flags.set(
            MouseFlags::REPORT_PROTOCOL,
            description.protocol == Protocol::Report,
        );
        flags.set(MouseFlags::REPORT_ID, description.report_id.is_some());
        flags.set(MouseFlags::INJECTABLE, description.injectable);
        let mut axes = [AxisExtent { min: 0, max: 0 }; AXES];
        let mut axes_present = 0;
        for (index, extent) in description.axes.iter().enumerate() {
            if let (Some(extent), Some(slot)) = (extent, axes.get_mut(index)) {
                *slot = AxisExtent {
                    min: extent.min,
                    max: extent.max,
                };
                axes_present |= 1 << index;
            }
        }
        MouseRecord {
            place: u32::from(description.id.index),
            generation: description.id.generation,
            controller: u32::from(description.owner.controller),
            slot: u32::from(description.owner.slot),
            interface: u32::from(description.owner.interface),
            flags,
            report_id: u32::from(description.report_id.unwrap_or_default()),
            buttons: description.buttons.bits(),
            axes_present,
            reserved: 0,
            axes,
            multipliers: description.multipliers.map(|multiplier| Fraction {
                numerator: multiplier.numerator(),
                denominator: multiplier.denominator(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    //! What an event is refused for before any mouse is looked at. The mice
    //! themselves are behind locks that disable interrupts, which a host test
    //! cannot take; the registry's own tests cover what becomes of an event
    //! that gets that far.

    use hypercall::{EventFlags, InjectEvent, InjectStatus};

    use super::inject;

    #[test]
    fn an_event_that_asks_for_something_undefined_is_refused() {
        for undefined in [
            InjectEvent {
                flags: EventFlags::from_bits_retain(1 << 31),
                ..InjectEvent::zeroed()
            },
            InjectEvent {
                reserved: 1,
                ..InjectEvent::zeroed()
            },
            InjectEvent {
                flags: EventFlags::ALL_TARGETS | EventFlags::from_bits_retain(1 << 8),
                ..InjectEvent::zeroed()
            },
        ] {
            assert_eq!(inject(&undefined), (InjectStatus::BadEvent, 0));
        }
    }

    #[cfg(feature = "xhci")]
    #[test]
    fn a_place_no_mouse_could_have_is_refused() {
        let event = InjectEvent {
            place: u32::from(u16::MAX) + 1,
            ..InjectEvent::zeroed()
        };
        assert_eq!(inject(&event), (InjectStatus::BadEvent, 0));
    }

    #[cfg(feature = "xhci")]
    #[test]
    fn an_event_reaches_a_mouse_the_registry_holds_and_the_list_names_it() {
        use hypercall::{InjectStatus, XhciList, XhciPresent};
        use usb::hid::{FieldPlan, ReportDescriptor, corpus::C32_TWO_MULTIPLIERS};
        use xhci::mouse::{
            registry,
            target::{MouseTarget, Owner},
        };

        use super::report;

        let mut descriptor = ReportDescriptor::new();
        descriptor.parse(C32_TWO_MULTIPLIERS).expect("a mouse");
        let mouse = descriptor.mice().next().expect("a mouse");
        let plan = FieldPlan::new(&descriptor, mouse).expect("a plan");
        let owner = Owner {
            controller: 2,
            slot: 3,
            interface: 0,
        };
        let registry = registry::shared();
        let id = registry
            .create(|id| MouseTarget::new(id, owner, Some(plan), true))
            .expect("a free place");
        let event = InjectEvent {
            place: u32::from(id.index),
            generation: id.generation,
            dx: 5,
            ..InjectEvent::zeroed()
        };
        // Not carried by an endpoint yet: refused.
        assert_eq!(inject(&event), (InjectStatus::NotAttached, 0));
        registry.with(id, |target| target.attach(Some(1_000_000)));
        assert_eq!(inject(&event), (InjectStatus::Queued, 1));
        let stale = InjectEvent {
            generation: id.generation + 1,
            ..event
        };
        assert_eq!(inject(&stale), (InjectStatus::StaleGeneration, 0));
        let mut list = XhciList::zeroed();
        assert_eq!(report(&mut list), XhciPresent::LAYER);
        let listed = list
            .mice()
            .iter()
            .find(|record| record.place == u32::from(id.index))
            .expect("the mouse listed");
        assert_eq!((listed.controller, listed.slot), (2, 3));
        // No controller was taken over in a host test.
        assert!(list.controllers().is_empty());
        registry.remove(id);
    }

    #[cfg(not(feature = "xhci"))]
    #[test]
    fn an_image_without_the_layer_has_no_mouse_at_any_place() {
        assert_eq!(
            inject(&InjectEvent::zeroed()),
            (InjectStatus::UnknownTarget, 0)
        );
    }
}
