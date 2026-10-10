
    /// Walks down the tree to where `leaf` goes, building and replacing tables
    /// on the way, and puts it there; answers whether it was put.
    ///
    /// Gives up — answering `false`, with whatever it did recorded in `made`
    /// to be taken back — where a table on the way is being retired, where this
    /// processor runs out of frames, or where the tree keeps changing under it
    /// for longer than [`ATTEMPTS`] steps.
    fn descend(
        &self,
        npt: &Npt,
        root: RootRef,
        record: &Root,
        plan: &Plan,
        mut leaf: ComposedLeaf,
        made: &mut Made,
    ) -> Result<bool, NptError> {
        let mut table = record.table();
        if !self.sourced(npt, record, table, plan.root) {
            return Ok(false);
        }
        let mut level = Level::Root;
        for _ in 0..ATTEMPTS {
            let index = level.index(leaf.l2);
            let value = self.load(table, index)?;
            if frozen(value) {
                return Ok(false);
            }
            self.passed(table);
            let child = self.child(value, level);
            if level == leaf.level && child.is_none() {
                let wanted = leaf.encoded();
                if entry::unchanged(value, wanted) {
                    return Ok(true);
                }
                if self.exchange(table, index, value, wanted)?.is_none() {
                    made.leaf = Some((table, index, wanted));
                    return Ok(true);
                }
                continue;
            }
            // A table is wanted below this entry: on the way to the leaf, or
            // already describing what the leaf would, more finely.
            let Some(below) = under(level) else {
                return Ok(false);
            };
            let source = plan.at(below);
            match child {
                Some(child)
                    if self
                        .shadows
                        .get(child)
                        .is_some_and(|shadow| shadow.describes(source)) =>
                {
                    table = child;
                    if level == leaf.level {
                        leaf = leaf.narrowed(below);
                    }
                    level = below;
                }
                // A table that no longer describes what the walk found, or a
                // leaf where the guest's tables now say something finer: taken
                // away, and the entry read again.
                Some(_) => self.replace(table, index, value)?,
                None if entry::present(value) => self.replace(table, index, value)?,
                None => {
                    let Some(built) = self.build(npt, root, record, source, below, leaf.l2) else {
                        return Ok(false);
                    };
                    let link = encode(Entry::Table {
                        frame: self.pool.frame(built),
                    });
                    if self.exchange(table, index, value, link)?.is_some() {
                        self.abandon(npt, built);
                        continue;
                    }
                    made.link(table, index, built);
                    table = built;
                    level = below;
                }
            }
        }
        Ok(false)
    }

    /// Whether the root table describes `source`, making it do so where it is
    /// a five-level root whose guest's table the first entry names has
    /// changed.
    ///
    /// Every other format's root is fixed by its key. A five-level root
    /// shadows the guest's table the first entry of the key's page names, and
    /// that entry changing — which its report empties the tree for — leaves
    /// the root shadowing a table it no longer describes, until the next
    /// description finds out and moves it.
    fn sourced(&self, npt: &Npt, record: &Root, table: u32, source: Source) -> bool {
        let Source::Shadow { page, parent, .. } = source else {
            return true;
        };
        let Some(shadow) = self.shadows.get(table) else {
            return false;
        };
        if shadow.describes(source) {
            return true;
        }
        let mut tracker = self.tracker.lock();
        // Asked again with the lock held: another processor may have moved it.
        if shadow.describes(source) {
            return true;
        }
        if let Some((old, _)) = shadow.registration(0) {
            tracker.unregister(&self.shadows, npt, old, Shadow { table, which: 0 });
        }
        self.empty(record);
        shadow.resource(page, parent);
        if !record.flushed()
            && tracker
                .register(
                    &self.shadows,
                    npt,
                    page,
                    Shadow { table, which: 0 },
                    Mapping::WHOLE,
                )
                .is_err()
        {
            record.flush_on_flush(true);
        }
        self.pending.store(tracker.pending(), Ordering::Relaxed);
        // The tree was emptied for the move, which this description began
        // before: it is described again.
        false
    }

    /// Builds the table at `level` describing `source` on the way to `l2`
    /// under tree `root`, registered for the guest's page it shadows where
    /// the tree watches anything — or `None` where this processor has no
    /// frame left for it.
    fn build(
        &self,
        npt: &Npt,
        root: RootRef,
        record: &Root,
        source: Source,
        level: Level,
        l2: PhysAddr,
    ) -> Option<u32> {
        let table = self.pool.take()?;
        let Some(shadow) = self.shadows.get(table) else {
            self.pool.give(table);
            return None;
        };
        let covered = level.span() * u64::from(ENTRIES);
        shadow.build(source, level, root.0, l2.as_u64() & !(covered - 1));
        if let Source::Shadow { page, mapping, .. } = source
            && !record.flushed()
            && !self.register(npt, page, table, 0, mapping)
        {
            record.flush_on_flush(true);
        }
        Some(table)
    }

    /// Registers the table `table` for the guest's page `page`, which starts
    /// its writes being watched; answers whether that was possible.
    fn register(
        &self,
        npt: &Npt,
        page: PhysAddr,
        table: u32,
        which: usize,
        mapping: Mapping,
    ) -> bool {
        let mut tracker = self.tracker.lock();
        let registered = tracker
            .register(&self.shadows, npt, page, Shadow { table, which }, mapping)
            .is_ok();
        self.pending.store(tracker.pending(), Ordering::Relaxed);
        registered
    }

    /// Gives back a table nothing ever linked, because another processor
    /// linked one first.
    fn abandon(&self, npt: &Npt, table: u32) {
        self.unregister(npt, table);
        self.pool.give(table);
    }

    /// Takes away whatever registrations `table` has.
    fn unregister(&self, npt: &Npt, table: u32) {
        let Some(shadow) = self.shadows.get(table) else {
            return;
        };
        let mut tracker = self.tracker.lock();
        for which in [0, 1] {
            if let Some((page, _)) = shadow.registration(which) {
                tracker.unregister(&self.shadows, npt, page, Shadow { table, which });
            }
        }
        self.pending.store(tracker.pending(), Ordering::Relaxed);
    }

    /// Takes back everything a description installed: its leaf, unless a
    /// write has since taken it away or replaced it, and every table it
    /// linked, with everything below them.
    fn undo(&self, made: &Made) {
        if let Some((table, index, placed)) = made.leaf {
            while let Ok(value) = self.load(table, index) {
                if !entry::unchanged(value, placed)
                    || !matches!(self.exchange(table, index, value, 0), Ok(Some(_)))
                {
                    break;
                }
            }
        }
        for &(table, index, linked) in made.links().iter().rev() {
            while let Ok(value) = self.load(table, index) {
                if self.child(value, Level::Root) != Some(linked) {
                    break;
                }
                match self.exchange(table, index, value, 0) {
                    Ok(None) => {
                        self.enqueue(linked);
                        break;
                    }
                    Ok(Some(_)) => {}
                    Err(_) => break,
                }
            }
        }
    }

    /// Whether every entry the walk `chain` read still says what the walk
    /// read, each `width` bytes.
    fn unchanged(&self, chain: &Chain, width: u16) -> bool {
        let width = usize::from(width);
        chain.links().iter().all(|link| {
            let mut bytes = [0; 8];
            // SAFETY: a link's page is a page of ordinary memory the guest owns,
            // reached through the window the composer was built with, which
            // `Chain::push` requires of whoever added the link; one aligned
            // entry, which the guest may be writing meanwhile, read in one
            // access, is what the window's read is for.
            let read = unsafe {
                self.pool
                    .window()
                    .read(link.page + u64::from(link.offset), &mut bytes[..width])
            };
            read.is_ok() && u64::from_le_bytes(bytes) == link.value
        })
    }

    /// Compares every composed entry registration `shadow` derives from the
    /// guest's page `page` against what the page says now, taking away those
    /// that no longer follow from it.
    ///
    /// Called with the tracker's lock held, which keeps every table it reaches
    /// from being retired meanwhile.
    fn resync(&self, page: PhysAddr, shadow: Shadow, judge: &mut impl FnMut(Shadowed) -> bool) {
        let Some(record) = self.shadows.get(shadow.table) else {
            return;
        };
        let (Some((_, mapping)), Some(form)) = (record.registration(shadow.which), record.form())
        else {
            return;
        };
        let Some(tree) = self.roots.get(RootRef(form.root)) else {
            return;
        };
        let key = tree.key();
        let Some(indices) = mapping.derived(mapping.base, mapping.base + mapping.width * mapping.count)
        else {
            return;
        };
        for index in indices {
            let Some(entry) = self.guests(page, mapping.source(index), mapping.width) else {
                continue;
            };
            // A table that depends on the guest's entry as a whole — a
            // five-level root on the first entry of its key's page — is
            // compared once, against the entry it was moved to follow.
            if shadow.which == WHOLE {
                if record.parent() != masked(entry) {
                    self.empty(tree);
                }
                return;
            }
            let at = PageTableIndex::new_truncate(index);
            let Ok(value) = self.load(shadow.table, at) else {
                continue;
            };
            if !entry::present(value) {
                continue;
            }
            let keep = match self.child(value, form.level) {
                Some(child) => self
                    .shadows
                    .get(child)
                    .is_some_and(|below| below.parent() == masked(entry)),
                None => judge(Shadowed {
                    key,
                    leaf: ComposedLeaf::decoded(
                        value,
                        form.level,
                        PhysAddr::new_truncate(record.base() + u64::from(index) * form.level.span()),
                    ),
                    entry,
                }),
            };
            if !keep {
                self.zap(shadow.table, index, form.level);
            }
        }
    }

    /// The guest's entry of `width` bytes at byte `offset` of its page `page`,
    /// as it is now.
    fn guests(&self, page: PhysAddr, offset: u16, width: u16) -> Option<u64> {
        let mut bytes = [0; 8];
        // SAFETY: `page` is one the tracker holds, which a table was registered
        // for only after a walk read it as ordinary memory the guest owns; it
        // stays the guest's while it is registered, and one aligned entry the
        // guest may be writing meanwhile, read in one access, is what the
        // window's read is for.
        let read = unsafe {
            self.pool.window().read(
                page + u64::from(offset),
                &mut bytes[..usize::from(width)],
            )
        };
        read.ok().map(|()| u64::from_le_bytes(bytes))
    }

    /// Empties a tree: every entry of its root taken away, and every table
    /// below it retired.
    ///
    /// Counted first, so that a description that began before sees the count
    /// move and takes back whatever it put in.
    fn empty(&self, record: &Root) {
        record.emptying();
        let table = record.table();
        for index in 0..ENTRIES {
            self.zap(table, index, Level::Root);
        }
    }

    /// Takes a tree no slot holds apart: its record freed, and its root table
    /// retired with everything below it.
    fn demolish(&self, root: RootRef) {
        if let Some(record) = self.roots.get(root) {
            record.emptying();
            self.enqueue(record.demolish());
        }
    }

    /// Retires every table taken away since this was last done: each entry of
    /// each replaced by the mark nothing can install over, the tables below
    /// them taken away in turn, and its registrations given up.
    ///
    /// Done outside every other lock, by whoever took the tables away, as soon
    /// as it has let go of what it held: a page whose last table has gone stops
    /// being watched here.
    fn retire(&self, npt: &Npt) {
        while let Some(table) = self.dequeue() {
            let level = self
                .shadows
                .get(table)
                .and_then(shadow::Record::form)
                .map_or(Level::Page, |form| form.level);
            for index in 0..ENTRIES {
                let at = PageTableIndex::new_truncate(index);
                if let Ok(value) = self.swap(table, at, FROZEN)
                    && let Some(child) = self.child(value, level)
                {
                    self.enqueue(child);
                }
            }
            self.unregister(npt, table);
            self.pool.retire(table);
        }
    }

    /// Frees every retired frame, once a barrier has passed and every
    /// processor describing an address when they were retired has finished.
    ///
    /// # Errors
    ///
    /// [`NptError::BarrierIncomplete`] if a processor did not leave the guest,
    /// in which case the frames stay retired.
    fn recycle(&self, npt: &Npt) -> Result<(), NptError> {
        let retired = self.pool.take_retired();
        if retired.len() == 0 {
            return Ok(());
        }
        if let Err(cause) = npt.settle() {
            self.pool.requeue(retired);
            return Err(cause);
        }
        self.pool.synchronize();
        self.pool.recycle(retired);
        Ok(())
    }

    /// Takes the composed entry `index` of `table`, at `level`, away, and
    /// queues the table it named for retirement.
    fn zap(&self, table: u32, index: u16, level: Level) {
        let at = PageTableIndex::new_truncate(index);
        while let Ok(value) = self.load(table, at) {
            if !entry::present(value) {
                return;
            }
            match self.exchange(table, at, value, 0) {
                Ok(None) => {
                    if let Some(child) = self.child(value, level) {
                        self.enqueue(child);
                    }
                    return;
                }
                Ok(Some(_)) => {}
                Err(_) => return,
            }
        }
    }

    /// Takes the composed entry `index` of `table` away if it still says
    /// `value`, queueing the table it named for retirement.
    fn replace(&self, table: u32, index: PageTableIndex, value: u64) -> Result<(), NptError> {
        if self.exchange(table, index, value, 0)?.is_none()
            && let Some(child) = self.child(value, Level::Root)
        {
            self.enqueue(child);
        }
        Ok(())
    }

    /// Says that a description passed through `table`, which starts its count
    /// of writes to the guest's table afresh.
    fn passed(&self, table: u32) {
        if let Some(shadow) = self.shadows.get(table)
            && shadow.writes.load(Ordering::Relaxed) != 0
        {
            shadow.writes.store(0, Ordering::Relaxed);
        }
    }

    /// The pool's frame of the table a present composed entry `value` at
    /// `level` names, or `None` where it names no table.
    fn child(&self, value: u64, level: Level) -> Option<u32> {
        if !entry::present(value) || entry::leaf(value, level) {
            return None;
        }
        self.pool.index(entry::frame(value))
    }

    /// Adds a table taken away to those to be retired.
    fn enqueue(&self, table: u32) {
        let Some(shadow) = self.shadows.get(table) else {
            return;
        };
        let mut head = self.queue.lock();
        shadow.queued.store(*head, Ordering::Relaxed);
        *head = table;
    }

    /// Takes one table to be retired off the queue.
    fn dequeue(&self) -> Option<u32> {
        let mut head = self.queue.lock();
        let table = *head;
        let shadow = self.shadows.get(table)?;
        *head = shadow.queued.load(Ordering::Relaxed);
        Some(table)
    }

    /// What entry `index` of composed table `table` says.
    fn load(&self, table: u32, index: PageTableIndex) -> Result<u64, NptError> {
        walk::load(self.pool.window(), self.pool.frame(table), index)
    }

    /// Makes entry `index` of composed table `table` say `value` if it still
    /// says `was`, answering what it says instead where it does not.
    fn exchange(
        &self,
        table: u32,
        index: PageTableIndex,
        was: u64,
        value: u64,
    ) -> Result<Option<u64>, NptError> {
        walk::exchange(self.pool.window(), self.pool.frame(table), index, was, value)
    }

    /// Makes entry `index` of composed table `table` say `value`, answering
    /// what it said.
    fn swap(&self, table: u32, index: PageTableIndex, value: u64) -> Result<u64, NptError> {
        walk::swap(self.pool.window(), self.pool.frame(table), index, value)
    }
}

