//! Walks of the nested page tables a guest keeps for a guest of its own.
//!
//! A guest that runs a guest of its own with nested paging translates that
//! guest's physical addresses through tables of its own, in the format its own
//! paging mode gives them. They are walked here as the processor walks them at
//! the nested level, which is not quite how it walks a guest's own page
//! tables:
//!
//! - every access is a user access, so every entry has to permit one, and the
//!   guest's write protection does not come into it — except under the
//!   guest-mode execute trap, where an entry marked supervisor permits every
//!   access and one marked user denies only the guest's guest's supervisor code
//!   execution, as the processor's own protection from executing user pages
//!   would;
//! - an access the guest's guest makes to its own page tables is a write,
//!   because the processor may have to record an access in them;
//! - execution is denied only where the guest has enabled no-execute, and the
//!   bit is reserved where it has not;
//! - an address bit beyond the physical width the guest is shown is a reserved
//!   bit.
//!
//! The walk records the accesses it makes in the guest's entries as the
//! processor would — accessed on every entry used, dirty on the leaf of a
//! write — with a compare-exchange that starts the walk over where the guest
//! changed the entry meanwhile. And it keeps every entry it read, as it was
//! once the access was recorded in it, for whatever is derived from the walk to
//! be checked against later.
//!
//! # Only the guest's own memory holds a table
//!
//! The guest names its tables by addresses it calls physical, and a table is
//! read only where that address is ordinary memory of the guest's at that very
//! address. Anything else — the hypervisor's memory the guest sees as zeroes, a
//! device, a page given to the guest over a frame of its own, nothing at all —
//! reads as zeroes here, which describe nothing. For the first of those that is
//! exactly what the guest reads there; for the rest it is a guest keeping its
//! tables somewhere no guest keeps tables, told that they describe nothing.
//!
//! What that buys is that every entry a walk that found a leaf went through is
//! one whose bytes are the guest's own, at the same address in the window as in
//! the guest's memory: zeroes describe nothing, so a page that read as zeroes
//! never has an entry in a walk that went on past it. Which is what lets the
//! entries be read again where they are, and the pages holding them be
//! watched.
//!
//! # Remembered pages
//!
//! Finding that a page is ordinary memory of the guest's asks the nested tables
//! for the guest and the hypervisor's own page tables, each under the lock it
//! is kept by. A guest's nested tables are a handful of pages walked over and
//! over, so what was found is remembered by whoever walks ([`Remembered`]), and
//! believed for as long as the description of the guest's memory has not been
//! made stricter since — which is what that description promises of anything
//! found while it read the same.

use core::cell::RefCell;

use npt::nested::{Chain, Link, NptFormat};
use x86_64::{PhysAddr, structures::idt::PageFaultErrorCode};

use super::{Mapped, Tables, Walk, WalkError, legacy, long, pae};
use crate::{
    Access, Addressing, MemoryError, Physical,
    access::{Permissions, designates_shadow_stack},
};

/// A guest's nested page tables, and what of the machine the guest is shown
/// decides how they are walked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a separate feature of the machine the guest is shown"
)]
pub struct NestedTables {
    /// The format the guest's paging mode gives them.
    pub format: NptFormat,
    /// Their root, as the guest names it in its block's nested table root.
    pub root: u64,
    /// Whether the guest has enabled no-execute.
    pub nxe: bool,
    /// The physical address width the guest is shown.
    pub physical_bits: u8,
    /// Whether the guest is shown 1 GiB pages.
    pub gib_pages: bool,
    /// Whether the guest's guest runs with the guest-mode execute trap, which
    /// changes what the guest's entries' user bits mean.
    pub gmet: bool,
    /// Whether the guest's guest runs with the supervisor shadow-stack check,
    /// under which its shadow-stack accesses reach only the pages the guest's
    /// entries mark for one.
    pub shadow_stack: bool,
}

