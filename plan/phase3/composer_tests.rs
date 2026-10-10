
#[cfg(test)]
mod tests {
    //! The composer over a run of host memory: its front standing in for the
    //! reserved chunk, as in these tables' own tests, and the rest for the
    //! guest's memory, where the guest's nested tables are written by hand.
    //!
    //! Two host threads stand in for two processors where a race is the point,
    //! sharing one list of frames kept aside: nothing has surveyed a roster
    //! here.

    extern crate std;

    use alloc::alloc::{Layout, alloc_zeroed};
    use core::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Barrier;

    use paging::{DirectMap, Frames, chunk, cpu::PatIndex};
    use svm::exit::NestedPageFault;
    use x86_64::{PhysAddr, VirtAddr};

    use super::{
        Chain, ComposedLeaf, Composer, FLOOD, Installed, Link, NptFormat, RootKey, RootRef,
        Shadowed, WARM,
    };
    use crate::{Access, Level, Npt, Outcome, tree::entry};

    /// A page.
    const PAGE: u64 = 4096;

    /// Where the guest's nested tables are, in the guest's memory: the root,
    /// then one table of each level below it.
    const TABLES: [u64; 4] = [0, PAGE, 2 * PAGE, 3 * PAGE];

    /// The two pages the guest's leaf alternates between.
    const TARGETS: [u64; 2] = [1 << 20, 2 << 20];

    /// The guest's guest's address the tests describe: entry 5 of the guest's
    /// page table, under entry 0 of every level above.
    const L2: u64 = 5 * PAGE;

    /// Present, writable and user-accessible: what every one of the guest's
    /// entries here carries.
    const OPEN: u64 = 0b111;

    /// The machine a test runs: the window over the chunk and the guest's
    /// memory, these tables, the composer, and where the guest's memory
    /// begins. The allocator over the chunk is answered beside it, because it
    /// is the one part two threads cannot share.
    struct Machine {
        window: DirectMap,
        npt: Npt,
        composer: Composer,
        ram: u64,
    }

    impl Machine {
        /// A machine whose guest's nested tables map `L2` to the first target.
        fn new() -> (Frames, Self) {
            let size = usize::try_from(2 * chunk::CHUNK_SIZE).expect("a host pointer");
            let align = usize::try_from(chunk::CHUNK_ALIGN).expect("a host pointer");
            let layout = Layout::from_size_align(size, align).expect("a layout");
            // SAFETY: the layout has a non-zero size.
            let base = unsafe { alloc_zeroed(layout) };
            assert!(!base.is_null(), "the test machine could not be allocated");
            let window = DirectMap::new(VirtAddr::from_ptr(base), 2 * chunk::CHUNK_SIZE)
                .expect("a window over the test machine");
            // SAFETY: the run was just allocated for this alone, is chunk
            // aligned, never freed, and the window begins at its first byte.
            let mut frames = unsafe { Frames::create(PhysAddr::new(0), window) }
                .expect("an allocator over the test chunk");
            let npt = Npt::create(&mut frames, window).expect("tables over the chunk");
            let composer = Composer::create(&mut frames, window, 1).expect("a composer");
            let machine = Self {
                window,
                npt,
                composer,
                ram: chunk::CHUNK_SIZE,
            };
            machine.put(TABLES[0], 0, TABLES[1]);
            machine.put(TABLES[1], 0, TABLES[2]);
            machine.put(TABLES[2], 0, TABLES[3]);
            machine.put(TABLES[3], 5, TARGETS[0]);
            (frames, machine)
        }

        /// A machine, and the tree for its guest's tables held.
        fn held() -> (Frames, Self, RootRef) {
            let (frames, machine) = Self::new();
            let root = machine
                .composer
                .root(&machine.npt, machine.key())
                .expect("a root");
            (frames, machine, root)
        }

        /// Makes entry `index` of the guest's table at `table` name `target`.
        fn put(&self, table: u64, index: u64, target: u64) {
            self.entry(table, index)
                .store((self.ram + target) | OPEN, Ordering::SeqCst);
        }

        /// Entry `index` of the guest's table at `table`.
        fn entry(&self, table: u64, index: u64) -> &AtomicU64 {
            let at = PhysAddr::new(self.ram + table + 8 * index);
            let pointer = self.window.ptr::<AtomicU64>(at).expect("the guest's memory");
            // SAFETY: the window reaches the guest's memory, which nothing but
            // these atomics touches.
            unsafe { pointer.as_ref() }
        }

