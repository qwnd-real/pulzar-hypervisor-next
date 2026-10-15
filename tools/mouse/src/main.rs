//! Lists the USB mice the pulzar hypervisor underneath speaks for, and moves
//! them, clicks them and scrolls them.
//!
//! ```text
//! mouse [--mouse PLACE[.GENERATION]] [--raw] list
//! mouse [--mouse PLACE[.GENERATION]] [--raw] move DX DY
//! mouse [--mouse PLACE[.GENERATION]] [--raw] click|down|up [BUTTON]
//! mouse [--mouse PLACE[.GENERATION]] [--raw] wheel N | pan N
//! mouse [--mouse PLACE[.GENERATION]] [--raw] replay FILE
//! ```
//!
//! Without `--mouse` an event goes to every mouse that takes one. `--raw` says
//! the wheels' numbers are the mouse's own counts rather than detents.
//!
//! There is no driver and no privileged step: the hypervisor answers the
//! hypercall at any privilege level, so this is an ordinary process in the
//! guest.
//!
//! # What it needs to be run under
//!
//! A guest of this hypervisor, built with the xHCI layer. Anywhere else the
//! instruction the calls are made with raises an invalid-opcode exception and
//! the operating system ends this process: pulzar answers `CPUID` as though no
//! hypervisor were there, so there is nothing to ask first.
//!
//! # Exit status
//!
//! 0 if every event was queued. 1 if the hypervisor refused a call or some
//! event was not queued, 2 for a command line or script that is not valid, 3
//! for an answer that is not this interface's, and 4 for a hypervisor built
//! against another version of the interface.

use std::{env, fs, process::ExitCode, thread};

use hypercall::{
    Answer, Dump, InjectResult, InjectStatus, Mismatch, Status, XhciList, XhciPresent,
};
use mouse::{Action, Aim, blocks, describe, parse, tree};

/// The hypervisor would not serve the call, or an event was not queued.
const REFUSED: u8 = 1;

/// The command line or the script is not valid.
const USAGE: u8 = 2;

/// Something answered that is not this interface.
const FOREIGN: u8 = 3;

/// The hypervisor and this tool were built against different versions of the
/// interface.
const STALE: u8 = 4;

/// What the command line asked for.
struct Request {
    /// Which mice events are for.
    aim: Aim,
    /// Whether the wheels' numbers are counts.
    raw: bool,
    /// The command and its words.
    words: Vec<String>,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => ExitCode::from(code),
    }
}

/// Reads the command line and does what it says.
fn run() -> Result<(), u8> {
    let request = arguments()?;
    match request.words.first().map(String::as_str) {
        Some("list") if request.words.len() == 1 => list(),
        Some("replay") => match request.words.as_slice() {
            [_, file] => replay(&request, file),
            _ => usage("replay takes one file"),
        },
        Some(_) => match parse(&request.words.join(" ")) {
            Ok(Some(Action::Step(step))) => send(&step.events(request.aim, request.raw)),
            Ok(Some(Action::Wait(_))) => usage("wait is for scripts"),
            Ok(None) => usage("no command"),
            Err(error) => usage(&error.to_string()),
        },
        None => usage("no command"),
    }
}

/// The options and the command, from the command line.
fn arguments() -> Result<Request, u8> {
    let mut request = Request {
        aim: Aim::All,
        raw: false,
        words: Vec::new(),
    };
    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--raw" => request.raw = true,
            "--mouse" => {
                let Some(name) = arguments.next() else {
                    return usage("--mouse takes a mouse");
                };
                match Aim::parse(&name) {
                    Ok(aim) => request.aim = aim,
                    Err(error) => return usage(&error.to_string()),
                }
            }
            _ => {
                request.words.push(argument);
                request.words.extend(arguments.by_ref());
            }
        }
    }
    Ok(request)
}

/// Says what is wrong with the command line.
fn usage<T>(why: &str) -> Result<T, u8> {
    eprintln!("mouse: {why}");
    eprintln!(
        "usage: mouse [--mouse PLACE[.GENERATION]] [--raw] \
         list | move DX DY | click|down|up [BUTTON] | wheel N | pan N | replay FILE"
    );
    Err(USAGE)
}

/// Prints every mouse the hypervisor speaks for.
fn list() -> Result<(), u8> {
    let mut list = Box::new(XhciList::zeroed());
    let answer = hypercall::xhci_enumerate(&mut list);
    served("the list of mice", answer, &*list)?;
    if !list.header.present.contains(XhciPresent::LAYER) {
        eprintln!("mouse: this hypervisor was built without the xHCI layer");
        return Err(REFUSED);
    }
    if list.controllers().is_empty() {
        println!("no controllers taken over");
    }
    print!("{}", tree(&list));
    if list.mice().is_empty() {
        println!("no mice");
    }
    for mouse in list.mice() {
        println!("{}", describe(mouse));
    }
    Ok(())
}