/// An access of a guest's guest, as the guest's nested tables judge it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NestedAccess {
    /// What the access is: a write for one to the guest's guest's own page
    /// tables.
    pub access: Access,
    /// Whether the guest's guest makes it at a supervisor privilege, which
    /// the tables tell apart only under the guest-mode execute trap, and there
    /// only for an instruction fetch.
    pub supervisor: bool,
    /// Whether it is a supervisor shadow-stack access, which the tables
    /// judge only where the guest's guest runs with the supervisor
    /// shadow-stack check.
    pub shadow_stack: bool,
}

/// What a walk of a guest's nested tables came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Walked {
    /// The tables translate the address and permit the access.
    Leaf(NestedLeaf),
    /// The tables refuse the access: the entry the walk stopped at was not
    /// present, or was present and refused it — because a bit it holds is
    /// reserved, where `reserved` says so, or because it or one above it does
    /// not permit the access.
    Refused {
        /// Whether the entry the walk stopped at was present.
        present: bool,
        /// Whether it stopped at a reserved bit.
        reserved: bool,
        /// Whether the leaf it stopped at marks its page for a supervisor
        /// shadow stack, under the supervisor shadow-stack check.
        supervisor_shadow_stack: bool,
    },
    /// The address is beyond any the tables of their format translate.
    Beyond,
}

/// The leaf a walk of a guest's nested tables ended at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NestedLeaf {
    /// Where, in what the guest calls physical, the region the leaf describes
    /// begins.
    pub base: PhysAddr,
    /// How many bytes the leaf describes.
    pub size: u64,
    /// What the entries on the way to it, and it, permit: a write where every
    /// one of them does, execution where none denies it.
    pub access: npt::Access,
    /// Whether every entry on the way to it, and it, marks the region user:
    /// what the guest-mode execute trap denies the guest's guest's supervisor
    /// code execution from. Without the trap the walk refuses every access
    /// through an entry that does not.
    pub user: bool,
    /// Whether the leaf records a write through it, this walk's included.
    pub dirty: bool,
    /// The entry of the guest's page-attribute table the leaf selects.
    pub memory: u8,
    /// Whether the leaf marks its page for a supervisor shadow stack: it is
    /// no-execute and supervisor, under entries that all permit a write.
    pub shadow_stack: bool,
}

/// What a processor walking guests' nested tables found to be ordinary memory
/// of the guest's lately, and whether the guest may write each page.
///
/// Believed for as long as the description of the guest's memory reads the
/// same count of tightenings it read when the page was found, and forgotten
/// all at once when it does not. Kept by the walker rather than shared: a
/// processor walks its own guest's guests' tables, and what it found costs it
/// nothing to find again on the rare occasion it has to.
#[derive(Clone, Copy, Debug)]
pub struct Remembered {
    /// The count of tightenings the pages were found under.
    epoch: u64,
    /// The pages, each with [`VALID`] set and [`WRITABLE`] where the guest
    /// may write it; zero for room that holds none.
    pages: [u64; REMEMBERED],
    /// Where the next page found goes, the one found longest ago giving way.
    next: usize,
}

impl Remembered {
    /// Nothing remembered.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            epoch: 0,
            pages: [0; REMEMBERED],
            next: 0,
        }
    }

    /// Whether the guest may write `page`, found to be ordinary memory of its
    /// own under `epoch` — or `None` where that is not remembered.
    fn recall(&mut self, epoch: u64, page: u64) -> Option<bool> {
        if self.epoch != epoch {
            self.forget(epoch);
            return None;
        }
        self.pages
            .iter()
            .find(|&&held| held & VALID != 0 && held & !OFFSET == page)
            .map(|&held| held & WRITABLE != 0)
    }

    /// Remembers `page` as ordinary memory of the guest's, which it may write
    /// where `writable` says so, found under `epoch`.
    fn remember(&mut self, epoch: u64, page: u64, writable: bool) {
        if self.epoch != epoch {
            self.forget(epoch);
        }
        self.pages[self.next] = page | VALID | if writable { WRITABLE } else { 0 };
        self.next = (self.next + 1) % REMEMBERED;
    }

    /// Forgets every page, from here on remembering pages found under
    /// `epoch`.
    fn forget(&mut self, epoch: u64) {
        *self = Self {
            epoch,
            ..Self::new()
        };
    }
}

