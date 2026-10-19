//! A shell onto the pulzar hypervisor underneath.
//!
//! It prints what the hypervisor holds for its guest's own guests, the
//! machine's own numbers, what its own TPM is doing and what its layer for the
//! USB mice has done (`dump`), and reads and writes the guest's memory, which
//! is how it shows what the guest's own hypervisor does: whether it intercepts
//! a register is a bit in a map in its memory, so the shell reads the bit. See
//! `help` for the commands.
//!
//! With a command on its command line it runs that command and returns;
//! without one it reads commands from standard input.
//!
//! There is no driver and no privileged step: the hypervisor answers the
//! hypercall at any privilege level and at either level of guest, so this is
//! an ordinary process in the guest or in one of the guest's own guests. The
//! first two dumps are of the processor the calls are made on; the TPM's is
//! the machine's.
//!
//! # What it needs to be run under
//!
//! A guest of this hypervisor, or a guest of that guest. Anywhere else the
//! instruction the calls are made with raises an invalid-opcode exception and
//! the operating system ends this process: pulzar answers `CPUID` as though no
//! hypervisor were there, so there is nothing to ask first.
//!
//! # Exit status
//!
//! `dump` makes every call and prints whatever was answered. Its status is
//! that of the first call that produced nothing to print: refused, answered
//! by something that is not this interface, served without a dump in the
//! buffer, or answered with a dump from another version. Any other command
//! that fails exits with 1.

mod guest;
mod l1;
mod shell;
mod vtpm;
mod xhci;

use std::{env, process::ExitCode};

use hypercall::{
    Answer, ClockSource, Dump, DumpHeader, GuestFlags, MachineDump, MachinePresent, Memory,
    Mismatch, NestedBlock, NestedCounts, NestedDump, NestedFormat, NestedGuest, NestedPresent,
    NestedSlot, SlotFlags, Status, TimeFlags, UNKNOWN, VtpmDump, XhciDump,
};

/// Runs the command line's command, or reads commands from standard input.
fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    if arguments.is_empty() {
        shell::interactive()
    } else {
        shell::once(&arguments.join(" "))
    }
}

/// Asks for every dump, and prints them or says why there is none.
fn dump_all() -> Result<(), u8> {
    let nested = dump_nested();
    let machine = dump_machine();
    let tpm = dump_tpm();
    let mice = dump_mice();
    nested.and(machine).and(tpm).and(mice)
}

/// Asks for the guest's guests' dump, and prints it.
fn dump_nested() -> Result<(), u8> {
    read_nested().map(|nested| report_nested(&nested))
}

/// Asks for the guest's guests' dump.
fn read_nested() -> Result<Box<NestedDump>, u8> {
    // Boxed rather than held on the stack, as every buffer the host is about
    // to write is: each is a few kilobytes.
    let mut nested = Box::new(NestedDump::zeroed());
    call("nested dump", hypercall::nested_dump(&mut nested), &*nested)?;
    Ok(nested)
}

/// Asks for the machine's dump, and prints it.
fn dump_machine() -> Result<(), u8> {
    let mut machine = Box::new(MachineDump::zeroed());
    call(
        "machine dump",
        hypercall::machine_dump(&mut machine),
        &*machine,
    )
    .map(|()| report_machine(&machine))
}

/// Asks for the TPM's dump, and prints it.
fn dump_tpm() -> Result<(), u8> {
    let mut tpm = Box::new(VtpmDump::zeroed());
    call("vtpm dump", hypercall::vtpm_dump(&mut tpm), &*tpm).map(|()| vtpm::report(&tpm))
}

/// Asks for the USB mice layer's dump, and prints it.
fn dump_mice() -> Result<(), u8> {
    let mut mice = Box::new(XhciDump::zeroed());
    call("xhci dump", hypercall::xhci_dump(&mut mice), &*mice).map(|()| xhci::report(&mice))
}

/// The hypervisor would not serve the call, and said why.
const REFUSED: u8 = 1;