/// Runs a script: its steps in order, and its pauses between them.
fn replay(request: &Request, file: &str) -> Result<(), u8> {
    let script = fs::read_to_string(file).map_err(|error| {
        eprintln!("mouse: cannot read {file}: {error}");
        USAGE
    })?;
    // Parsed whole before anything is sent, so a script with a mistake in its
    // last line does not move the mouse first.
    let mut actions = Vec::new();
    for (index, line) in script.lines().enumerate() {
        match parse(line) {
            Ok(action) => actions.extend(action),
            Err(error) => {
                eprintln!("mouse: {file}:{}: {error}", index + 1);
                return Err(USAGE);
            }
        }
    }
    let mut pending = Vec::new();
    let mut outcome = Ok(());
    for action in actions {
        match action {
            Action::Step(step) => pending.extend(step.events(request.aim, request.raw)),
            Action::Wait(pause) => {
                outcome = outcome.and(send(&std::mem::take(&mut pending)));
                thread::sleep(pause);
            }
        }
    }
    outcome.and(send(&pending))
}

/// Injects `events`, and says what became of any that was not queued.
fn send(events: &[hypercall::InjectEvent]) -> Result<(), u8> {
    let mut outcome = Ok(());
    let mut first = 0;
    for block in blocks(events) {
        let mut result = Box::new(InjectResult::zeroed());
        let answer = hypercall::xhci_inject(&block, &mut result);
        served("the injection", answer, &*result)?;
        if !result.header.present.contains(XhciPresent::LAYER) {
            eprintln!("mouse: this hypervisor was built without the xHCI layer");
            return Err(REFUSED);
        }
        for (index, status) in result.outcomes().enumerate() {
            match status {
                Some(InjectStatus::Queued) => {}
                Some(status) => {
                    eprintln!("mouse: event {}: {}", first + index + 1, status.name());
                    outcome = Err(REFUSED);
                }
                None => {
                    eprintln!(
                        "mouse: event {}: a status this build does not know",
                        first + index + 1
                    );
                    outcome = Err(REFUSED);
                }
            }
        }
        first += usize::try_from(block.count).unwrap_or(usize::MAX);
    }
    outcome
}

/// Whether `answer` is a served call with an answer this build reads in
/// `dump`, saying why not where it is not.
fn served(what: &str, answer: Answer, dump: &impl Dump) -> Result<(), u8> {
    match answer {
        Answer::Status(Status::Ok) => {}
        Answer::Status(Status::Version) => {
            eprintln!("mouse: the hypervisor does not implement this version of the interface");
            return Err(STALE);
        }
        Answer::Status(status) => {
            eprintln!("mouse: the hypervisor refused {what}: {status}");
            return Err(REFUSED);
        }
        Answer::Unknown(word) => {
            eprintln!("mouse: {what} was answered with {word:#x}, which is not this interface's");
            return Err(FOREIGN);
        }
    }
    dump.validate().map_err(|mismatch| {
        eprintln!("mouse: the answer to {what} is not readable: {mismatch}");
        match mismatch {
            Mismatch::Version { .. } => STALE,
            Mismatch::Magic { .. } | Mismatch::Size { .. } => FOREIGN,
        }
    })
}

#[cfg(test)]
mod tests {
    //! The one decision the program makes beyond its library: what an answer
    //! means for the exit status.

    use hypercall::{Answer, DumpHeader, InjectResult, Status, XhciPresent};

    use super::{FOREIGN, REFUSED, STALE, served};

    #[test]
    fn an_answer_is_read_only_if_it_was_served_and_is_this_interfaces() {
        let mut result = InjectResult::zeroed();
        assert_eq!(
            served("x", Answer::Status(Status::Version), &result),
            Err(STALE)
        );
        assert_eq!(
            served("x", Answer::Status(Status::TooSmall), &result),
            Err(REFUSED)
        );
        assert_eq!(served("x", Answer::Unknown(77), &result), Err(FOREIGN));
        assert_eq!(
            served("x", Answer::Status(Status::Ok), &result),
            Err(FOREIGN),
            "nothing was written"
        );
        result.header = DumpHeader::new::<InjectResult>(XhciPresent::LAYER, 0, 0, 3, 1);
        assert_eq!(served("x", Answer::Status(Status::Ok), &result), Ok(()));
        result.header.version += 1;
        assert_eq!(served("x", Answer::Status(Status::Ok), &result), Err(STALE));
    }
}