impl Default for Remembered {
    fn default() -> Self {
        Self::new()
    }
}

/// Walks the guest's nested tables `tables` for the guest's guest's physical
/// address `l2`, for `access`, through `physical`, the guest's memory.
///
/// Where `update` says so, the access is recorded in the entries as the
/// processor records it; otherwise the walk only reads. Every entry of a walk
/// that found a leaf is in `chain` afterwards, from the top down, as it was
/// once the access was recorded in it; `chain` is left as it was otherwise.
///
/// # Errors
///
/// [`MemoryError::Npt`] or [`MemoryError::Paging`] if the guest's memory could
/// not be asked about, which says nothing about the guest's tables.
pub fn walk_nested(
    physical: Physical<'_>,
    remembered: &mut Remembered,
    tables: NestedTables,
    l2: u64,
    access: NestedAccess,
    update: bool,
    chain: &mut Chain,
) -> Result<Walked, MemoryError> {
    let nesting = Nesting {
        physical,
        remembered: RefCell::new(remembered),
    };
    let recording = Recording::new(&nesting);
    let walked = walk(&recording, tables, l2, access, update)?;
    if matches!(walked, Walked::Leaf(_)) {
        *chain = Chain::new();
        for link in recording.links() {
            // SAFETY: the walk found a leaf, so every entry it went through was
            // present — and the guest's memory reads as zeroes, which are not,
            // wherever it is not ordinary memory of the guest's at that very
            // address. So the link's page is the guest's own and the window
            // the guest's memory was reached through reaches it at that
            // address, which is the window whoever this chain is handed to
            // reads through.
            unsafe { chain.push(link) };
        }
    }
    Ok(walked)
}

/// The walk itself, over any entries, recorded.
fn walk<E: Entries>(
    recording: &Recording<'_, E>,
    tables: NestedTables,
    l2: u64,
    access: NestedAccess,
    update: bool,
) -> Result<Walked, MemoryError> {
    if l2 >= reach(tables.format) {
        return Ok(Walked::Beyond);
    }
    let shadow_stack = tables.shadow_stack && access.shadow_stack;
    let addressing = Addressing::nested(&tables, access.supervisor, shadow_stack);
    loop {
        recording.clear();
        let mut walk = Walk {
            tables: recording,
            addressing: &addressing,
            linear: l2,
            access: Some(access.access),
            update,
            shadow_stack,
            permissions: Permissions::new(),
        };
        let attempt = match tables.format {
            NptFormat::Legacy2 { .. } => legacy::walk(&mut walk),
            NptFormat::Pae3 => pae::walk(&mut walk),
            NptFormat::Long4 => long::walk(&mut walk, false),
            NptFormat::Long5 => long::walk(&mut walk, true),
        };
        match attempt {
            Ok(mapped) => return Ok(Walked::Leaf(leaf(tables.format, recording, mapped))),
            Err(WalkError::Retry) => {}
            Err(WalkError::Memory(MemoryError::PageFault { error_code, .. })) => {
                let code = PageFaultErrorCode::from_bits_truncate(u64::from(error_code));
                let present = code.contains(PageFaultErrorCode::PROTECTION_VIOLATION);
                let reserved = code.contains(PageFaultErrorCode::MALFORMED_TABLE);
                // A permission refusal is the walk's last word on the leaf,
                // so the entries read reach it; any other stopped earlier.
                let links = recording.links.borrow();
                return Ok(Walked::Refused {
                    present,
                    reserved,
                    supervisor_shadow_stack: tables.shadow_stack
                        && present
                        && !reserved
                        && marks_shadow_stack(tables.format, &links.entries[..links.len]),
                });
            }
            Err(WalkError::Memory(error)) => return Err(error),
        }
    }
}

