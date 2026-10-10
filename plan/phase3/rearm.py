p = 'crates/npt/src/nested/tracker.rs'
s = open(p, encoding='utf-8').read()


def rep(old, new):
    global s
    assert s.count(old) == 1, (old[:200], s.count(old))
    s = s.replace(old, new)


rep("""    /// Registers `shadow` for `page`, which `shadows` keeps the list of, and
    /// starts watching the page's writes where nothing was watching them.
    ///""", """    /// Registers `shadow` for `page`, which `shadows` keeps the list of, and
    /// starts watching the page's writes where nothing was watching them.
    ///
    /// A page already in the table is asked again whether its writes are
    /// watched, and is watched afresh where they are not: these tables
    /// describe a page some other way when it stops being the guest's memory
    /// for a while, and the tables shadowing it from before are emptied for
    /// that, but its slot may outlast them in a tree no processor has entered
    /// since.
    ///""")

rep("""        let slot = if let Some(slot) = self.find(page) {
            slot
        } else {""", """        let slot = if let Some(slot) = self.find(page) {
            if !npt.watching(page) {
                npt.track(page).map_err(Refused::Untracked)?;
                // Watched again from now, which no barrier already passed or
                // being passed is for.
                if self.slots[slot].tier == Tier::Tracked as u32 {
                    self.pending += 1;
                }
                self.slots[slot].tier = Tier::Pending as u32;
                self.note(page);
            }
            slot
        } else {""")
open(p, 'w', encoding='utf-8', newline='').write(s)

p = 'crates/npt/src/lib.rs'
s = open(p, encoding='utf-8').read()
rep("""    /// Stops watching the writes of one page, describing it as the guest's
    /// memory again.""", """    /// Whether the writes of `page` are watched, as these tables say now.
    ///
    /// A page these tables cannot be walked to is answered as not watched,
    /// which is the answer that makes a caller watch it rather than rely on
    /// it.
    pub(crate) fn watching(&self, page: PhysAddr) -> bool {
        // Held for the reason `translate` holds it: the tree standing still.
        let _held = self.map.read();
        self.tree.tracked(page).unwrap_or(false)
    }

    /// Stops watching the writes of one page, describing it as the guest's
    /// memory again.""")
open(p, 'w', encoding='utf-8', newline='').write(s)
print('ok')
