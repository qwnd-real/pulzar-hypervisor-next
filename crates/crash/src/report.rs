//! The text of the report: what stopped the machine, and what every processor
//! was doing when it did.
//!
//! Most important first, because a screen shows only as much as fits: the
//! cause, then the stopping processor's guest as its block stands, then that
//! guest's memory around where it was, then the round trips that led up to
//! it, and last every other processor. The codes beside the text carry all of
//! it.

use core::fmt::{self, Write};

use svm::{ControlArea, Event, ExitCode, SaveArea, Segment};
use vcpu::{BlockId, Vcpu};

use crate::{
    Cause, Context, Inspect,
    flight::{Record, Station},
    freeze::Census,
    stations,
};

/// Round trips shown for the stopping processor.
const OWN_RECORDS: usize = 16;

/// Round trips shown for every other processor.
const OTHER_RECORDS: usize = 3;

/// Quadwords of the guest's stack shown.
const STACK_QUADWORDS: usize = 8;

/// Bytes of the guest's code shown, from where it was.
const CODE_BYTES: usize = 16;

/// Bytes of a long-mode interrupt gate.
const GATE_BYTES: u64 = 16;

/// Where a long-mode task state segment keeps its stack pointers: the three
/// privilege stacks from byte 4, the seven interrupt stacks from byte 36.
const TSS_PRIVILEGE_STACKS: u64 = 4;
const TSS_INTERRUPT_STACKS: u64 = 36;

/// The double-fault vector, whose gate is shown whatever the cause.
const DOUBLE_FAULT: u8 = 8;

/// Writes the whole report to `out`.
///
/// `me` is the stopping processor's index, where it knows it; `census` is how
/// the freeze went.
pub(crate) fn compose(
    out: &mut impl Write,
    cause: &Cause<'_>,
    context: &Context<'_>,
    me: Option<usize>,
    census: Census,
) -> fmt::Result {
    writeln!(out, "pulzar stopped: {cause}")?;
    #[cfg(not(feature = "no-crash"))]
    crate::watchdog::report(out, cause)?;
    machine(out, me, census)?;
    #[cfg(not(feature = "no-crash"))]
    crate::watchdog::census(out)?;
    #[cfg(not(feature = "no-crash"))]
    vlapic::trace::schema(out)?;
    #[cfg(not(feature = "no-crash"))]
    if let Cause::Watchdog { child, .. } = cause
        && let Some(victim) = stations().and_then(|stations| stations.get(*child))
    {
        writeln!(
            out,
            "-- watchdog victim cpu {child}: full retained flight history"
        )?;
        records(out, victim, crate::flight::DEPTH)?;
        history(out, *child)?;
    }
    let own = me.and_then(|me| stations()?.get(me));
    if let Some(station) = own {
        station.read_note(|note| {
            let _ = writeln!(out, "reason: {note}");
        });
    }
    if let Some(vcpu) = context.vcpu {
        guest(out, vcpu)?;
        if let Some(inspect) = context.inspect {
            memory(out, vcpu.control(), vcpu.save(), inspect)?;
        }
    }
    if let Some(station) = own {
        writeln!(out, "-- round trips, newest first")?;
        records(out, station, OWN_RECORDS)?;
    }
    others(out, me)?;
    #[cfg(not(feature = "no-crash"))]
    if let Some(stations) = stations() {
        for index in 0..stations.len() {
            if matches!(cause, Cause::Watchdog { child, .. } if *child == index) {
                continue;
            }
            history(out, index)?;
        }
    }
    Ok(())
}

/// Prints the bounded transition record, including explicit losses and
/// provenance.
#[cfg(not(feature = "no-crash"))]
fn history(out: &mut impl Write, index: usize) -> fmt::Result {
    let snapshot = cpu::roster()
        .ok()
        .and_then(|roster| roster.entries().get(index))
        .and_then(|entry| vlapic::trace::snapshot(entry.index()));
    writeln!(
        out,
        "-- cpu {index}: timer/IPI transitions, not an instruction trace"
    )?;
    match snapshot {
        Some(snapshot) => write!(out, "{snapshot}"),
        None => writeln!(out, "unavailable"),
    }
}

/// Which processor stopped the machine, and how the others took it.
fn machine(out: &mut impl Write, me: Option<usize>, census: Census) -> fmt::Result {
    match me {
        Some(me) => write!(out, "cpu {me}")?,
        None => write!(out, "a processor not yet attached")?,
    }
    write!(
        out,
        ", {} of {} others frozen",
        census.frozen, census.others
    )?;
    if census.unsent {
        write!(out, " (the freeze could not be sent)")?;
    }
    write!(out, ", tsc {:#x}", processor::timestamp())?;
    if let Some(now) = clock::now() {
        let millis = now.nanos() / 1_000_000;
        write!(out, ", up {}.{:03} s", millis / 1000, millis % 1000)?;
    }
    writeln!(out)
}