/// Something answered that is not this interface.
const FOREIGN: u8 = 2;

/// The call was served and the buffer holds no dump, which nothing should be
/// able to produce.
const UNWRITTEN: u8 = 3;

/// The hypervisor and this tool were built against different versions of the
/// interface.
const STALE: u8 = 4;

/// Whether the call for `name` answered with a dump this build can read,
/// saying why not where it did not, as the exit status it is owed.
fn call(name: &str, answer: Answer, dump: &impl Dump) -> Result<(), u8> {
    match answer {
        Answer::Status(Status::Ok) => {}
        Answer::Status(status) => {
            eprintln!("debug-dump: the hypervisor refused the {name}: {status}");
            return Err(REFUSED);
        }
        Answer::Unknown(word) => {
            eprintln!(
                "debug-dump: something intercepted the {name} call and answered {word:#018x}, \
                 which is not a status this interface defines — this is probably not a pulzar \
                 guest"
            );
            return Err(FOREIGN);
        }
    }
    dump.validate().map_err(|mismatch| {
        eprintln!("debug-dump: the {name} is not one this build can read: {mismatch}");
        match mismatch {
            Mismatch::Magic { .. } => UNWRITTEN,
            Mismatch::Version { .. } | Mismatch::Size { .. } => STALE,
        }
    })
}

/// Prints the whole of a nested dump, section by section, saying so where the
/// host could not read one.
fn report_nested(dump: &NestedDump) {
    heading("pulzar nested dump", &dump.header);
    let present = dump.header.present;
    section(present.contains(NestedPresent::GUEST), "the guest", || {
        guest(&dump.guest);
    });
    section(
        present.contains(NestedPresent::SLOT),
        "the slot the caller runs in",
        || slot(&dump.slot),
    );
    section(
        present.contains(NestedPresent::BLOCK),
        "the block it is run with",
        || {
            block(
                &dump.block,
                present.contains(NestedPresent::SLOT).then_some(&dump.slot),
            );
        },
    );
    section(
        present.contains(NestedPresent::COUNTS),
        "its guest's guests' exits on this processor",
        || {
            nested_counts(&dump.counts);
            by_code(dump.codes.iter().copied().zip(0..));
        },
    );
}

/// Prints the whole of a machine dump, section by section.
fn report_machine(dump: &MachineDump) {
    println!();
    heading("pulzar machine dump", &dump.header);
    let present = dump.header.present;
    section(present.contains(MachinePresent::TIME), "time", || {
        time(dump);
    });
    section(
        present.contains(MachinePresent::EXITS),
        "the guest's exits on this processor",
        || {
            row("total", &dump.exits.total.to_string());
            let sparse = usize::try_from(dump.exits.sparse_entries)
                .unwrap_or(usize::MAX)
                .min(dump.sparse.len());
            by_code(
                dump.codes.iter().copied().zip(0..).chain(
                    dump.sparse[..sparse]
                        .iter()
                        .map(|entry| (entry.count, entry.code)),
                ),
            );
        },
    );
    section(
        present.contains(MachinePresent::HYPERCALLS),
        "hypercalls on every processor",
        || {
            for (status, count) in Status::ALL.into_iter().zip(dump.hypercalls.answered) {
                row(status_name(status), &count.to_string());
            }
        },
    );
    section(
        present.contains(MachinePresent::NESTED),
        "the guest's guests' exits on this processor",
        || {
            row("total", &dump.nested.total.to_string());
            row("to the guest", &dump.nested.reflected.to_string());
            row("answered here", &dump.nested.answered.to_string());
            row("unanswered", &dump.nested.unanswered.to_string());
        },
    );
    section(
        present.contains(MachinePresent::MEMORY),
        "the memory reserved for the hypervisor",
        || {
            memory(&dump.memory);
        },
    );
}

