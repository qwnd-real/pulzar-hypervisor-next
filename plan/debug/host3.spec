<<<OLD
use core::mem::offset_of;
===
use core::{
    mem::offset_of,
    sync::atomic::{AtomicU64, Ordering},
};
>>>
<<<OLD
    ABSENT, ApicDump, Avic, AvicFlags, BANK_SLOTS, Command, DebtKind, Decoded, Dump, DumpHeader,
    Emulated, EmulatedFlags, GuestFlags, Header, LOGICAL_ENTRIES, LVT_ENTRIES, Mode, NESTED_CODES,
    NestedBlock, NestedCounts, NestedDump, NestedFormat, NestedGuest, NestedPresent, NestedSlot,
    PAGE_BYTES, PHYSICAL_ENTRIES, Present, Real, RealFlags, Request, SOURCES, SlotFlags,
    SourceState, Startup, Status, TimerMode, UNKNOWN, Wire,
};
===
    ABSENT, ApicDump, Avic, AvicFlags, BANK_SLOTS, ClockSource, Command, DebtKind, Decoded, Dump,
    DumpHeader, Emulated, EmulatedFlags, Exits, GuestFlags, Header, Hypercalls, LOGICAL_ENTRIES,
    LVT_ENTRIES, MACHINE_CODES, MachineDump, MachinePresent, Mode, NESTED_CODES, NestedBlock,
    NestedCounts, NestedDump, NestedExits, NestedFormat, NestedGuest, NestedPresent, NestedSlot,
    PAGE_BYTES, PHYSICAL_ENTRIES, Present, Real, RealFlags, Request, SOURCES, SPARSE_CODES,
    SlotFlags, SourceState, SparseCount, STATUSES, Startup, Status, Time, TimeFlags, TimerMode,
    UNKNOWN, Wire,
};
>>>
<<<OLD
use crate::{deliver::Deliver, instruction::Completion};
===
use crate::{
    census::{Census, DENSE, SPARSE},
    deliver::Deliver,
    instruction::Completion,
};
>>>
<<<OLD
    trace!("exits: a guest hypercall {command:#018x} was answered with {status:?}");
===
    trace!("exits: a guest hypercall {command:#018x} was answered with {status:?}");
    // A `u64` of calls is past wrapping by any rate a guest can make them.
    ANSWERED[status.word() as usize].fetch_add(1, Ordering::Relaxed);
>>>
<<<OLD
pub(crate) struct Sources<'a> {
    /// This processor's share of the guest's own guests, where the guest may
    /// run any.
    pub(crate) nested: Option<&'a Nested>,
}
===
pub(crate) struct Sources<'a> {
    /// This processor's share of the guest's own guests, where the guest may
    /// run any.
    pub(crate) nested: Option<&'a Nested>,
    /// This processor's counts of its guest's exits.
    pub(crate) census: &'a Census,
}

/// How many hypercalls have been answered with each status, on every
/// processor, indexed by the status's word.
///
/// The machine's rather than a processor's, because nothing about a call
/// belongs to the processor it arrived on, and kept where every processor
/// reaches it for the same reason. The cost is one relaxed atomic addition per call
/// on a line every processor may write, which only a guest making calls as
/// fast as it can would notice — and it is the guest's own calls it would be
/// slowing. An instruction that is not this interface's is not counted at all,
/// so nothing else that uses `VMMCALL` pays for this.
static ANSWERED: [AtomicU64; STATUSES] = [const { AtomicU64::new(0) }; STATUSES];
>>>
<<<OLD
        Command::NESTED_DUMP => nested_dump(vcpu, partition, tables, sources.nested, request),
===
        Command::NESTED_DUMP => nested_dump(vcpu, partition, tables, sources.nested, request),
        Command::MACHINE_DUMP => machine_dump(vcpu, partition, tables, sources, request),
>>>
<<<OLD
/// The header of a dump `D` naming the sections in `present`, for the
===
/// Writes the machine's own numbers into the buffer the caller named.
///
/// Every number is read before the guest's memory is reached, as for every
/// dump; the hypercall counts therefore do not yet include this call.
fn machine_dump(
    vcpu: &Vcpu,
    partition: &Partition,
    tables: Option<NestedTables>,
    sources: Sources<'_>,
    request: Request,
) -> Status {
    let mut dump = MachineDump::zeroed();
    let mut present = MachinePresent::HYPERCALLS | MachinePresent::EXITS;
    if let Some(time) = time() {
        dump.time = time;
        present |= MachinePresent::TIME;
    }
    let codes = sources.census.lifetime_codes();
    dump.codes = *codes.dense();
    for (slot, &(code, count)) in dump.sparse.iter_mut().zip(codes.sparse()) {
        *slot = SparseCount {
            code: code.bits(),
            count,
        };
    }
    dump.exits = Exits {
        total: sources.census.lifetime(),
        sparse_entries: codes.sparse().len() as u64,
    };
    dump.hypercalls = Hypercalls {
        answered: core::array::from_fn(|index| ANSWERED[index].load(Ordering::Relaxed)),
    };
    if let Some(nested) = sources.nested {
        let counts = nested.counts();
        let [reflected, answered, unanswered] = counts.outcomes;
        dump.nested = NestedExits {
            total: counts.exits,
            reflected,
            answered,
            unanswered,
        };
        present |= MachinePresent::NESTED;
    }
    let header = dump_header::<MachineDump>(vcpu, present);
    copy_out(
        vcpu,
        partition,
        tables,
        request,
        size_of::<MachineDump>(),
        |buffer| {
            for (flag, offset, bytes) in [
                (
                    MachinePresent::TIME,
                    offset_of!(MachineDump, time),
                    dump.time.wire(),
                ),
                (
                    MachinePresent::EXITS,
                    offset_of!(MachineDump, exits),
                    dump.exits.wire(),
                ),
                (
                    MachinePresent::EXITS,
                    offset_of!(MachineDump, codes),
                    dump.codes.wire(),
                ),
                (
                    MachinePresent::EXITS,
                    offset_of!(MachineDump, sparse),
                    dump.sparse.wire(),
                ),
                (
                    MachinePresent::HYPERCALLS,
                    offset_of!(MachineDump, hypercalls),
                    dump.hypercalls.wire(),
                ),
                (
                    MachinePresent::NESTED,
                    offset_of!(MachineDump, nested),
                    dump.nested.wire(),
                ),
            ] {
                if present.contains(flag) {
                    buffer.section(offset, bytes)?;
                }
            }
            buffer.section(offset_of!(MachineDump, header), header.wire())
        },
    )
}

/// How long the hypervisor has been running and by what clock, or `None`
/// before a clock is installed.
fn time() -> Option<Time> {
    let source = clock::source()?;
    let uptime = clock::now()?;
    let wall = clock::wall_clock();
    let mut flags = TimeFlags::empty();
    flags.set(TimeFlags::WALL, wall.is_some());
    Some(Time {
        flags,
        uptime_nanos: uptime.nanos(),
        wall_nanos: wall.map_or(0, clock::Wall::nanos),
        timestamp: processor::timestamp(),
        frequency: source.frequency().hz(),
        source: match source.kind() {
            clock::Kind::Tsc => ClockSource::Tsc,
            clock::Kind::Hpet => ClockSource::Hpet,
            clock::Kind::PmTimer => ClockSource::PmTimer,
        }
        .word(),
        bits: source.bits(),
    })
}

/// The header of a dump `D` naming the sections in `present`, for the
>>>