impl ComposedLeaf {
    /// The quadword the processor's page walker reads for the leaf.
    fn encoded(self) -> u64 {
        encode(Entry::Leaf {
            kind: Kind::Ram {
                spa: self.frame,
                access: self.access,
            },
            level: self.level,
            frame: self.frame,
            memory: self.memory,
        })
    }

    /// The slice of the leaf at `level`, below its own, that covers `l2`.
    fn narrowed(self, level: Level) -> Self {
        let within = self.l2.align_down(level.span()) - self.l2.align_down(self.level.span());
        Self {
            level,
            frame: self.frame + within,
            ..self
        }
    }

    /// The leaf a composed entry `value` at `level` describing the region from
    /// `l2` is.
    fn decoded(value: u64, level: Level, l2: PhysAddr) -> Self {
        let mut access = Access::empty();
        access.set(Access::WRITE, entry::writable(value));
        access.set(Access::EXECUTE, entry::executable(value));
        Self {
            l2,
            level,
            frame: entry::leaf_frame(value, level),
            access,
            memory: entry::memory(value, level),
        }
    }
}

/// What one description installed, to be taken back if it has to be.
#[derive(Debug)]
struct Made {
    /// The leaf put in place: the table, the entry and what it was made to
    /// say.
    leaf: Option<(u32, PageTableIndex, u64)>,
    /// The tables linked: the table linked into, the entry, and the table
    /// linked.
    links: [(u32, PageTableIndex, u32); 3],
    /// How many of `links` there are.
    count: usize,
}