/// How much of the memory reserved for the hypervisor is in use.
///
/// The whole chunk is the hypervisor's, so what it is using is both what the
/// frame allocator has handed out and the metadata at the front of the chunk,
/// which the allocator never has. The two are printed apart because only the
/// first says anything about what the running guest has cost: the metadata is
/// the same number on every machine running an image of this build.
fn memory(section: &Memory) {
    let used = section.metadata_bytes + section.allocated_bytes;
    row(
        "used",
        &format!(
            "{} of {} ({})",
            size(used),
            size(section.reserved_bytes),
            share(used, section.reserved_bytes)
        ),
    );
    row("reserved", &bytes(section.reserved_bytes));
    row("held by metadata", &bytes(section.metadata_bytes));
    row("handed out", &bytes(section.allocated_bytes));
    row("free", &bytes(section.free_bytes));
}

/// What a dump is of.
fn heading<P>(title: &str, header: &DumpHeader<P>) {
    println!("{title}");
    row(
        "processor",
        &format!(
            "{} of {}",
            known(header.cpu_index, |index| index.to_string()),
            known(header.processors, |count| count.to_string())
        ),
    );
    row(
        "apic id",
        &known(header.apic_id, |apic_id| format!("{apic_id:#010x}")),
    );
    row("called at cpl", &header.cpl.to_string());
    row("interface version", &header.version.to_string());
    row("dump size", &format!("{} bytes", header.bytes));
}

/// Prints one section under its own heading, or says the host could not read
/// it.
///
/// A missing section is a line rather than nothing at all: "the host could not
/// read this" and "this is all zeroes" are different answers, and a reader
/// must not have to guess which it has.
fn section(present: bool, name: &str, print: impl FnOnce()) {
    println!();
    if !present {
        println!("{name}: not read");
        return;
    }
    println!("{name}");
    print();
}

/// The guest's own state as a hypervisor.
fn guest(section: &NestedGuest) {
    row("state", &guest_state(section.flags));
    row("host save area", &address(section.host_save));
    row("nested root of its own block", &address(section.nested_cr3));
    row("asid of its own block", &section.asid.to_string());
    row(
        "asids for its guests",
        &format!(
            "{} from {}",
            known(section.asid_count, |count| count.to_string()),
            known(section.asid_base, |base| base.to_string())
        ),
    );
    row(
        "asids it is told it has",
        &section.asids_advertised.to_string(),
    );
}

/// What is kept for the slot the caller runs in.
fn slot(section: &NestedSlot) {
    let flags = section.flags;
    row("slot", &section.index.to_string());
    row("state", &slot_state(flags));
    row(
        "guest's block",
        &held(flags.contains(SlotFlags::HELD), section.vmcb12),
    );
    row(
        "guest's nested root",
        &held(
            flags.contains(SlotFlags::NESTED_PAGING),
            section.guest_nested_cr3,
        ),
    );
    row("guest's table format", &format_name(section.format));
    if flags.contains(SlotFlags::NESTED_PAGING) {
        row(
            "physical width judged",
            &format!("{} bits", section.physical_bits),
        );
    }
    row(
        "composed root",
        &held(flags.contains(SlotFlags::COMPOSED), section.composed_root),
    );
    row(
        "guest's asid for it",
        &if flags.contains(SlotFlags::ASID12) {
            section.asid12.to_string()
        } else {
            "none".to_owned()
        },
    );
    row("guest's msr permission map", &address(section.msrpm12));
    bitmap("exits to the guest", &section.reflect);
    bitmap("exits decided here", &section.decide);
}

