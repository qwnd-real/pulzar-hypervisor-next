//! Working out which processors a command names, and giving it to them.
//!
//! This is the one place a guest's interrupt command register becomes an
//! interrupt somewhere else. What a command asks for is
//! [`crate::registers::icr`]'s to decode and to judge; what is here is what
//! becomes of a command the architecture defines — which is one of five quite
//! different things, only two of which are an interrupt at all.
//!
//! # Delivering is setting a bit, and then telling somebody
//!
//! Both halves are needed and the second is the one easily forgotten: the
//! target may not be looking at its controller. [`doorbell`] is that half, and
//! the ordering that stops a wakeup being lost is stated there.
//!
//! The bit goes into the target's register page, which is where the hardware
//! delivers from where it drives that controller. So the second half is the
//! hardware's doorbell for a target inside its guest that the hardware drives,
//! and a host interrupt for any other: [`doorbell::notify`] chooses.
//!
//! # Nothing here fails in a way the guest can see
//!
//! A command naming a mode the architecture reserves, or a processor that does
//! not exist, is one real hardware would also do nothing useful with — so it is
//! dropped, and said once. A message no processor accepted is the one of those
//! the architecture gives a bit for, and it is recorded in the sender's error
//! status as well.
//!
//! # Limitations
//!
//! A system-management interrupt directed through the interrupt command
//! register is not delivered: the guest's system-management mode is not
//! virtualised, and there is no state in which the target could execute an SMI
//! handler. Chipset-initiated system management is unaffected, since it
//! bypasses this controller entirely. Software that uses an interrupt-command
//! SMI to rendezvous its processors will wait indefinitely for the ones this
//! controller owns.

pub(crate) mod doorbell;
pub(crate) mod error;
pub(crate) mod message;

mod arbitration;
mod destination;
mod startup;

use descriptors::Vector;
use log::{trace, warn};

use crate::{
    delivery::{
        arbitration::candidates,
        destination::targets,
        doorbell::{notify, nudge},
        startup::{initialize, start},
    },
    machine::{diagnostics::Report, ownership},
    priority,
    registers::{
        Accepted, StartupPage, Vlapic,
        base::Mode,
        error::Errors,
        icr::{Command, Delivery, Trigger},
    },
};

