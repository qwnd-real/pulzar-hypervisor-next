<<<OLD
mod issue;
mod nested;
===
mod issue;
mod machine;
mod nested;
>>>
<<<OLD
    issue::{Answer, apic_dump, issue, nested_dump},
===
    issue::{Answer, apic_dump, issue, machine_dump, nested_dump},
    machine::{
        ClockSource, Exits, Hypercalls, MACHINE_CODES, MachineDump, MachinePresent, NestedExits,
        SPARSE_CODES, SparseCount, Time, TimeFlags,
    },
>>>
<<<OLD
pub const VERSION: u16 = 3;
===
pub const VERSION: u16 = 4;
>>>
<<<OLD
    pub const NESTED_DUMP: Self = Self(2);
===
    pub const NESTED_DUMP: Self = Self(2);

    /// The machine's own numbers, written into the caller's buffer.
    ///
    /// How long the hypervisor has been running and by what clock, the calling
    /// processor's exits by code, the machine's hypercalls by how each was
    /// answered, and the exits of the guest's own guests on the calling
    /// processor.
    pub const MACHINE_DUMP: Self = Self(3);
>>>
<<<OLD
            code if code == Self::NESTED_DUMP.0 => Some(Self::NESTED_DUMP),
===
            code if code == Self::NESTED_DUMP.0 => Some(Self::NESTED_DUMP),
            code if code == Self::MACHINE_DUMP.0 => Some(Self::MACHINE_DUMP),
>>>
<<<OLD
            Self::NESTED_DUMP => size_of::<NestedDump>() as u64,
===
            Self::NESTED_DUMP => size_of::<NestedDump>() as u64,
            Self::MACHINE_DUMP => size_of::<MachineDump>() as u64,
>>>
<<<OLD
impl Status {
    /// The status a word names, or `None` for one this interface does not
===
/// How many statuses this interface defines.
pub const STATUSES: usize = Status::ALL.len();

impl Status {
    /// Every status, in the order of the words they travel as.
    pub const ALL: [Self; 8] = [
        Self::Ok,
        Self::Version,
        Self::UnknownCommand,
        Self::Misaligned,
        Self::TooSmall,
        Self::Unreachable,
        Self::Unwritable,
        Self::Faulted,
    ];

    /// The status a word names, or `None` for one this interface does not
>>>
<<<OLD
            (Command::NESTED_DUMP, size_of::<NestedDump>()),
===
            (Command::NESTED_DUMP, size_of::<NestedDump>()),
            (Command::MACHINE_DUMP, size_of::<MachineDump>()),
>>>
<<<OLD
    use crate::{ApicDump, NestedDump};
===
    use crate::{ApicDump, MachineDump, NestedDump};
>>>
<<<OLD
        for code in [0, Command::NESTED_DUMP.code() + 1, u16::MAX] {
===
        for code in [0, Command::MACHINE_DUMP.code() + 1, u16::MAX] {
>>>
<<<OLD
        for status in [
            Status::Ok,
            Status::Version,
            Status::UnknownCommand,
            Status::Misaligned,
            Status::TooSmall,
            Status::Unreachable,
            Status::Unwritable,
            Status::Faulted,
        ] {
            assert_eq!(Status::from_word(status.word()), Some(status));
        }
===
        for (index, status) in Status::ALL.into_iter().enumerate() {
            assert_eq!(Status::from_word(status.word()), Some(status));
            assert_eq!(status.word(), index as u64, "the list is in word order");
        }
>>>
