//! What replaces what: the edits one table's identity calls for, and the
//! extent they answer for.
//!
//! The plan is built as a reader walks, so what it touches is bounded to
//! what a reader is owed, and it does not edit a field for both the reasons
//! a firmware leaves an identity out: a string one of the placeholders the
//! firmware writes where an identity would stand says as much written as a
//! string index zero does, and neither turns into a replacement. What an
//! edit carries is bounded where the plan is too — a field too long for an
//! edit's containers is left the firmware's own, the containers' capacity
//! being the rule that decides it.

use heapless::Vec;
use spoof::Seed;

use super::walk::Structure;
use crate::{SmbiosError, as_u64};

/// Maximum number of length-preserving edits in one table plan. Preparation
/// refuses the complete plan when this bound is exceeded.
pub const MAX_EDITS: usize = 32;

/// How many bytes an edit's containers hold, set past any serial real
/// firmware writes yet low enough that a string clearly not one — a buffer
/// dumped into the table whole — is left as it stands.
const STRING_MAX: usize = 64;

/// The kinds whose serial number is the identity a reader reads: system,
/// board and chassis, each naming it at the one byte all three reserve.
const IDENTITY_KINDS: core::ops::RangeInclusive<u8> = 1..=3;

/// The system information's kind, the only record whose UUID field is
/// defined by the encodings.
const SYSTEM_KIND: u8 = 1;

/// The formatted byte every identity kind names its serial number by.
const SERIAL_AT: usize = 0x07;

/// The formatted byte the system information's UUID field stands at, and
/// how many bytes it takes, the field the spec places between the version
/// string and the SKU number.
const UUID_AT: usize = 0x08;
const UUID_BYTES: usize = 16;

/// The placeholders firmware writes where an identity would stand, spelled
/// lowercase to be read back the same however the firmware capitalized it.
const PLACEHOLDERS: [&[u8]; 2] = [b"to be filled by o.e.m", b"default string"];

/// The order the UUID's octets run in once 2.6 made three of its fields
/// little-endian integers, opposite the canonical order of the same UUID.
/// Reversal and restoration are the same turn of it, the map being its own
/// inverse, so one table of indexes serves reading and writing both.
const REVERSED: [usize; UUID_BYTES] = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15];

/// What replaces what, in the order the walk met them: where an edit stands,
/// what the firmware wrote there, and what the replacement is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    at: usize,
    original: Vec<u8, STRING_MAX>,
    replacement: Vec<u8, STRING_MAX>,
}

impl Edit {
    /// Carries an explicit replacement only when both byte spans fit and
    /// have identical lengths.
    pub(crate) fn from_bytes(at: usize, original: &[u8], replacement: &[u8]) -> Option<Self> {
        (original.len() == replacement.len()).then_some(())?;
        Some(Self {
            at,
            original: carry(original)?,
            replacement: carry(replacement)?,
        })
    }

    /// The offset in the table bytes where the edit stands, its original
    /// with it and its replacement over the same bytes.
    #[must_use]
    pub const fn at(&self) -> usize {
        self.at
    }

    /// The bytes the firmware wrote where the edit stands.
    #[must_use]
    pub fn original(&self) -> &[u8] {
        &self.original
    }

    /// The replacement bytes, always the same length as the original.
    #[must_use]
    pub fn replacement(&self) -> &[u8] {
        &self.replacement
    }
}

/// One table's identity, as a plan of edits over the extent the walk of its
/// bytes reached.
///
/// No edit overlaps another and each preserves its original's length, so a
/// caller applies them in whatever order it reaches them. The extent is the
/// plan's bound as much as the edits are its body: wherever a caller copies
/// or re-reaches the table, the extent is where a reader reads, and what it
/// edits is never further than what it copies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditPlan {
    edits: Vec<Edit, MAX_EDITS>,
    walked_len: usize,
}

impl EditPlan {
    /// A plan from the parts the walk built them, as far as the walk reached.
    pub(crate) fn new(edits: Vec<Edit, MAX_EDITS>, walked_len: usize) -> Self {
        Self { edits, walked_len }
    }

    /// The edits, in the order the walk met their records.
    #[must_use]
    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }

    /// How far the walk reached, in table bytes — the extent the edits
    /// answer for, and the whole of what a caller copies to re-reach them.
    #[must_use]
    pub const fn walked_len(&self) -> usize {
        self.walked_len
    }
}