/// The stopping processor's guest: the block it ran last and, when that was a
/// block its guest ran a guest of its own in, the guest's own block too.
fn guest(out: &mut impl Write, vcpu: &Vcpu) -> fmt::Result {
    let selected = vcpu.selected();
    writeln!(out, "-- block {}", crate::flight::block(selected))?;
    block(out, vcpu.control(), vcpu.save())?;
    let registers = vcpu.registers();
    writeln!(
        out,
        "rbx {:#x} rcx {:#x} rdx {:#x} rsi {:#x} rdi {:#x} rbp {:#x}",
        registers.rbx, registers.rcx, registers.rdx, registers.rsi, registers.rdi, registers.rbp,
    )?;
    writeln!(
        out,
        "r8 {:#x} r9 {:#x} r10 {:#x} r11 {:#x} r12 {:#x} r13 {:#x} r14 {:#x} r15 {:#x}",
        registers.r8,
        registers.r9,
        registers.r10,
        registers.r11,
        registers.r12,
        registers.r13,
        registers.r14,
        registers.r15,
    )?;
    if selected != BlockId::Primary {
        writeln!(out, "-- block 0, the guest's own")?;
        block(out, vcpu.primary_control(), vcpu.primary_save())?;
    }
    Ok(())
}

/// One block: the exit it ended at, what it was delivering, and the state its
/// guest was in.
fn block(out: &mut impl Write, control: &ControlArea, save: &SaveArea) -> fmt::Result {
    writeln!(
        out,
        "exit {} info1 {:#x} info2 {:#x}",
        control.exit_code, control.exit_info_1, control.exit_info_2,
    )?;
    write!(out, "delivering ")?;
    event(out, control.exit_interrupt_info)?;
    write!(out, ", injecting ")?;
    event(out, control.event_injection)?;
    writeln!(
        out,
        ", vintr {:#x}, shadow {:#x}",
        control.interrupt_control.into_bits(),
        control.interrupt_state.into_bits(),
    )?;
    writeln!(
        out,
        "rip {:#x} rsp {:#x} rax {:#x} rflags {:#x} cpl {}",
        save.rip, save.rsp, save.rax, save.rflags, save.cpl,
    )?;
    writeln!(
        out,
        "cr0 {:#x} cr2 {:#x} cr3 {:#x} cr4 {:#x} efer {:#x}",
        save.cr0, save.cr2, save.cr3, save.cr4, save.efer,
    )?;
    segment(out, "cs", &save.cs)?;
    segment(out, " ss", &save.ss)?;
    segment(out, " tr", &save.tr)?;
    writeln!(out)?;
    segment(out, "idtr", &save.idtr)?;
    segment(out, " gdtr", &save.gdtr)?;
    write!(out, " gs {:#x}", save.gs.base)?;
    writeln!(out, " kgs {:#x}", save.kernel_gs_base)?;
    writeln!(
        out,
        "dr7 {:#x} dr6 {:#x} ncr3 {:#x} asid {}",
        save.dr7, save.dr6, control.nested_cr3, control.asid,
    )
}

/// An event in `EVENTINJ`'s encoding, or "nothing".
fn event(out: &mut impl Write, event: Event) -> fmt::Result {
    if !event.valid() {
        return write!(out, "nothing");
    }
    write!(out, "{:?} {}", event.kind(), event.vector().number())?;
    if event.error_code_valid() {
        write!(out, " code {:#x}", event.error_code())?;
    }
    Ok(())
}

/// A segment register: its selector, base and limit.
fn segment(out: &mut impl Write, name: &str, segment: &Segment) -> fmt::Result {
    write!(
        out,
        "{name} {:#06x}/{:#x}/{:#x}",
        segment.selector, segment.base, segment.limit,
    )
}

/// The guest's memory around where it stopped: the gates of the event it was
/// delivering and of a double fault, the stacks its task state names, the top
/// of its stack, and its code.
fn memory(
    out: &mut impl Write,
    control: &ControlArea,
    save: &SaveArea,
    inspect: Inspect<'_>,
) -> fmt::Result {
    writeln!(out, "-- guest memory")?;
    let delivering = control.exit_interrupt_info;
    if delivering.valid() && delivering.vector().number() != DOUBLE_FAULT {
        gate(out, save, delivering.vector().number(), inspect)?;
    }
    gate(out, save, DOUBLE_FAULT, inspect)?;
    stacks(out, save, inspect)?;
    write!(out, "stack")?;
    for index in 0..STACK_QUADWORDS as u64 {
        match quadword(inspect, save.rsp.wrapping_add(index * 8)) {
            Some(value) => write!(out, " {value:#x}")?,
            None => write!(out, " ?")?,
        }
    }
    writeln!(out)?;
    let mut code = [0; CODE_BYTES];
    write!(out, "code")?;
    if inspect(save.cs.base.wrapping_add(save.rip), &mut code) {
        for byte in code {
            write!(out, " {byte:02x}")?;
        }
    } else {
        write!(out, " unreadable")?;
    }
    writeln!(out)
}

