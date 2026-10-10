---

## 5. Regression checks for the non-nested path (every phase)

### 5.1 What is run

| Id | Check | Configuration | Pass rule |
|---|---|---|---|
| REG-1 | `cargo build`, `cargo clippy --all-targets`, `cargo fmt --all -- --check` | default build and `--features hv-core/nested` | zero warnings, no diff (AGENTS.md §9) |
| REG-2 | disassembly of the release image (`cargo xtask disasm`, §7.1, wrapping `analysis/scratch/fn.py`, `annotate.py`, `compare.py`) | `NESTED = false` and `true` | the world switch differs from the baseline dump exactly by the sequence of `hot-path.md` §2: `push rax` and `push qword ptr [rcx + VMRUN]` after `push rcx`, `pop rax` between `vmload` and `vmrun`, `pop rax` between `vmrun` and `vmsave` — four instructions (see the last section about the count); the exit callback in `Exits::run` gains at most one load, one compare and one predictable branch before `call Exits::exit`, and `Exits::enter` the same; nothing else in (a)–(e) of `hot-path.md` §1 changed |
| REG-3 | probe suite `off` (§5.3) | `NESTED = false` | all PASS |
| REG-4 | QEMU boots: `cargo xtask run --os linux` and `--os windows` | `NESTED = false`, then `NESTED = true` with no L1 hypervisor | Linux reaches its login prompt on the serial console, Windows its desktop; pulzar's log free of `error`/`warn` beyond the pre-phase baseline's |
| REG-5 | exits per second and per-code `MEASURE_EXITS` means under QEMU with a fixed workload (Linux guest: `stress-ng --cpu 1 --timer 1 --timer-freq 1000 -t 60`; the probe's `regress` suite) | both | exits/s within ± 10 % and per-code means within + 10 % of the baseline (QEMU timing is only a sanity check) |
| REG-6 | the probe's `regress` suite on RM-1 (bare metal): L1 loops of `cpuid` (72h), `rdmsr` TSC_ADJUST (7Ch, `INTERCEPTED_MSRS`), `wrmsr` x2APIC TPR (7Ch, vlapic), `hlt` woken by a self-IPI (78h + INTR), `PULZ` `APIC_DUMP` (81h); L1-side round trip with `measure-exits` off, and the `L1(code)` windows with it on; §4.1 method | `NESTED = false`; `NESTED = true` at L1 (configuration C2 of §4.4) | median ≤ baseline + max(5 cycles, 1 %) per code; for `cpuid` the stricter B7 rule (≤ + 5 cycles) |
| REG-7 | bare-metal boot and CPU benchmark: MB-4 and MB-5 in configurations C1 and C2 (Hyper-V off) | both | medians within ± 2 % (boot) and ± 1 % (CPU) of the baseline, and within the run-to-run spread |
| REG-8 | all host unit tests of every crate (§6.1) | — | all pass |

### 5.2 Baselines

- **`phase-0-pre`**: the commit before phase 0 **plus task 0.10 alone**
  (`MEASURE_EXITS` must exist to measure a baseline, so 0.10 lands and is
  measured before 0.4 changes the switch — see the last section). Contains the
  REG-2 disassembly dump, REG-5/REG-6/REG-7 numbers, the `off`-suite results
  and the pulzar log of the REG-4 boots.
- **`phase-N-end`** at the close of every phase. Each phase compares against
  `phase-0-pre` (S4, B7) and against the previous `phase-N-end` (creeping
  regressions: no REG-6 median worse by more than 1 % phase over phase).

### 5.3 Suite `off` — the nested-off personality (probe, `NESTED = false`)

| Id | Ph | Kind | Stimulus | Expected |
|---|---|---|---|---|
| OFF-01 | 0 | P | `cpuid` Fn8000_0001, Fn8000_000A | ECX[2] = 1; Fn8000_000A equal to the host record (passed through, `architecture.md` §3); SKINIT as the host has it (unchanged unless OQ-6 is adopted for all configurations) |
| OFF-02 | 0 | P | `rdmsr` VM_CR; `wrmsr` VM_CR | SVMDIS = 1, LOCK = 1 (`crates/exits/src/msr.rs:384`); write outcome identical to `phase-0-pre` |
| OFF-03 | 0 | P | `rdmsr` EFER; `wrmsr` EFER with SVME | SVME reads 0; write outcome identical to `phase-0-pre` |
| OFF-04 | 0 | P | VMRUN, VMLOAD, VMSAVE, STGI, CLGI, INVLPGA, SKINIT | `#UD` each (`crates/exits/src/hidden_svm.rs:14`) |
| OFF-05 | 0 | A | = SURF-HSAVE-01 | virtual VM_HSAVE_PA with the `#GP` rules; the physical register untouched (task 0.1, S1) |
| OFF-06 | 0 | P | `PULZ` `APIC_DUMP` | answered as today |

---

## 6. Host unit tests

### 6.1 How to run them on the Windows host

Unit tests run natively on `x86_64-pc-windows-msvc` with the workaround for
the LLVM Windows-unwind failure of `docs/instruction-memory-resolution.md`:
LLVM on `PATH`, `CC=clang`, `AR=llvm-ar`, `CFLAGS=-fno-lto`, and
`-Clinker-plugin-lto -Clinker=<sysroot>\lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe`.
The local script `tmp/verify.ps1` (ignored by git) already runs the gates and
then the tests with exactly that environment:

```powershell
pwsh -File tmp/verify.ps1 -Label nested-p2 -Packages svm,vcpu,memory,npt,partition,inject,vlapic,emulate,nested,exits,config,hypercall
```

The same from Git Bash (for scripts and CI on WH-1):

```sh
export PATH="/c/Program Files/LLVM/bin:$PATH" LIBCLANG_PATH="C:\\Program Files\\LLVM\\bin" CC=clang AR=llvm-ar CFLAGS=-fno-lto
SYSROOT="$(rustc --print sysroot)"
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-Clinker-plugin-lto -Clinker=$SYSROOT\\lib\\rustlib\\x86_64-pc-windows-msvc\\bin\\rust-lld.exe"
cargo test --target x86_64-pc-windows-msvc -p svm -p vcpu -p memory -p npt -p partition -p inject -p vlapic -p emulate -p nested -p exits -p config -p hypercall
```

Conventions (as the existing tests): `#[cfg(test)] mod tests` at the end of the
module (`crates/vcpu/src/invalid.rs:631`) or a `tests.rs` beside `mod.rs`
(`crates/memory/src/walk/tests.rs`), `extern crate std;` inside the test module
of a `no_std` crate, synthetic memory from `alloc_zeroed` standing in for the
chunk and a `DirectMap` pointed at it (`crates/npt/src/lib.rs:1345` tests),
host threads standing in for processors. No test needs privileged state; every
architectural value in a test is a literal from the anchor (not recomputed by
the code under test).

### 6.2 Per crate and module

| Crate / module | Tests | What they prove |
|---|---|---|
| `svm` | UT-SVM-1 `InterceptBitmap` concatenation of the six words; UT-SVM-2 `ExitCode::index()` = (code >> 6, 1 << (code & 63)) for every code < C0h and `None` for 400h–407h, F000_0000h and the negative codes, plus the compile-time assertion "exit code = intercept bit" for every named code; UT-SVM-3 `TlbControl::from_raw` for all 256 values (reserved → `FlushAll`); UT-SVM-4 `VmcbView` reads every field of a buffer once; UT-SVM-5 `copy_vmload_set` copies exactly the 12 items (every other byte of both pages unchanged); UT-SVM-6 `NestedPageFault` builder bit positions (P, RW, US, RSV, ID, 32, 33; 37 = 0); UT-SVM-7 the `CleanBits` membership table of every Fig. 15-4 field | DEC-05's key fact, A-26, DEC-04, `nested-npt.md` §7.1, DEC-09 |
| `vcpu` | UT-VCPU-1 `create_auxiliary` returns a zeroed block, clean 0; UT-VCPU-2 `select`/`selected`, `control()`/`save()` follow the selection, `primary_*` always VMCB01; UT-VCPU-3 per-block `Entry` (clean, TLB command) independent; UT-VCPU-4 `flush()` publishes 01h on whichever block enters next once an auxiliary exists, `flush_block` only on that block; UT-VCPU-5 `soil_block`; UT-VCPU-6 `vmload_set()`, `tsc_offset()`, `guest_timestamp()` read VMCB01 with an auxiliary selected; UT-VCPU-7 `Block.vmrun_target` inside the second cache line (const assert) and `run` passes the selected block's address; UT-VCPU-8 `invalid::check` with `Limits`: every new `Invalid` variant (CR3/CR4/EFER bits by mode and CPUID view, CET/SSP, PAE PDPEs, EVENTINJ mode rules, vNMI without the NMI intercept, ASID ≥ limit) positive and negative, and `Limits::host()` reproduces today's results for the existing vectors | DEC-06, DEC-08, I-4, I-5, `modules.md` §2, task 0.5–0.7 |
| `memory` | UT-MEM-1 `walk_nested` translation for `Legacy2` (4 KiB, 4 MiB with PSE), `Pae3` (4 KiB, 2 MiB), `Long4` (4 KiB, 2 MiB, 1 GiB), `Long5`; UT-MEM-2 the nested policy: every access user, walk-writes need W, NX only with `nxe`, CR0.WP ignored, reserved bits by `physical_bits`; UT-MEM-3 A on every chain entry and D on the leaf for writes and walk-writes, set atomically, restart when a host thread changes the entry between read and update; UT-MEM-4 `visit` reports each table page in order; UT-MEM-5 `Composed` reads/writes through a synthetic L1 NPT, zero-frame pages read 0; UT-MEM-6 the existing `Linear` tests pass with `Physical` and with an identity `Composed` | E2, E4, E9, DEC-26, task 3.4/3.4b |
| `npt` | UT-NPT-1 leaf memory-type encoding (PAT bit 12 for large leaves, bit 7 for 4 KiB; PCD, PWT) and partition leaves byte-identical to today (golden values); UT-NPT-2 `Protection::WriteTracked` splits and `Outcome::Tracked` for writes only; UT-NPT-3 `track` returns no `Change`, `untrack` a loosening; UT-NPT-4 the `on_tightened` hook runs inside `barrier`; UT-NPT-5 `Composer::root` find/create/refcount/LRU (32 live, 16 warm), `release`; UT-NPT-6 `install` registers intermediate tables with the tracker before they are reachable; UT-NPT-7 the generation protocol: two host threads, fill versus `written` on the same page, 10⁶ iterations, never a surviving entry derived from a stale generation (`nested-npt.md` §6.4); UT-NPT-8 `written` zaps exactly the overlapped indices and retires orphans; UT-NPT-9 `resync` visits exactly the derived entries; UT-NPT-10 `pending`/`settle_pending`, threshold 64, promotion to Tracked; UT-NPT-11 `zap_root`; UT-NPT-12 `reclaim`: retired frames reused only after the barrier (I-9), triggers at 12.5 % free and 256 retired; UT-NPT-13 reserve ≥ 4 frames guarantees progress with an empty pool; UT-NPT-14 tracker capacity and overflow list; UT-NPT-15 `track_page`/`generation` for MSRPM pages | DEC-07, I-3, I-9, `nested-npt.md` §4–§8, R-3 |
| `partition` | UT-PART-1 `Asids::take_block` contiguous, BASE = partition ASID + 1, N = min(host NASID − 2, 32 767); UT-PART-2 `region` answers used for VMCB12/IOPM/MSRPM/VMLOAD operands (RAM, chunk, interposed, sunk, nothing); UT-PART-3 `with_composed_memory` | DEC-08, NE-5, SEC-1 |
| `inject` | UT-INJ-1 `window_open`/`interrupts_unmasked` with the GIF term (V_GIF with VGIF_EN, else the software GIF); UT-INJ-2 NMI injection gated on GIF; the STGI intercept set while an NMI is owed at GIF = 0 without vNMI and cleared after delivery; UT-INJ-3 `raise_debug_trap`; UT-INJ-4 `combine_exceptions` table (benign/contributory/`#PF` → `#DF` → shutdown) through its new public API; UT-INJ-5 with an auxiliary block selected every read is VMCB01's | DEC-12, §7.2, A19, F12 |
| `vlapic` | UT-VLAPIC-1 `pending_hint()` is never false when `nominate()` would nominate — property test over 10⁵ random IRR/ISR/TPR/NMI/INIT states, and ordered after `set_away(true)` | task 6.3, `modules.md` §8 |
| `emulate` | UT-EMU-1 `next_rip` over `Composed`; UT-EMU-2 `Mmio::dispatch` over `Composed` (phase 5); UT-EMU-3 the tracked-page device kind: `lock cmpxchg`, `xchg`, `lock or/and/add`, `cmpxchg16b`, plain `mov` of 1/2/4/8/16 bytes performed on the backing page with the exact architectural result (flags, RAX/RDX:RAX), and the written byte range reported; UT-EMU-4 `address_size` for VMRUN/VMLOAD/VMSAVE/INVLPGA in 16/32/64-bit code with and without 67h | R-3, gotcha 17, task 3.4b, 5.1 |
| `nested::route` | UT-NST-ROUTE-1 the §A compile-time properties (`L0_OWNED ∩ CONDITIONAL = 0`, `CONDITIONAL ⊆ ACCEPTED`, `L0_REQUIRED_02 ⊆ ACCEPTED`, `STRIP_02 ⊆ L0_OWNED`, `L0_REQUIRED_02 ∖ (CONDITIONAL ∪ L0_OWNED)` = {72h, 7Fh, 80h}); UT-NST-ROUTE-2 for every one of the 181 rows of `exit-routing.md`, `route()` on a `Route` built from VMCB12 words all-zero, all-ones and 10⁴ random, with V_INTR_MASKING 0/1 and the VGIF/VMSAVE-virt flags: Reflect exactly for "iff 12" rows with 12's bit, Decide for `CONDITIONAL` (+ 08h/18h when V_INTR_MASKING = 0), Handle for `L0_OWNED` and the unintercepted `L0_REQUIRED_02` codes, Decide(chain) for ≥ C0h and negatives; UT-NST-ROUTE-3 the compare chain: 400h → NPF, −1 → VMCB02-invalid, every other code (401h–404h, 406h, 407h, F000_0000h, −2, −3, −4 and 10⁴ random values) → unexpected/stop; UT-NST-ROUTE-4 the VMCB02 intercept-word formula of §A | DEC-05, I-2, SEC-2, every `exit-routing.md` row |
| `nested::advertise` | UT-NST-ADV-1 CPUID answers for host feature sets of Zen 2/3/4/5, a KVM-like subset and `fallbacks`, for every phase: EDX = host ∩ `ADVERTISABLE`, EBX = N, ECX = 0, SKINIT cleared, Fn8000_001F SEV bits 0 | DEC-14, §3.1 |
| `nested::virtual_svm` | UT-NST-VSVM-1 the MSR rule table of §3.2 (EFER.SVME with SVMDIS, LMA change, EnhancedTlbi; VM_CR bits, LOCK, SVMDIS with SVME; VM_HSAVE_PA alignment, width, zero; SVM_KEY; reset) | §3.2, gotcha 42, S3 |
| `nested::asid` | UT-NST-ASID-1 a → BASE + a − 1 for [1, N); INVLPGA a = 0 → partition ASID, a ≥ N → no-op; TLB_CONTROL map incl. reserved → 01h and 03h/07h → 01h without FlushByAsid; strongest-wins combination (01 > 03 > 07 > 00) | DEC-08, CA74 |
| `nested::validate` | UT-NST-VAL-1 NE-5…NE-25, each positive and negative, against L1's `Limits` (the probe keeps its own independent vectors) | §11 |
| `nested::merge` | UT-NST-MERGE-1 one table-driven case per CA/SA row with a "VMCB02 on nested entry" rule (inputs: VMCB12, VMCB01, flags, `Advertised`; output: the 02 field); UT-NST-MERGE-2 phase-6 group skipping: a set clean bit with a current slot skips exactly its group, uncovered fields always read; UT-NST-MERGE-3 soil exactly the written groups; UT-NST-MERGE-4 SPEC_CTRL pass-through, CLEAR_RAP, FRED refusal, V_INTR_MASKING forced, TSC sum wrapping, G_PAT source by NP | `state-mapping.md` Tables 1–2, G-1, G-2, DEC-09, DEC-19, DEC-28–30 |
| `nested::reflect` | UT-NST-REFL-1 writeback from VMCB02 + slot to VMCB12: every nw byte unchanged (pattern), CPL as a byte, 068h bit 0 only, the 060h read-modify-write, G_PAT only with NP = 1, V_IRQ by owner (L1, L0Window, Parked), EVENTINJ.V rule; UT-NST-REFL-2 the VMCB01 fix-up and its soiling; UT-NST-REFL-3 synthesized `ExitInfo` per `exit-routing.md` §E (never VMCB02's stale nRIP/count); UT-NST-REFL-4 `VMEXIT_INVALID` writes EXITCODE only | §6.1, §6.4, G-3, G-6 |
| `nested::events` | UT-NST-EVT-1 `IntrGate` for the five rows of §7.3 plus shadow and `l2_gif`; UT-NST-EVT-2 the `v_irq` ownership machine (L1 → L0Window → L1 at VINTR; Parked at CLGI, restored at STGI; written back at a reflect); UT-NST-EVT-3 `raise_in_l2` (intercepted → synthesized exit with §E values; not → combine and inject, CR2 for `#PF`; `#DF` and shutdown combinations → 48h/7Fh synthesized or L1 shutdown); UT-NST-EVT-4 `L2Pending` records the next RIP for TYPE 4 and TYPE 3 vectors 3/4; UT-NST-EVT-5 the IRET-window mirror of `complete_iret`; UT-NST-EVT-6 the INIT decision (intercept, R_INIT, reset) | §7, DEC-11, DEC-13, F12 |
| `nested::svm_insn`, `nested::handle` | UT-NST-INSN-1 L1 and L2 VMLOAD/VMSAVE operand classes (RAM, chunk, hole, device → zeros/dropped; misaligned or ≥ 2^PA → `#GP`), the §15.33.1 checks from L1's view, STGI/CLGI with software GIF, INVLPGA mapping, SKINIT `#UD`; UT-NST-HND-1 CPUID with L1's view and L2's CR4 bits, the Section A dispatch table MS1–MS21 against a fake L1 context | §4, DEC-15, Section A |
| `nested::npf`, `nested::track` | UT-NST-NPF-1 the composition rule (size = min of L1 leaf, L0 run, tracking; W = W₁ ∧ W_k ∧ ¬tracked ∧ (D₁ ∨ write); X per NXE; memory type per §4.4) over synthetic L1 NPTs and L0 answers; UT-NST-NPF-2 classification (L1 fault, fill, serve device/chunk/nothing, tracked page, NP = 0); UT-NST-NPF-3 synthesized EXITINFO1; UT-NST-TRK-1 written index ranges for 1/2/4/8/16-byte and misaligned stores, the 32-write flood threshold, MSRPM pages → generation only | `nested-npt.md` §4, §7, §6.4 |
| `nested::slot`, `nested::lib`, `nested::census` | UT-NST-SLOT-1 LRU of four, eviction resets `merged` and soils, epoch mismatch re-resolves, MSRPM composition `(MSR_PROT ? 12 : 0) \| 01` in place and its recompose triggers, IOPM Direct/Copied decision; UT-NST-LVL-1 level transitions (step 8 → L2, reflect → L1, INVALID stays L1, reset → L1); UT-NST-CEN-1 saturating counters, summary line format | DEC-02, DEC-10, BK1, BK10–BK20 |
| `exits` | UT-EXITS-1 dispatch of 7Ah/80h–86h to `nested` when present, `hidden_svm` otherwise; UT-EXITS-2 `wakeable` GIF term; UT-EXITS-3 `startable` calls `Nested::reset`; UT-EXITS-4 `Hidden::HostSave` (VM_HSAVE_PA) in all configurations; UT-EXITS-5 Fn8000_000A through `nested` when enabled, unchanged when not; UT-EXITS-6 the `Outcome::Tracked` arm of the renamed `npf.rs` | `exit-routing.md` §D, task 0.1, 0.3 |
| `config`, `hypercall`, `xtask` | UT-CFG-1 `NESTED` and `MEASURE_EXITS` false by default; UT-HC-1 the hook command codes and structure sizes/alignment; UT-XT-1 `probe.cfg` generation, the `--probe` ESP layout, QEMU argument construction for nested/probe runs, the result-line parser of `xtask report` | DEC-23, §2.1.9, §7 |

---

## 7. Tooling

### 7.1 `xtask` additions

The design calls the runner "`xtask vm`"; the existing subcommand is
`cargo xtask run` (`vm.rs` is its module, `crates/xtask/src/main.rs`), so the
additions are flags on `run` plus three new subcommands:

| Addition | Effect |
|---|---|
| `run --nested` | builds hv-core with the `nested` feature (§2.1.9) |
| `run --core-features <list>` | any of `nested-test`, `measure-exits`, `tiny-pool`, `fallbacks`, `software-apic` |
| `run --probe [--suite …] [--tests <glob>] [--phase N] [--seed S] [--iterations N] [--mode l1 \| hw \| l1-preebs] [--timeout <min>]` | builds `tools/nested-probe` and hv-loader with `probe-guest`; stages `EFI/BOOT/BOOTX64.EFI` (hv-loader), `pulzar.efi` (hv-core), `EFI/pulzar/nested-probe.efi`, `EFI/pulzar/probe.cfg` (generated, including `host.*`/`expect.*` from the machine's feature record); implies `--os none`; results directory per §7.4; passes `--serial-log <dir>/pulzar.log --serial-log <dir>/probe.log` (debug console → pulzar, COM1 → probe, `crates/xtask/src/vm.rs:276-302`) and `-device isa-debug-exit,iobase=0xf4,iosize=0x04`; QEMU status 33 = pass, 35 = fail, anything else or the timeout = error. `cargo xtask probe …` is an alias |
| `run --probe --no-hypervisor` | hardware mode on KVM's nested SVM: the probe is `EFI/BOOT/BOOTX64.EFI`, no pulzar (produces the QEMU "feature record" and `kvm-oracle` results) |
| `usb --probe \| --pulzar [--mode hw] <dir>` | writes the bare-metal stick layout of §7.3 into a directory to copy to a FAT32 stick |
| `report <results dir> [--against <baseline>]` | parses `NP` lines, `STAT` lines and pulzar's census lines into `summary.md`, `results.json`, `bench.json`; applies the §4.1 statistics and the §4/§5 thresholds against a baseline; non-zero exit on a failed gate |
| `disasm --switch --router --hot` | runs the `analysis/scratch` scripts (`fn.py`, `annotate.py`, `compare.py`) on the release image and checks REG-2, the phase-2 router bound (≤ 12 instructions from the exit-code load to the branch, `hot-path.md` §3.2) and the phase-6 hot-function checklist (no unexpected calls, spills, bounds checks, `__chkstk`, panics) |

New workspace members: `tools/nested-probe` (§2.1), `tools/nested-census`
(§3.1). New features: hv-loader `probe-guest`; hv-core `nested`,
`measure-exits`, `nested-test`, `tiny-pool`, `fallbacks`, `software-apic`
(§2.1.9); `config` `nested`, `measure-exits`.

### 7.2 Nested QEMU on a Linux host (QH-1)

1. AMD host with SVM enabled in firmware; kernel with `kvm_amd`.
2. `echo 'options kvm_amd nested=1' | sudo tee /etc/modprobe.d/kvm-nested.conf`,
   reload `kvm_amd`, and check `cat /sys/module/kvm_amd/parameters/nested` → `1`
   (or `Y`). `xtask run --nested`/`--probe` refuses to start and prints this
   recipe when the file does not say so.
3. QEMU ≥ 8.2 and `swtpm` (Windows runs); OVMF is fetched by xtask as today.
4. The invocation stays `-machine q35,accel=kvm,kernel-irqchip=on` with the
   8-vCPU SMT topology (`crates/xtask/src/vm.rs:33,178`); for nested runs the
   processor becomes `host,+svm,invtsc=on,topoext=on` — `-cpu host` already
   passes SVM through with `nested=1`, and the explicit `+svm` makes QEMU fail
   loudly instead of silently giving pulzar a machine without it.
5. What KVM gives its L1 (pulzar) differs from RM-1 (no AVIC, possibly no
   VMSAVE-virt or vNMI depending on the host kernel); the probe's `--no-hypervisor`
   run records it, and tests needing absent features SKIP. The host kernel
   version and `kvm_amd` parameters go into `meta.toml`.
6. Timeouts are scaled by 30 (§2.1.7); performance numbers from QEMU are never
   used for §4.

### 7.3 Bare-metal media

| Stick | Layout |
|---|---|
| probe (`usb --probe`) | `EFI/BOOT/BOOTX64.EFI` = hv-loader (`probe-guest`), `pulzar.efi` = hv-core (features per run), `EFI/pulzar/nested-probe.efi`, `EFI/pulzar/probe.cfg` |
| hardware mode (`usb --probe --mode hw`) | `EFI/BOOT/BOOTX64.EFI` = `nested-probe.efi`, `EFI/pulzar/probe.cfg` with `mode = hw` |
| real L1 (`usb --pulzar`) | `EFI/BOOT/BOOTX64.EFI` = hv-loader, `pulzar.efi`; the loader then boots the internal disk's `\EFI\Microsoft\Boot\bootmgfw.efi` |

The probe's UART and, for logging builds, pulzar's UART are captured by a
second machine (115 200 8N1); captured files are copied into the results
directory of §7.4 by hand or by the capture script, which starts
`xtask report` when it sees the `SUMMARY` line.

### 7.4 Results collection and archive

Everything lives under `.tmp` (ignored by git, `.gitignore`):

| Path | Content |
|---|---|
| `.tmp/nested-virt/results/<YYYYMMDD-HHMM>-<commit8>-<machine>-<kind>/` | one run: `probe.cfg`, `probe.log`, `pulzar.log`, `meta.toml` (commit, a hash of the uncommitted diff, features, machine id, host kernel and QEMU versions for QEMU runs, firmware settings for bare metal), `summary.md`, `results.json`, `bench.json`, guest logs for real-L1 runs |
| `.tmp/nested-virt/results/index.md` | one line per run: date, commit, machine, kind (suite/bench/RL id), verdict, link |
| `.tmp/nested-virt/results/machines/<id>.toml` | feature records with the P-1…P-5 results and the oracle-derived `expect.*` values (§1.2, §2.7) |
| `.tmp/nested-virt/analysis/baselines/<name>/` | `phase-0-pre`, `phase-N-end`: REG numbers, disassembly dumps, `off`-suite results, bench JSON |
| `.tmp/nested-virt/analysis/phase-N-gate.md` | the gate report of phase N: every checklist item of §7.5 with its result link — this is what the phases' "recorded in `analysis/`" refers to |
| `.tmp/nested-virt/analysis/audit-control-save.md` | the phase-0 caller audit (task 0.6) |
| `.tmp/nested-virt/analysis/disasm-hot-functions.md` | the phase-6 disassembly checklist |

### 7.5 Per-phase gate checklist

"All earlier" means every suite, bench and check of the previous phases is
re-run and still passes.

| Phase | Unit tests (§6) | Probe suites | Hardware probes / oracle | Fuzz, MP, stress | Real L1s (§3) | Benchmarks (§4) | Regression (§5) |
|---|---|---|---|---|---|---|---|
| 0 | `svm`, `vcpu` (UT-VCPU-1…8), `nested` pure modules (route, advertise, virtual_svm, asid), `exits` UT-EXITS-4, `config` | `off` on QH-1 and RM-1 | — | — | — | B7 baseline (`phase-0-pre`) | REG-1…REG-8 against `phase-0-pre` (REG-2: the switch sequence) |
| 1 | + `validate`, `svm_insn`, `inject` GIF, `advertise` per phase | `surface` on QH-1, RM-1, RM-2 — normal, `nested-test` and `fallbacks` builds | P-1, P-2 on RM-1 and RM-2; oracle of kind-A `surface` tests | — | RL-KVM-0 | — | REG with `NESTED = false`; `off` |
| 2 | + `merge`, `reflect`, `slot`, `events` (gate Closed/Static), `handle`, route ROUTE-2/3 | + `core` (Ph ≤ 2) and the Ph-2 rows of `events` (EVT-GATE-01/02, EVT-SHADOW-03/04, EVT-VIRQ-*, EVT-CR8-01, EVT-NMI-01); destructive CORE-DESTR-01/02 | oracle of kind-A `core` tests | MP-01, 06, 07, 09 | RL-KVM-S (recommended) | first B0, B1, B2, B3, B7, B8 recorded (not gated); `disasm --router` ≤ 12 | REG |
| 3 | + `npt` (UT-NPT-*), `memory` walk_nested/Composed, `npf`, `track`, `emulate` UT-EMU-1/3 | + `npt`; `core` NP = 1 rows (CORE-SA-04, CORE-L2SVM-05), `tiny-pool` build for NPT-POOL-01/03, NPT-FLUSH-03 | oracle of kind-A `npt` tests | MP-02, MP-03 (10⁷), 04, 08, 11 | RL-KVM-1 | B4, B5, B6, BN-1…4 recorded | REG |
| 4 | + `nested::events` complete (UT-NST-EVT-*), `inject` NMI/INIT paths | + `events` (all), CORE-DESTR-03; `l1-preebs` synthetic R-2 (both boots) | oracle of kind-A `events` tests; P-3c/p3e early if EVT-SHADOW-02 or CORE-A19 disagree | MP-05, 10; STRESS-01, 03, 04 | RL-KVM-2, RL-HV-1, RL-R2 | — | REG |
| 5 | + `emulate` UT-EMU-2, CET/pause/DA merge rows | + Ph-5 rows (CORE-CET-01, CORE-PAUSE-*, CORE-DA-01, CORE-MSR-02 MS7/MS8, CORE-MASK-01 full audit, NPT-L0-06, NPT-L0-08) | P-1…P-5 complete on RM-1 and RM-2; oracle of every kind-A test; `expect.*` final | FUZZ-* 10⁸ on RM-1, 10⁶ on QH-1; STRESS-02 | RL-HV-2; RL-REG after each task | — | REG |
| 6 | + phase-6 merge skipping (UT-NST-MERGE-2), MSRPM caching, Unsynced tier, targeted barrier, `vlapic` UT-VLAPIC-1 | all suites after **each** task 6.1–6.7; + CORE-CLEAN-02/03, CORE-X-MSR-07, NPT-TRK-05 (Unsynced) | — | FUZZ-* 10⁷ smoke after each task | RL-REG after each task | **B0–B8 gated on RM-1 (S5)**; BN-5, BN-6, BN-SPEC; `disasm --hot` checklist | REG against `phase-0-pre` and `phase-5-end` |
| 7 | all | all suites on the release candidate on QH-1, RM-1, RM-2 | — | FUZZ-* 10⁸ on the release candidate | RL-7.1…RL-7.8 on RM-1 and RM-2 | final report: B0–B8, BN-*, MB-1…MB-6 in C0–C3 | final regression report (S4); `NESTED` default decided with the user (task 7.4) |
