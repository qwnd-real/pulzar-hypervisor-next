def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (p, old[:200], s.count(old))
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)


edit('crates/npt/src/tree/mod.rs', [
("""    /// Where a guest physical address really is, or `None` if nothing describes
    /// it yet.
    ///
    /// `None` is not a failure: a guest's memory is described as it is touched,
    /// so an address it has not touched has no translation.
    ///
    /// # Errors
    ///
    /// [`NptError::Unreachable`] if the window does not reach one of these
    /// tables, which is a broken window rather than anything about `gpa`.
    pub(crate) fn translate(""", """    /// The leaf describing the region `gpa` is in, or `None` if nothing
    /// describes it yet.
    ///
    /// # Errors
    ///
    /// [`NptError::Unreachable`] if the window does not reach one of these
    /// tables.
    pub(crate) fn leaf(&self, gpa: PhysAddr) -> Result<Option<Leaf>, NptError> {
        let at = self.find(gpa)?;
        if !entry::present(at.value) {
            return Ok(None);
        }
        let mut access = Access::empty();
        access.set(Access::WRITE, entry::writable(at.value));
        access.set(Access::EXECUTE, entry::executable(at.value));
        Ok(Some(Leaf {
            base: gpa.align_down(at.level.span()),
            level: at.level,
            frame: entry::leaf_frame(at.value, at.level),
            access,
            tracked: entry::tracked(at.value),
        }))
    }

    /// Where a guest physical address really is, or `None` if nothing describes
    /// it yet.
    ///
    /// `None` is not a failure: a guest's memory is described as it is touched,
    /// so an address it has not touched has no translation.
    ///
    /// # Errors
    ///
    /// [`NptError::Unreachable`] if the window does not reach one of these
    /// tables, which is a broken window rather than anything about `gpa`.
    pub(crate) fn translate("""),
])

edit('crates/npt/src/lib.rs', [
("""    pub fn translate(&self, gpa: PhysAddr) -> Result<Option<Translation>, NptError> {
        let _held = self.map.read();
        self.tree.translate(gpa)
    }""", """    pub fn translate(&self, gpa: PhysAddr) -> Result<Option<Translation>, NptError> {
        let _held = self.map.read();
        self.tree.translate(gpa)
    }

    /// The leaf these tables describe the region `gpa` is in with, or `None`
    /// if nothing describes it yet.
    ///
    /// What a table composed out of these and a guest's own nested tables
    /// for a guest of its own may say of the memory there is no more than
    /// this: the same frames, at most these permissions, and a region no
    /// larger. Unlike [`Npt::translate`] a page whose writes are watched is
    /// not writable here, because a composed table writing it would write it
    /// unseen.
    ///
    /// # Errors
    ///
    /// [`NptError::Unreachable`] if the window does not reach one of these
    /// tables.
    pub fn leaf(&self, gpa: PhysAddr) -> Result<Option<Leaf>, NptError> {
        // Held for the reason `translate` holds it: the tree standing still.
        let _held = self.map.read();
        self.tree.leaf(gpa)
    }"""),
("""/// Why a guest physical address could not be described.""", """/// One leaf of a guest's nested tables, as [`Npt::leaf`] answers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leaf {
    /// Where the region it describes begins, in the guest's memory.
    pub base: PhysAddr,
    /// The level it describes the region at, which is how large it is.
    pub level: Level,
    /// Where the memory behind the region begins.
    pub frame: PhysAddr,
    /// What the guest may do there without an exit.
    pub access: Access,
    /// Whether the guest's writes there are watched.
    pub tracked: bool,
}

impl Leaf {
    /// How many bytes it describes.
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.level.span()
    }
}

/// Why a guest physical address could not be described."""),
])
print('ok')
