//! The entry point the firmware leaves behind: which of the two encodings
//! named the table, and what the bytes state about it.
//!
//! The encodings sign what they state — an anchor, a length the entry claims
//! for its own bytes, and the checksum that length reaches — so a reader
//! validates what it found before trusting the table it names. What the
//! encodings do not say is honored nowhere here: whether the table's bytes
//! are reachable is the caller's to prove, and the one caution past the
//! encodings' letter — how large a stated table extent is believed — is the
//! sanity a reader applies against firmware that states more than it can
//! hold.

use heapless::Vec;
use spoof::Seed;
use x86_64::PhysAddr;

use super::{
    plan::{self, Edit, EditPlan, MAX_EDITS},
    walk::Structures,
};
use crate::SmbiosError;

/// How much of an entry point is read to validate it: the longest field the
/// encodings define, and so the read a caller reaches the bytes with.
pub const ENTRY_BYTES: usize = 32;

/// How large a stated table extent is believed, which the encodings leave to
/// whoever trusts them: a table the size of the whole low megabyte is larger
/// than every firmware files, and the walk's own extents bound the rest.
const SCAN_CEILING: usize = 1 << 20;

const ANCHOR_3: [u8; 5] = *b"_SM3_";
const ANCHOR_2: [u8; 4] = *b"_SM_";
const INTERIM_ANCHOR: [u8; 5] = *b"_DMI_";

/// The lengths the 3.0 encoding declares for the bytes it signs.
const VISIBLE_3: core::ops::RangeInclusive<u8> = 0x18..=0x20;

/// The lengths the 2.x encoding declares for the bytes it signs.
const VISIBLE_2: core::ops::RangeInclusive<u8> = 0x1e..=0x20;

/// Offsets of the 3.0 entry point: the length it claims, the version pair it
/// names, the extent it states for its table, and the table address.
const LENGTH_3: usize = 0x06;
const VERSION_3: usize = 0x07;
const EXTENT_3: usize = 0x0c;
const TABLE_3: usize = 0x10;

/// Offsets of the 2.x entry point: the length and version its surrounding
/// half claims, and then — the part a reader stands on whatever that half
/// says — where the interim anchor stands, the extent and address and count
/// it guards, and the packed version it still carries.
const LENGTH_2: usize = 0x05;
const VERSION_2: usize = 0x06;
const INTERIM_2: usize = 0x10;
const EXTENT_2: usize = 0x16;
const TABLE_2: usize = 0x18;
const COUNT_2: usize = 0x1c;
const PACKED_2: usize = 0x1e;

/// How many bytes the interim anchor and its guarded fields stand over, its
/// checksum included.
const INTERIM_SPAN_2: usize = 0x0f;

/// Validates bytes as a 3.0 entry point and answers the table it names.
///
/// What is signed is the anchor, the length the entry claims for its own
/// bytes, and the checksum over that much. The table is refused where the
/// entry places nothing — the null address — or beyond what a physical
/// address can answer, each being a placement no reader follows.
///
/// # Errors
///
/// [`SmbiosError::BadEntryPoint`] when any of what the encodings sign does
/// not check out, or where the table is placed nowhere a reader can stand.
pub fn v3_entry(
    bytes: &[u8; ENTRY_BYTES],
    entry_point: PhysAddr,
) -> Result<SmbiosTable, SmbiosError> {
    if bytes[..ANCHOR_3.len()] != ANCHOR_3
        || !VISIBLE_3.contains(&bytes[LENGTH_3])
        || !checksums(&bytes[..usize::from(bytes[LENGTH_3])])
    {
        return Err(refused(entry_point));
    }
    let limit = stated(field::<4>(bytes, EXTENT_3)).min(SCAN_CEILING);
    let table = match PhysAddr::try_new(u64::from_le_bytes(field::<8>(bytes, TABLE_3))) {
        Ok(table) if !table.is_null() => table,
        _ => return Err(refused(entry_point)),
    };
    Ok(SmbiosTable {
        layout: Layout::Le64,
        version: (bytes[VERSION_3], bytes[VERSION_3 + 1]),
        entry_point,
        table,
        limit,
        count: None,
    })
}

