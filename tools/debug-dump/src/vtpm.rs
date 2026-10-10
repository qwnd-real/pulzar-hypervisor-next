//! The report of the TPM of the hypervisor's own: how taking the machine's
//! TPM over went, the TPM's guest, the interface as it reads now, what the
//! guest's commands came to, and how the TPM was given time.

use hypercall::{
    EnclaveFlags, Generation, InterfaceFlags, Outcome, SLICE_ENDINGS, SLICE_KINDS, Stage, UNKNOWN,
    VtpmCommands, VtpmDump, VtpmEnclave, VtpmInterface, VtpmPresent, VtpmSchedule, VtpmTakeover,
};

use super::{address, code_name, heading, named, row, section, unknown};

/// Prints the whole of a TPM dump, section by section.
pub(super) fn report(dump: &VtpmDump) {
    println!();
    heading("pulzar vtpm dump", &dump.header);
    let present = dump.header.present;
    let hz = present
        .contains(VtpmPresent::SCHEDULE)
        .then_some(dump.schedule.hz)
        .filter(|hz| *hz != 0);
    section(
        present.contains(VtpmPresent::TAKEOVER),
        "taking the machine's tpm over",
        || takeover(&dump.takeover),
    );
    section(
        present.contains(VtpmPresent::ENCLAVE),
        "the tpm's own guest",
        || enclave(&dump.enclave),
    );
    section(
        present.contains(VtpmPresent::INTERFACE),
        "the interface the guest drives it through",
        || interface(&dump.interface),
    );
    section(
        present.contains(VtpmPresent::COMMANDS),
        "the guest's commands",
        || commands(&dump.commands, hz),
    );
    section(
        present.contains(VtpmPresent::SCHEDULE),
        "the time the tpm was given",
        || schedule(&dump.schedule),
    );
}

/// How taking the machine's TPM over went.
fn takeover(section: &VtpmTakeover) {
    row(
        "outcome",
        &Outcome::from_word(section.outcome).map_or_else(
            || unknown(u64::from(section.outcome)),
            |outcome| outcome.name().to_owned(),
        ),
    );
    if let Some(stage) = Stage::from_word(section.stage) {
        if stage != Stage::None {
            row("stopped at", stage.name());
        }
    } else {
        row("stopped at", &unknown(u64::from(section.stage)));
    }
    let text = text(&section.error);
    if !text.is_empty() {
        row("because", &text);
    }
    row("firmware's start method", &method(section.firmware_method));
    row("start method presented", &method(section.presented_method));
}

/// The TPM's own guest.
fn enclave(section: &VtpmEnclave) {
    let flags = section.flags;
    row(
        "state",
        &named([
            (flags.contains(EnclaveFlags::STARTED), "powered on"),
            (flags.contains(EnclaveFlags::FAILED), "failed"),
            (flags.contains(EnclaveFlags::FAULTED), "by a fault"),
        ]),
    );
    row(
        "computes with",
        &Generation::from_word(section.generation).map_or_else(
            || unknown(u64::from(section.generation)),
            |generation| generation.name().to_owned(),
        ),
    );
    row("last request", &section.request_sequence.to_string());
    row("last answered", &section.status_sequence.to_string());
    row("its answer", &response(u64::from(section.status)));
    if flags.contains(EnclaveFlags::FAULTED) {
        row(
            "fault",
            &format!(
                "{:#x} {}",
                section.fault_code,
                code_name(section.fault_code)
            ),
        );
        row(
            "fault information",
            &format!(
                "{:#018x} {:#018x}",
                section.fault_info[0], section.fault_info[1]
            ),
        );
        row("fault at", &address(section.fault_rip));
    }
}

/// The interface, as it reads now.
fn interface(section: &VtpmInterface) {
    let localities = section.flags.contains(InterfaceFlags::LOCALITIES);
    row("control area", &address(section.control));
    row(
        "pages",
        &format!("{} from {}", section.pages, address(section.first_page)),
    );
    row(
        "layout",
        if localities {
            "five localities, locality 0 served"
        } else {
            "a control area alone"
        },
    );
    row(
        "command buffer",
        &format!(
            "{} bytes at {}",
            section.command_size,
            address(section.command_at)
        ),
    );
    row(
        "response buffer",
        &format!(
            "{} bytes at {}",
            section.response_size,
            address(section.response_at)
        ),
    );
    if localities {
        row("interface identifier", &register(section.interface));
        row("locality state", &register(section.locality_state));
        row("locality status", &register(section.locality_status));
    }
    row("request", &register(section.request));
    row("status", &register(section.status));
    row("cancel", &register(section.cancel));
    row("start", &register(section.start));
    row(
        "running",
        &if section.flags.contains(InterfaceFlags::RUNNING) {
            format!("request {}", section.sequence)
        } else {
            "nothing".to_owned()
        },
    );
}

/// What the guest's commands came to, with times in microseconds where the
/// counter's rate `hz` is known.
fn commands(section: &VtpmCommands, hz: Option<u64>) {
    for (name, count) in [
        ("polls", section.polls),
        ("started", section.started),
        ("finished", section.completed),
        ("answered in failure mode", section.refused),
        ("starts dropped", section.dropped),
        ("cancels passed on", section.cancels),
    ] {
        row(name, &count.to_string());
    }
    if section.started != 0 {
        row("last command", &command(section.last_command));
    }
    if let Some(average) = section.latency_total.checked_div(section.completed) {
        row("last response", &response(section.last_response));
        row("latency, average", &span(average, hz));
        row("latency, longest", &span(section.latency_max, hz));
    }
    row(
        "last started, finished",
        &format!(
            "{:#018x}, {:#018x}",
            section.last_started, section.last_completed
        ),
    );
}