impl Made {
    /// Nothing installed yet.
    const fn new() -> Self {
        Self {
            leaf: None,
            links: [(0, PageTableIndex::new_truncate(0), 0); 3],
            count: 0,
        }
    }

    /// Records a table linked.
    fn link(&mut self, table: u32, index: PageTableIndex, linked: u32) {
        if let Some(slot) = self.links.get_mut(self.count) {
            *slot = (table, index, linked);
            self.count += 1;
        }
    }

    /// The tables linked.
    fn links(&self) -> &[(u32, PageTableIndex, u32)] {
        &self.links[..self.count]
    }
}

/// Whether a composed leaf `value` lets the access `cause` describes through.
fn permits(value: u64, cause: NestedPageFault) -> bool {
    !(cause.write() && !entry::writable(value))
        && !(cause.instruction_fetch() && !entry::executable(value))
}

/// The level of the tables a composed entry at `level` names.
const fn under(level: Level) -> Option<Level> {
    match level {
        Level::Root => Some(Level::Pointer),
        Level::Pointer => Some(Level::Directory),
        Level::Directory => Some(Level::Page),
        Level::Page => None,
    }
}

/// Whether a composed entry is the mark of a table being retired, which
/// describes nothing and which nothing installs over.
const fn frozen(value: u64) -> bool {
    value & FROZEN != 0 && !entry::present(value)
}

