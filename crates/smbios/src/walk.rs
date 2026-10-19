//! Walking a table: the records a reader meets in order, the strings each
//! names, and how far all of it stands.
//!
//! The walk is a reader's, not the specification's alone, because a record's
//! own length is the only thing that says where the next one stands. A
//! header too short to be a record, or one whose length escapes the table it
//! claims from, leaves the next record without a position, and a reader
//! refuses rather than guesses — the same verdict, over the whole table,
//! that the plan of one identity is one reading of one table. A record is
//! read only when its pool of strings ends in the terminator every pool
//! carries, the walk stopping short of one whose pool the table cuts off,
//! and the extent it reaches — where a caller that copies the table is
//! bounded — is every byte it advanced through, and never more.

use crate::{SmbiosError, as_u64};

/// How many bytes every header stands on: kind, length, and the two of the
/// handle, the least a record can be placed by.
const HEADER: usize = 4;

/// The kind of structure a table without a declared count ends in, walked
/// because a reader meets it there and stopped at, after it, as the same
/// reader stops.
const END_OF_TABLE: u8 = 127;

/// One record as a reader holds it: where it stands in the table, the kind
/// and handle naming it, and the two areas its length places — the formatted
/// one, and the pool of strings the formatted fields refer to by number.
#[derive(Clone, Copy, Debug)]
pub struct Structure<'a> {
    at: usize,
    kind: u8,
    handle: u16,
    formatted: &'a [u8],
    pool: &'a [u8],
}

impl<'a> Structure<'a> {
    /// The offset in the table bytes where the record's header stands.
    #[must_use]
    pub const fn at(&self) -> usize {
        self.at
    }

    /// The record's type number, in the encodings' numbering.
    #[must_use]
    pub const fn kind(&self) -> u8 {
        self.kind
    }

    /// The record's handle, the number a guest reaches the same record by.
    #[must_use]
    pub const fn handle(&self) -> u16 {
        self.handle
    }

    /// The record's formatted area — the header it stands on and the fields
    /// beneath it, to the last byte its length places.
    #[must_use]
    pub fn formatted(&self) -> &[u8] {
        self.formatted
    }

    /// The `index`th string the record names, numbered from one and given
    /// without the NUL that ends it — and missing, when the record's pool
    /// does not carry a string the formatted fields number that high, or
    /// none at all, for index zero is how a formatted field leaves a string
    /// unset.
    #[must_use]
    pub fn string(&self, index: u8) -> Option<PoolString<'a>> {
        if index == 0 {
            return None;
        }
        let pool = self.pool;
        let mut offset = 0;
        for _ in 1..index {
            let separating = pool[offset..].iter().position(|&byte| byte == 0)?;
            offset += separating + 1;
        }
        let separating = pool[offset..].iter().position(|&byte| byte == 0)?;
        Some(PoolString {
            at: self.at + self.formatted.len() + offset,
            bytes: &pool[offset..offset + separating],
        })
    }
}

/// One string a record names, as the table carries it: where in the table
/// the bytes stand and what they read before their NUL.
#[derive(Clone, Copy, Debug)]
pub struct PoolString<'a> {
    at: usize,
    bytes: &'a [u8],
}

impl<'a> PoolString<'a> {
    /// The offset in the table bytes where the string's bytes stand.
    #[must_use]
    pub const fn at(&self) -> usize {
        self.at
    }

    /// The string, its NUL left out: what a reader reads and what replaces
    /// it answer for.
    #[must_use]
    pub fn bytes(&self) -> &'a [u8] {
        self.bytes
    }
}

/// The walking itself, kept in one value so the extent it reaches survives
/// it: every `next` owes one record more of the table, or the verdict that
/// stops the walk once, and [`walked`][Self::walked] answers for where it
/// stood afterwards.
#[derive(Clone, Debug)]
pub struct Structures<'a> {
    bytes: &'a [u8],
    count: Option<u16>,
    seen: usize,
    at: usize,
    walked: usize,
    done: bool,
    strict: bool,
}

impl<'a> Structures<'a> {
    /// A walk over the table bytes, stopped at the number the entry
    /// declares — or at the walk's own reading of the table's end, where the
    /// entry carries no count for a reader to trust.
    pub(crate) fn new(bytes: &'a [u8], count: Option<u16>) -> Self {
        Self {
            bytes,
            count,
            seen: 0,
            at: 0,
            walked: 0,
            done: false,
            strict: false,
        }
    }