/// What the record's identity calls for, appended where the walk met it: one
/// edit at most out of each rule the kinds carry, whichever applies.
pub(crate) fn fill(
    planned: &mut Vec<Edit, MAX_EDITS>,
    structure: &Structure,
    version: (u8, u8),
    seed: &Seed,
) -> Result<(), SmbiosError> {
    serial(planned, structure, seed)?;
    uuid(planned, structure, version, seed)?;
    Ok(())
}

/// The record's serial number, replaced where the firmware places a string
/// for one and left where it does not.
fn serial(
    planned: &mut Vec<Edit, MAX_EDITS>,
    structure: &Structure,
    seed: &Seed,
) -> Result<(), SmbiosError> {
    if !IDENTITY_KINDS.contains(&structure.kind()) {
        return Ok(());
    }
    let Some(index) = structure.formatted().get(SERIAL_AT).copied() else {
        return Ok(());
    };
    // Index zero is how a record leaves a field unset. An index past the
    // pool the record names strings from is the firmware's to have written
    // instead of a string, and neither turns an identity into a replacement.
    if index == 0 {
        return Ok(());
    }
    let Some(string) = structure.string(index) else {
        return Ok(());
    };
    if is_placeholder(string.bytes()) {
        return Ok(());
    }
    let Some(original) = carry(string.bytes()) else {
        return Ok(());
    };
    // The slot is the field of bytes the keyed replacement is asked about:
    // the string stands in it zero-trailing, the same shape an identity is
    // always known in, and everything past the string is dropped, so not
    // one byte a reader would find moves.
    let mut slot = [0; STRING_MAX];
    slot[..original.len()].copy_from_slice(string.bytes());
    let replaced = spoof::text(&slot, seed);
    let Some(replacement) = carry(&replaced[..original.len()]) else {
        return Ok(());
    };
    record(
        planned,
        Edit {
            at: string.at(),
            original,
            replacement,
        },
    )
}

/// The system information's UUID, replaced in the octet order the table
/// carries it, which is the canonical one's own since version 2.6 — and as
/// the field stands, where a reader of an earlier table took the bytes as
/// the UUID itself.
fn uuid(
    planned: &mut Vec<Edit, MAX_EDITS>,
    structure: &Structure,
    version: (u8, u8),
    seed: &Seed,
) -> Result<(), SmbiosError> {
    if structure.kind() != SYSTEM_KIND {
        return Ok(());
    }
    let Some(wire) = structure
        .formatted()
        .get(UUID_AT..UUID_AT + UUID_BYTES)
        .and_then(|bytes| <[u8; UUID_BYTES]>::try_from(bytes).ok())
    else {
        return Ok(());
    };
    let read_in = if version >= (2, 6) { swap(&wire) } else { wire };
    let stamped = spoof::uuid(&read_in, seed);
    let written_out = if version >= (2, 6) {
        swap(&stamped)
    } else {
        stamped
    };

    let Some(original) = carry(&wire) else {
        return Ok(());
    };
    let Some(replacement) = carry(&written_out) else {
        return Ok(());
    };
    record(
        planned,
        Edit {
            at: structure.at() + UUID_AT,
            original,
            replacement,
        },
    )
}

/// An edit's byte container, built within the capacity it carries — which is
/// the rule for what a plan leaves untouched, since whatever a replacement
/// would take more bytes than the container holds is left the firmware's own.
fn carry(bytes: &[u8]) -> Option<Vec<u8, STRING_MAX>> {
    Vec::try_from(bytes).ok()
}

/// One more edit into the plan, or the verdict a plan at its capacity owes:
/// a table whose identity fields name more than the plan's count could
/// hold is as unsteady from there as a corrupt one.
pub(crate) fn record(planned: &mut Vec<Edit, MAX_EDITS>, edit: Edit) -> Result<(), SmbiosError> {
    let at = as_u64(edit.at());
    planned
        .push(edit)
        .map_err(|_| SmbiosError::PlansExhausted { at })
}

/// Whether a string is one of the placeholders the firmware writes where an
/// identity would stand: they are read fallen-flat to lowercase, with the
/// whitespace at either end falling away with them.
fn is_placeholder(serial: &[u8]) -> bool {
    let trimmed = trimmed(serial);
    PLACEHOLDERS.iter().any(|placeholder| {
        trimmed.len() >= placeholder.len()
            && trimmed[..placeholder.len()].eq_ignore_ascii_case(placeholder)
    })
}