/// The block the processor runs the guest's guest with, beside the guest's own
/// nested root where the slot was read too, so the two roots read side by side.
fn block(section: &NestedBlock, slot: Option<&NestedSlot>) {
    row("nested root run with", &address(section.nested_cr3));
    if let Some(slot) = slot {
        row(
            "guest's own nested root",
            &held(
                slot.flags.contains(SlotFlags::NESTED_PAGING),
                slot.guest_nested_cr3,
            ),
        );
    }
    row(
        "nested paging",
        &format!(
            "{:#018x}  {}",
            section.nested_paging,
            if section.nested_paging & NESTED_PAGING_ENABLE == 0 {
                "disabled"
            } else {
                "enabled"
            }
        ),
    );
    row("asid", &section.asid.to_string());
    row("flush on entry", &tlb_control(section.tlb_control));
    row(
        "interrupt control",
        &format!("{:#018x}", section.interrupt_control),
    );
    row(
        "virtualization control",
        &format!("{:#018x}", section.virtualization_control),
    );
    row("msr permission map", &address(section.msr_permissions));
    row("io permission map", &address(section.io_permissions));
    bitmap("intercepts", &section.intercepts);
}

/// What has been counted of the guest's guests' exits.
fn nested_counts(section: &NestedCounts) {
    for (name, count) in [
        ("exits", section.exits),
        ("to the guest", section.reflected),
        ("answered here", section.answered),
        ("unanswered", section.unanswered),
        ("synthesized for the guest", section.synthesized),
        ("vmruns entered", section.entered),
        ("vmruns refused", section.refused),
        ("composed faults described", section.faults_described),
        ("composed faults to the guest", section.faults_handed),
        ("composed faults served here", section.faults_served),
        ("flush points", section.flush_points),
        ("nested page faults", section.page_faults),
        ("other codes", section.others),
        ("entries owed and unarmed", section.unarmed),
    ] {
        row(name, &count.to_string());
    }
}

/// How long the hypervisor has been running, and by what clock.
fn time(dump: &MachineDump) {
    let time = &dump.time;
    row(
        "clock",
        &ClockSource::from_word(time.source).map_or_else(
            || unknown(u64::from(time.source)),
            |source| source.name().to_owned(),
        ),
    );
    row(
        "clock rate",
        &format!("{} ticks per second", time.frequency),
    );
    row("clock width", &format!("{} bits", time.bits));
    row("uptime", &uptime(time.uptime_nanos));
    row(
        "wall clock",
        &if time.flags.contains(TimeFlags::WALL) {
            civil(time.wall_nanos)
        } else {
            "none: firmware reported no time".to_owned()
        },
    );
    row("timestamp counter", &format!("{:#018x}", time.timestamp));
}

/// Every code with a count, most frequent first, by name.
///
/// Codes nothing reported are left out: a guest takes a handful of kinds of
/// exit, and the hundreds of zeroes beside them are noise.
fn by_code(counts: impl Iterator<Item = (u64, u64)>) {
    let mut counted: Vec<(u64, u64)> = counts.filter(|&(count, _)| count != 0).collect();
    counted.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    if counted.is_empty() {
        row("by code", "none");
    }
    for (count, code) in counted {
        row(
            &format!("{code:#05x} {}", code_name(code)),
            &count.to_string(),
        );
    }
}

/// A bitmap over exit codes, as a table: thirty-two codes to a row, lowest
/// first, with the code a row begins at beside it. A dot is a code the map
/// does not hold and a hash one it does.
fn bitmap(name: &str, words: &[u64; 3]) {
    for (line, first) in (0..words.len() * 2).zip((0_u64..).step_by(32)) {
        let half = (words[line / 2] >> ((line % 2) * 32)) & u64::from(u32::MAX);
        let label = if line == 0 { name } else { "" };
        println!("  {label:<COLUMN$}{first:#04x}: {}", bits(half));
    }
}

/// Thirty-two bits as one row of a table, lowest first.
fn bits(word: u64) -> String {
    (0..u32::BITS)
        .map(|bit| if word & (1 << bit) == 0 { '.' } else { '#' })
        .collect()
}

/// One named value, in the column the whole report lines up on.
fn row(name: &str, value: &str) {
    println!("  {name:<COLUMN$}{value}");
}

/// A header field, or that the host could not read it.
fn known(value: u32, show: impl FnOnce(u32) -> String) -> String {
    if value == UNKNOWN {
        "unknown".to_owned()
    } else {
        show(value)
    }
}