/// Delivers a command the guest wrote to its interrupt command register.
///
/// Nothing here fails in a way the guest can see. A command naming a mode the
/// architecture reserves, or a processor that does not exist, is one real
/// hardware would also do nothing useful with — so it is dropped, and a message
/// no processor accepted is recorded as well, which is what a controller does
/// with one.
pub(crate) fn send(from: &Vlapic, lapics: &[Vlapic], command: Command) {
    let mode = from.mode();
    #[cfg(not(feature = "no-crash"))]
    record_sent(from, command, mode);
    let Some(delivery) = command.delivery(mode) else {
        // Lowest priority is the one reserved encoding worth telling apart in the
        // log: x2APIC removed it, so a guest that asks for one in that face has
        // asked for something the older face would have delivered.
        if from.diagnostics().say(Report::ReservedCommand) {
            warn!(
                "vlapic: {} sent a command with {}: {:#x}",
                from.index(),
                if command.wants_lowest_priority() {
                    "a lowest-priority delivery, which the wide face does not have"
                } else {
                    "a reserved delivery mode"
                },
                command.bits()
            );
        }
        return;
    };
    // Judged whole, before a single processor is named. A command the
    // architecture does not define must not have reset, started or interrupted
    // half the machine by the time that is noticed.
    if !command.legal(mode) {
        if from.diagnostics().say(Report::IllegalCommand) {
            warn!(
                "vlapic: {} sent a command no processor would send: {:#x}",
                from.index(),
                command.bits()
            );
        }
        return;
    }
    // A synchronisation message that reloads arbitration identifiers and does
    // nothing else. No processor this hypervisor runs on arbitrates over a bus,
    // so there is nothing for it to reload.
    if command.is_init_deassert() {
        trace!(
            "vlapic: {} sent an init de-assert, which does nothing",
            from.index()
        );
        return;
    }
    // A vector no controller may deliver is the *sender's* error, and is caught
    // before the targets are worked out. Recording it on the receivers instead
    // would put the error on the wrong controllers — and on every one of them
    // for a single malformed broadcast, so that one guest mistake contaminated
    // the error status of the whole machine.
    if matches!(delivery, Delivery::Fixed | Delivery::LowestPriority)
        && !priority::legal(command.vector())
    {
        error::noticed(from, Errors::SEND_ILLEGAL_VECTOR);
        return;
    }

    match delivery {
        // One of the named processors takes it, and which one is the chipset's
        // choice on real hardware rather than the architecture's. The set is
        // walked in the order arbitration puts it in until a processor takes it,
        // because a processor that refuses has not consumed the interrupt — it is
        // meant for one of the set, and the next one is entitled to it.
        Delivery::LowestPriority => {
            let named = targets(from, lapics, command);
            if !candidates(named, command.vector()).any(|target| {
                #[cfg(not(feature = "no-crash"))]
                record_target(from, target, command);
                accept(from, target, delivery, command.vector(), command.trigger())
            }) {
                // Every processor the command named refused it, or it named none
                // that was accepting. Nothing has it, and the architecture's
                // nearest report is the one for a message nobody accepted.
                refused_by_all(from, delivery, command);
            }
        }
        Delivery::Fixed => {
            // Each target answers for itself, so what any one of them made of it
            // is nothing the others depend on: a fixed interrupt names the
            // processors it names, and one that refuses has refused. Every one
            // of them is offered it whatever the others answered, and what the
            // sender is owed is decided from all of the answers together.
            let mut named = Named::default();
            for target in targets(from, lapics, command) {
                #[cfg(not(feature = "no-crash"))]
                record_target(from, target, command);
                let taken = accept(from, target, delivery, command.vector(), command.trigger());
                named.offered(target.index() == from.index(), taken);
            }
            if named.unaccepted() {
                error::noticed(from, Errors::SEND_ACCEPT);
            }
        }
        // A non-maskable interrupt is delivered to the processor rather than to
        // the register file, so it deliberately does not go through the
        // acceptance that would refuse it. That is right for a controller its
        // guest has *software*-disabled, which the architecture says still takes
        // one; one whose guest has switched it off through the base register
        // takes nothing at all, and refuses it — see [`raise`]. INIT and a
        // start-up message are wider than that, and the deviation is stated
        // where the modes are: [`crate::registers::base`].
        //
        // A message of any of the three that names no processor at all was
        // accepted by none, which the sender is told as it is of a fixed one.
        Delivery::NonMaskable => {
            to_each(from, targets(from, lapics, command), |target| {
                #[cfg(not(feature = "no-crash"))]
                record_target(from, target, command);
                raise(from, target);
            });
        }
        Delivery::Init => {
            to_each(from, targets(from, lapics, command), |target| {
                #[cfg(not(feature = "no-crash"))]
                record_target(from, target, command);
                initialize(from, target);
            });
        }
        Delivery::Startup => {
            let page = StartupPage::new(command.vector().number());
            to_each(from, targets(from, lapics, command), |target| {
                #[cfg(not(feature = "no-crash"))]
                record_target(from, target, command);
                start(from, target, page);
            });
        }
        // Deliberately not delivered, and this is a limitation of the machine
        // Pulzar presents rather than an oversight.
        //
        // Forwarding one to the real processor would take the *host* into
        // system-management mode over host state, running firmware's handler
        // against a context it was not written for, and the guest would see
        // nothing of it either way. Emulating one would need virtual
        // system-management machinery — a separate mode, its own save state, its
        // own memory aperture — that nothing in this hypervisor has.
        //
        // So the guest's interrupt command register cannot send this one thing,
        // and a guest whose firmware or operating system relies on an SMI
        // rendezvous will not get one.
        Delivery::SystemManagement => {
            if from.diagnostics().say(Report::SystemManagement) {
                warn!(
                    "vlapic: {} sent a system-management interrupt, which this machine does not \
                     deliver",
                    from.index()
                );
            }
        }
    }
}