/// The bytes a serial reads where whitespace falls away at either end, which
/// is how the placeholders announce themselves the same despite the spaces
/// around them — and the reading that leaves an all-blank serial nothing at
/// all.
fn trimmed(serial: &[u8]) -> &[u8] {
    let Some(first) = serial.iter().position(|byte| !byte.is_ascii_whitespace()) else {
        return &[];
    };
    let Some(last) = serial.iter().rposition(|byte| !byte.is_ascii_whitespace()) else {
        return &[];
    };
    &serial[first..=last]
}

/// The octets as the other order holds them: canonical bytes in the GUID
/// order, and the other way back, in the one map.
fn swap(uuid: &[u8; UUID_BYTES]) -> [u8; UUID_BYTES] {
    let mut reversed = [0; UUID_BYTES];
    for (reversed, from) in reversed.iter_mut().zip(REVERSED) {
        *reversed = uuid[from];
    }
    reversed
}

#[cfg(test)]
mod tests {
    //! What a plan edits where a firmware placed an identity, and what it
    //! keeps wherever the identity was already no one's.

    use heapless::Vec;
    use spoof::Seed;
    use x86_64::PhysAddr;

    use super::EditPlan;
    use crate::{entry::v3_entry, testdata};

    /// The entry point every fixture is stated from, and the seeds the
    /// replacements are keyed and unkeyed by.
    const POINT: PhysAddr = PhysAddr::new(0x9f_0000);
    const SEED: Seed = Seed::new([7; 16]);
    const OTHER: Seed = Seed::new([11; 16]);

    /// The UUID the fixture's system information starts out carrying, far
    /// enough from the blanked field any stamped field has to differ from.
    const ISSUED: [u8; 16] = [0x55; 16];

