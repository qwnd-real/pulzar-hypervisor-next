//! Letting go of shadow state without leaking the memory behind it.
//!
//! Memory the controller may still reach is not handed out again until the
//! controller provably no longer does: a reset of it has completed, it has
//! halted, the command that released the memory has completed, or it has
//! written to the Event Ring that replaced the one in the memory. Each run is
//! retired with the event it waits for, and reclaimed when that event is seen.

use super::{Cx, Phase, State, Virtual, journal::Kind};
use crate::{arena::Quiescence, backend::Arena, device::Slot};

impl<A: Arena> State<A> {
    /// Retires every run of the layer's memory the shadow holds, to be
    /// handed out again once `until` has happened, and forgets the shadow.
    pub(super) fn tear_down<G>(&mut self, cx: &Cx<'_, G>, until: Quiescence) {
        self.tear_down_mice(cx, until);
        self.made.clear();
        self.controls.clear();
        if let Some(commands) = self.commands.take() {
            self.arena.retire(commands.ring.into_memory(), until);
        }
        if let Some(dcbaa) = self.dcbaa.take() {
            self.arena.retire(dcbaa, until);
        }
        for index in 0..self.slots.len() {
            let slot = core::mem::replace(&mut self.slots[index], Slot::new());
            if let Some(output) = slot.output {
                self.arena.retire(output.shadow, until);
            }
        }
        for slot in 0..self.interrupters.len() {
            self.retire_shadow(slot, until);
        }
    }

    /// The guest reset the controller, or the function lost its state: the
    /// shadow goes, the virtual registers return to their initial values, and
    /// everything comes back as the guest programs the controller again
    /// (xHCI §4.2, §5.4.1).
    pub(super) fn reset<G>(&mut self, cx: &Cx<'_, G>) {
        cx.shared.note(cx.now, Kind::Reset, 0, 0);
        self.tear_down(cx, Quiescence::Reset);

        self.reset_interrupters();
        cx.shared.held.clear();
        self.virt = Virtual::default();
        cx.shared.watch_none();
        self.set_phase(cx, Phase::Resetting);
    }

    /// The controller's reset completed: it reaches nothing it was given, so
    /// everything retired is free.
    pub(super) fn reset_done<G>(&mut self, cx: &Cx<'_, G>) {
        self.arena.reclaim(Quiescence::Reset);
        self.set_phase(cx, Phase::Configuring);
    }
}