/// The leaf a walk that went through the entries `recording` holds ended at,
/// having translated to `mapped`.
fn leaf<E: Entries>(format: NptFormat, recording: &Recording<'_, E>, mapped: Mapped) -> NestedLeaf {
    let links = recording.links.borrow();
    let entries = &links.entries[..links.len];
    // The levels the walk did not go down to, below the leaf.
    let skipped = format.depth().saturating_sub(entries.len());
    let shift = PAGE_SHIFT
        + match format {
            NptFormat::Legacy2 { .. } => LEGACY_INDEX_BITS,
            _ => INDEX_BITS,
        } * u32::try_from(skipped).unwrap_or(0);
    let size = 1 << shift;
    let shadow_stack = marks_shadow_stack(format, entries);
    let leaf = entries.last().map_or(0, |&(_, value)| value);
    // The four pointers of the physical-address extension carry no
    // permissions.
    let permitting = entries
        .iter()
        .skip(usize::from(format == NptFormat::Pae3))
        .map(|&(_, value)| value);
    let (mut access, mut user) = (npt::Access::all(), true);
    for value in permitting {
        if value & WRITE == 0 {
            access.remove(npt::Access::WRITE);
        }
        if value & NO_EXECUTE != 0 {
            access.remove(npt::Access::EXECUTE);
        }
        user &= value & USER != 0;
    }
    let attribute = if shift == PAGE_SHIFT {
        PAT_SMALL
    } else {
        PAT_LARGE
    };
    let memory = u8::from(leaf & WRITE_THROUGH != 0)
        | u8::from(leaf & CACHE_DISABLE != 0) << 1
        | u8::from(leaf & attribute != 0) << 2;
    NestedLeaf {
        base: PhysAddr::new_truncate(mapped.gpa.as_u64() & !(size - 1)),
        size,
        access,
        user,
        dirty: leaf & DIRTY != 0,
        memory,
        shadow_stack,
    }
}

/// Whether the last of `entries`, which a walk of `format` read from the top
/// down to a leaf, marks its page for a supervisor shadow stack.
fn marks_shadow_stack(format: NptFormat, entries: &[(u64, u64)]) -> bool {
    let Some((&(_, leaf), above)) = entries.split_last() else {
        return false;
    };
    // The four pointers of the physical-address extension carry no
    // permissions.
    let above = above.iter().skip(usize::from(format == NptFormat::Pae3));
    designates_shadow_stack(
        leaf,
        above.into_iter().all(|&(_, value)| value & WRITE != 0),
    )
}

/// One past the highest address tables of `format` translate.
const fn reach(format: NptFormat) -> u64 {
    match format {
        NptFormat::Legacy2 { .. } | NptFormat::Pae3 => 1 << 32,
        NptFormat::Long4 => 1 << 48,
        NptFormat::Long5 => 1 << 57,
    }
}

/// Where the entries a walk of a guest's nested tables reads are.
trait Entries {
    /// The entry of `width` bytes at `address`.
    fn read(&self, address: PhysAddr, width: usize) -> Result<u64, MemoryError>;

    /// Makes the entry of `width` bytes at `address` say `new` if it still
    /// says `old`.
    fn replace(
        &self,
        address: PhysAddr,
        width: usize,
        old: u64,
        new: u64,
    ) -> Result<Replaced, MemoryError>;
}

/// What became of recording an access in an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Replaced {
    /// The entry records it.
    Done,
    /// The entry no longer said what the walk read, and the walk starts over.
    Lost,
    /// The entry is somewhere the guest may not write, so nothing records it
    /// and the walk goes on without.
    Refused,
}

/// A guest's memory, read the way its nested tables are.
struct Nesting<'a, 'r> {
    /// The guest's memory.
    physical: Physical<'a>,
    /// What the walker found of it lately.
    remembered: RefCell<&'r mut Remembered>,
}