        /// The tree for the guest's tables.
        fn key(&self) -> RootKey {
            RootKey {
                l1_ncr3: PhysAddr::new(self.ram + TABLES[0]),
                format: NptFormat::Long4,
                nxe: true,
                l1_pat: paging::cpu::PAT_AT_RESET,
            }
        }

        /// The walk to `L2`, as the guest's tables say now.
        fn chain(&self) -> Chain {
            let mut chain = Chain::new();
            for (level, &(table, index)) in [
                (TABLES[0], 0),
                (TABLES[1], 0),
                (TABLES[2], 0),
                (TABLES[3], 5),
            ]
            .iter()
            .enumerate()
            {
                let value = self.entry(table, index).load(Ordering::SeqCst);
                // SAFETY: the guest's memory is reached through the window the
                // composer was built with.
                assert!(unsafe {
                    chain.push(Link {
                        page: PhysAddr::new(self.ram + table),
                        offset: u16::try_from(8 * index).expect("an offset in a page"),
                        value,
                        table: (level < 3).then(|| PhysAddr::new(value & !0xFFF)),
                    })
                });
            }
            chain
        }

        /// The leaf the walk `chain` ends at says to compose.
        fn leaf(chain: &Chain) -> ComposedLeaf {
            let last = chain.links().last().expect("a walk");
            ComposedLeaf {
                l2: PhysAddr::new(L2),
                level: Level::Page,
                frame: PhysAddr::new(last.value & !0xFFF),
                access: Access::all(),
                memory: PatIndex::WRITE_BACK,
            }
        }

        /// Describes `L2` under `root` from what the guest's tables say now.
        ///
        /// The tables watching the guest's pages takes come from the list
        /// these tables were built with, which has room for them: nothing here
        /// can refill it.
        fn describe(&self, root: RootRef) -> Installed {
            let fill = self.composer.begin(&self.npt, root).expect("frames");
            let chain = self.chain();
            self.composer
                .install(&self.npt, root, Self::leaf(&chain), &chain, fill)
                .expect("an install")
        }

        /// Where the composed tree for `root` sends `L2`, if anywhere.
        fn composed(&self, root: RootRef) -> Option<u64> {
            let mut table = self.composer.root_address(root).expect("a root");
            for level in [Level::Root, Level::Pointer, Level::Directory, Level::Page] {
                let index = level.index(PhysAddr::new(L2));
                let value = crate::tree::walk::load(self.window, table, index).ok()?;
                if !entry::present(value) {
                    return None;
                }
                if entry::leaf(value, level) {
                    return Some(entry::leaf_frame(value, level).as_u64());
                }
                table = entry::frame(value);
            }
            None
        }

        /// The guest writes entry `index` of its table at `table`, and the
        /// write is reported.
        fn write(&self, table: u64, index: u64, target: u64) -> super::Written {
            self.put(table, index, target);
            let offset = u16::try_from(8 * index).expect("an offset in a page");
            self.composer.written(
                &self.npt,
                PhysAddr::new(self.ram + table),
                offset..offset + 8,
            )
        }
    }

    /// A read of the guest's guest's final address.
    fn read() -> NestedPageFault {
        NestedPageFault::new().with_final_address(true)
    }

    #[test]
    fn a_tree_is_found_by_what_it_is_composed_from_and_kept_once_let_go() {
        let (_frames, machine, root) = Machine::held();
        let (npt, composer) = (&machine.npt, &machine.composer);
        machine.describe(root);
        assert_eq!(
            composer.root(npt, machine.key()),
            Ok(root),
            "the same guest's tables are the same tree"
        );
        let other = composer
            .root(
                npt,
                RootKey {
                    nxe: false,
                    ..machine.key()
                },
            )
            .expect("a root");
        assert_ne!(other, root, "and anything else they depend on is another");

        composer.release(npt, root);
        composer.release(npt, root);
        assert_eq!(
            composer.root(npt, machine.key()),
            Ok(root),
            "a tree no slot holds is kept, and found again"
        );
        composer.release(npt, root);
        for pat in 0..=WARM as u64 {
            let warm = composer
                .root(
                    npt,
                    RootKey {
                        l1_pat: pat,
                        ..machine.key()
                    },
                )
                .expect("a root");
            composer.release(npt, warm);
        }
        let again = composer.root(npt, machine.key()).expect("a root");
        assert!(
            composer
                .roots
                .get(again)
                .is_some_and(|record| record.zaps() == 0),
            "past the trees kept, the one let go of longest ago was taken apart, and the \
             tree found for it now is new"
        );
    }

