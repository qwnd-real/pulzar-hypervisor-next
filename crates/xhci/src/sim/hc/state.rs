//! When an endpoint's state reaches its Output Endpoint Context (xHCI §4.8.3).
//!
//! A command's change of an endpoint's state is written before the command's
//! Command Completion Event, the latest the specification allows. A change no
//! command made — a doorbell restarting a stopped endpoint, an error halting
//! a running one — is written when [`StateWrite`] says, which may be later:
//! software is told not to depend on EP State being current, and to follow
//! the events instead. A restart is written before the endpoint's next
//! Transfer Event at the latest, as §4.8.3 requires.

use alloc::vec::Vec;

use super::{MICROFRAME, Nanos, State};
use crate::sim::{config::StateWrite, events::Fault, slot::Lag};

/// What changed an endpoint's state, when no command did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    /// A doorbell restarted it: Stopped to Running.
    Restart,
    /// An error halted it, or put it in the Error state.
    Error,
}

impl State {
    /// When a change of `change`'s kind reaches the Output Endpoint Context
    /// under the controller's knobs: at once if `None`.
    pub(super) fn lag_of(&self, change: Change) -> Option<Lag> {
        match (self.config.knobs.state_write, change) {
            (StateWrite::Immediate, _) => None,
            (StateWrite::AfterEvent, Change::Error) => Some(Lag::AfterEvent(None)),
            (StateWrite::AfterEvent, Change::Restart) => Some(Lag::Restart { completion: false }),
            (StateWrite::NextCompletion, Change::Error) => Some(Lag::NextCompletion),
            (StateWrite::NextCompletion, Change::Restart) => {
                Some(Lag::Restart { completion: true })
            }
        }
    }

    /// Writes the state of slot `id`'s endpoint `dci`, which no command
    /// changed, now if `lag` is `None`, else when `lag` says.
    ///
    /// # Errors
    ///
    /// [`Fault`] if the Output Endpoint Context cannot be reached.
    pub(super) fn note_change(&mut self, id: u8, dci: u8, lag: Option<Lag>) -> Result<(), Fault> {
        match lag {
            None => self.write_endpoint_state(id, dci),
            Some(lag) => {
                self.forget_lag(id, dci);
                self.lags.push((id, dci, lag));
                Ok(())
            }
        }
    }

    /// Writes the state of slot `id`'s endpoint `dci` if a doorbell restarted
    /// it and that has not been written yet: it is, before any Transfer Event
    /// of the endpoint (xHCI §4.8.3).
    ///
    /// # Errors
    ///
    /// [`Fault`] if the Output Endpoint Context cannot be reached.
    pub(super) fn before_transfer(&mut self, id: u8, dci: u8) -> Result<(), Fault> {
        let restarted = self.lags.iter().any(|&(slot, index, lag)| {
            (slot, index) == (id, dci) && matches!(lag, Lag::Restart { .. })
        });
        if restarted {
            self.write_endpoint_state(id, dci)?;
        }
        Ok(())
    }

    /// Writes the states that wait for the next Command Completion Event.
    ///
    /// # Errors
    ///
    /// [`Fault`] if an Output Endpoint Context cannot be reached.
    pub(super) fn before_completion(&mut self) -> Result<(), Fault> {
        let due: Vec<(u8, u8)> = self
            .lags
            .iter()
            .filter(|(_, _, lag)| {
                matches!(lag, Lag::NextCompletion | Lag::Restart { completion: true })
            })
            .map(|&(id, dci, _)| (id, dci))
            .collect();
        for (id, dci) in due {
            self.write_endpoint_state(id, dci)?;
        }
        Ok(())
    }

    /// Writes the states whose time has come.
    pub(super) fn write_lags(&mut self) {
        let now = self.now;
        let due: Vec<(u8, u8)> = self
            .lags
            .iter()
            .filter(|(_, _, lag)| matches!(lag, Lag::AfterEvent(Some(at)) if *at <= now))
            .map(|&(id, dci, _)| (id, dci))
            .collect();
        for (id, dci) in due {
            if let Err(Fault(at)) = self.write_endpoint_state(id, dci) {
                self.fail(at);
                return;
            }
        }
    }

    /// Notes that the Transfer Events explaining the changes of `explained`,
    /// as slot and Device Context Index, were written: a change that lags its
    /// event is written a microframe later.
    pub(super) fn explained(&mut self, explained: &[(u8, u8)]) {
        let due = self.now + MICROFRAME;
        for lag in &mut self.lags {
            if lag.2 == Lag::AfterEvent(None) && explained.contains(&(lag.0, lag.1)) {
                lag.2 = Lag::AfterEvent(Some(due));
            }
        }
    }

    /// When the next state that lags its event is written.
    pub(super) fn next_lag(&self) -> Option<Nanos> {
        self.lags
            .iter()
            .filter_map(|(_, _, lag)| match lag {
                Lag::AfterEvent(at) => *at,
                _ => None,
            })
            .min()
    }

    /// Forgets that the state of slot `id`'s endpoint `dci` waits to be
    /// written: it was written, or the endpoint is gone.
    pub(super) fn forget_lag(&mut self, id: u8, dci: u8) {
        self.lags
            .retain(|&(slot, index, _)| (slot, index) != (id, dci));
    }

    /// Forgets every state of slot `id` that waits to be written.
    pub(super) fn forget_lags(&mut self, id: u8) {
        self.lags.retain(|&(slot, _, _)| slot != id);
    }
}
