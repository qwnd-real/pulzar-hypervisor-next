//! What the hypervisor's interface asks of the mice: which there are and
//! what they can report, and movement and buttons to inject into them.
//!
//! Both go through the registry, a place at a time, each behind its own
//! lock: neither waits for a controller.
//!
//! # Invariants
//!
//! - An event is injected only into the target its name and generation name, or
//!   with generation 0 the target that has the place then, and only while an
//!   endpoint the layer emulates carries its reports.

use usb::{
    Protocol,
    hid::{Axis, Buttons, Extent, FieldPlan, Multiplier},
};

use super::{
    registry::{Registry, TARGETS},
    target::{InjectError, Injection, MouseTarget, Owner, TargetId},
};

/// What became of an event injected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// It was queued.
    Queued,
    /// The target that had that name is gone, and another has its place.
    StaleGeneration,
    /// No target has that place.
    UnknownTarget,
    /// The target's queue has no room for the change of buttons; the
    /// movement was queued.
    QueueFull,
    /// No endpoint the layer emulates carries the target's reports now.
    NotAttached,
    /// The target has no report in the protocol the guest set.
    NotInjectable,
}

/// A mouse the layer speaks for, as the interface describes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Description {
    /// Its name.
    pub id: TargetId,
    /// Where its reports come from.
    pub owner: Owner,
    /// The ID its reports start with, if they have one.
    pub report_id: Option<u8>,
    /// The protocol the guest set its interface to.
    pub protocol: Protocol,
    /// Whether an endpoint the layer emulates carries its reports.
    pub attached: bool,
    /// Whether it has a report in the protocol the guest set, so that it
    /// takes events.
    pub injectable: bool,
    /// The buttons its report can say are held.
    pub buttons: Buttons,
    /// The logical extents of each axis its report has, by [`Axis::ALL`].
    pub axes: [Option<Extent>; Axis::ALL.len()],
    /// The Resolution Multipliers of its Wheel and its AC Pan.
    pub multipliers: [Multiplier; 2],
}

impl Description {
    /// What `target` is.
    fn of(target: &MouseTarget) -> Self {
        let plan = target.plan();
        Self {
            id: target.id(),
            owner: target.owner(),
            report_id: plan.and_then(FieldPlan::report_id),
            protocol: target.protocol(),
            attached: target.attached(),
            injectable: plan.is_some(),
            buttons: plan.map_or(Buttons::empty(), FieldPlan::buttons),
            axes: Axis::ALL.map(|axis| {
                plan.and_then(|plan| plan.axis(axis))
                    .map(|control| control.logical())
            }),
            multipliers: target.multipliers(),
        }
    }
}

impl Registry {
    /// Injects `injection` into the target in place `index`, if it is of
    /// `generation`, or whatever its generation with 0. The caller lets the
    /// tick know the target has something to report.
    #[must_use]
    pub fn inject(&self, index: u16, generation: u32, injection: &Injection) -> Status {
        let Some(id) = self.named(index) else {
            return Status::UnknownTarget;
        };
        if generation != 0 && generation != id.generation {
            return Status::StaleGeneration;
        }
        self.with(id, |target| {
            if !target.attached() {
                return Status::NotAttached;
            }
            match target.inject(injection) {
                Ok(()) => Status::Queued,
                Err(InjectError::NotInjectable) => Status::NotInjectable,
                Err(InjectError::QueueFull(_)) => Status::QueueFull,
            }
        })
        // Gone since it was named.
        .unwrap_or(Status::StaleGeneration)
    }

    /// Injects `injection` into every target an endpoint carries; returns
    /// into how many it was queued.
    #[must_use]
    pub fn inject_all(&self, injection: &Injection) -> usize {
        let mut queued = 0;
        self.each(|target| {
            if target.attached() && target.inject(injection).is_ok() {
                queued += 1;
            }
        });
        queued
    }