/// Validates bytes as a 2.x entry point and answers the table it names.
///
/// The interim anchor and the span it guards are what a reader stands on
/// however the entry's surrounding half reads: firmware writes entries
/// whose `_SM_` half fails its own checksum, and the table still walks from
/// the guarded fields — with the version, then, read from the packed byte
/// the guard covers, as an operating system gathers it when the anchor
/// misread.
///
/// # Errors
///
/// [`SmbiosError::BadEntryPoint`] when the interim anchor or the bytes it
/// guards do not check out, or where the guarded table field names no
/// address at all.
pub fn v2_entry(
    bytes: &[u8; ENTRY_BYTES],
    entry_point: PhysAddr,
) -> Result<SmbiosTable, SmbiosError> {
    if bytes[INTERIM_2..INTERIM_2 + INTERIM_ANCHOR.len()] != INTERIM_ANCHOR
        || !checksums(&bytes[INTERIM_2..INTERIM_2 + INTERIM_SPAN_2])
    {
        return Err(refused(entry_point));
    }
    let limit = usize::from(u16::from_le_bytes(field::<2>(bytes, EXTENT_2)));
    let table = PhysAddr::new(u64::from(u32::from_le_bytes(field::<4>(bytes, TABLE_2))));
    if table.is_null() {
        return Err(refused(entry_point));
    }
    Ok(SmbiosTable {
        layout: Layout::Le32,
        count: Some(u16::from_le_bytes(field::<2>(bytes, COUNT_2))),
        version: legacy_version(bytes).unwrap_or_else(|| packed_version(bytes)),
        entry_point,
        table,
        limit,
    })
}

/// The version the entry's surrounding half claims, in the length that half
/// declares, with the versions firmware has long named but not meant corrected.
fn legacy_version(bytes: &[u8; ENTRY_BYTES]) -> Option<(u8, u8)> {
    if bytes[..ANCHOR_2.len()] != ANCHOR_2
        || !VISIBLE_2.contains(&bytes[LENGTH_2])
        || !checksums(&bytes[..usize::from(bytes[LENGTH_2])])
    {
        return None;
    }
    Some(corrected((bytes[VERSION_2], bytes[VERSION_2 + 1])))
}

/// The version an interim-only entry carries, in the two packed hex digits
/// the encodings reserve for it.
const fn packed_version(bytes: &[u8; ENTRY_BYTES]) -> (u8, u8) {
    (bytes[PACKED_2] >> 4, bytes[PACKED_2] & 0x0f)
}

/// Versions entries have named for themselves since long before they meant
/// them; every one is the reading a reader makes of an entry, not what the
/// entry wrote.
const fn corrected(version: (u8, u8)) -> (u8, u8) {
    match version {
        (2, 0x1f | 0x21) => (2, 3),
        (2, 0x33) => (2, 6),
        version => version,
    }
}

/// Whether bytes sum to nothing, which is all any of the encodings' checksums
/// say: the sum of the signed span including the checksum byte itself.
fn checksums(bytes: &[u8]) -> bool {
    let sum: u32 = bytes.iter().map(|&byte| u32::from(byte)).sum();
    sum.is_multiple_of(256)
}

/// The one error any refusal of entry-point bytes is: the entry point the
/// failed bytes were handed over from.
fn refused(entry_point: PhysAddr) -> SmbiosError {
    SmbiosError::BadEntryPoint {
        entry_point: entry_point.as_u64(),
    }
}

/// The little-endian field of `N` bytes standing at `at`, read in one place
/// so the offsets above name fields and not byte arithmetic. The offsets are
/// the ones the tests read through every field of, in range of the read.
fn field<const N: usize>(bytes: &[u8; ENTRY_BYTES], at: usize) -> [u8; N] {
    let mut value = [0; N];
    value.copy_from_slice(&bytes[at..at + N]);
    value
}