    /// A complete-inventory walk: a missing record or string terminator is
    /// corruption, rather than the end of a readable prefix.
    pub(crate) fn strict(bytes: &'a [u8], count: Option<u16>) -> Self {
        Self {
            strict: true,
            ..Self::new(bytes, count)
        }
    }

    /// How far the walk reached, in table bytes: the bytes before it are the
    /// ones a reader is owed, and the bytes past it are ones no reader
    /// reaches, which is what makes them as untouched as they are unedited.
    #[must_use]
    pub const fn walked(&self) -> usize {
        self.walked
    }
}

impl<'a> Iterator for Structures<'a> {
    type Item = Result<Structure<'a>, SmbiosError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        // A reader stops where it is owed every record the entry counts, and
        // where no place is left for another record's header.
        if self
            .count
            .is_some_and(|count| self.seen >= usize::from(count))
        {
            self.done = true;
            if self.strict && self.at != self.bytes.len() {
                return Some(Err(SmbiosError::CorruptTable {
                    at: as_u64(self.at),
                }));
            }
            return None;
        }
        if self.at + HEADER > self.bytes.len() {
            self.done = true;
            return self.strict.then_some(Err(SmbiosError::CorruptTable {
                at: as_u64(self.at),
            }));
        }
        let at = self.at;
        let kind = self.bytes[at];
        let length = usize::from(self.bytes[at + 1]);
        // A length too short to cover a header is not a record: there is no
        // re-reading the next one's place from a header that small, which is
        // what makes corruption here refuse the whole table.
        if length < HEADER {
            self.done = true;
            self.walked = at.min(self.bytes.len());
            return Some(Err(SmbiosError::CorruptTable { at: as_u64(at) }));
        }
        // Nor can the next record's place stand past it, where the length
        // reaches beyond the bytes the caller handed over.
        if at + length > self.bytes.len() {
            self.done = true;
            self.walked = at.min(self.bytes.len());
            return Some(Err(SmbiosError::CorruptTable { at: as_u64(at) }));
        }

        // A pool is over where it carries two NULs together — its strings
        // each ended by one, the set by a further one — and where the table
        // ends first, the pool never ends at all.
        let pool_at = at + length;
        let mut terminated = pool_at;
        while terminated + 1 < self.bytes.len()
            && (self.bytes[terminated] != 0 || self.bytes[terminated + 1] != 0)
        {
            terminated += 1;
        }

        // The reader stands past the record and the terminator it found,
        // trimmed never beyond the table itself — which is what leaves the
        // walk's extent whole over records it did not read.
        let walked = (terminated + 2).min(self.bytes.len());
        self.walked = walked;
        self.at = terminated + 2;
        self.seen += 1;

        // A pool the table ends through ends the walk right at the record.
        // With no terminator to prove the strings over, no reader reads it,
        // and the extent stays where the walk stood rather than past it.
        if terminated + 1 >= self.bytes.len() {
            self.done = true;
            return self
                .strict
                .then_some(Err(SmbiosError::CorruptTable { at: as_u64(at) }));
        }

        let structure = Structure {
            at,
            kind,
            handle: u16::from_le_bytes([self.bytes[at + 2], self.bytes[at + 3]]),
            formatted: &self.bytes[at..at + length],
            pool: &self.bytes[pool_at..=terminated],
        };

        // Past a table the entry carries no count for, the end-of-table
        // record itself is the last thing a reader meets.
        self.done = self.count.is_none() && kind == END_OF_TABLE;
        Some(Ok(structure))
    }
}

#[cfg(test)]
mod tests {
    //! What records a walk yields, where each stands, and where walking
    //! stops, whatever bytes a table carries.

    use super::Structures;
    use crate::{SmbiosError, testdata};