    /// The table bytes of one plan, as a 3.0 entry states them: a system
    /// information with its serial and UUID named by real identity, a board
    /// and a chassis whose serials the firmware left placeholder words in, a
    /// processor carrying no serial the plan reads, and the record nothing
    /// follows.
    fn identity(uuid: [u8; 16]) -> Vec<u8, 256> {
        let mut system = [0; 21];
        system[..4].copy_from_slice(&[1, 2, 1, 3]);
        system[4..20].copy_from_slice(&uuid);
        testdata::table(&[
            &testdata::record(
                1,
                0x0001,
                &system,
                &[
                    b"To Be Filled By O.E.M.",
                    b"Cool Board",
                    b"S3X9NX0K123456",
                    b"Family",
                    b"Asset",
                ],
            ),
            &board_named(&[1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0], b"DEFAULT STRING"),
            &testdata::record(
                3,
                0x0003,
                &[1, 3, 1, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                &[b"To Be Filled By O.E.M.", b"Chassis-77"],
            ),
            &testdata::record(
                4,
                0x0004,
                &[1, 4, 3, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                &[b"Pulse Processor", b"Processor Serial"],
            ),
            &testdata::record(127, 0xffff, &[], &[]),
        ])
    }

    /// A table of just the board kind, its serial naming the single string
    /// given, the string indexes otherwise not set.
    fn board_named(formatted: &[u8], serial: &[u8]) -> Vec<u8, 256> {
        testdata::table(&[&testdata::record(2, 0x0002, formatted, &[serial])])
    }

    fn board(serial: &[u8]) -> Vec<u8, 256> {
        board_named(&[1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0], serial)
    }

    /// The plan over `bytes`, as its entry states the table there.
    fn planned(version: (u8, u8), bytes: &[u8]) -> EditPlan {
        let stated = u32::try_from(bytes.len()).unwrap();
        let table = v3_entry(&testdata::entry3(version, stated, 0x9f_0000), POINT).unwrap();
        table.edits(bytes, &SEED).unwrap()
    }

    /// The uuid edited out of a system record whose fields name no string,
    /// replacing `issued`: the replacement, in the bytes the table carries.
    fn stamped(version: (u8, u8), issued: &[u8; 16]) -> [u8; 16] {
        let mut system = [0; 21];
        system[4..20].copy_from_slice(issued);
        let bytes = testdata::table(&[&testdata::record(1, 0x0001, &system, &[])]);
        let plan = planned(version, &bytes);
        let edits = plan.edits();
        assert_eq!(edits.len(), 1);
        <[u8; 16]>::try_from(edits[0].replacement()).unwrap()
    }

    /// The one edit over the board kind's lone record, from `bytes`.
    fn board_edit(bytes: &[u8]) -> super::Edit {
        let plan = planned((3, 7), bytes);
        let mut edits = plan.edits().iter();
        let edit = edits.next().unwrap().clone();
        assert!(edits.next().is_none());
        edit
    }

    #[test]
    fn a_plan_edits_what_the_identity_fields_stand_in() {
        let bytes = identity(ISSUED);
        let plan = planned((3, 7), &bytes);
        assert_eq!(plan.walked_len(), bytes.len());

        let edits = plan.edits();
        assert_eq!(edits.len(), 2);
        let serial = &edits[0];
        assert_eq!(serial.at(), 59);
        assert_eq!(serial.original(), b"S3X9NX0K123456".as_slice());
        assert_eq!(serial.replacement().len(), serial.original().len());
        assert_ne!(serial.replacement(), serial.original());

        let uuid = &edits[1];
        assert_eq!(uuid.at(), 8);
        assert_eq!(uuid.original(), ISSUED.as_slice());
        assert_ne!(uuid.replacement(), uuid.original());
    }

    #[test]
    fn a_plan_edits_nowhere_the_firmware_wrote_a_placeholder_word() {
        let placeholders: [&[u8]; 4] = [
            b"to be filled by o.e.m.",
            b"DEFAULT STRING",
            b" Default String ",
            b"To Be Filled By O.E.M.",
        ];
        for placeholder in placeholders {
            let bytes = board(placeholder);
            let plan = planned((3, 7), &bytes);
            assert!(
                plan.edits().is_empty(),
                "edited the placeholder {placeholder:?}"
            );
        }
    }

    #[test]
    fn a_plan_edits_the_serial_a_real_string_names() {
        let serial = board_edit(&board(b"Chassis-77"));
        assert_eq!(serial.at(), 17);
        assert_eq!(serial.original(), b"Chassis-77".as_slice());
        assert_ne!(serial.replacement(), serial.original());
    }

    #[test]
    fn a_plan_edits_a_serial_only_where_a_string_is_named_for_it() {
        // Index zero is how a record leaves a field unset.
        let unset = board_named(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], b"Serial");
        assert!(planned((3, 7), &unset).edits().is_empty());
        // An index past the pool the record names strings from is firmware
        // pointing nowhere: what stood there is not a string to replace.
        let named = board_named(&[1, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0], b"Serial");
        assert!(planned((3, 7), &named).edits().is_empty());
    }

    #[test]
    fn a_plan_leaves_a_field_its_containers_are_not_sized_for() {
        const STRETCHED: [u8; 70] = [b'S'; 70];
        let bytes = board_named(&[1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0], &STRETCHED);
        // The string is named and stands, and passes no placeholder: it is
        // the edit to be sized that leaves it out.
        assert!(planned((3, 7), &bytes).edits().is_empty());
    }

    #[test]
    fn a_uuid_edit_carries_the_specs_version_and_variant() {
        // The encodings since 2.6 reorder the uuid field's integers in the
        // wire bytes: the replacement is forged in the canonical order and
        // turned back, so its version and variant stamps stand where the
        // field's own readers look for them within the replaced bytes.
        let wire = stamped((3, 7), &ISSUED);
        assert_eq!(wire[7] & 0xf0, 0x40);
        assert_eq!(wire[8] >> 6, 0b10);
        let small = stamped((2, 6), &ISSUED);
        assert_eq!(small[7] & 0xf0, 0x40);
        assert_eq!(small[8] >> 6, 0b10);
        // Tables before 2.6 are read taking the bytes as the uuid itself:
        // the stamp stands in the canonical order that reading names.
        let canonical = stamped((2, 4), &ISSUED);
        assert_eq!(canonical[6] & 0xf0, 0x40);
        assert_eq!(canonical[8] >> 6, 0b10);
    }

    #[test]
    fn a_plan_replaces_a_uuid_even_where_the_firmware_left_none() {
        for blank in [[0_u8; 16], [0xff_u8; 16]] {
            assert_ne!(stamped((3, 7), &blank), blank);
        }
    }

    #[test]
    fn a_plan_is_keyed_by_the_seed_the_edits_are_asked_of() {
        let bytes = identity(ISSUED);
        let first = planned((3, 7), &bytes);
        assert_eq!(first, planned((3, 7), &bytes));

        let stated = u32::try_from(bytes.len()).unwrap();
        let table = v3_entry(&testdata::entry3((3, 7), stated, 0x9f_0000), POINT).unwrap();
        let other = table.edits(&bytes, &OTHER).unwrap();
        assert_ne!(first, other);
    }
}