impl Nesting<'_, '_> {
    /// Whether the page holding `address` is ordinary memory of the guest's
    /// at that very address, and whether the guest may write it — or `None`
    /// for a page that is anything else.
    fn own(&self, address: PhysAddr) -> Result<Option<bool>, MemoryError> {
        let page = address.align_down(PAGE);
        // Before the page is looked up, so that a tightening made while it
        // is leaves what was found looking stale rather than current.
        let epoch = self.physical.epoch();
        if let Some(writable) = self.remembered.borrow_mut().recall(epoch, page.as_u64()) {
            return Ok(Some(writable));
        }
        let own = self.physical.own(page)?;
        if let Some(writable) = own {
            self.remembered
                .borrow_mut()
                .remember(epoch, page.as_u64(), writable);
        }
        Ok(own)
    }
}

impl Entries for Nesting<'_, '_> {
    fn read(&self, address: PhysAddr, width: usize) -> Result<u64, MemoryError> {
        if self.own(address)?.is_none() {
            return Ok(0);
        }
        let mut bytes = [0; size_of::<u64>()];
        // SAFETY: the page is ordinary memory of the guest's at this very
        // address, which the window reaches as memory and nothing of this
        // hypervisor's holds a reference into; the guest may be writing the
        // entry meanwhile, and one naturally aligned entry is read in one
        // access, which is what the window's read is for.
        unsafe {
            self.physical
                .window()
                .read(address, &mut bytes[..width.min(size_of::<u64>())])
        }?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn replace(
        &self,
        address: PhysAddr,
        width: usize,
        old: u64,
        new: u64,
    ) -> Result<Replaced, MemoryError> {
        if self.own(address)? != Some(true) {
            return Ok(Replaced::Refused);
        }
        let window = self.physical.window();
        let replaced = if width == size_of::<u32>() {
            // SAFETY: as for the read, and the guest may write the page, so
            // the hypervisor writing the bits the processor would write there
            // is a write the guest is owed; one locked compare-exchange of one
            // aligned entry, which the guest's own writes may race.
            unsafe { window.replace32(address, narrow(old), narrow(new)) }?
        } else {
            // SAFETY: as for the doubleword.
            unsafe { window.replace64(address, old, new) }?
        };
        Ok(if replaced {
            Replaced::Done
        } else {
            Replaced::Lost
        })
    }
}

/// The low half of an entry of a format whose entries are four bytes.
fn narrow(value: u64) -> u32 {
    let [a, b, c, d, ..] = value.to_le_bytes();
    u32::from_le_bytes([a, b, c, d])
}

/// Entries read by one walk, from the top down, as they were once the walk
/// had recorded its access in them.
struct Recording<'e, E> {
    /// Where they are read from.
    entries: &'e E,
    /// What was read.
    links: RefCell<Links>,
}

/// The entries one walk read: where each is, and what it said.
#[derive(Clone, Copy, Debug)]
struct Links {
    entries: [(u64, u64); DEPTH],
    len: usize,
}

impl<'e, E: Entries> Recording<'e, E> {
    /// Nothing read yet, from `entries`.
    const fn new(entries: &'e E) -> Self {
        Self {
            entries,
            links: RefCell::new(Links {
                entries: [(0, 0); DEPTH],
                len: 0,
            }),
        }
    }

    /// Forgets what was read, for a walk starting over.
    fn clear(&self) {
        self.links.borrow_mut().len = 0;
    }

    /// Records that the entry at `address` said `value`.
    fn read(&self, address: PhysAddr, value: u64) {
        let mut links = self.links.borrow_mut();
        let len = links.len;
        if let Some(slot) = links.entries.get_mut(len) {
            *slot = (address.as_u64(), value);
            links.len += 1;
        }
    }

    /// Records that the entry at `address`, the last read, now says `value`.
    fn replaced(&self, address: PhysAddr, value: u64) {
        let mut links = self.links.borrow_mut();
        let last = links.len.checked_sub(1);
        if let Some(last) = last.and_then(|last| links.entries.get_mut(last))
            && last.0 == address.as_u64()
        {
            last.1 = value;
        }
    }