    #[test]
    fn a_table_walks_its_records_in_their_order() {
        let bytes = testdata::table(&[
            &testdata::record(1, 0x0101, &[0; 8], &[b"a", b"b"]),
            &testdata::record(2, 0x4545, &[0; 8], &[b"c"]),
            &testdata::record(127, 0xffff, &[], &[]),
        ]);
        let mut walk = Structures::new(&bytes, None);

        let first = walk.next().unwrap().unwrap();
        assert_eq!(first.kind(), 1);
        assert_eq!(first.handle(), 0x0101);
        assert_eq!(first.at(), 0);
        assert_eq!(first.formatted().len(), 12);

        let said = first.string(1).unwrap();
        assert_eq!(said.at(), 12);
        assert_eq!(said.bytes(), b"a".as_slice());
        let said = first.string(2).unwrap();
        assert_eq!(said.at(), 14);
        assert_eq!(said.bytes(), b"b".as_slice());
        assert!(first.string(0).is_none());
        assert!(first.string(3).is_none());

        let second = walk.next().unwrap().unwrap();
        assert_eq!(second.kind(), 2);
        assert_eq!(second.handle(), 0x4545);
        let named = second.string(1).unwrap();
        assert_eq!(named.at(), 29);
        assert_eq!(named.bytes(), b"c".as_slice());

        let marked = walk.next().unwrap().unwrap();
        assert_eq!(marked.kind(), 127);

        assert!(walk.next().is_none());
        assert_eq!(walk.walked(), bytes.len());
    }

    #[test]
    fn a_walk_the_entry_counts_stops_where_it_is_owed() {
        let bytes = testdata::table(&[
            &testdata::record(1, 0x0001, &[0; 4], &[]),
            &testdata::record(127, 0x00ff, &[], &[]),
            &testdata::record(9, 0x0009, &[0; 4], &[]),
        ]);
        let mut walk = Structures::new(&bytes, Some(2));
        assert_eq!(walk.next().unwrap().unwrap().kind(), 1);
        assert_eq!(walk.next().unwrap().unwrap().kind(), 127);
        assert!(walk.next().is_none());
        // The extent ends where the third record would have stood, however
        // many bytes past it the table still carries.
        assert_eq!(walk.walked(), 16);
    }

    #[test]
    fn a_record_too_short_for_a_header_leaves_nothing_to_walk() {
        let bytes = testdata::table(&[
            &testdata::record(4, 0x0004, &[0; 4], &[b"d"]),
            &[5, 3, 0x10, 0],
        ]);
        let mut walk = Structures::new(&bytes, None);
        assert_eq!(walk.next().unwrap().unwrap().kind(), 4);
        match walk.next() {
            Some(Err(SmbiosError::CorruptTable { at })) => assert_eq!(at, 11),
            walked => panic!("a table walked past its short record: {walked:?}"),
        }
        assert!(walk.next().is_none());
        assert_eq!(walk.walked(), 11);
    }

    #[test]
    fn a_record_whose_length_escapes_the_table_leaves_nothing_to_walk() {
        let bytes = testdata::table(&[
            &testdata::record(4, 0x0004, &[0; 4], &[b"d"]),
            &[5, 8, 0x10, 0],
        ]);
        let mut walk = Structures::new(&bytes, None);
        assert_eq!(walk.next().unwrap().unwrap().kind(), 4);
        match walk.next() {
            Some(Err(SmbiosError::CorruptTable { at })) => assert_eq!(at, 11),
            walked => panic!("a table walked past its over-running record: {walked:?}"),
        }
        assert!(walk.next().is_none());
        assert_eq!(walk.walked(), 11);
    }

    #[test]
    fn a_pool_the_table_ends_through_ends_the_walk() {
        let bytes = testdata::table(&[
            &testdata::record(4, 0x0004, &[0; 4], &[b"d"]),
            &[9, 6, 0x09, 0, b'a', b'b'],
        ]);
        let mut walk = Structures::new(&bytes, None);
        assert_eq!(walk.next().unwrap().unwrap().kind(), 4);
        // The pool the table ends through never proves its strings, so the
        // stood-at precedent is unread and the walk stops there.
        assert!(walk.next().is_none());
        assert_eq!(walk.walked(), bytes.len());
    }

    #[test]
    fn a_walk_stops_short_of_bytes_no_header_fits_in() {
        let bytes = testdata::table(&[&testdata::record(4, 0x0004, &[0; 4], &[b"d"]), &[5]]);
        let mut walk = Structures::new(&bytes, None);
        assert_eq!(walk.next().unwrap().unwrap().kind(), 4);
        assert!(walk.next().is_none());
        // The stub is walked no farther than the record before it left.
        assert_eq!(walk.walked(), 11);
    }
}