    #[test]
    fn a_leaf_is_described_under_tables_shadowing_the_guests_and_they_are_watched() {
        let (_frames, machine, root) = Machine::held();
        assert_eq!(machine.composed(root), None, "a tree starts empty");

        assert_eq!(machine.describe(root), Installed::Placed { settle: false });

        assert_eq!(machine.composed(root), Some(machine.ram + TARGETS[0]));
        assert!(machine.composer.satisfies(root, PhysAddr::new(L2), read()));
        assert!(
            !machine
                .composer
                .satisfies(root, PhysAddr::new(L2 + PAGE), read()),
            "and nothing beside it is described"
        );
        assert_eq!(
            machine.composer.pending(),
            4,
            "each of the guest's four tables is watched, none of them everywhere yet"
        );
        for table in TABLES {
            let page = PhysAddr::new(machine.ram + table);
            assert_eq!(
                machine.npt.fault(page, NestedPageFault::new().with_write(true)),
                Ok(Outcome::Tracked { page }),
                "the guest writing its table at {table:#x} is reported"
            );
        }
        assert_eq!(
            machine.describe(root),
            Installed::Placed { settle: false },
            "and describing it again finds it described"
        );
    }

    #[test]
    fn a_write_to_a_watched_table_takes_away_what_was_derived_from_it() {
        let (_frames, machine, root) = Machine::held();
        machine.describe(root);

        let written = machine.write(TABLES[3], 6, TARGETS[1]);
        assert!(!written.flooded);
        assert_eq!(
            machine.composed(root),
            Some(machine.ram + TARGETS[0]),
            "an entry beside the one described takes nothing away"
        );

        machine.write(TABLES[3], 5, TARGETS[1]);
        assert_eq!(
            machine.composed(root),
            None,
            "the entry described is taken away"
        );
        machine.describe(root);
        assert_eq!(
            machine.composed(root),
            Some(machine.ram + TARGETS[1]),
            "and described again as the guest now says"
        );

        machine.write(TABLES[2], 0, TABLES[3]);
        assert_eq!(
            machine.composed(root),
            None,
            "a write to the entry naming a table takes the table away"
        );
        let page = PhysAddr::new(machine.ram + TABLES[3]);
        assert_eq!(
            machine.npt.fault(page, NestedPageFault::new().with_write(true)),
            Ok(Outcome::Filled),
            "and the guest's table nothing shadows any more is no longer watched"
        );
        assert_eq!(machine.composer.pending(), 3);
    }

    #[test]
    fn a_description_overtaken_by_a_write_is_taken_back() {
        let (_frames, machine, root) = Machine::held();
        machine.describe(root);
        machine.write(TABLES[3], 5, TARGETS[0]);

        let fill = machine.composer.begin(&machine.npt, root).expect("frames");
        let chain = machine.chain();
        // The guest changes its entry after the walk read it.
        machine.put(TABLES[3], 5, TARGETS[1]);
        assert_eq!(
            machine.composer.install(
                &machine.npt,
                root,
                Machine::leaf(&chain),
                &chain,
                fill
            ),
            Ok(Installed::Raced)
        );
        assert_eq!(
            machine.composed(root),
            None,
            "and nothing derived from what it overwrote is left"
        );
    }

