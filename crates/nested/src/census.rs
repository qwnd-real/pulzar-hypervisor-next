//! A running count of what a guest's guests' exits were, and whose.
//!
//! The guest's own exits are counted where they are answered; its guests'
//! never reach that path, so they are counted here instead, by the same rule:
//! nothing is written per exit, because writing is far slower than an exit, and
//! one summary goes out every [`NestedCensus::INTERVAL`] exits. Beside each
//! exit's code it counts where the exit went — to the guest, answered here, or
//! nowhere — which is what tells a guest's guest that is running from one that
//! is bouncing between the levels, and how often the guest's `VMRUN`s are
//! entered, refused, or ended by an exit this hypervisor made up. Where the
//! guest runs its guest with nested paging of its own, it counts how the
//! nested page faults were answered and how many flush points the guest
//! made, beside what the composed tables report of themselves.

use log::info;
use svm::ExitCode;

use crate::npf::Faulted;

/// Where an exit of a guest's guest went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// To the guest, which asked to be told of it.
    Reflected,
    /// Answered here, and the guest's guest resumed.
    Answered,
    /// Nowhere: nothing answers it, and the processor stops.
    Unanswered,
}

/// One processor's counts of its guest's guests' exits.
#[derive(Debug)]
pub struct NestedCensus {
    /// Counts for the codes with an intercept bit, indexed by the code.
    codes: [u32; INTERCEPTED_CODES],
    /// Nested page faults, the one code above those that occurs.
    page_faults: u32,
    /// Every other code above them.
    others: u32,
    /// Exits by where they went, in [`Outcome`] order.
    outcomes: [u64; OUTCOMES],
    /// Exits the guest was told of that the processor never took.
    synthesized: u64,
    /// The guest's `VMRUN`s that entered its guest.
    entered: u64,
    /// The guest's `VMRUN`s refused with `VMEXIT_INVALID`.
    refused: u64,
    /// Nested page faults of a guest's guest on composed tables, by how they
    /// were answered: described, handed to the guest, served here.
    faults: [u64; FAULTED],
    /// Points at which the guest relied on its edits to its nested tables.
    flush_points: u64,
    /// Exits counted since the last summary.
    counted: u64,
    /// Exits counted since this processor started.
    lifetime: u64,
}

impl NestedCensus {
    /// Exits between summaries.
    const INTERVAL: u64 = 2_000;

    /// How many codes one summary names, most frequent first.
    const NAMED: usize = 6;

