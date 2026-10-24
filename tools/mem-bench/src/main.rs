//! Measures how fast the pulzar hypervisor underneath moves guest memory to a
//! tool.
//!
//! It allocates a region, fills it with a pattern, and asks the hypervisor
//! where each page of it is (`TRANSLATE_GVA`). Then it reads the region back
//! `--read-size` bytes at a time (a page by default) into a buffer of its own,
//! by physical address (`READ_GPA`) and, for comparison, by linear address
//! (`READ_GVA`), timing every call, and checks that what came back is what it
//! wrote. An empty call is timed first: it is the cost of the exit alone, which
//! everything else pays and nothing can be below.
//!
//! # Which memory
//!
//! `--space` says whose physical memory the addresses are in: `host` (also
//! `l0`) is the machine's, with no tables in between, and the fastest;
//! `guest` (`l1`) is the guest's, which is what a guest's guest's hypervisor
//! addresses its structures by; `own` (`l2`) is the caller's own. The first two
//! need a hypervisor built with trusted-guest unless the caller is the guest
//! itself, for which `guest` is `own`. The page tables are walked in the same
//! space, so for `host` the tool's page table root is read as the physical
//! address it is, which is the machine's only where the tool runs in the guest
//! and the guest is identity mapped.
//!
//! # What the numbers are
//!
//! Latencies are per call, from the processor's cycle counter, which is
//! calibrated against the clock at the start; the cycle counter's own cost is
//! in them, a few tens of cycles. Rates are bytes over the wall time of the
//! whole phase, which pays for the loop as well; checking what was read is
//! outside the timed window of each call but inside the phase's wall time.
//! Physical addresses are taken once and used for every pass: a page the
//! operating system moves between the translation and the read shows up as a
//! mismatch.
//!
//! # What it needs to be run under
//!
//! A guest of the hypervisor, or a guest of that guest. Anywhere else the
//! instruction the calls are made with raises an invalid-opcode exception and
//! the operating system ends this process.

mod stats;

use std::{
    arch::x86_64::_rdtsc,
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, bail, ensure};
use clap::{Parser, ValueEnum};
use hypercall::{Answer, MemorySpace, Status};

use crate::stats::{Clock, Latency, float, gibibytes_per_second, gigabytes_per_second};

/// The size of a page, and the most one read may move.
const PAGE: usize = 4096;

/// How long the cycle counter is watched to find its rate.
const CALIBRATION: Duration = Duration::from_millis(100);

/// The memory the addresses are in.
#[derive(Clone, Copy, Debug, ValueEnum)]
enum Space {
    /// The machine's own, with no tables in between.
    #[value(alias = "l0")]
    Host,
    /// The guest's.
    #[value(alias = "l1")]
    Guest,
    /// The caller's own.
    #[value(alias = "l2")]
    Own,
}

impl Space {
    const fn wire(self) -> MemorySpace {
        match self {
            Self::Host => MemorySpace::Host,
            Self::Guest => MemorySpace::Guest,
            Self::Own => MemorySpace::Own,
        }
    }
}

/// The order the pages are visited in.
#[derive(Clone, Copy, Debug, ValueEnum)]
enum Order {
    Sequential,
    Random,
}

#[derive(Debug, Parser)]
#[command(about, version)]
struct Cli {
    /// Whose physical memory the addresses are in.
    #[arg(long, value_enum, default_value = "host")]
    space: Space,
    /// How big the region is, in mebibytes.
    #[arg(long, default_value_t = 16)]
    size: usize,
    /// How many bytes each read moves, in one call: at most one page.
    #[arg(long, default_value_t = PAGE)]
    read_size: usize,
    /// How many timed passes over the region each phase makes.
    #[arg(long, default_value_t = 8)]
    passes: usize,
    /// How many passes are made before the timed ones, for a phase to settle.
    #[arg(long, default_value_t = 1)]
    warmup: usize,
    /// How many empty calls are timed for the cost of the exit alone.
    #[arg(long, default_value_t = 50_000)]
    empty: usize,
    /// The order pages are visited in.
    #[arg(long, value_enum, default_value = "sequential")]
    order: Order,
    /// The page tables addresses are walked through, as `CR3` holds them, or
    /// zero for the caller's own.
    #[arg(long, default_value_t = 0)]
    root: u64,
    /// Leave out the reads by linear address.
    #[arg(long)]
    no_gva: bool,
    /// Do not check what was read against what was written.
    #[arg(long)]
    no_verify: bool,
}

/// A page, aligned as one.
#[derive(Clone)]
#[repr(align(4096))]
struct Page([u8; PAGE]);