    #[test]
    fn a_description_racing_a_write_never_leaves_a_stale_leaf() {
        /// Rounds of the race, each ended by both threads meeting.
        const ROUNDS: usize = 20_000;
        let (_frames, machine, root) = Machine::held();
        machine.describe(root);
        let meet = Barrier::new(2);

        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..ROUNDS {
                    meet.wait();
                    for _ in 0..4 {
                        let fill = machine.composer.begin(&machine.npt, root).expect("frames");
                        let chain = machine.chain();
                        machine
                            .composer
                            .install(&machine.npt, root, Machine::leaf(&chain), &chain, fill)
                            .expect("an install");
                    }
                    meet.wait();
                }
            });
            for round in 0..ROUNDS {
                meet.wait();
                machine.write(TABLES[3], 5, TARGETS[round % 2]);
                meet.wait();
                if let Some(frame) = machine.composed(root) {
                    assert_eq!(
                        frame,
                        machine.ram + TARGETS[round % 2],
                        "round {round}: a composed leaf survived the write it was derived \
                         from before"
                    );
                }
            }
        });
    }

    #[test]
    fn pending_pages_are_settled_by_one_barrier_and_compared_against() {
        let (_frames, machine, root) = Machine::held();
        machine.describe(root);
        let barriers = machine.npt.epoch();
        // A write that slipped past before watching was in force everywhere:
        // made, and never reported.
        machine.put(TABLES[3], 5, TARGETS[1]);

        let mut judged = 0;
        machine
            .composer
            .settle_pending(&machine.npt, |shadowed: Shadowed| {
                judged += 1;
                shadowed.leaf.frame.as_u64() == shadowed.entry & !0xFFF
            })
            .expect("a barrier with nobody inside the guest");

        assert_eq!(machine.npt.epoch(), barriers + 1, "one barrier for all four");
        assert_eq!(machine.composer.pending(), 0);
        assert_eq!(judged, 1, "the one leaf derived from the four pages is judged");
        assert_eq!(
            machine.composed(root),
            None,
            "and the one the slipped write made stale is taken away"
        );
        assert_eq!(
            machine.npt.tightened(),
            0,
            "a barrier for watching is no barrier for what an address means"
        );
        machine
            .composer
            .settle_pending(&machine.npt, |_| true)
            .expect("nothing to settle");
        assert_eq!(
            machine.npt.epoch(),
            barriers + 1,
            "with nothing pending, settling passes no barrier"
        );
    }

    #[test]
    fn a_table_written_without_pause_gives_its_tree_up_to_being_emptied_at_flushes() {
        let (_frames, machine, root) = Machine::held();
        machine.describe(root);
        for write in 1..=FLOOD {
            assert!(!machine.write(TABLES[3], 9, TARGETS[0]).flooded, "write {write}");
        }
        assert!(machine.write(TABLES[3], 9, TARGETS[0]).flooded);
        assert_eq!(machine.composed(root), None, "the tree is emptied");
        let record = machine.composer.roots.get(root).expect("a root");
        assert!(record.flushed());

        assert!(
            machine.composer.flush(&machine.npt, root),
            "a flush point empties it"
        );
        assert!(!record.flushed(), "and starts watching again");
        assert!(!machine.composer.flush(&machine.npt, root));
    }

    #[test]
    fn a_barrier_for_what_an_address_means_empties_every_tree_built_before_it() {
        let (_frames, machine, root) = Machine::held();
        machine.describe(root);
        machine.composer.refresh(&machine.npt, root);
        assert!(machine.composed(root).is_some(), "nothing has changed yet");

        machine
            .npt
            .barrier(crate::Change::Tightened {
                first: PhysAddr::new(machine.ram),
                bytes: PAGE,
            })
            .expect("a barrier");
        machine.composer.refresh(&machine.npt, root);
        assert_eq!(machine.composed(root), None);
    }

    #[test]
    fn retired_tables_are_freed_only_by_reclaiming() {
        let (_frames, machine, root) = Machine::held();
        let pool = &machine.composer.pool;
        machine.describe(root);
        let free = pool.free();
        machine.write(TABLES[0], 0, TABLES[1]);
        assert_eq!(
            pool.retired(),
            3,
            "the three tables below the root are retired, not freed"
        );
        assert_eq!(pool.free(), free);

        machine.composer.reclaim(&machine.npt).expect("a barrier");
        assert_eq!(pool.retired(), 0);
        assert_eq!(pool.free(), free + 3, "and freed by reclaiming");
    }

    #[test]
    fn the_tracker_finds_every_page_after_others_have_left() {
        let (mut frames, machine) = Machine::new();
        let shadows = &machine.composer.shadows;
        let mut tracker =
            super::Tracker::create(&mut frames, machine.window, 16).expect("a tracker");
        let pages: [u64; 8] = core::array::from_fn(|page| {
            machine.ram + (16 + u64::try_from(page).expect("a small index")) * PAGE
        });
        for (table, &page) in (0..).zip(&pages) {
            machine.npt.frames.stock(&mut frames);
            tracker
                .register(
                    shadows,
                    &machine.npt,
                    PhysAddr::new(page),
                    super::Shadow { table, which: 0 },
                    super::Mapping::WHOLE,
                )
                .expect("room for eight pages in sixteen slots");
        }
        assert_eq!(
            tracker.register(
                shadows,
                &machine.npt,
                PhysAddr::new(machine.ram + 40 * PAGE),
                super::Shadow {
                    table: 8,
                    which: 0
                },
                super::Mapping::WHOLE,
            ),
            Err(super::tracker::Refused::Full),
            "the tracker is never more than half full"
        );
        for (table, &page) in (0..).zip(&pages).step_by(2) {
            tracker.unregister(
                shadows,
                &machine.npt,
                PhysAddr::new(page),
                super::Shadow { table, which: 0 },
            );
        }
        for (table, &page) in (0..).zip(&pages).skip(1).step_by(2) {
            assert_eq!(
                tracker
                    .shadows(shadows, PhysAddr::new(page))
                    .collect::<std::vec::Vec<_>>(),
                [super::Shadow { table, which: 0 }],
                "page {page:#x} is still found after its neighbours left"
            );
        }
    }
}