/// Records a raw software-routed command before any validation or target
/// selection.
#[cfg(not(feature = "no-crash"))]
fn record_sent(from: &Vlapic, command: Command, mode: Mode) {
    use crate::trace::{Event, Kind, Sticky};

    let mut event = Event::new(
        Kind::IpiSend,
        [
            Some(command.bits()),
            Some(mode as u64),
            Some(u64::from(from.apic_id().get())),
            None,
            None,
            None,
            None,
            None,
        ],
    )
    .retain(Sticky::IpiSent);
    event.source = Some(from.index().into());
    from.record(event);
}

/// Records the actual selected recipient, not every arbitration scan candidate.
#[cfg(not(feature = "no-crash"))]
fn record_target(from: &Vlapic, target: &Vlapic, command: Command) {
    use crate::trace::{Event, Kind};

    target.record(
        Event::new(
            Kind::IpiTarget,
            [
                Some(command.bits()),
                Some(u64::from(from.apic_id().get())),
                Some(u64::from(target.apic_id().get())),
                Some(target.epoch()),
                Some(u64::from(ownership::owns(target))),
                None,
                None,
                None,
            ],
        )
        .between(from.index(), target.index()),
    );
}

/// Performs `deliver` on every processor in `named`, and records against the
/// sender a message that named none.
///
/// A message no controller was there to take is one no controller accepted,
/// which is what the sender's send-accept error reports (AMD64 Architecture
/// Programmer's Manual, volume 2, figure 16-16).
fn to_each<'a>(
    from: &Vlapic,
    named: impl Iterator<Item = &'a Vlapic>,
    mut deliver: impl FnMut(&'a Vlapic),
) {
    let mut any = false;
    for target in named {
        deliver(target);
        any = true;
    }
    if !any {
        error::noticed(from, Errors::SEND_ACCEPT);
    }
}

/// What became of a fixed interrupt across the processors it named, as far as
/// the sender's send-accept error is concerned.
///
/// The error says that a message the controller sent was not accepted by any
/// other controller (volume 2, figure 16-16): so it is owed when nothing took
/// the interrupt, and not when the only processor named was the sender itself,
/// which is no other controller to have refused it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Named {
    /// Whether a processor other than the sender was named.
    others: bool,
    /// Whether the sender named itself.
    sender: bool,
    /// Whether any processor named took it.
    accepted: bool,
}

impl Named {
    /// Records one processor the interrupt was offered to.
    const fn offered(&mut self, sender: bool, accepted: bool) {
        if sender {
            self.sender = true;
        } else {
            self.others = true;
        }
        self.accepted |= accepted;
    }

    /// Whether the sender is owed its send-accept error.
    const fn unaccepted(self) -> bool {
        !self.accepted && (self.others || !self.sender)
    }
}