/// A physical address.
fn address(address: u64) -> String {
    format!("{address:#018x}")
}

/// An address that is only there where `held`.
fn held(held: bool, value: u64) -> String {
    if held {
        address(value)
    } else {
        "none".to_owned()
    }
}

/// A value this build has no name for, printed as the word it is.
fn unknown(word: u64) -> String {
    format!("unknown ({word:#x})")
}

/// The format of the guest's nested tables.
fn format_name(word: u32) -> String {
    if word == UNKNOWN {
        return "none".to_owned();
    }
    NestedFormat::from_word(word).map_or_else(
        || unknown(u64::from(word)),
        |format| format.name().to_owned(),
    )
}

/// What a block's flush field asks for on the way in.
fn tlb_control(word: u32) -> String {
    match word {
        0 => "nothing".to_owned(),
        1 => "everything".to_owned(),
        3 => "this guest's translations".to_owned(),
        7 => "this guest's non-global translations".to_owned(),
        _ => unknown(u64::from(word)),
    }
}

/// What a hypercall answered with was, as a row of the report names it.
fn status_name(status: Status) -> &'static str {
    match status {
        Status::Ok => "served",
        Status::Version => "refused: version",
        Status::UnknownCommand => "refused: unknown command",
        Status::Misaligned => "refused: misaligned",
        Status::TooSmall => "refused: too small",
        Status::Unreachable => "refused: unreachable",
        Status::Unwritable => "refused: unwritable",
        Status::Faulted => "refused: faulted",
        Status::BadArgument => "refused: bad argument",
        Status::Denied => "refused: denied",
        Status::NotReady => "refused: not ready",
    }
}

/// The guest's condition as a hypervisor.
fn guest_state(flags: GuestFlags) -> String {
    named([
        (flags.contains(GuestFlags::SVME), "extension enabled"),
        (flags.contains(GuestFlags::GIF), "gif set"),
        (
            flags.contains(GuestFlags::COMPOSER),
            "composes nested tables",
        ),
        (flags.contains(GuestFlags::INNER), "called from its guest"),
    ])
}

/// A slot's condition.
fn slot_state(flags: SlotFlags) -> String {
    named([
        (flags.contains(SlotFlags::HELD), "holds a block"),
        (flags.contains(SlotFlags::NESTED_PAGING), "nested paging"),
        (flags.contains(SlotFlags::NXE), "no-execute"),
        (flags.contains(SlotFlags::COMPOSED), "composed"),
        (flags.contains(SlotFlags::ASID12), "asid known"),
        (flags.contains(SlotFlags::SVME), "its extension enabled"),
        (flags.contains(SlotFlags::GIF), "its gif set"),
        (flags.contains(SlotFlags::PARKED), "interrupt parked"),
        (flags.contains(SlotFlags::INJECTED), "event injected"),
        (flags.contains(SlotFlags::INTERRUPTED), "event interrupted"),
    ])
}

/// The names of the conditions that hold, or a dash where none of them does.
fn named<'a>(held: impl IntoIterator<Item = (bool, &'a str)>) -> String {
    let names: Vec<&str> = held
        .into_iter()
        .filter_map(|(held, name)| held.then_some(name))
        .collect();
    if names.is_empty() {
        "-".to_owned()
    } else {
        names.join(", ")
    }
}

/// What the architecture calls the exit reporting `code`.
fn code_name(code: u64) -> String {
    let register = code & 0xF;
    match code {
        0x00..=0x0F => format!("read cr{register}"),
        0x10..=0x1F => format!("write cr{register}"),
        0x20..=0x2F => format!("read dr{register}"),
        0x30..=0x3F => format!("write dr{register}"),
        0x40..=0x5F => format!("exception {}", code - 0x40),
        0x90..=0x9F => format!("cr{register} write trap"),
        _ => NAMED_CODES
            .iter()
            .find(|&&(named, _)| named == code)
            .map_or_else(|| "undocumented".to_owned(), |&(_, name)| name.to_owned()),
    }
}

