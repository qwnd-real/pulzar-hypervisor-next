//! The shell: a line is a command, and what the tool can do is a command.
//!
//! Run with a command on its command line it runs that one and returns, with
//! the exit status the command earned. Run with none it reads commands from its
//! standard input until the end of it or `quit`, prompting only when that is a
//! terminal, and a command that fails prints why and leaves the shell running.

use std::{
    io::{self, BufRead, IsTerminal, Write},
    process::ExitCode,
};

use anyhow::{Context, Result, anyhow, bail};
use hypercall::MemorySpace;

use crate::{
    NestedDump, dump_all, dump_machine, dump_mice, dump_nested, dump_tpm,
    guest::{self, Address},
    l1, read_nested,
};

/// What the shell remembers between commands.
#[derive(Debug)]
pub(crate) struct Session {
    /// The space physical addresses are in.
    pub(crate) space: MemorySpace,
    /// The page tables linear addresses are walked through, or zero for the
    /// caller's own.
    pub(crate) root: u64,
    /// The guest's control block, where the user named one.
    pub(crate) vmcb: Option<u64>,
}

impl Session {
    /// A session that reads the caller's own memory through the caller's own
    /// page tables.
    pub(crate) const fn new() -> Self {
        Self {
            space: MemorySpace::Own,
            root: 0,
            vmcb: None,
        }
    }
}

/// Why a command did not do what it was asked.
#[derive(Debug)]
pub(crate) enum Failure {
    /// A dump the hypervisor would not give, already reported, with the exit
    /// status it earns.
    Dump(u8),
    /// Anything else.
    Error(anyhow::Error),
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        Self::Error(error)
    }
}

/// What the shell does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    Continue,
    Quit,
}

/// How many bytes `read-gpa` and `read-gva` show when not told.
const DEFAULT_READ: u64 = 64;

