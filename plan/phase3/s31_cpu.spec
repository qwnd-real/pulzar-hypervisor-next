/// [`PAT_ENTRIES`] as the value of `IA32_PAT`.
pub const PAT_POLICY: u64 = table(PAT_ENTRIES);
@@@@
/// [`PAT_ENTRIES`] as the value of `IA32_PAT`.
pub const PAT_POLICY: u64 = table(PAT_ENTRIES);

/// One entry of the page attribute table, as a page table entry selects it with
/// its `PAT`, `PCD` and `PWT` bits.
///
/// Always one of the eight: there is no way to make one that names an entry
/// the table does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatIndex(u8);

impl PatIndex {
    /// The entry every mapping of the hypervisor's own is made through, and
    /// write-back.
    pub const WRITE_BACK: Self = Self(0);

    /// The first entry of [`PAT_ENTRIES`] that names `memory_type`.
    ///
    /// Every memory type is named by some entry, which is asserted rather than
    /// handled.
    #[must_use]
    pub const fn of(memory_type: MemoryType) -> Self {
        let mut entry = 0;
        while entry < PAT_ENTRIES.len() - 1 && PAT_ENTRIES[entry] as u8 != memory_type as u8 {
            entry += 1;
        }
        Self::truncate(entry)
    }

    /// The entry `PAT:PCD:PWT` selects, out of those three bits of `index`.
    #[must_use]
    pub const fn truncate(index: usize) -> Self {
        /// The three bits a page table entry selects an entry with.
        const ENTRY: usize = 0b111;
        // Masked to three bits before it is narrowed, so nothing is lost.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the value is masked to three bits first"
        )]
        Self((index & ENTRY) as u8)
    }

    /// Which entry, from zero to seven.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// The memory type the entry names under [`PAT_POLICY`].
    #[must_use]
    pub const fn memory_type(self) -> MemoryType {
        PAT_ENTRIES[self.0 as usize]
    }
}
