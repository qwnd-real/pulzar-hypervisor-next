//! Tells the pulzar hypervisor underneath where a Windows kernel keeps its
//! processes, and prints which process each address space it saw loaded
//! belongs to.
//!
//! The offsets are read out of the kernel's own symbols, because they change
//! with every build of it: the kernel's debug directory names its symbol file,
//! which is downloaded from a symbol server if it is not already cached, and
//! its type records say where each field is. The hypervisor is then told with
//! one hypercall. It follows the address spaces the guest loads only from
//! `track` until `untrack`: following them costs an exit for every switch of
//! address space, so it is asked for rather than implied.
//!
//! # What it needs to be run under
//!
//! The same as the other tools that call the hypervisor: a guest of it, or a
//! guest of that guest. Anywhere else the instruction the calls are made with
//! raises an invalid-opcode exception and the operating system ends this
//! process; `initialize --dry-run` only reads the symbols and calls nothing.
//!
//! `track` is made by whichever level this runs at, and that level's address
//! spaces are the ones followed.

mod identity;
mod layout;
mod types;

use std::{env, fs, path::PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use hypercall::{
    Answer, Dump, NtosDump, NtosLayout, NtosOutcome, NtosPresent, NtosSource, NtosTracking, Status,
};

use crate::identity::{Identity, MICROSOFT};

/// What the tool is told to do.
#[derive(Debug, Parser)]
#[command(about, version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Reads the kernel's symbols and tells the hypervisor where its structures
    /// are.
    Initialize(Initialize),
    /// Starts following the address spaces this machine's kernel loads.
    Track,
    /// Stops following them, so that the hypervisor intercepts no writes of
    /// `CR3`.
    Untrack,
    /// Prints what the hypervisor has learned of the kernel.
    Dump,
}

#[derive(Debug, Args)]
struct Initialize {
    /// The kernel to read the symbols of. Defaults to the one this machine
    /// runs.
    #[arg(long)]
    kernel: Option<PathBuf>,
    /// A symbol file to use instead of finding the one that goes with the
    /// kernel.
    #[arg(long, conflicts_with = "kernel")]
    pdb: Option<PathBuf>,
    /// The symbol server to download the symbol file from.
    #[arg(long, default_value = MICROSOFT)]
    symbol_server: String,
    /// Where downloaded symbol files are kept.
    #[arg(long)]
    cache: Option<PathBuf>,
    /// Print the offsets and stop, without calling the hypervisor.
    #[arg(long)]
    dry_run: bool,
}