    /// The first target in place `from` or after, and the place after it:
    /// to go through every target, start at 0 and go on from the place
    /// returned.
    #[must_use]
    pub fn describe(&self, from: u16) -> Option<(Description, u16)> {
        (from..u16::try_from(TARGETS).unwrap_or(u16::MAX)).find_map(|index| {
            let id = self.named(index)?;
            self.with(id, |target| (Description::of(target), index + 1))
        })
    }
}

#[cfg(test)]
mod tests {
    use usb::{
        Protocol,
        hid::{Axis, Buttons, FieldPlan, Motion, ReportDescriptor, corpus::C32_TWO_MULTIPLIERS},
    };

    use super::Status;
    use crate::mouse::{
        registry::Registry,
        target::{Injection, MouseTarget, Owner},
    };

    fn plan() -> FieldPlan {
        let mut descriptor = ReportDescriptor::new();
        descriptor.parse(C32_TWO_MULTIPLIERS).expect("a mouse");
        let mouse = descriptor.mice().next().expect("a mouse");
        FieldPlan::new(&descriptor, mouse).expect("a plan")
    }

    fn owner(slot: u8) -> Owner {
        Owner {
            controller: 1,
            slot,
            interface: 0,
        }
    }

    fn click() -> Injection {
        Injection {
            motion: Motion {
                x: 3,
                ..Motion::NONE
            },
            press: Buttons::button(1).expect("a button"),
            ..Injection::default()
        }
    }

    #[test]
    fn an_event_reaches_the_target_named_while_an_endpoint_carries_it() {
        let registry = Registry::new();
        let id = registry
            .create(|id| MouseTarget::new(id, owner(1), Some(plan()), true))
            .unwrap();
        assert_eq!(
            registry.inject(id.index, id.generation, &click()),
            Status::NotAttached
        );
        registry.with(id, |target| target.attach(Some(1_000_000)));
        assert_eq!(
            registry.inject(id.index, id.generation, &click()),
            Status::Queued
        );
        assert_eq!(registry.inject(id.index, 0, &click()), Status::Queued);
        assert_eq!(
            registry.inject(id.index, id.generation + 1, &click()),
            Status::StaleGeneration
        );
        assert_eq!(
            registry.inject(id.index + 1, 0, &click()),
            Status::UnknownTarget
        );
        assert_eq!(registry.inject_all(&click()), 1);
        // The place taken by another target: the old name is refused.
        registry.remove(id);
        let next = registry
            .create(|id| MouseTarget::new(id, owner(2), Some(plan()), true))
            .unwrap();
        assert_eq!(next.index, id.index);
        assert_eq!(
            registry.inject(id.index, id.generation, &click()),
            Status::StaleGeneration
        );
    }

    #[test]
    fn a_target_with_no_report_in_its_protocol_takes_no_event() {
        let registry = Registry::new();
        let id = registry
            .create(|id| MouseTarget::new(id, owner(1), Some(plan()), false))
            .unwrap();
        registry.with(id, |target| {
            target.attach(Some(1_000_000));
            target.set_protocol(Protocol::Boot);
        });
        assert_eq!(
            registry.inject(id.index, 0, &click()),
            Status::NotInjectable
        );
    }

    #[test]
    fn every_target_is_described_once() {
        let registry = Registry::new();
        let ids: alloc::vec::Vec<_> = (1..=3)
            .map(|slot| {
                registry
                    .create(|id| MouseTarget::new(id, owner(slot), Some(plan()), true))
                    .unwrap()
            })
            .collect();
        registry.remove(ids[1]);
        let mut seen = alloc::vec::Vec::new();
        let mut from = 0;
        while let Some((description, next)) = registry.describe(from) {
            seen.push(description);
            from = next;
        }
        assert_eq!(seen.len(), 2);
        assert_eq!([seen[0].id, seen[1].id], [ids[0], ids[2]]);
        let first = seen[0];
        assert_eq!(first.owner, owner(1));
        assert_eq!(first.protocol, Protocol::Report);
        assert!(!first.attached);
        assert!(first.injectable);
        assert_eq!(first.buttons.bits(), 0b111);
        assert!(first.axes[Axis::Wheel as usize].is_some());
        assert!(first.axes[Axis::Z as usize].is_none());
    }
}
