//! Failed shadow construction preserves DMA retirement and returns unused
//! memory.

use super::{SEGMENT_TRBS, State};
use crate::{
    arena::{
        ArenaError, Class, CommandId, Quiescence,
        tests::{Chunk, drain},
    },
    backend::Registers,
    controller::Snapshot,
    layout::InterrupterTarget,
    sim::{Shadowed, SimConfig},
};

/// The arena allocates Event Ring memory in pages.
const PAGE: u64 = 4096;

#[test]
fn repeated_segment_allocation_failure_preserves_quarantine_and_reuses_the_table() {
    let host = Shadowed::new(&SimConfig::default());
    let geometry = *host.layer().registers().geometry();
    let baseline = host.layer().state.lock().baseline;
    let mut chunk = Chunk::new();
    let mut state = State::new(
        geometry,
        0,
        chunk.arena(&geometry),
        &Snapshot::default(),
        baseline,
    );
    // Command 0 already owns a retired allocation. Discard must reserve a
    // different number, which cannot stand for that command's completion.
    state.next_command = 1;
    let mut runs = drain(&mut state.arena, Class::EventRing, PAGE);
    let table = runs.pop().expect("a table's page");
    let table_at = table.iova();
    let until = [
        Quiescence::Reset,
        Quiescence::Halted,
        Quiescence::Completed(CommandId::new(0)),
        Quiescence::Switched(InterrupterTarget::default()),
    ];
    assert!(runs.len() >= until.len());
    for (index, run) in runs.into_iter().enumerate() {
        state.arena.retire(run, until[index % until.len()]);
    }
    state.discard(table);

    for _ in 0..64 {
        // The only free page holds the table, not a segment. Neither the
        // failed construction nor freeing its table observes DMA quiescence.
        assert!(state.new_shadow(SEGMENT_TRBS).is_none());
        let table = state
            .arena
            .alloc(Class::EventRing, PAGE)
            .expect("the unused table is free again");
        assert_eq!(table.iova(), table_at);
        assert_eq!(
            state
                .arena
                .alloc(Class::EventRing, PAGE)
                .map(|run| run.iova()),
            Err(ArenaError::Exhausted(Class::EventRing)),
        );
        state.discard(table);
        assert!(!state.arena.is_idle());
    }

    // Only an actual reset observation releases all the old DMA lifetimes.
    state.arena.reclaim(Quiescence::Reset);
    assert!(state.arena.is_idle());
}