/// The mark: a bit the page walker ignores in an entry that is not present.
const FROZEN: u64 = 1 << 62;

/// The registration a five-level root depends on the first entry of its
/// key's page by, as a whole.
const WHOLE: usize = 1;

/// Entries in one composed table.
const ENTRIES: u16 = 512;

/// Slots in the tracker: twice the pool's frames, so that it is never more
/// than half full while every table shadows a page of its own.
const TRACKED: usize = 16_384;

/// How many of the guest's pages may be pending before the barrier for them
/// is passed without waiting for a flush point.
const PENDING_LIMIT: u32 = 64;

/// How many writes to one of the guest's tables, with no description passing
/// through a table composed from it in between, make it written too often to
/// watch.
const FLOOD: u32 = 32;

/// The pool is short when fewer than one frame in this many is free.
const LOW_WATER: u32 = 8;

/// The pool is short when this many frames wait to be freed.
const RETIRED_LIMIT: u32 = 256;

/// How many steps a description takes before giving up on a tree that keeps
/// changing under it.
const ATTEMPTS: usize = 64;

/// Bytes in a page.
const PAGE: u64 = 4096;

/// The end of the queue of tables to retire.
const NONE: u32 = u32::MAX;

const _: () = {
    /// Refuses a type that more than one processor cannot share.
    const fn shared<T: Send + Sync>() {}
    shared::<Composer>();
};
