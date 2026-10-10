def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (p, old[:200], s.count(old))
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)


edit('crates/nested/src/merge.rs', [
("""    /// The guest's page-attribute table, which is its guest's too while the
    /// guest translates its guest's memory itself.
    pub pat: u64,""", """    /// The page-attribute table the guest's guest's memory types go through:
    /// the guest's own, which is its guest's too while the guest translates
    /// its guest's memory itself, or the guest's guest's own out of the
    /// guest's block where the guest gives it nested paging.
    pub pat: u64,"""),
("""    /// The tables the guest's guest's physical addresses are translated by.
    pub nested_cr3: PhysAddr,""", """    /// The tables the guest's guest's physical addresses are translated by:
    /// the guest's memory's own, or the tree composed from the guest's tables
    /// for its guest where the guest gives it nested paging.
    pub nested_cr3: PhysAddr,"""),
("""/// The tables the guest's guest's physical addresses are translated by, and
/// the page-attribute table its memory types go through.
///
/// The guest's guest translates its own linear addresses with tables the guest
/// maintains for it, into what the guest calls physical — so it runs on the
/// guest's own tables, and its memory types are the guest's.""", """/// The tables the guest's guest's physical addresses are translated by, and
/// the page-attribute table its memory types go through, as the context says.
///
/// Without nested paging of the guest's, the guest's guest translates its own
/// linear addresses with tables the guest maintains for it, into what the
/// guest calls physical — so it runs on the guest's own memory's tables, and
/// its memory types are the guest's. With it, the guest's guest's physical
/// addresses are the guest's tables' to translate, so it runs on the tables
/// composed from them, and its memory types are its own table's combined with
/// what the guest's tables select."""),
])

edit('crates/nested/src/reflect.rs', [
("""//! the guest's guest's, as a machine of its own leaves them, and so are the
//! speculation controls and — without nested paging for its guest —
//! the page-attribute table, which are registers both levels share there.""", """//! the guest's guest's, as a machine of its own leaves them, and so are the
//! speculation controls and — without nested paging for its guest —
//! the page-attribute table, which are registers both levels share there.
//! With nested paging for its guest the page-attribute table is its guest's
//! own, which goes back into the guest's block as the processor writes it
//! there, and the guest's own is left as it was."""),
("""        put(offset_of!(SaveArea, cr2), &save.cr2.to_le_bytes())?;""", """        put(offset_of!(SaveArea, cr2), &save.cr2.to_le_bytes())?;
        if held.paging().is_some() {
            put(offset_of!(SaveArea, g_pat), &save.g_pat.to_le_bytes())?;
        }"""),
])
print('ok')
