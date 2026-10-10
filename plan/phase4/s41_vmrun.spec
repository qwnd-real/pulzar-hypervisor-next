<<<OLD
//! A block that breaks one gets `VMEXIT_INVALID`, which no guest's guest is
//! entered for — and so does one that asks for what is not carried out for a
//! guest's guest: its guest's interrupt flag masking the guest's interrupts,
//! the guest's own interrupts and non-maskable interrupts delivered into its
//! guest rather than ending its run, or nested paging of the guest's where the
//! guest was not told of it.
===
//! A block that breaks one gets `VMEXIT_INVALID`, which no guest's guest is
//! entered for — and so does one that asks for what is not carried out for a
//! guest's guest: the guest's own interrupts and non-maskable interrupts
//! delivered into its guest rather than ending its run, or nested paging of
//! the guest's where the guest was not told of it.
>>>
<<<OLD
use crate::{
    Host, Level, Nested, NestedError,
    merge::{self, Context},
===
use crate::{
    Host, Level, Nested, NestedError,
    events::Gate,
    merge::{self, Context},
>>>
<<<OLD
    /// The guest's `VMRUN` is not complete until its guest exits to it, so
    /// what it resumes with then — the block's address, as named in its
    /// accumulator, and the instruction after its `VMRUN` — is kept, with
    /// whether the guest could be interrupted, which is what decides whether
    /// an interrupt of its own may end its guest's run.
===
    /// The guest's `VMRUN` is not complete until its guest exits to it, so
    /// what it resumes with then — the block's address, as named in its
    /// accumulator, and the instruction after its `VMRUN` — is kept, and so is
    /// whether the guest could be interrupted, in the gate that decides when
    /// an interrupt of its own may end its guest's run.
>>>
<<<OLD
        let held = self.slots.slot_mut(slot);
        held.set_route(merged.route);
        held.begin(accepted.control.event_injection);
===
        let gate = Gate::of(
            accepted
                .control
                .interrupt_control
                .intercept_interrupt_masking(),
            interruptible,
        );
        let held = self.slots.slot_mut(slot);
        held.set_route(merged.route);
        held.begin(accepted.control.event_injection, gate);
>>>
<<<OLD
        self.host = Host {
            vmcb12: address,
            next_rip,
            interruptible,
        };
===
        self.host = Host {
            vmcb12: address,
            next_rip,
        };
>>>