/// What the shell answers `help` with.
const HELP: &str = "\
commands:
  dump [nested|machine|vtpm|xhci]   everything the hypervisor holds, or one part of it
  read-gpa <address> [length]       physical memory, in the current space
  read-gva <address> [length]       memory at a linear address, through the current root
  write-gpa <address> <hex bytes>   write physical memory
  write-gva <address> <hex bytes>   write at a linear address, whatever its pages allow
  translate <address>               the physical address of a linear one
  space [own|guest|host]            whose physical memory addresses are in
  root [address]                    the page tables linear addresses are walked through
                                    (0 is the caller's own)
  track | untrack                   start or stop following the kernel's address spaces
  l1 use <address>                  name the guest's control block for its guest
  l1 vmcb                           how the guest runs its guest
  l1 intercepts                     every exit the guest intercepts of its guest
  l1 msr <register>                 whether the guest intercepts reads and writes of a register
  l1 io <port>                      whether the guest intercepts a port
  help | quit
numbers are decimal, or hexadecimal with 0x.
the guest's own memory needs no more than a guest of the hypervisor; the others
need an image built with trusted-guest.";

/// Reads commands from standard input until it ends.
pub(crate) fn interactive() -> ExitCode {
    let mut session = Session::new();
    let input = io::stdin();
    let terminal = input.is_terminal();
    let mut lines = input.lock().lines();
    loop {
        if terminal {
            print!("pulzar> ");
            // A prompt that is not shown is a nuisance, not a failure.
            let _ = io::stdout().flush();
        }
        let Some(Ok(line)) = lines.next() else {
            break;
        };
        match execute(&mut session, &line) {
            Ok(Flow::Quit) => break,
            Ok(Flow::Continue) => {}
            Err(failure) => report(&failure),
        }
    }
    ExitCode::SUCCESS
}

/// Runs the one command the command line holds.
pub(crate) fn once(line: &str) -> ExitCode {
    match execute(&mut Session::new(), line) {
        Ok(_) => ExitCode::SUCCESS,
        Err(Failure::Dump(code)) => ExitCode::from(code),
        Err(failure) => {
            report(&failure);
            ExitCode::FAILURE
        }
    }
}

/// Says why a command failed, unless it already did.
fn report(failure: &Failure) {
    if let Failure::Error(error) = failure {
        eprintln!("debug-dump: {error:#}");
    }
}

/// Runs one command.
fn execute(session: &mut Session, line: &str) -> Result<Flow, Failure> {
    let mut words = line.split_whitespace();
    let Some(command) = words.next().filter(|word| !word.starts_with('#')) else {
        return Ok(Flow::Continue);
    };
    let arguments: Vec<&str> = words.collect();
    match command {
        "help" | "?" => println!("{HELP}"),
        "quit" | "exit" => return Ok(Flow::Quit),
        "dump" => dump(&arguments)?,
        "read-gpa" => read(session, &arguments, Kind::Physical)?,
        "read-gva" => read(session, &arguments, Kind::Linear)?,
        "write-gpa" => write(session, &arguments, Kind::Physical)?,
        "write-gva" => write(session, &arguments, Kind::Linear)?,
        "translate" => translate(session, &arguments)?,
        "space" => space(session, &arguments)?,
        "root" => root(session, &arguments)?,
        "track" => tracking(hypercall::ntos_track)?,
        "untrack" => tracking(hypercall::ntos_untrack)?,
        "l1" => level_one(session, &arguments)?,
        unknown => {
            return Err(anyhow!("`{unknown}` is not a command; `help` lists them").into());
        }
    }
    Ok(Flow::Continue)
}

/// Prints the dumps the hypervisor keeps: all of them, or the one named.
fn dump(arguments: &[&str]) -> Result<(), Failure> {
    let result = match arguments {
        [] | ["all"] => dump_all(),
        ["nested"] => dump_nested(),
        ["machine"] => dump_machine(),
        ["vtpm"] => dump_tpm(),
        ["xhci"] => dump_mice(),
        _ => return Err(anyhow!("dump takes nested, machine, vtpm or xhci").into()),
    };
    result.map_err(Failure::Dump)
}

/// Which kind of address a memory command names.
#[derive(Clone, Copy)]
enum Kind {
    Physical,
    Linear,
}

impl Kind {
    /// The address, in the session's terms.
    const fn in_session(self, session: &Session) -> Address {
        match self {
            Self::Physical => Address::Physical,
            Self::Linear => Address::Linear { root: session.root },
        }
    }
}

/// Shows memory as a dump.
fn read(session: &Session, arguments: &[&str], kind: Kind) -> Result<()> {
    let address = number(argument(arguments, 0, "an address")?)?;
    let length = arguments
        .get(1)
        .map(|word| number(word))
        .transpose()?
        .unwrap_or(DEFAULT_READ);
    let fetched = guest::fetch(session.space, kind.in_session(session), address, length)?;
    print!("{}", guest::hexdump(address, &fetched.bytes));
    if let Some(status) = fetched.stopped {
        println!(
            "stopped after {} of {length} bytes: {status}",
            fetched.bytes.len()
        );
    }
    Ok(())
}

/// Writes bytes.
fn write(session: &Session, arguments: &[&str], kind: Kind) -> Result<()> {
    let address = number(argument(arguments, 0, "an address")?)?;
    let bytes = bytes(&arguments[1..])?;
    guest::store(session.space, kind.in_session(session), address, &bytes)?;
    println!("wrote {} byte(s) at {address:#x}", bytes.len());
    Ok(())
}

/// Shows where a linear address is.
fn translate(session: &Session, arguments: &[&str]) -> Result<()> {
    let address = number(argument(arguments, 0, "an address")?)?;
    let (physical, contiguous) = guest::translate(session.space, session.root, address)?;
    println!("{address:#x} -> {physical:#x}, the same mapping for {contiguous:#x} byte(s)");
    Ok(())
}

/// Shows or sets whose physical memory addresses are in.
fn space(session: &mut Session, arguments: &[&str]) -> Result<()> {
    if let Some(&word) = arguments.first() {
        session.space = match word {
            "own" => MemorySpace::Own,
            "guest" => MemorySpace::Guest,
            "host" => MemorySpace::Host,
            _ => bail!("a space is own, guest or host"),
        };
    }
    println!("addresses are in {}", session.space.name());
    Ok(())
}

/// Shows or sets the page tables linear addresses are walked through.
fn root(session: &mut Session, arguments: &[&str]) -> Result<()> {
    if let Some(&word) = arguments.first() {
        session.root = number(word)?;
    }
    if session.root == 0 {
        println!("linear addresses are walked through the caller's own page tables");
    } else {
        println!("linear addresses are walked through {:#x}", session.root);
    }
    Ok(())
}

/// Starts or stops following the kernel's address spaces.
fn tracking(call: fn(&mut hypercall::NtosTracking) -> hypercall::Answer) -> Result<()> {
    use hypercall::{Answer, Dump, NtosTracking, Status};

    let mut result = NtosTracking::zeroed();
    match call(&mut result) {
        Answer::Status(Status::Ok) => {}
        Answer::Status(status) => bail!("the hypervisor refused: {status}"),
        Answer::Unknown(word) => bail!("something answered {word:#018x}, which is not a status"),
    }
    result
        .validate()
        .context("the hypervisor's answer is not one this build can read")?;
    match result.level() {
        Some(level) => println!("following the address spaces of {}", level.name()),
        None => println!("following no address spaces"),
    }
    Ok(())
}

/// What the guest's hypervisor does, read out of its memory.
fn level_one(session: &mut Session, arguments: &[&str]) -> Result<(), Failure> {
    let Some((&subcommand, rest)) = arguments.split_first() else {
        return Err(anyhow!("l1 takes use, vmcb, intercepts, msr or io").into());
    };
    if subcommand == "use" {
        session.vmcb = Some(number(argument(rest, 0, "an address")?)?);
        println!(
            "the guest's control block is at {:#x}",
            session.vmcb.unwrap_or(0)
        );
        return Ok(());
    }
    let nested: Box<NestedDump> = read_nested().map_err(Failure::Dump)?;
    let block = l1::block(session, &nested)?;
    match subcommand {
        "vmcb" => l1::show(&block)?,
        "intercepts" => l1::intercepts(&block)?,
        "msr" => l1::msr(&block, number_as(argument(rest, 0, "a register")?)?)?,
        "io" => l1::io(&block, number_as(argument(rest, 0, "a port")?)?)?,
        _ => return Err(anyhow!("l1 takes use, vmcb, intercepts, msr or io").into()),
    }
    Ok(())
}

/// The argument at `index`, or what the command needed and was not given.
fn argument<'a>(arguments: &[&'a str], index: usize, what: &str) -> Result<&'a str> {
    arguments
        .get(index)
        .copied()
        .with_context(|| format!("the command needs {what}"))
}