    /// What was read, as links of a chain: each entry names the table the
    /// next is in, and the last names none.
    fn links(&self) -> impl Iterator<Item = Link> + '_ {
        let links = *self.links.borrow();
        (0..links.len).map(move |at| {
            let (address, value) = links.entries[at];
            Link {
                page: PhysAddr::new_truncate(address & !OFFSET),
                offset: offset(address),
                value,
                table: links
                    .entries
                    .get(at + 1)
                    .filter(|_| at + 1 < links.len)
                    .map(|&(next, _)| PhysAddr::new_truncate(next & !OFFSET)),
            }
        })
    }

    /// Replaces an entry, recording what it says now where it was replaced.
    fn replace(
        &self,
        address: PhysAddr,
        width: usize,
        old: u64,
        new: u64,
    ) -> Result<bool, MemoryError> {
        Ok(match self.entries.replace(address, width, old, new)? {
            Replaced::Done => {
                self.replaced(address, new);
                true
            }
            Replaced::Lost => false,
            // The walk goes on, and what was read stays what the entry says.
            Replaced::Refused => true,
        })
    }
}

impl<E: Entries> Tables for Recording<'_, E> {
    fn read32(&self, address: PhysAddr) -> Result<u32, MemoryError> {
        let value = self.entries.read(address, size_of::<u32>())?;
        self.read(address, value);
        Ok(narrow(value))
    }

    fn read64(&self, address: PhysAddr) -> Result<u64, MemoryError> {
        let value = self.entries.read(address, size_of::<u64>())?;
        self.read(address, value);
        Ok(value)
    }

    fn replace32(&self, address: PhysAddr, old: u32, new: u32) -> Result<bool, MemoryError> {
        self.replace(address, size_of::<u32>(), u64::from(old), u64::from(new))
    }

    fn replace64(&self, address: PhysAddr, old: u64, new: u64) -> Result<bool, MemoryError> {
        self.replace(address, size_of::<u64>(), old, new)
    }
}

/// The byte of its page an address is at.
fn offset(address: u64) -> u16 {
    // Masked to the twelve bits of an offset within a page first.
    u16::try_from(address & OFFSET).unwrap_or(0)
}

/// How many pages a processor remembers.
const REMEMBERED: usize = 8;

/// The bit marking room in [`Remembered`] that holds a page.
const VALID: u64 = 1 << 0;

/// The bit marking a remembered page the guest may write.
const WRITABLE: u64 = 1 << 1;

/// The most entries any format's walk reads.
const DEPTH: usize = 5;

/// Bytes in a page.
const PAGE: u64 = 4096;

/// The bits of an address below its page.
const OFFSET: u64 = PAGE - 1;

/// Bits of an address below the smallest page.
const PAGE_SHIFT: u32 = 12;

/// Bits of an address one table of eight-byte entries indexes.
const INDEX_BITS: u32 = 9;

/// Bits of an address one table of four-byte entries indexes.
const LEGACY_INDEX_BITS: u32 = 10;

/// The bit of an entry permitting a write through it.
const WRITE: u64 = 1 << 1;

/// The bit of an entry marking what it describes user.
const USER: u64 = 1 << 2;

/// The bit of an entry denying execution through it.
const NO_EXECUTE: u64 = 1 << 63;

/// The bit of a leaf recording a write through it.
const DIRTY: u64 = 1 << 6;

/// The bits of a leaf selecting its memory type, lowest first.
const WRITE_THROUGH: u64 = 1 << 3;
/// See [`WRITE_THROUGH`].
const CACHE_DISABLE: u64 = 1 << 4;
/// The page-attribute bit of a leaf describing the smallest page.
const PAT_SMALL: u64 = 1 << 7;
/// The page-attribute bit of a leaf describing a larger one.
const PAT_LARGE: u64 = 1 << 12;

const _: () = assert!(
    NptFormat::Long5.depth() == DEPTH,
    "a walk reads no more entries than the deepest format has"
);

#[cfg(test)]
mod tests;