fn main() -> ExitCode {
    match run(&Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mem-bench: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> Result<()> {
    ensure!(
        cli.size > 0 && cli.passes > 0,
        "the region and the passes must not be empty"
    );
    ensure!(
        (1..=PAGE).contains(&cli.read_size),
        "the read size must be between 1 and {PAGE} bytes, a page"
    );
    let pages = cli.size * (1 << 20) / PAGE;
    let clock = calibrate();
    let mut region = vec![Page([0; PAGE]); pages];
    for (index, page) in region.iter_mut().enumerate() {
        fill(index, &mut page.0);
    }
    println!("mem-bench");
    println!(
        "  region          {} MiB, {pages} pages, at {:#x}",
        cli.size,
        region.as_ptr() as u64
    );
    println!("  addresses in    {}", cli.space.wire().name());
    println!(
        "  page tables     {}",
        if cli.root == 0 {
            "the caller's own".to_owned()
        } else {
            format!("{:#x}", cli.root)
        }
    );
    println!(
        "  passes          {} timed after {} warm-up",
        cli.passes, cli.warmup
    );
    println!("  read size       {} bytes a call", cli.read_size);
    println!("  cycle counter   {:.3} GHz", clock.0);

    let bench = Bench {
        space: cli.space.wire(),
        root: cli.root,
        clock,
        verify: !cli.no_verify,
        read: cli.read_size,
    };
    let order = visit(pages, cli.order);

    bench.empty(cli.empty)?;
    let (physical, contiguous) = bench.translate(&region, &order, cli.warmup, cli.passes)?;
    summarize_runs(&physical, &contiguous, &order);
    bench.reads(
        "READ_GPA",
        &region,
        &order,
        cli.warmup,
        cli.passes,
        Reader::Physical(&physical),
    )?;
    if !cli.no_gva {
        bench.reads(
            "READ_GVA",
            &region,
            &order,
            cli.warmup,
            cli.passes,
            Reader::Linear,
        )?;
    }
    Ok(())
}

/// What a phase measures, and how.
struct Bench {
    space: MemorySpace,
    root: u64,
    clock: Clock,
    verify: bool,
    /// How many bytes each read asks for, at most a page.
    read: usize,
}

/// How a read finds its bytes.
#[derive(Clone, Copy)]
enum Reader<'a> {
    /// By the physical address, from the translation of each page.
    Physical(&'a [u64]),
    /// By the linear address.
    Linear,
}

impl Bench {
    /// Times calls that move nothing: the exit and the hypervisor's decoding
    /// of the call, and no memory.
    fn empty(&self, calls: usize) -> Result<()> {
        let mut samples = Vec::with_capacity(calls);
        let started = Instant::now();
        for _ in 0..calls {
            let before = tsc();
            let moved = hypercall::read_gpa(self.space, 0, &mut []);
            let after = tsc();
            served(moved.answer)?;
            samples.push(after - before);
        }
        let elapsed = started.elapsed();
        println!("\nempty call (the exit alone)");
        self.latency(&mut samples);
        println!(
            "  rate            {:.0} calls/s",
            float(calls as u64) / elapsed.as_secs_f64()
        );
        Ok(())
    }

    /// Finds where every page is, and how far each mapping goes on.
    fn translate(
        &self,
        region: &[Page],
        order: &[usize],
        warmup: usize,
        passes: usize,
    ) -> Result<(Vec<u64>, Vec<u64>)> {
        let mut physical = vec![0; region.len()];
        let mut contiguous = vec![0; region.len()];
        let mut samples = Vec::with_capacity(order.len() * passes);
        let mut moved_pages = 0;
        let mut started = Instant::now();
        for pass in 0..warmup + passes {
            if pass == warmup {
                started = Instant::now();
            }
            for &index in order {
                let address = region[index].0.as_ptr() as u64;
                let before = tsc();
                let translated = hypercall::translate_gva(self.space, self.root, address);
                let after = tsc();
                served(translated.answer)?;
                if pass >= warmup {
                    samples.push(after - before);
                }
                if pass > 0 && physical[index] != translated.address {
                    moved_pages += 1;
                }
                physical[index] = translated.address;
                contiguous[index] = translated.contiguous;
            }
        }
        let elapsed = started.elapsed();
        println!("\nTRANSLATE_GVA, one page at a time");
        self.latency(&mut samples);
        println!(
            "  rate            {:.0} translations/s",
            float(samples.len() as u64) / elapsed.as_secs_f64()
        );
        if moved_pages != 0 {
            println!(
                "  warning         {moved_pages} translation(s) differed between passes: the operating system moved pages"
            );
        }
        Ok((physical, contiguous))
    }

    /// Reads the region in chunks of [`Bench::read`] bytes, `passes` times.
    fn reads(
        &self,
        name: &str,
        region: &[Page],
        order: &[usize],
        warmup: usize,
        passes: usize,
        reader: Reader<'_>,
    ) -> Result<()> {
        let mut buffer = vec![0; self.read];
        let chunks = PAGE.div_ceil(self.read);
        let mut samples = Vec::with_capacity(order.len() * chunks * passes);
        let mut bytes = 0_u64;
        let mut mismatches = 0_u64;
        let mut started = Instant::now();
        for pass in 0..warmup + passes {
            if pass == warmup {
                started = Instant::now();
            }
            for &index in order {
                for (chunk, expected) in region[index].0.chunks(self.read).enumerate() {
                    let offset = chunk * self.read;
                    let before = tsc();
                    let moved = match reader {
                        Reader::Physical(physical) => hypercall::read_gpa(
                            self.space,
                            physical[index] + offset as u64,
                            &mut buffer[..expected.len()],
                        ),
                        Reader::Linear => hypercall::read_gva(
                            self.space,
                            self.root,
                            region[index].0.as_ptr() as u64 + offset as u64,
                            &mut buffer[..expected.len()],
                        ),
                    };
                    let after = tsc();
                    served(moved.answer)?;
                    ensure!(
                        moved.bytes == expected.len() as u64,
                        "{name} moved {} of {} bytes at offset {offset} of page {index}",
                        moved.bytes,
                        expected.len()
                    );
                    if pass >= warmup {
                        samples.push(after - before);
                        bytes += moved.bytes;
                    }
                    if self.verify && &buffer[..expected.len()] != expected {
                        mismatches += 1;
                    }
                }
            }
        }
        let elapsed = started.elapsed();
        let calls = samples.len();
        println!("\n{name}, {} bytes a call", self.read);
        self.latency(&mut samples);
        println!(
            "  moved           {} MiB in {:.3} ms",
            bytes >> 20,
            elapsed.as_secs_f64() * 1e3
        );
        println!(
            "  rate            {:.3} GB/s ({:.3} GiB/s), {:.0} calls/s",
            gigabytes_per_second(bytes, elapsed),
            gibibytes_per_second(bytes, elapsed),
            float(calls as u64) / elapsed.as_secs_f64()
        );
        if self.verify {
            println!(
                "  checked         {}",
                if mismatches == 0 {
                    "every byte read back as it was written".to_owned()
                } else {
                    format!("{mismatches} read(s) came back different from what was written")
                }
            );
        }
        Ok(())
    }

    /// Prints a run of per-call cycle counts as latencies.
    fn latency(&self, samples: &mut [u64]) {
        let Some(latency) = Latency::of(samples) else {
            return;
        };
        let line = |name: &str, cycles: f64| {
            println!(
                "  {name:<15} {:>10.1} ns {:>12.0} cycles",
                self.clock.nanos(cycles),
                cycles
            );
        };
        println!("  calls           {}", latency.calls);
        line("min", float(latency.min));
        line("mean", latency.mean);
        line("median", float(latency.p50));
        line("p90", float(latency.p90));
        line("p99", float(latency.p99));
        line("p99.9", float(latency.p999));
        line("max", float(latency.max));
        line("std deviation", latency.deviation);
    }
}

/// Says how many translations a physically contiguous mapping would have
/// saved: the runs the pages fall into, in the order they were visited in.
fn summarize_runs(physical: &[u64], contiguous: &[u64], order: &[usize]) {
    let mut sorted: Vec<usize> = order.to_vec();
    sorted.sort_unstable();
    let runs = 1 + sorted
        .windows(2)
        .filter(|pair| physical[pair[1]] != physical[pair[0]] + PAGE as u64)
        .count();
    let largest = contiguous.iter().copied().max().unwrap_or(0);
    println!(
        "  layout          {} page(s) in {runs} physically contiguous run(s); the widest mapping is {} KiB",
        physical.len(),
        largest >> 10
    );
}

/// The page order for a pass.
fn visit(pages: usize, order: Order) -> Vec<usize> {
    let mut visit: Vec<usize> = (0..pages).collect();
    if matches!(order, Order::Random) {
        // A fixed seed, so two runs touch the same pages in the same order.
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        for at in (1..pages).rev() {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            visit.swap(at, usize::try_from(state % (at as u64 + 1)).unwrap_or(0));
        }
    }
    visit
}

/// What page `index` holds, which no other page does.
fn fill(index: usize, page: &mut [u8; PAGE]) {
    for (offset, byte) in page.iter_mut().enumerate() {
        *byte = (index.wrapping_mul(131) ^ offset.wrapping_mul(7) ^ (offset >> 8)).to_le_bytes()[0];
    }
}

/// The cycle counter's rate, found by watching it against the clock.
fn calibrate() -> Clock {
    let (started, before) = (Instant::now(), tsc());
    thread::sleep(CALIBRATION);
    let (elapsed, after) = (started.elapsed(), tsc());
    Clock(float(after - before) / float(u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX)))
}

/// The processor's cycle counter.
fn tsc() -> u64 {
    // SAFETY: the instruction reads a counter and touches no memory; it is
    // available on every processor this tool can run on.
    unsafe { _rdtsc() }
}

/// Whether a call was served, saying why not where it was not.
fn served(answer: Answer) -> Result<()> {
    match answer {
        Answer::Status(Status::Ok) => Ok(()),
        Answer::Status(Status::Denied) => bail!(
            "the hypervisor will not reach that memory: its image is not built with trusted-guest \
             (try --space own)"
        ),
        Answer::Status(status) => bail!("the hypervisor refused the call: {status}"),
        Answer::Unknown(word) => bail!(
            "something intercepted the call and answered {word:#018x}, which is not a status this \
             interface defines — this is probably not a pulzar guest"
        ),
    }
}