/// An extent stated in four bytes, widened for the caller's readings: a
/// widening, since a 32-bit extent is held whole by the 64-bit `usize`
/// every target this crate is built for.
const fn stated(bytes: [u8; 4]) -> usize {
    let extent = u32::from_le_bytes(bytes);
    extent as usize
}

/// How wide the table address an entry point carries is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// The 2.x encoding's 32-bit field, which is why a table it names sits
    /// under 4 GiB whatever the machine.
    Le32,
    /// The 3.0 encoding's 64-bit field.
    Le64,
}

/// What an entry point states about its table: where the entry point and the
/// table sit, what a walk owes to, and how the version reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmbiosTable {
    layout: Layout,
    version: (u8, u8),
    entry_point: PhysAddr,
    table: PhysAddr,
    limit: usize,
    count: Option<u16>,
}

impl SmbiosTable {
    /// How wide the entry point's table address is written.
    #[must_use]
    pub const fn layout(&self) -> Layout {
        self.layout
    }

    /// The specification version the entry names, major then minor — with
    /// the 2.x encoding's later corrections beneath it, where they apply.
    #[must_use]
    pub const fn version(&self) -> (u8, u8) {
        self.version
    }

    /// The physical address the entry point bytes were handed over from.
    #[must_use]
    pub const fn entry_point(&self) -> PhysAddr {
        self.entry_point
    }

    /// The physical address the entry point names the table at.
    #[must_use]
    pub const fn table(&self) -> PhysAddr {
        self.table
    }

    /// How many bytes the entry states the table spans, past whatever the
    /// caller has already cautioned.
    #[must_use]
    pub const fn limit(&self) -> usize {
        self.limit
    }

    /// The structure count the entry carries, where the encoding declares
    /// one — which the 3.0 encoding does not, leaving the walk to answer for
    /// the table's end itself.
    #[must_use]
    pub const fn count(&self) -> Option<u16> {
        self.count
    }

    /// The structures the table holds, over bytes the caller has already
    /// reached through the table's address and the extent the entry stated.
    #[must_use]
    pub fn structures<'a>(&self, bytes: &'a [u8]) -> Structures<'a> {
        Structures::new(bytes, self.count)
    }

    /// The identity edits the table calls for, in the order the walk met
    /// them: the serial number of every identity structure the firmware
    /// places, and the UUID of the system information.
    ///
    /// One corruption refuses the whole plan, the edits of a table standing
    /// or falling together, and with them answers the extent the walk
    /// reached — where a caller planning to copy the table is bounded, byte
    /// for byte, to the reading it edits.
    ///
    /// # Errors
    ///
    /// [`SmbiosError::CorruptTable`] the first time the walk meets a structure
    /// whose length places no next record, and [`SmbiosError::PlansExhausted`]
    /// where the table's fields name more edits than one plan carries: either
    /// way the whole plan is refused, and the bytes the walk reached are left
    /// as the firmware wrote them.
    pub fn edits(&self, bytes: &[u8], seed: &Seed) -> Result<EditPlan, SmbiosError> {
        let mut walk = self.structures(bytes);
        let mut planned = Vec::<Edit, MAX_EDITS>::new();
        for structure in &mut walk {
            let structure = structure?;
            plan::fill(&mut planned, &structure, self.version, seed)?;
        }
        Ok(EditPlan::new(planned, walk.walked()))
    }
}

#[cfg(test)]
mod tests {
    //! What an entry point's bytes state when they parse, and what they
    //! refuse however they are mangled.

    use x86_64::PhysAddr;

    use super::{Layout, SCAN_CEILING, SmbiosTable, v2_entry, v3_entry};
    use crate::{SmbiosError, testdata};

    /// The address every test hands its entry point over from, against what
    /// every refusal says.
    const POINT: PhysAddr = PhysAddr::new(0x9f_0000);