/// Every exit code the architecture names one at a time.
const NAMED_CODES: [(u64, &str); 63] = [
    (0x60, "intr"),
    (0x61, "nmi"),
    (0x62, "smi"),
    (0x63, "init"),
    (0x64, "vintr"),
    (0x65, "cr0 selective write"),
    (0x66, "idtr read"),
    (0x67, "gdtr read"),
    (0x68, "ldtr read"),
    (0x69, "tr read"),
    (0x6A, "idtr write"),
    (0x6B, "gdtr write"),
    (0x6C, "ldtr write"),
    (0x6D, "tr write"),
    (0x6E, "rdtsc"),
    (0x6F, "rdpmc"),
    (0x70, "pushf"),
    (0x71, "popf"),
    (0x72, "cpuid"),
    (0x73, "rsm"),
    (0x74, "iret"),
    (0x75, "software interrupt"),
    (0x76, "invd"),
    (0x77, "pause"),
    (0x78, "hlt"),
    (0x79, "invlpg"),
    (0x7A, "invlpga"),
    (0x7B, "io"),
    (0x7C, "msr"),
    (0x7D, "task switch"),
    (0x7E, "ferr freeze"),
    (0x7F, "shutdown"),
    (0x80, "vmrun"),
    (0x81, "vmmcall"),
    (0x82, "vmload"),
    (0x83, "vmsave"),
    (0x84, "stgi"),
    (0x85, "clgi"),
    (0x86, "skinit"),
    (0x87, "rdtscp"),
    (0x88, "icebp"),
    (0x89, "wbinvd"),
    (0x8A, "monitor"),
    (0x8B, "mwait"),
    (0x8C, "mwait armed"),
    (0x8D, "xsetbv"),
    (0x8E, "rdpru"),
    (0x8F, "efer write trap"),
    (0xA0, "invlpgb"),
    (0xA1, "invlpgb illegal"),
    (0xA2, "invpcid"),
    (0xA3, "mcommit"),
    (0xA4, "tlbsync"),
    (0xA5, "bus lock"),
    (0xA6, "idle hlt"),
    (0x400, "nested page fault"),
    (0x401, "avic incomplete ipi"),
    (0x402, "avic unaccelerated access"),
    (0x403, "vmgexit"),
    (u64::MAX, "invalid"),
    (u64::MAX - 1, "busy"),
    (u64::MAX - 2, "idle required"),
    (u64::MAX - 3, "invalid pmc"),
];

/// Nanoseconds as days, hours, minutes and seconds.
fn uptime(nanos: u64) -> String {
    let seconds = nanos / NANOS_PER_SECOND;
    format!(
        "{}d {:02}:{:02}:{:02}.{:03} ({nanos} ns)",
        seconds / SECONDS_PER_DAY,
        seconds % SECONDS_PER_DAY / 3600,
        seconds % 3600 / 60,
        seconds % 60,
        nanos % NANOS_PER_SECOND / 1_000_000
    )
}