/// Gives one processor an interrupt, and makes sure it notices.
///
/// Answers whether the interrupt is now recorded somewhere that will deliver
/// it. A refusal is not a failure — a controller that is switched off or
/// software-disabled refuses interrupts, which is what a real one does — but it
/// is the difference between a fixed interrupt, where each target answers for
/// itself, and a redirectable one, where a refusal means the next processor in
/// the set has to be offered it.
///
/// Whether a controller is accepting is checked at the target rather than
/// filtered here, because it is the target's own state and may change between
/// the two.
fn accept(
    from: &Vlapic,
    target: &Vlapic,
    delivery: Delivery,
    vector: Vector,
    trigger: Trigger,
) -> bool {
    #[cfg(not(feature = "no-crash"))]
    let before = (target.epoch(), target.requests(vector));
    if !ownership::owns(target) {
        #[cfg(not(feature = "no-crash"))]
        record_acceptance(
            from,
            target,
            delivery,
            (vector, trigger),
            before,
            crate::trace::Outcome::Unowned,
        );
        refused(from, target, delivery);
        return false;
    }
    let accepted = target.accept(vector, trigger);
    #[cfg(not(feature = "no-crash"))]
    record_acceptance(
        from,
        target,
        delivery,
        (vector, trigger),
        before,
        crate::trace::Outcome::accepted(accepted),
    );
    match accepted {
        // It is in the target's register page now, and the target may not be
        // looking at it.
        Accepted::Requested | Accepted::Coalesced => {
            // Another processor's message asks for this one back; one this
            // processor sent itself was sent from inside its guest, which it
            // is answering already.
            if from.index() != target.index() {
                target.summoned();
            }
            notify(from, target);
            true
        }
        // A vector no controller may deliver is the receiver's to report, and is
        // reported on the receiver: the sender has already been refused for
        // exactly this on every path that reaches here, so nothing but a
        // mis-decode gets this far. The record is made here rather than inside
        // the acceptance because raising the interrupt it arms needs both
        // controllers — the target's to publish into, and this one's to ring the
        // doorbell with.
        Accepted::Illegal => {
            target.diagnostics().declined();
            error::record(from, target, Errors::RECEIVE_ILLEGAL_VECTOR);
            false
        }
        // The refusal the architecture defines: a controller its guest switched
        // off or software-disabled, saying no to something it is entitled to say
        // no to.
        Accepted::Refused => {
            target.diagnostics().declined();
            trace!(
                "vlapic: {} offered {vector} to {}, which did not take it",
                from.index(),
                target.index()
            );
            false
        }
        // A stable publication was not confirmed. A bit may already be set;
        // withdrawing it could clear another sender's coalesced request.
        Accepted::Resetting => {
            target.diagnostics().dropped();
            if from.diagnostics().say(Report::Resetting) {
                warn!(
                    "vlapic: {} offered {vector} to {}, whose register file was being reset; \
                     publication is uncertain and a request bit may be present",
                    from.index(),
                    target.index()
                );
            }
            false
        }
    }
}

/// Records the sender's outcome and target samples before any wake attempt.
#[cfg(not(feature = "no-crash"))]
fn record_acceptance(
    from: &Vlapic,
    target: &Vlapic,
    delivery: Delivery,
    interrupt: (Vector, Trigger),
    before: (u64, bool),
    outcome: crate::trace::Outcome,
) {
    use crate::trace::{Event, Kind, Outcome, Sticky};

    let (vector, trigger) = interrupt;
    target.record(
        Event::new(
            Kind::IpiAcceptance,
            [
                Some(u64::from(vector.number())),
                Some(delivery as u64),
                Some(u64::from(trigger == Trigger::Level)),
                Some(outcome as u64),
                Some(u64::from(before.1)),
                Some(u64::from(target.requests(vector))),
                Some(before.0),
                Some(target.epoch()),
            ],
        )
        .between(from.index(), target.index())
        .retain(
            if matches!(outcome, Outcome::Requested | Outcome::Coalesced) {
                Sticky::IpiReceived
            } else {
                Sticky::IpiRefused
            },
        ),
    );
}

/// Gives one processor a non-maskable interrupt, and makes sure it notices.
///
/// A controller its guest switched off through the base register takes no
/// message at all, and this one is not needed to restart its processor the way
/// an INIT and a start-up message are: it is refused, and recorded as a message
/// nobody accepted.
fn raise(from: &Vlapic, target: &Vlapic) {
    if !ownership::owns(target) {
        #[cfg(not(feature = "no-crash"))]
        record_nmi_outcome(from, target, crate::trace::Outcome::Unowned);
        refused(from, target, Delivery::NonMaskable);
        return;
    }
    if target.mode() == Mode::Disabled {
        #[cfg(not(feature = "no-crash"))]
        record_nmi_outcome(from, target, crate::trace::Outcome::Refused);
        target.diagnostics().declined();
        error::noticed(from, Errors::SEND_ACCEPT);
        return;
    }
    target.raise_nmi();
    #[cfg(not(feature = "no-crash"))]
    record_nmi_outcome(from, target, crate::trace::Outcome::Success);
    nudge(from, target);
}