    #[test]
    fn a_v3_entry_states_the_table_it_names() {
        assert_eq!(
            v3_entry(&testdata::entry3((3, 7), 0x1_0000, 0x9f_0000), POINT),
            Ok(SmbiosTable {
                layout: Layout::Le64,
                version: (3, 7),
                entry_point: POINT,
                table: PhysAddr::new(0x9f_0000),
                limit: 0x1_0000,
                count: None,
            })
        );
    }

    #[test]
    fn a_mangled_v3_entry_is_refused() {
        let whole = testdata::entry3((3, 7), 0x1_0000, 0x9f_0000);
        let refused = Err(SmbiosError::BadEntryPoint {
            entry_point: 0x9f_0000,
        });

        let mut checksum_bitten = whole;
        checksum_bitten[0x05] ^= 1;
        let mut length_short = whole;
        length_short[0x06] = 0x17;
        let mut length_past = whole;
        length_past[0x06] = 0x21;
        let mut anchor_other = whole;
        anchor_other[..5].copy_from_slice(b"_SM2_");
        for mangled in [checksum_bitten, length_short, length_past, anchor_other] {
            assert_eq!(v3_entry(&mangled, POINT), refused);
        }

        // The places a table can be named at are those a reader can follow:
        // nowhere is not one of them, and neither is a place past what a
        // physical address can answer.
        assert_eq!(
            v3_entry(&testdata::entry3((3, 7), 0x1_0000, 0), POINT),
            refused
        );
        assert_eq!(
            v3_entry(&testdata::entry3((3, 7), 0x1_0000, u64::MAX), POINT),
            refused
        );
    }

    #[test]
    fn a_stated_table_extent_past_the_ceiling_is_believed_no() {
        let cautious = v3_entry(&testdata::entry3((3, 7), 0x00ff_ffff, 0x9f_0000), POINT).unwrap();
        assert_eq!(cautious.limit(), SCAN_CEILING);
    }

    #[test]
    fn a_v2_entry_states_the_table_it_names() {
        assert_eq!(
            v2_entry(
                &testdata::entry2(Some((2, 0x1f)), 0x1_000, 0x9f_0000, 42, 0x24),
                POINT
            ),
            Ok(SmbiosTable {
                layout: Layout::Le32,
                version: (2, 3),
                entry_point: POINT,
                table: PhysAddr::new(0x9f_0000),
                limit: 0x1_000,
                count: Some(42),
            })
        );
    }

    #[test]
    fn the_versions_a_2x_entry_names_either_half_reads() {
        for (named, means) in [
            ((2, 0x1f), (2, 3)),
            ((2, 0x21), (2, 3)),
            ((2, 0x33), (2, 6)),
            ((2, 4), (2, 4)),
        ] {
            let named = v2_entry(
                &testdata::entry2(Some(named), 0x1_000, 0x9f_0000, 42, 0x24),
                POINT,
            )
            .unwrap();
            assert_eq!(named.version(), means);
        }
    }

    #[test]
    fn an_interim_only_entry_carries_the_packed_version() {
        let only = v2_entry(&testdata::entry2(None, 0x1_000, 0x9f_0000, 42, 0x24), POINT).unwrap();
        assert_eq!(only.version(), (2, 4));
    }

    #[test]
    fn a_mangled_v2_entry_is_refused() {
        let whole = testdata::entry2(Some((2, 4)), 0x1_000, 0x9f_0000, 42, 0x24);
        let refused = Err(SmbiosError::BadEntryPoint {
            entry_point: 0x9f_0000,
        });

        let mut checksum_bitten = whole;
        checksum_bitten[0x15] ^= 1;
        let mut anchor_broken = whole;
        anchor_broken[0x12] ^= 1;
        let mut table_nowhere = whole;
        table_nowhere[0x18..0x1c].copy_from_slice(&0_u32.to_le_bytes());
        for mangled in [checksum_bitten, anchor_broken, table_nowhere] {
            assert_eq!(v2_entry(&mangled, POINT), refused);
        }
    }
}
