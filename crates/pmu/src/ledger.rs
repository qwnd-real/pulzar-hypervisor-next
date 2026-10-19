//! What work the guest was spared costs its counters, learned once.
//!
//! An instruction this hypervisor performs for the guest, and a fast path that
//! answers the guest's guest without the guest's own handler running, both
//! leave the guest's counters short of what a machine of its own would have
//! counted. What they are short of depends on what is counted, so it is learned
//! per event the first time it is needed and given again every time after —
//! for the events that vary from run to run as well, whose single sample is
//! then the estimate.

use crate::selector::Config;

/// Where the guest was spared work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    /// A `CPUID` this hypervisor answered for the level that executed it.
    Cpuid {
        /// The leaf asked.
        leaf: u32,
        /// The subleaf asked.
        subleaf: u32,
    },
    /// A `CPUID` of the guest's guest answered with what the guest answered
    /// before, without the guest's handler running again: from the guest
    /// resuming at its `VMRUN` to its next `VMRUN` of the same guest.
    Recalled {
        /// The leaf asked.
        leaf: u32,
        /// The subleaf asked.
        subleaf: u32,
        /// The state of the asking guest the answer depends on.
        state: u64,
        /// Whether it was asked at privilege level zero.
        privileged: bool,
    },
}

/// What a learned cost is a count of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// What a counter configured so counts.
    Counter(Config),
    /// What the retired-instructions counter counts.
    Instructions,
}

/// One learned cost.
#[derive(Clone, Copy, Debug)]
struct Entry {
    site: Site,
    event: Event,
    count: u64,
}

/// How many costs are kept: every counter's event at a few dozen sites.
const ENTRIES: usize = 64;

/// The learned costs, the oldest giving way to a new one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ledger {
    entries: [Option<Entry>; ENTRIES],
    /// The entry the next new cost replaces.
    next: usize,
}

impl Ledger {
    /// Nothing learned.
    pub(crate) const EMPTY: Self = Self {
        entries: [None; ENTRIES],
        next: 0,
    };

    /// What `event` costs at `site`, if it has been learned.
    pub(crate) fn cost(&self, site: Site, event: Event) -> Option<u64> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.site == site && entry.event == event)
            .map(|entry| entry.count)
    }

    /// Records that `event` costs `count` at `site`, in place of what was
    /// learned for both before or of the cost learned longest ago.
    pub(crate) fn learn(&mut self, site: Site, event: Event, count: u64) {
        let at = self
            .entries
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry.site == site && entry.event == event))
            .unwrap_or_else(|| {
                let at = self.next;
                self.next = (at + 1) % ENTRIES;
                at
            });
        self.entries[at] = Some(Entry { site, event, count });
    }
}

#[cfg(test)]
mod tests {
    //! What is kept, and what gives way.

    use super::{ENTRIES, Event, Ledger, Site};

    fn site(leaf: u32) -> Site {
        Site::Cpuid { leaf, subleaf: 0 }
    }

    #[test]
    fn a_cost_is_given_for_its_site_and_event_alone() {
        let mut ledger = Ledger::EMPTY;
        ledger.learn(site(1), Event::Instructions, 7);
        assert_eq!(ledger.cost(site(1), Event::Instructions), Some(7));
        assert_eq!(ledger.cost(site(2), Event::Instructions), None);
        let recalled = Site::Recalled {
            leaf: 1,
            subleaf: 0,
            state: 0,
            privileged: true,
        };
        assert_eq!(ledger.cost(recalled, Event::Instructions), None);
    }

    #[test]
    fn learning_again_replaces_and_the_oldest_gives_way() {
        let mut ledger = Ledger::EMPTY;
        ledger.learn(site(0), Event::Instructions, 1);
        ledger.learn(site(0), Event::Instructions, 2);
        assert_eq!(ledger.cost(site(0), Event::Instructions), Some(2));
        let entries = u32::try_from(ENTRIES).unwrap();
        for leaf in 1..=entries {
            ledger.learn(site(leaf), Event::Instructions, u64::from(leaf));
        }
        assert_eq!(ledger.cost(site(0), Event::Instructions), None);
        for leaf in 1..=entries {
            assert_eq!(
                ledger.cost(site(leaf), Event::Instructions),
                Some(u64::from(leaf))
            );
        }
    }
}
