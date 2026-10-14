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

    use hypercall::{AXES, AxisExtent, Fraction, INJECT_STATUSES, MouseFlags, MouseRecord};
    use usb::{
        Protocol,
        hid::{Axis, Buttons, Motion},
    };
    use xhci::mouse::{
        api::{Description, Status},
        registry::{self, TARGETS},
        target::Injection,
    };

    use super::{EventFlags, InjectEvent, InjectStatus, XhciDump, XhciList, XhciPresent};

    /// How many events have been injected with each status, on every processor.
    ///
    /// The machine's rather than a processor's, like the count of hypercalls: a
    /// relaxed addition per event is nothing beside the lock the event takes.
    static INJECTED: [AtomicU64; INJECT_STATUSES] = [const { AtomicU64::new(0) }; INJECT_STATUSES];

    // The report descriptor's axes are the record's.
    const _: () = assert!(Axis::ALL.len() == AXES);

    // The registry's places are the list's records.
    const _: () = assert!(TARGETS == hypercall::MAX_TARGETS);

    /// Lists the mice in `list`, which the caller has zeroed.
    pub(crate) fn report(list: &mut XhciList) -> XhciPresent {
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

    /// Fills `dump`, which the caller has zeroed.
    pub(crate) fn tally(dump: &mut XhciDump) -> XhciPresent {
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

    #[cfg(not(feature = "xhci"))]
    #[test]
    fn an_image_without_the_layer_has_no_mouse_at_any_place() {
        assert_eq!(
            inject(&InjectEvent::zeroed()),
            (InjectStatus::UnknownTarget, 0)
        );
    }
}