/// The guest's interrupt gate for `vector`: where it goes, through which
/// selector, on which interrupt stack, and whether it is present.
fn gate(out: &mut impl Write, save: &SaveArea, vector: u8, inspect: Inspect<'_>) -> fmt::Result {
    write!(out, "idt[{vector}] ")?;
    let offset = u64::from(vector) * GATE_BYTES;
    if offset + GATE_BYTES > u64::from(save.idtr.limit) + 1 {
        return writeln!(out, "past the limit");
    }
    let mut gate = [0; 16];
    if !inspect(save.idtr.base.wrapping_add(offset), &mut gate) {
        return writeln!(out, "unreadable");
    }
    let target = u64::from(u16::from_le_bytes([gate[0], gate[1]]))
        | u64::from(u16::from_le_bytes([gate[6], gate[7]])) << 16
        | u64::from(u32::from_le_bytes([gate[8], gate[9], gate[10], gate[11]])) << 32;
    let selector = u16::from_le_bytes([gate[2], gate[3]]);
    let stack = gate[4] & 0b111;
    let attributes = gate[5];
    writeln!(
        out,
        "{target:#x} sel {selector:#06x} ist {stack} type {:#x} dpl {} present {}",
        attributes & 0xF,
        (attributes >> 5) & 0b11,
        attributes >> 7,
    )
}

/// The stack pointers the guest's task state segment holds: the one for
/// privilege level zero and the seven interrupt stacks.
fn stacks(out: &mut impl Write, save: &SaveArea, inspect: Inspect<'_>) -> fmt::Result {
    let base = save.tr.base;
    write!(out, "tss rsp0 ")?;
    match quadword(inspect, base.wrapping_add(TSS_PRIVILEGE_STACKS)) {
        Some(value) => write!(out, "{value:#x}")?,
        None => write!(out, "?")?,
    }
    for index in 0..7 {
        write!(out, " ist{} ", index + 1)?;
        match quadword(inspect, base.wrapping_add(TSS_INTERRUPT_STACKS + index * 8)) {
            Some(value) => write!(out, "{value:#x}")?,
            None => write!(out, "?")?,
        }
    }
    writeln!(out)
}

/// The quadword at `address` in guest memory, if it can be read.
fn quadword(inspect: Inspect<'_>, address: u64) -> Option<u64> {
    let mut bytes = [0; 8];
    inspect(address, &mut bytes).then(|| u64::from_le_bytes(bytes))
}

/// The newest `count` round trips `station` recorded, one line each, timed
/// against the newest.
fn records(out: &mut impl Write, station: &Station, count: usize) -> fmt::Result {
    let mut newest = None;
    for record in station.latest(count) {
        let newest = *newest.get_or_insert(record.tsc);
        round_trip(out, &record, newest.wrapping_sub(record.tsc))?;
    }
    Ok(())
}

/// One round trip: which block, the exit, where, what was being delivered and
/// injected, and how many ticks before the newest it ended.
fn round_trip(out: &mut impl Write, record: &Record, before: u64) -> fmt::Result {
    if !record.coherent {
        return writeln!(
            out,
            "#{} partial/overwritten; fields not decoded",
            record.sequence
        );
    }
    write!(
        out,
        "#{} b{} {} rip {:#x} i1 {:#x} i2 {:#x}",
        record.sequence,
        record.block,
        ExitCode::from_bits(record.exit),
        record.rip,
        record.info1,
        record.info2,
    )?;
    let interrupted = Event::from_bits(record.interrupted);
    if interrupted.valid() {
        write!(out, " delivering ")?;
        event(out, interrupted)?;
    }
    let injected = Event::from_bits(record.injected);
    if injected.valid() {
        write!(out, " injected ")?;
        event(out, injected)?;
    }
    writeln!(out, " vintr {:#x} -{before}t", record.interrupts)
}

/// Every other processor: where the freeze found it, why it last gave up on
/// its guest, the block it entered last, and its last few round trips.
fn others(out: &mut impl Write, me: Option<usize>) -> fmt::Result {
    let Some(stations) = stations() else {
        return Ok(());
    };
    for (index, station) in stations.iter().enumerate() {
        if Some(index) == me || station.latest(1).next().is_none() && !station.frozen() {
            continue;
        }
        write!(out, "-- cpu {index} ")?;
        if station.frozen() {
            let (rip, rsp) = station.frozen_at();
            #[cfg(not(feature = "no-crash"))]
            writeln!(
                out,
                "frozen at {} on {rsp:#x}",
                crate::watchdog::Address(rip)
            )?;
            #[cfg(feature = "no-crash")]
            writeln!(out, "frozen at {rip:#x} on {rsp:#x}")?;
        } else {
            writeln!(out, "did not freeze")?;
        }
        station.read_note(|note| {
            let _ = writeln!(out, "reason: {note}");
        });
        if let Some((control, save)) = station.last_block() {
            writeln!(
                out,
                "last block: exit {} rip {:#x} rsp {:#x} cr3 {:#x} cpl {}",
                control.exit_code, save.rip, save.rsp, save.cr3, save.cpl,
            )?;
        }
        records(out, station, OTHER_RECORDS)?;
    }
    Ok(())
}