fn main() -> std::process::ExitCode {
    let result = match Cli::parse().command {
        Command::Initialize(arguments) => initialize(&arguments),
        Command::Track => tracking("track", hypercall::ntos_track),
        Command::Untrack => tracking("untrack", hypercall::ntos_untrack),
        Command::Dump => dump(),
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ntos: {error:#}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Finds the layout and, unless told not to, hands it to the hypervisor.
fn initialize(arguments: &Initialize) -> Result<()> {
    let symbols = symbol_file(arguments)?;
    let layout = types::read_layout(&symbols)?;
    print_layout(&layout);
    if arguments.dry_run {
        return Ok(());
    }
    let mut result = NtosTracking::zeroed();
    served(
        "initialize",
        hypercall::ntos_initialize(&layout, &mut result),
    )?;
    report(&result)
}

/// Asks the hypervisor to start or stop following address spaces, through
/// `call`, and prints what it follows now.
fn tracking(name: &str, call: fn(&mut NtosTracking) -> Answer) -> Result<()> {
    let mut result = NtosTracking::zeroed();
    served(name, call(&mut result))?;
    report(&result)
}

/// Prints which level's address spaces the hypervisor follows, if any.
fn report(result: &NtosTracking) -> Result<()> {
    result
        .validate()
        .context("the hypervisor's answer is not one this build can read")?;
    match (result.level(), result.level) {
        (Some(level), _) => println!(
            "the hypervisor follows the address spaces of {}",
            level.name()
        ),
        (None, 0) => println!("the hypervisor follows no address spaces"),
        (None, word) => bail!("the hypervisor follows a level this build does not know: {word}"),
    }
    Ok(())
}

/// The symbol file to read the layout out of: the one named, or the one that
/// goes with the kernel, downloaded if it is not cached.
fn symbol_file(arguments: &Initialize) -> Result<PathBuf> {
    if let Some(symbols) = &arguments.pdb {
        return Ok(symbols.clone());
    }
    let kernel = arguments.kernel.clone().map_or_else(installed_kernel, Ok)?;
    let image =
        fs::read(&kernel).with_context(|| format!("{} could not be read", kernel.display()))?;
    let identity = Identity::of(&image)?;
    let cache = arguments
        .cache
        .clone()
        .map_or_else(identity::default_cache, Ok)?;
    identity::fetch(&identity, &arguments.symbol_server, &cache)
}

/// The kernel this machine runs.
fn installed_kernel() -> Result<PathBuf> {
    let root = env::var_os("SystemRoot").context(
        "SystemRoot is not set, so the installed kernel cannot be found; name one with --kernel",
    )?;
    Ok(PathBuf::from(root).join("System32").join("ntoskrnl.exe"))
}

/// Prints every offset of the layout.
fn print_layout(layout: &NtosLayout) {
    println!("kernel layout:");
    for (name, offset) in [
        ("_KPCR.Prcb", layout.kpcr_prcb),
        ("_KPRCB.CurrentThread", layout.kprcb_current_thread),
        ("_KTHREAD.ApcState.Process", layout.kthread_process),
        (
            "_EPROCESS.UniqueProcessId",
            layout.eprocess_unique_process_id,
        ),
        (
            "_EPROCESS.SectionBaseAddress",
            layout.eprocess_section_base_address,
        ),
    ] {
        println!("  {name:<30} {offset:#x}");
    }
}

/// Reads and prints what the hypervisor has learned.
fn dump() -> Result<()> {
    // Boxed rather than held on the stack, as every buffer the host is about
    // to write is.
    let mut dump = Box::new(NtosDump::zeroed());
    served("dump", hypercall::ntos_dump(&mut dump))?;
    dump.validate()
        .context("the hypervisor's answer is not one this build can read")?;
    let present = dump.header.present;
    if !present.contains(NtosPresent::STATE) {
        bail!("the hypervisor could not read its state");
    }
    let state = &dump.state;
    match hypercall::NtosLevel::from_word(state.level) {
        Some(level) => println!("following the address spaces of {}", level.name()),
        None => println!("following no address spaces"),
    }
    println!(
        "initialized {} time(s); {} process(es) held, {} forgotten for room",
        state.initializations, state.tracked, state.evicted
    );
    println!("looked at:");
    for (source, count) in NtosSource::ALL.into_iter().zip(state.observed) {
        println!("  {count:>12} {}", source.name());
    }
    println!("came of it:");
    for (outcome, count) in NtosOutcome::ALL.into_iter().zip(state.outcomes) {
        println!("  {count:>12} {}", outcome.name());
    }
    if present.contains(NtosPresent::PROCESSES) {
        let mut processes = dump.listed().to_vec();
        processes.sort_by_key(|process| process.id);
        println!(
            "{:>8} {:>14} {:>18} {:>18}  address spaces, newest first",
            "id", "loads", "image", "structure"
        );
        for process in processes {
            let spaces: Vec<String> = process
                .address_spaces
                .iter()
                .filter(|&&space| space != 0)
                .map(|space| format!("{space:#x}"))
                .collect();
            println!(
                "{:>8} {:>14} {:>#18x} {:>#18x}  {}",
                process.id,
                process.switches,
                process.base_address,
                process.object,
                spaces.join(" ")
            );
        }
    }
    Ok(())
}

/// Whether the call named by `name` was served, saying why not where it was
/// not.
fn served(name: &str, answer: Answer) -> Result<()> {
    match answer {
        Answer::Status(Status::Ok) => Ok(()),
        Answer::Status(status) => bail!("the hypervisor refused the {name} call: {status}"),
        Answer::Unknown(word) => bail!(
            "something intercepted the {name} call and answered {word:#018x}, which is not a \
             status this interface defines — this is probably not a pulzar guest"
        ),
    }
}