    /// A census that has counted nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            codes: [0; INTERCEPTED_CODES],
            page_faults: 0,
            others: 0,
            outcomes: [0; OUTCOMES],
            synthesized: 0,
            entered: 0,
            refused: 0,
            faults: [0; FAULTED],
            flush_points: 0,
            counted: 0,
            lifetime: 0,
        }
    }

    /// Counts one exit of a guest's guest reporting `code` that went where
    /// `outcome` says, and writes a summary if enough have accumulated —
    /// answering whether it did, for whatever reports beside it.
    pub fn exit(&mut self, code: ExitCode, outcome: Outcome) -> bool {
        // Saturating, because a counter that wrapped would report a busy guest
        // as an idle one.
        if let Some(count) = usize::try_from(code.bits())
            .ok()
            .and_then(|index| self.codes.get_mut(index))
        {
            *count = count.saturating_add(1);
        } else if code == ExitCode::NPF {
            self.page_faults = self.page_faults.saturating_add(1);
        } else {
            self.others = self.others.saturating_add(1);
        }
        let outcome = &mut self.outcomes[outcome as usize];
        *outcome = outcome.saturating_add(1);
        self.counted = self.counted.saturating_add(1);
        self.lifetime = self.lifetime.saturating_add(1);
        let due = self.counted >= Self::INTERVAL;
        if due {
            self.summarize();
        }
        due
    }

    /// Counts a nested page fault of a guest's guest on composed tables,
    /// answered as `faulted` says.
    pub const fn fault(&mut self, faulted: &Faulted) {
        let index = match faulted {
            Faulted::Resolved => 0,
            Faulted::Reflected => 1,
            Faulted::Served(_) => 2,
        };
        self.faults[index] = self.faults[index].saturating_add(1);
    }

    /// Counts a point at which the guest relied on its edits to the nested
    /// tables of a guest it runs with nested paging of its own.
    pub const fn flush_point(&mut self) {
        self.flush_points = self.flush_points.saturating_add(1);
    }

    /// Counts an exit the guest was told of that the processor never took.
    pub const fn synthesized(&mut self) {
        self.synthesized = self.synthesized.saturating_add(1);
    }

    /// Counts a `VMRUN` of the guest's, entered where `entered` says so and
    /// refused otherwise.
    pub const fn vmrun(&mut self, entered: bool) {
        if entered {
            self.entered = self.entered.saturating_add(1);
        } else {
            self.refused = self.refused.saturating_add(1);
        }
    }

    /// Writes one summary and starts counting afresh, but for the lifetime
    /// total.
    fn summarize(&mut self) {
        let [reflected, answered, unanswered] = self.outcomes;
        info!(
            "nested: {} exits of the guest's guest ({} in all): {reflected} to the guest, \
             {answered} answered here, {unanswered} unanswered; {} synthesized; {} VMRUNs \
             entered, {} refused",
            self.counted, self.lifetime, self.synthesized, self.entered, self.refused
        );
        for _ in 0..Self::NAMED {
            let Some((code, count)) = (0..)
                .zip(&mut self.codes)
                .filter(|(_, count)| **count != 0)
                .max_by_key(|(_, count)| **count)
                .map(|(code, count)| (ExitCode::from_bits(code), core::mem::take(count)))
            else {
                break;
            };
            match code.reason() {
                Some(reason) => info!("nested:   {count} of {reason:?}"),
                None => info!("nested:   {count} of undocumented code {:#x}", code.bits()),
            }
        }
        if self.page_faults != 0 {
            info!("nested:   {} nested page faults", self.page_faults);
        }
        if self.others != 0 {
            info!("nested:   {} of other codes", self.others);
        }
        let [described, handed, served] = self.faults;
        if described + handed + served + self.flush_points != 0 {
            info!(
                "nested:   on composed tables, {described} faults described, {handed} handed to \
                 the guest, {served} served here; {} flush points",
                self.flush_points
            );
        }
        *self = Self {
            lifetime: self.lifetime,
            ..Self::new()
        };
    }
}

impl Default for NestedCensus {
    fn default() -> Self {
        Self::new()
    }
}

/// How many exit codes have an intercept bit.
const INTERCEPTED_CODES: usize = 0xC0;

/// How many places an exit can go.
const OUTCOMES: usize = 3;

/// How many ways a nested page fault on composed tables is answered.
const FAULTED: usize = 3;

#[cfg(test)]
mod tests {
    //! The counts against what was recorded.

    use svm::ExitCode;

    use super::{NestedCensus, Outcome};

    #[test]
    fn every_exit_is_counted_by_its_code_and_where_it_went() {
        let mut census = NestedCensus::new();
        census.exit(ExitCode::CPUID, Outcome::Reflected);
        census.exit(ExitCode::CPUID, Outcome::Answered);
        census.exit(ExitCode::NPF, Outcome::Answered);
        census.exit(ExitCode::INVALID, Outcome::Unanswered);
        assert_eq!(census.codes[0x72], 2, "CPUID");
        assert_eq!((census.page_faults, census.others), (1, 1));
        assert_eq!(census.outcomes, [1, 2, 1]);
        assert_eq!(census.lifetime, 4);
    }

    #[test]
    fn a_summary_starts_the_count_afresh_but_for_the_lifetime() {
        let mut census = NestedCensus::new();
        census.vmrun(true);
        for _ in 0..NestedCensus::INTERVAL {
            census.exit(ExitCode::HLT, Outcome::Answered);
        }
        assert_eq!(census.counted, 0);
        assert_eq!(census.entered, 0);
        assert_eq!(census.lifetime, NestedCensus::INTERVAL);
    }
}