/// Nanoseconds since the Unix epoch as a UTC date and time.
///
/// The proleptic Gregorian calendar from a day count, by the era arithmetic
/// that needs no table: four-hundred-year eras of 146 097 days, years counted
/// from March so that the leap day is the last day of the year.
fn civil(nanos: u64) -> String {
    let seconds = nanos / NANOS_PER_SECOND;
    let days = seconds / SECONDS_PER_DAY;
    let shifted = days + EPOCH_SHIFT;
    let era = shifted / DAYS_PER_ERA;
    let day_of_era = shifted % DAYS_PER_ERA;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * march_month + 2) / 5 + 1;
    let month = if march_month < 10 {
        march_month + 3
    } else {
        march_month - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds % SECONDS_PER_DAY / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// A number of bytes as a person reads one: the largest binary unit that does
/// not make it a fraction of one, or the count itself below a kilobyte.
fn size(count: u64) -> String {
    for (unit, name) in [
        (1_u64 << 40, "TiB"),
        (1_u64 << 30, "GiB"),
        (1_u64 << 20, "MiB"),
        (1_u64 << 10, "KiB"),
    ] {
        if count >= unit {
            let hundredths = u128::from(count) * 100 / u128::from(unit);
            return format!("{}.{:02} {name}", hundredths / 100, hundredths % 100);
        }
    }
    format!("{count} bytes")
}

/// A number of bytes with the exact count behind it, which is what a reader
/// comparing it against another one has to be given: a size that rounds to the
/// same figure as the total is not the same number of bytes as the total.
fn bytes(count: u64) -> String {
    let size = size(count);
    if count < (1 << 10) {
        size
    } else {
        format!("{size} ({count} bytes)")
    }
}

/// How much of `whole` a part of it is, to a hundredth of a percent.
fn share(part: u64, whole: u64) -> String {
    if whole == 0 {
        return "0.00%".to_owned();
    }
    let hundredths = u128::from(part) * 10_000 / u128::from(whole);
    format!("{}.{:02}%", hundredths / 100, hundredths % 100)
}

/// How wide the name column is, which every line of the report lines up on.
const COLUMN: usize = 32;

/// The nested paging control word's enable bit.
const NESTED_PAGING_ENABLE: u64 = 1;

/// Nanoseconds in a second.
const NANOS_PER_SECOND: u64 = 1_000_000_000;

/// Seconds in a day.
const SECONDS_PER_DAY: u64 = 86_400;

/// Days in a four-hundred-year era of the Gregorian calendar.
const DAYS_PER_ERA: u64 = 146_097;

/// Days from 0000-03-01 to the Unix epoch, which is where the era arithmetic
/// counts from.
const EPOCH_SHIFT: u64 = 719_468;

#[cfg(test)]
mod tests {
    //! There is no hypervisor to call here, so what is tested is the part that
    //! can go wrong without one: how a bitmap becomes a table, how codes and
    //! times are named, and that whole reports render for dumps whose every
    //! section is present and for dumps with none.

    use hypercall::{
        DumpHeader, MachineDump, MachinePresent, Memory, NestedDump, NestedFormat, NestedPresent,
        SPARSE_CODES, SlotFlags, SparseCount, TimeFlags, UNKNOWN,
    };

    use super::{
        bits, bytes, civil, code_name, format_name, report_machine, report_nested, share, size,
        uptime,
    };

    #[test]
    fn a_word_becomes_one_row_of_the_table() {
        assert_eq!(bits(0), ".".repeat(32));
        assert_eq!(bits(u64::from(u32::MAX)), "#".repeat(32));
        assert!(bits(0b1101).starts_with("#.##"));
        assert!(bits(1 << 31).ends_with(".#"));
    }

    #[test]
    fn every_kind_of_code_has_a_name() {
        assert_eq!(code_name(0x00), "read cr0");
        assert_eq!(code_name(0x18), "write cr8");
        assert_eq!(code_name(0x4E), "exception 14");
        assert_eq!(code_name(0x72), "cpuid");
        assert_eq!(code_name(0x81), "vmmcall");
        assert_eq!(code_name(0x9F), "cr15 write trap");
        assert_eq!(code_name(0x400), "nested page fault");
        assert_eq!(code_name(u64::MAX), "invalid");
        assert_eq!(code_name(0xBF), "undocumented");
    }

    #[test]
    fn times_read_as_a_person_reads_them() {
        assert_eq!(civil(0), "1970-01-01T00:00:00Z");
        assert_eq!(civil(1_700_000_000 * 1_000_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(civil(951_782_400 * 1_000_000_000), "2000-02-29T00:00:00Z");
        assert!(uptime(90_061_500_000_000).starts_with("1d 01:01:01.500"));
    }

    #[test]
    fn a_byte_count_reads_in_the_unit_that_fits_it() {
        assert_eq!(size(0), "0 bytes");
        assert_eq!(size(1023), "1023 bytes");
        assert_eq!(size(1 << 10), "1.00 KiB");
        assert_eq!(size(64 << 20), "64.00 MiB");
        assert_eq!(size(128 << 20), "128.00 MiB");
        assert_eq!(size(1 << 30), "1.00 GiB");
        // With the exact count behind it where the size is not the count, which
        // is every count a report carries: a size that rounds to the same figure
        // as the total is not the same number of bytes as the total.
        assert_eq!(bytes(0), "0 bytes");
        assert_eq!(bytes(1023), "1023 bytes");
        assert_eq!(bytes(1 << 10), "1.00 KiB (1024 bytes)");
        assert_eq!(bytes(64 << 20), "64.00 MiB (67108864 bytes)");
        assert_eq!(bytes((64 << 20) + 1), "64.00 MiB (67108865 bytes)");
    }

    #[test]
    fn a_share_is_a_percentage_of_the_whole() {
        assert_eq!(share(0, 0), "0.00%");
        assert_eq!(share(0, 64), "0.00%");
        assert_eq!(share(64, 64), "100.00%");
        assert!(share(1, 3).starts_with("33.33"));
        assert_eq!(share(3 << 20, 64 << 20), "4.68%");
    }

    #[test]
    fn a_format_is_named_or_said_to_be_absent() {
        assert_eq!(format_name(UNKNOWN), "none");
        assert_eq!(
            format_name(NestedFormat::Long4.word()),
            NestedFormat::Long4.name()
        );
        assert!(format_name(0xFF).starts_with("unknown"));
    }

    #[test]
    fn a_nested_dump_with_every_section_present_renders() {
        let mut dump = NestedDump::zeroed();
        dump.header = DumpHeader::new::<NestedDump>(NestedPresent::all(), 1, 2, 3, 4);
        dump.slot.flags = SlotFlags::all();
        dump.slot.format = NestedFormat::Long5.word();
        dump.slot.reflect = [u64::MAX; 3];
        dump.block.intercepts = [0x5555_5555_5555_5555; 3];
        dump.block.nested_paging = 1;
        dump.codes = [u64::MAX; hypercall::NESTED_CODES];
        report_nested(&dump);
    }

    #[test]
    fn a_nested_dump_with_nothing_in_it_renders_as_nothing_read() {
        let mut dump = NestedDump::zeroed();
        dump.header =
            DumpHeader::new::<NestedDump>(NestedPresent::empty(), UNKNOWN, UNKNOWN, 0, UNKNOWN);
        report_nested(&dump);
    }

    #[test]
    fn a_machine_dump_with_every_section_present_renders() {
        let mut dump = MachineDump::zeroed();
        dump.header = DumpHeader::new::<MachineDump>(MachinePresent::all(), 0, 1, 0, 2);
        dump.time.flags = TimeFlags::WALL;
        dump.time.wall_nanos = u64::MAX;
        dump.time.uptime_nanos = u64::MAX;
        dump.codes = [1; hypercall::MACHINE_CODES];
        dump.sparse = [SparseCount {
            code: 0x400,
            count: 7,
        }; SPARSE_CODES];
        // More entries claimed than the dump can carry, which is clamped rather
        // than read past the end.
        dump.exits.sparse_entries = u64::MAX;
        dump.hypercalls.answered = [u64::MAX; hypercall::STATUSES];
        dump.memory = Memory {
            reserved_bytes: 64 << 20,
            metadata_bytes: 1 << 20,
            allocated_bytes: 3 << 20,
            free_bytes: 60 << 20,
        };
        report_machine(&dump);
    }

    #[test]
    fn a_machine_dump_with_nothing_in_it_renders_as_nothing_read() {
        let mut dump = MachineDump::zeroed();
        dump.header = DumpHeader::new::<MachineDump>(MachinePresent::empty(), 0, 0, 0, 1);
        report_machine(&dump);
    }
}