/// How the TPM was given time.
fn schedule(section: &VtpmSchedule) {
    let hz = (section.hz != 0).then_some(section.hz);
    row("counter rate", &format!("{} ticks per second", section.hz));
    row("ticks", &section.ticks.to_string());
    row("ticks finding work starving", &section.starving.to_string());
    row("processors asked", &section.calls.to_string());
    for (name, count) in SLICE_NAMES.into_iter().zip(section.slices) {
        row(name, &count.to_string());
    }
    for (name, count) in ENDING_NAMES.into_iter().zip(section.endings) {
        row(name, &count.to_string());
    }
    row("time in the tpm's guest", &span(section.running, hz));
    row(
        "work",
        &if section.work == 0 {
            "none".to_owned()
        } else {
            format!("waiting since {:#018x}", section.work)
        },
    );
    row("slice running on", &position(section.slice));
    row("tick carried by", &position(section.duty));
}

/// What each kind of slice is called, in the order the dump counts them.
const SLICE_NAMES: [&str; SLICE_KINDS] = ["slices in halts", "slices in waits", "slices forced"];

/// What each way a slice ends is called, in the order the dump counts them.
const ENDING_NAMES: [&str; SLICE_ENDINGS] = [
    "slices ended idle",
    "slices stopped",
    "slices found it busy",
    "slices ended in failure",
];

/// The text of a run of bytes padded with zeroes.
fn text(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// A start method of the TPM2 table, by number and name.
fn method(word: u32) -> String {
    let name = match word {
        UNKNOWN => return "not read".to_owned(),
        2 => "started through acpi",
        7 => "command response buffer",
        8 => "command response buffer, then acpi",
        _ => "other",
    };
    format!("{word} ({name})")
}

/// A register's value.
fn register(value: u32) -> String {
    if value == UNKNOWN {
        "none".to_owned()
    } else {
        format!("{value:#010x}")
    }
}

/// A command code, with the name of the commonest commands.
fn command(code: u64) -> String {
    COMMANDS
        .iter()
        .find(|&&(named, _)| named == code)
        .map_or_else(
            || format!("{code:#x}"),
            |&(_, name)| format!("{code:#x} {name}"),
        )
}

/// A response code, with the name of the two every reader looks for.
fn response(code: u64) -> String {
    match code {
        0 => "0 success".to_owned(),
        0x101 => "0x101 failure".to_owned(),
        _ => format!("{code:#x}"),
    }
}

/// A span of ticks, in microseconds where the rate is known.
fn span(ticks: u64, hz: Option<u64>) -> String {
    match hz {
        Some(hz) => {
            let micros = u128::from(ticks) * 1_000_000 / u128::from(hz);
            format!("{micros} µs")
        }
        None => format!("{ticks} ticks"),
    }
}

/// A position held one past itself, or nobody.
fn position(held: u64) -> String {
    held.checked_sub(1).map_or_else(
        || "nobody".to_owned(),
        |position| format!("processor {position}"),
    )
}

/// The commands a TPM driver makes most, by code.
const COMMANDS: [(u64, &str); 16] = [
    (0x120, "EvictControl"),
    (0x129, "HierarchyChangeAuth"),
    (0x131, "CreatePrimary"),
    (0x143, "SelfTest"),
    (0x144, "Startup"),
    (0x145, "Shutdown"),
    (0x153, "Create"),
    (0x157, "Load"),
    (0x165, "FlushContext"),
    (0x173, "ReadPublic"),
    (0x176, "StartAuthSession"),
    (0x17A, "GetCapability"),
    (0x17B, "GetRandom"),
    (0x17C, "GetTestResult"),
    (0x17E, "PCR_Read"),
    (0x182, "PCR_Extend"),
];

#[cfg(test)]
mod tests {
    //! Whole reports for dumps with every section and with none, and the
    //! values named in them.

    use hypercall::{
        DumpHeader, EnclaveFlags, InterfaceFlags, Outcome, Stage, VtpmDump, VtpmPresent,
    };

    use super::{command, method, position, report, response, span, text};

    #[test]
    fn a_dump_with_every_section_present_renders() {
        let mut dump = VtpmDump::zeroed();
        dump.header = DumpHeader::new::<VtpmDump>(VtpmPresent::all(), 0, 0, 3, 4);
        dump.takeover.outcome = Outcome::Kept.word();
        dump.takeover.stage = Stage::Read.word();
        dump.takeover.error[..4].copy_from_slice(b"late");
        dump.enclave.flags = EnclaveFlags::all();
        dump.interface.flags = InterfaceFlags::all();
        dump.commands.started = 3;
        dump.commands.completed = 2;
        dump.commands.last_started = 10;
        dump.schedule.hz = 1_000_000;
        dump.schedule.duty = 1;
        report(&dump);
    }

    #[test]
    fn a_dump_with_nothing_in_it_renders_as_nothing_read() {
        let mut dump = VtpmDump::zeroed();
        dump.header = DumpHeader::new::<VtpmDump>(VtpmPresent::empty(), 0, 0, 3, 4);
        report(&dump);
    }

    #[test]
    fn values_are_named() {
        assert_eq!(text(b"late\0\0\0"), "late");
        assert_eq!(method(7), "7 (command response buffer)");
        assert_eq!(method(u32::MAX), "not read");
        assert_eq!(command(0x17A), "0x17a GetCapability");
        assert_eq!(command(0x999), "0x999");
        assert_eq!(response(0x101), "0x101 failure");
        assert_eq!(span(3_000, Some(1_000_000_000)), "3 µs");
        assert_eq!(span(3, None), "3 ticks");
        assert_eq!(position(0), "nobody");
        assert_eq!(position(2), "processor 1");
    }
}