/// Records the sender of an NMI without inventing a maskable-vector request.
#[cfg(not(feature = "no-crash"))]
fn record_nmi_outcome(from: &Vlapic, target: &Vlapic, outcome: crate::trace::Outcome) {
    use crate::trace::{Event, Kind, NmiOperation, Outcome, Sticky};

    target.record(
        Event::new(
            Kind::Nmi,
            [
                Some(NmiOperation::Queued as u64),
                None,
                Some(u64::from(target.watchdog_nmis())),
                Some(outcome as u64),
                None,
                None,
                None,
                None,
            ],
        )
        .between(from.index(), target.index())
        .retain(if outcome == Outcome::Success {
            Sticky::IpiReceived
        } else {
            Sticky::IpiRefused
        }),
    );
}

/// Records that a message could not be given to a processor this hypervisor
/// does not run, and says so once.
///
/// Such a processor is executing firmware's own code on real hardware and is
/// not looking at its emulated controller: a request bit set in it is one
/// nothing will ever consume, and a non-maskable interrupt counted there is one
/// the processor is handed as the first event it sees if the guest ever starts
/// it — in real mode, before it has an interrupt descriptor table to take it
/// through. INIT and start-up are the two messages that have somewhere else to
/// go in that window, and [`startup`] is where they go; there is nowhere to put
/// these.
///
/// Recorded as a message no processor accepted, which is exactly what happened,
/// and said once per controller rather than once per message: a guest can send
/// these as fast as it can write a register.
fn refused(from: &Vlapic, target: &Vlapic, delivery: Delivery) {
    target.diagnostics().dropped();
    error::noticed(from, Errors::SEND_ACCEPT);
    if from.diagnostics().say(Report::Unrun) {
        warn!(
            "vlapic: {} sent {delivery:?} to {}, which this hypervisor does not run",
            from.index(),
            target.index()
        );
    }
}

/// Records that a redirectable interrupt was offered to every processor the
/// command named and taken by none of them.
///
/// Which is not nothing having happened: the guest asked for the interrupt to
/// be delivered to one of a set, and it has been delivered to none. The set can
/// be empty — a command naming processors whose controllers are all
/// software-disabled — or every one of them can refuse it in the window between
/// being found accepting and being offered it, which is the target's own
/// guest's state changing and cannot be closed from here.
///
/// Recorded as a message no processor accepted, which is what happened, and
/// said once per controller rather than once per message: a guest that offlines
/// a processor with a redirectable interrupt in flight can produce these as
/// fast as it can write a register. The loss is counted against the sender,
/// because a command nobody took had no one target to count it against.
fn refused_by_all(from: &Vlapic, delivery: Delivery, command: Command) {
    from.diagnostics().dropped();
    error::noticed(from, Errors::SEND_ACCEPT);
    if from.diagnostics().say(Report::Unaccepted) {
        warn!(
            "vlapic: {} sent {delivery:?} {} to processors none of which took it",
            from.index(),
            command.vector()
        );
    }
}

#[cfg(test)]
mod tests {
    //! When the sender of a fixed interrupt is owed its send-accept error,
    //! over every way the processors it named can answer.

    use super::Named;

    /// What the sender is owed after offering the interrupt to processors
    /// that are or are not the sender and that did or did not take it.
    fn owed(offers: &[(bool, bool)]) -> bool {
        let mut named = Named::default();
        for &(sender, accepted) in offers {
            named.offered(sender, accepted);
        }
        named.unaccepted()
    }

    #[test]
    fn a_message_nobody_was_there_to_take_is_owed_the_error() {
        assert!(owed(&[]));
    }

    #[test]
    fn a_message_one_processor_took_is_owed_nothing() {
        assert!(!owed(&[(false, true)]));
        assert!(!owed(&[(false, false), (false, true), (false, false)]));
        assert!(!owed(&[(true, true), (false, false)]));
    }

    #[test]
    fn a_message_every_other_processor_refused_is_owed_the_error() {
        assert!(owed(&[(false, false)]));
        assert!(owed(&[(false, false), (false, false)]));
        assert!(owed(&[(true, false), (false, false)]));
    }

    #[test]
    fn a_message_only_to_the_sender_is_never_another_controllers_refusal() {
        assert!(!owed(&[(true, false)]));
        assert!(!owed(&[(true, true)]));
    }
}
