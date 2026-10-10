/// `IA32_PAT`, whose eight entries name the cache type each `PAT:PCD:PWT`
/// combination in a page table entry selects.
const IA32_PAT: u32 = 0x277;

/// The one page attribute table layout every processor in the machine runs
/// with: write-back, write-through, uncached-minus, uncached, repeated for the
/// upper four entries.
///
/// It is the architecture's own layout after reset, chosen for that reason: it
/// is what firmware most likely already has, so establishing it usually writes
/// nothing at all, and it is the layout under which `PCD` and `PWT` alone name
/// a cache type. That in turn is why [`crate::CacheType`] needs no `PAT` bit,
/// whose position differs between 4 KiB and large pages.
pub const PAT_POLICY: u64 = 0x0007_0406_0007_0406;
@@@@
/// `IA32_PAT`, whose eight entries name the cache type each `PAT:PCD:PWT`
/// combination in a page table entry selects.
const IA32_PAT: u32 = 0x277;

/// A memory type an entry of the page attribute table can name, as the
/// architecture encodes it there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MemoryType {
    /// Uncached, and no range register can make it otherwise.
    Uncached = 0x00,
    /// Uncached, with writes gathered and sent in bursts.
    WriteCombining = 0x01,
    /// Cached for reads, with every write sent through to memory as well.
    WriteThrough = 0x04,
    /// Cached for reads, with writes sent to memory and not cached.
    WriteProtected = 0x05,
    /// Cached, with writes buffered.
    WriteBack = 0x06,
    /// Uncached, unless a range register allows write-combining.
    UncachedMinus = 0x07,
}

impl MemoryType {
    /// The type an entry of the table encoded as `encoding` names, or `None`
    /// for an encoding the architecture reserves.
    #[must_use]
    pub const fn from_encoding(encoding: u8) -> Option<Self> {
        Some(match encoding {
            0x00 => Self::Uncached,
            0x01 => Self::WriteCombining,
            0x04 => Self::WriteThrough,
            0x05 => Self::WriteProtected,
            0x06 => Self::WriteBack,
            0x07 => Self::UncachedMinus,
            _ => return None,
        })
    }
}

/// What each of the eight entries of the one page attribute table every
/// processor in the machine runs with names, in entry order.
///
/// The four entries `PCD` and `PWT` select on their own are the architecture's
/// layout after reset — write-back, write-through, uncached-minus, uncached —
/// so a mapping that leaves the `PAT` bit clear has the type those two bits
/// name under the reset layout as well. That is why [`crate::CacheType`] needs
/// no `PAT` bit, whose position differs between 4 KiB and large pages.
///
/// The four the `PAT` bit selects hold every type the reset layout lacks:
/// write-combining and write-protected, besides write-back and uncached again.
/// Nothing of the hypervisor's own sets that bit; what does is a guest's
/// guest's memory, whose type is the one the guest chose for it and has to be
/// expressible whatever the guest chose.
pub const PAT_ENTRIES: [MemoryType; 8] = [
    MemoryType::WriteBack,
    MemoryType::WriteThrough,
    MemoryType::UncachedMinus,
    MemoryType::Uncached,
    MemoryType::WriteBack,
    MemoryType::WriteCombining,
    MemoryType::WriteProtected,
    MemoryType::Uncached,
];

/// [`PAT_ENTRIES`] as the value of `IA32_PAT`.
pub const PAT_POLICY: u64 = table(PAT_ENTRIES);

/// The value `IA32_PAT` has after reset: write-back, write-through,
/// uncached-minus, uncached, repeated for the upper four entries.
///
/// What a processor coming out of reset finds there, and so what a guest's
/// own copy of the register holds when its processor is reset.
pub const PAT_AT_RESET: u64 = 0x0007_0406_0007_0406;

/// The value of `IA32_PAT` whose entries name `entries`, in entry order.
const fn table(entries: [MemoryType; 8]) -> u64 {
    let mut value = 0;
    let mut entry = 0;
    while entry < entries.len() {
        value |= (entries[entry] as u64) << (entry as u32 * u8::BITS);
        entry += 1;
    }
    value
}
@@@@
/// Establishes [`PAT_POLICY`] on the calling processor.
///
/// Reports whether it had to be written, which is worth logging on the boot
/// processor: a firmware that reprograms the page attribute table is unusual
/// enough to want a record of, and an application processor that needs a write
/// when the boot processor did not means the two started from different state.
///
/// Nothing is written when the register already holds the policy, which is the
/// common case and the only one that costs nothing.
@@@@
/// Establishes [`PAT_POLICY`] on the calling processor.
///
/// Reports whether it had to be written. A processor fresh from firmware needs
/// the write, the policy's upper half not being the reset layout; one that
/// already holds the policy — the boot processor once the loader has run on it
/// — writes nothing, which is the only case that costs nothing.