/// A number: decimal, or hexadecimal after `0x`, with `_` allowed between
/// digits.
fn number(word: &str) -> Result<u64> {
    let digits = word.replace('_', "");
    match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => digits.parse(),
    }
    .with_context(|| format!("`{word}` is not a number"))
}

/// A number that has to fit a narrower type.
fn number_as<T: TryFrom<u64>>(word: &str) -> Result<T> {
    T::try_from(number(word)?).map_err(|_| anyhow!("`{word}` is too large"))
}

/// Bytes written as pairs of hexadecimal digits, in any number of words.
fn bytes(words: &[&str]) -> Result<Vec<u8>> {
    let digits: String = words
        .iter()
        .map(|word| word.strip_prefix("0x").unwrap_or(word))
        .collect();
    if digits.is_empty() || !digits.len().is_multiple_of(2) || !digits.is_ascii() {
        bail!("bytes are pairs of hexadecimal digits");
    }
    (0..digits.len())
        .step_by(2)
        .map(|at| {
            u8::from_str_radix(&digits[at..at + 2], 16)
                .with_context(|| format!("`{}` is not a byte", &digits[at..at + 2]))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    //! How a line is understood.

    use super::{bytes, number};

    #[test]
    fn numbers_are_decimal_or_hexadecimal() {
        assert_eq!(number("4096").unwrap(), 4096);
        assert_eq!(number("0x1000").unwrap(), 0x1000);
        assert_eq!(number("0xC000_0080").unwrap(), 0xC000_0080);
        assert!(number("0x").is_err());
        assert!(number("banana").is_err());
    }

    #[test]
    fn bytes_are_pairs_of_digits_in_any_words() {
        assert_eq!(
            bytes(&["de", "ad", "be", "ef"]).unwrap(),
            [0xDE, 0xAD, 0xBE, 0xEF]
        );
        assert_eq!(bytes(&["deadbeef"]).unwrap(), [0xDE, 0xAD, 0xBE, 0xEF]);
        assert_eq!(bytes(&["0x01", "0x02"]).unwrap(), [1, 2]);
        assert!(bytes(&[]).is_err());
        assert!(bytes(&["abc"]).is_err());
        assert!(bytes(&["zz"]).is_err());
    }
}
