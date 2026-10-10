# Testing and benchmarks

The test, probe and benchmark plan for nested SVM. It is written so that an
engineer can build every suite, hook, probe and benchmark from it without
redesigning anything; where the design documents and the needs of testing
disagree, the test is specified the correct way and the conflict is listed in
the last section. Hardware facts cite the anchor (`[APM2 §x p.N]`, anchor ids
A-nn / B-n / F-n / gotcha n, `hardware-anchor/`); design facts cite `DEC-nn`,
`architecture.md` §n, `state-mapping.md` row ids (CA/SA/MS/BK), `exit-routing.md`
exit codes; code facts cite `path:line`.

## Conventions used in every table

| Item | Meaning |
|---|---|
| Test ids | `SURF-*` (§2.2), `CORE-*` (§2.3), `NPT-*` (§2.4), `EVT-*` (§2.5), `FUZZ-*` (§2.6), `HW-P1…P5` (§2.7), `MP-*`, `STRESS-*` (§2.8), `OFF-*` (nested-off personality, §5), `RL-*` (real L1s, §3), `B0…B8`, `BN-*` (micro benchmarks), `MB-*` (macro benchmarks, §4), `REG-*` (§5), `UT-*` (host unit tests, §6) |
| **Ph** | first phase whose gate the test belongs to; it stays in every later gate |
| **Kind** | **A** = architectural: the expected value is what bare-metal AMD hardware gives an L1; the test also runs in the probe's hardware mode (§2.7.6) where the real CPU is the oracle. **P** = pulzar policy (a decision the manual leaves open or an L0-specific rule); skipped in hardware mode. **H** = needs the L0 test hooks of §2.1.9; A/P tests may carry **[H]** sub-assertions that are skipped where hooks are absent |
| `12.X`, `02.X`, `01.X` | field X of VMCB12, VMCB02, VMCB01 (as in `state-mapping.md`) |
| E1, E2, EII, nRIP, DA | EXITINFO1, EXITINFO2, EXITINTINFO, next RIP (0C8h), decode-assist count/bytes (0D0h–0DFh) |
| EII / EVENTINJ encoding | vector 7:0, TYPE 10:8 (0 INTR, 2 NMI, 3 exception, 4 soft int), EV 11, V 31, error code 63:32 [APM2 §15.20 p.552] |
| `T-VMCB`, `P64`, … | the standard VMCB12 template and L2 payloads of §2.1.6 |
| REFLECT-OK / INVALID-OK / HEALTH | the standard post-conditions of §2.1.7 |

---

## 1. Strategy and levels of testing

### 1.1 Levels

| # | Level | What it proves | Where it runs | When |
|---|---|---|---|---|
| L-1 | Host unit tests (§6) | the pure logic in isolation: routing masks and the router for every exit code, advertisement, virtual-MSR rules, ASID arithmetic, merge and writeback tables row by row, VMCB12 validation, the composition rule, the tracker/generation protocol (host threads), clean-bit and `Entry` bookkeeping | natively on the Windows development host (`x86_64-pc-windows-msvc`) with the LLVM workaround (§6.1) | every commit (AGENTS.md §9 gates) |
| L-2 | Synthetic L1 under QEMU (§2) | the whole L0 path (world switch, router, reflect, merge, composed tables, events) against an L1 that exercises every row on purpose; many host feature sets (KVM advertises subsets) | QEMU with nested KVM on a Linux host (QH-1, §1.2) | every phase gate, nightly |
| L-3 | Synthetic L1 on bare metal (§2) | the same suites on real silicon, plus the hardware probes P-1…P-5 and the oracle runs (§2.7), AVIC on/off (R-8), fuzzing at 10⁸ (S6), stress | RM-1, RM-2 | every phase gate from phase 1 |
| L-4 | Real L1s (§3) | that real hypervisors (KVM, Hyper-V/VBS/HVCI/WSL2, VirtualBox, VMware) work with their normal and stressful workloads | bare metal (authoritative); QEMU for smoke only | phases 1, 3, 4, 5 milestones; phase 7 matrix |
| L-5 | Fuzzing (§2.6) | S6: hostile VMCB12/MSRPM/IOPM/NPT content never crashes, hangs or leaks L0 | probe fuzz mode; 10⁶ under QEMU, 10⁸ on RM-1 | phase 5 onward |
| L-6 | Benchmarks (§4) | S5 budgets B0–B8, NPT costs, macro workloads | bare metal only (RM-1 primary, RM-2 secondary) | first numbers phase 2/3, budgets phase 6, report phase 7 |
| L-7 | Non-nested regression (§5) | S4: with nested off nothing changed except the world-switch additions | QEMU + RM-1 | every phase |

Why every level is needed: under QEMU pulzar itself is a KVM guest, so "the
hardware" below it is KVM's nested-SVM emulation. That is ideal for functional
iteration (fast rebuilds, eight vCPUs with SMT topology, host feature sets that
differ from the reference machine) but it cannot establish hardware facts
(P-1…P-5), timings, or AVIC behavior (KVM does not give its L1 AVIC), and three
levels of nesting under KVM are slow (R-14). Bare metal is therefore
authoritative for §2.7, §4 and the phase-7 matrix, and QEMU is authoritative
for nothing that bare metal also runs.

### 1.2 Reference machines

| Id | Machine | Role | Notes |
|---|---|---|---|
| RM-1 | The user's development machine: AMD Ryzen 7 7800X3D (Zen 4, family 19h, 8 cores / 16 threads; `docs/instruction-memory-resolution.md`) with its installed Windows 11 | primary bare-metal machine: probe suites, hardware probes, budgets (S5), fuzz 10⁸, Windows/Hyper-V L1 (it already runs Hyper-V) | Zen 4 has VGIF, vNMI, VMSAVE-virt, INVLPGB, AVIC/x2AVIC, SHSTK; no ERAPS, no FRED — the ERAPS/FRED paths (DEC-29, DEC-30) are covered only by hooks and unit tests until RM-3 exists. Booted from a USB stick (§7.3); the internal ESP keeps Windows' own `bootmgfw.efi` |
| RM-2 | A second AMD generation (OQ-10), recommended Zen 3 (VGIF, INVLPGB, no vNMI) | secondary bare metal: vNMI-less NMI path (IRET window, `inject::Blocking::Iret`), R-15 fallbacks on real silicon, second budget sample | also recommended as QH-1 when booted into Linux |
| RM-3 | Optional Zen 5 | ERAPS (DEC-30), later FRED (DEC-29) | if available before phase 7 |
| QH-1 | Linux host on AMD with `kvm_amd nested=1` (OQ-11) running `cargo xtask run --probe` | functional suites under QEMU, fuzz smoke, nested QEMU configuration of §7.2 | Windows hosts cannot run the KVM invocation `xtask` uses (`crates/xtask/src/vm.rs:178`) |
| WH-1 | RM-1 booted into Windows | build, clippy, fmt, host unit tests only | runs Hyper-V; QEMU/WSL/Docker unavailable there (`docs/instruction-memory-resolution.md`) |

Every machine has a **feature record** produced by the probe's hardware mode
(§2.7.1) — CPUID Fn8000_0001, Fn8000_000A (EAX/EBX/ECX/EDX), leaf 7, Fn8000_0008
(PA width), LA57, CET/SHSTK, INVLPGB/TlbiCtl, ERAPS, FRED, the PAT and TSC
frequency, DE_CFG[1] — archived as
`.tmp/nested-virt/results/machines/<id>.toml` together with the P-1…P-5
results. Under QEMU the same record is produced by running the probe in
hardware mode with no pulzar (`--no-hypervisor`, §7.1), which captures what
KVM advertises to its L1. The record is the "host" every advertisement test
compares against (SURF-CPUID-02).

Bare-metal requirements: SVM enabled in firmware setup; CSM off; a
16550-compatible UART reachable by port I/O for the probe's result channel
(motherboard header or a PCIe serial card, captured by a second machine;
§2.1.8), and for benchmark runs Core Performance Boost and global C-states
disabled in firmware setup (§4.1).

### 1.3 Success criteria → where they are measured

| # | Criterion (README) | Measured by | Gate |
|---|---|---|---|
| S1 | synthetic L1 suite passes | §2.2–§2.5 all PASS on QH-1, RM-1, RM-2; §2.7 oracle runs agree | phases 1–6 |
| S2 | KVM L1 runs an SMP Linux L2 with NP, virtio, kernel build | RL-KVM-1, RL-KVM-2, RL-7.5 | phases 3, 4, 7 |
| S3 | Windows 11 + Hyper-V (VBS, HVCI, WSL2) stable 24 h; spoofing answers | RL-HV-1, RL-HV-2, RL-7.1 | phases 4, 5, 7 |
| S4 | non-nested regression | §5 (REG-1…REG-8) | every phase |
| S5 | cycle budgets B0–B8 | §4.2 | phase 6 (recorded from phase 2) |
| S6 | 10⁸ fuzz iterations clean | FUZZ-* on RM-1 (§2.6) | phase 5 |

### 1.4 Rules for all levels

- No retries in a gate: a test that fails once fails the gate; flaky means
  failing. Any failure found in L-4 or by fuzzing becomes a probe regression
  test before it is fixed (phase-7 task 7.2); the test id is recorded in the
  results index (§7.4).
- Every probe test ends with the HEALTH post-condition (§2.1.7): an L0 that
  logged a stop, a hardware `VMEXIT_INVALID` on VMCB02, a SEC audit violation or
  a canary violation fails the test that was running, whatever that test
  itself observed.
- Tests encode the design. Where the probe's hardware-mode oracle (§2.7.6)
  disagrees with a kind-A expectation on the reference machine, the result is
  escalated to the design (DEC-27 style), never fixed silently in pulzar or in
  the test.

---

## 2. The synthetic L1 suite `nested-probe.efi` (`tools/nested-probe`)

### 2.1 Architecture

#### 2.1.1 What the probe is

A new workspace member `tools/nested-probe`, a `no_std`/`no_main` UEFI
application built for `x86_64-unknown-uefi` exactly like `hv-loader`
(`forced-target`, the workspace `uefi` dependency, used only before
`ExitBootServices`). It is an L1 hypervisor written for testing: it enables
SVM, builds VMCB12s, L2 page tables, L1 NPTs, MSR/IO permission maps and L2
payloads, executes `VMRUN`, and checks what comes back.

Dependencies: `svm` (VMCB layout and names only — its offsets are checked
against the APM at compile time), `hypercall` (the hook ABI of §2.1.9),
`x86_64`, `uefi` (it writes its results itself, §2.1.8, and uses no logger).
It must **not** depend on `nested`, `vcpu`,
`npt`, `memory`, `partition` or `inject`: the probe is the oracle for those
crates and must encode the architecture independently (a shared bug would
pass both sides).

Three modes, chosen by the configuration file (§2.1.2):

| Mode | Booted by | What it is | Used for |
|---|---|---|---|
| `l1` (default) | pulzar, as the guest's boot application | an L1 hypervisor under pulzar | §2.2–§2.6, §2.8 |
| `hw` | firmware directly (no hv-loader, no pulzar) | a hypervisor on the real CPU (or on KVM with `--no-hypervisor`) | hardware probes P-1…P-5 and oracle runs (§2.7), B0 (§4.2) |
| `l1-preebs` | pulzar | `l1` with one scenario run before `ExitBootServices` | the R-2 reproduction (§3.6) |

#### 2.1.2 Boot chain and staging

Pulzar's loader starts the hypervisor from `\pulzar.efi` on its own volume and
then loads the guest image from the one volume holding
`\EFI\Microsoft\Boot\bootmgfw.efi` (`crates/hv-loader/src/firmware.rs:55,58`,
`load_guest` `:96-111`, refusing more than one match with
`GuestImageAmbiguous` `:105`). The guest's boot application is started through
the portal. For probe runs:

- `hv-loader` gets a cargo feature `probe-guest` that makes the guest image
  path `\EFI\pulzar\nested-probe.efi`. Without it a bare-metal machine with
  Windows installed has two `bootmgfw.efi` (the stick's and the internal ESP's)
  and the loader refuses to boot; with it the probe is found only on the
  stick, whatever the machine has installed.
- The staged volume (`dist/esp/` under QEMU, a FAT32 stick on bare metal):
  `EFI/BOOT/BOOTX64.EFI` = hv-loader (`probe-guest`), `pulzar.efi` = hv-core
  (with the features of §2.1.9), `EFI/pulzar/nested-probe.efi`,
  `EFI/pulzar/probe.cfg`. In hardware mode `EFI/BOOT/BOOTX64.EFI` is the probe
  itself and neither pulzar image is present.
- `probe.cfg` (key = value lines, written by xtask): `mode`, `phase`, `suites`,
  `tests` (glob), `seed`, `iterations`, `port` (result UART base),
  `timeout_scale`, `cpus`, `expect.*` (hardware-probe outcomes from the
  machine's feature record: `expect.p1`, `expect.p2`, `expect.p3a…e`,
  `expect.p4a…c`, `expect.a05.*`), `host.*` (the host's Fn8000_000A,
  Fn8000_0001 and PA width from the feature record, §1.2), `hooks` (whether
  pulzar was built with `nested-test`).

#### 2.1.3 Boot services or after `ExitBootServices`: after

**Decision.** The probe uses boot services only to prepare (phase A) and runs
every test after it has called `ExitBootServices` and become a minimal
operating system (phase B) that owns the machine, its own descriptor tables,
its own interrupt controller programming, and starts its own application
processors with INIT-SIPI-SIPI through the virtual APIC.

**Justification from the code.**
1. *Application processors only exist after `ExitBootServices`.* Pulzar starts
   the physical APs in `Firmware::handed`
   (`crates/exits/src/firmware.rs:219-291`, `apic::start` at `:263`) — on the
   portal's `ExitSucceeded` notification — and only then calls
   `vlapic::bring_up_finished` (`:271`). During boot services only the boot
   processor runs in the guest. Every multi-CPU requirement of the plan (the
   phase-2 "2+ CPUs running L2 concurrently", M-1…M-11, the 10⁷ fill-versus-edit
   race, cross-CPU IPI storms, INIT sent to a CPU at L2, P-5) needs APs, and a
   guest gets them by sending INIT-SIPI-SIPI to processors pulzar has parked in
   wait-for-startup (`crates/hv-core/src/main.rs:519`, `:615`, `:659`: every
   processor but the boot one is "started by the guest itself").
2. *The L0 configuration under test is the post-boot one.* Until the notification
   pulzar is in `Stage::Portal`/`LoaderHandled`: the portal pages are exposed
   in the partition NPT (a different `Exposed` answer in `nested-npt.md` §2.2),
   the NVMe/Ethernet controllers are not adopted (no interposed regions to
   reach from L2, DEC-18), and the portal is retired only at the first exit
   after the guest has left it (`retire`, `firmware.rs:167-192`). Every real L1
   hypervisor in the matrix of §3 runs in the post-boot configuration (R-2 is
   the exception and has its own mode).
3. *Interrupt tests need the controller and the IDT.* Under boot services
   firmware owns the LAPIC timer, its IDT and TPL-driven `STI`/`CLI`; the
   event suite (§2.5) needs exact control of L1's IF, TPR, pending vectors and
   NMI handlers.
4. *Memory placement.* After `ExitBootServices` the probe owns all
   conventional memory, so it can place VMCB12s, L1 NPT pages and L2 memory at
   chosen addresses (above 4 GiB, straddling 2 MiB and 1 GiB boundaries) and
   aim deliberately at the chunk, holes and device apertures.

**Phase A (boot services, boot processor).** Read `probe.cfg` from the probe's
own volume; `GetMemoryMap`; allocate the low page for the AP trampoline
(`AllocatePages(MaxAddress 0x9_FFFF)`, the SIPI vector is its page number), the
probe's own page tables and GDT/IDT below 4 GiB (APs load CR3 in 32-bit mode),
and one arena of `min(RAM/2, 3 GiB)` below 4 GiB plus, if RAM exists above
4 GiB, a 256 MiB high arena; find the ACPI RSDP in the configuration table and
read the MADT (APIC ids) and MCFG; locate the chunk (§2.1.4); record the GOP
framebuffer (fallback output, §2.1.8); then `ExitBootServices` (retrying once
with a fresh map key).

**Phase B (minimal OS).** Load the probe's GDT (64-, 32-, 16-bit code and data,
a TSS per CPU), IDT (256 gates, per-CPU IST stack for NMI/#DF/#MC), page
tables (identity map of all RAM and the MMIO below 4 GiB with 1 GiB/2 MiB
pages, 4 KiB where tests need them), mask the legacy PICs, put the local APIC
in x2APIC mode (its MSRs are intercepted by pulzar's controller model,
`vlapic::intercepted()`, `crates/hv-core/src/main.rs:645`), start every AP
listed in the MADT with INIT, SIPI, SIPI (vector = trampoline page), wait
10 ms/200 µs per the MP protocol. Each AP goes real → protected → long mode in
the trampoline, loads the probe's tables, reports its APIC id, and enters the
per-CPU runner (§2.1.7). Every CPU then sets EFER.SVME and its own
VM_HSAVE_PA page.

#### 2.1.4 Memory map and special addresses

| Region | Size | Content |
|---|---|---|
| per-CPU L1 area | 1 MiB per CPU | stacks, host-save page, VMCB12 pool (64 pages), MSRPM/IOPM pool, result pages |
| L2 arena | 64 MiB per CPU (low arena), carved into 2 MiB-aligned L2 images | L2 memory; for NP = 1 the L2-physical space is mapped onto it by L1 NPTs |
| L1 NPT pool | 16 MiB shared | L1's NPT table pages (the pages L0 will write-track) |
| high arena | 256 MiB above 4 GiB (if RAM exists) | VMCB12s, L2 memory and NPT pages above 4 GiB |
| canary pages | every arena page not given to L2 in fuzz mode | pattern `0xC1C1_0000_0000_0000 ^ l1_physical_address` per quadword (§2.6.3) |

Special addresses the tests aim at, each discovered at run time and printed in
the result header:

| Name | How it is found |
|---|---|
| `CHUNK` | the memory-map region of type `EfiReservedMemoryType` (or `RuntimeServicesData`) below 4 GiB of at least `CHUNK_SIZE + CHUNK_ALIGN` bytes (`crates/paging/src/chunk.rs:48`; the loader's allocation `crates/hv-loader/src/firmware.rs:286-310`) whose pages read as zeros and drop a written byte (write `0x5A`, read back 0), confirmed on 16 sampled pages |
| `HOLE` | a 2 MiB-aligned range below 2^PA covered by no memory-map descriptor and no MCFG/PCI BAR |
| `ABOVE_PA` | `1 << PA` (PA from Fn8000_0008) |
| `LAPIC` | `0xFEE0_0000` |
| `E1000E_BAR0`, `NVME_BAR0` | PCI configuration space through ports 0xCF8/0xCFC (guest port I/O is not intercepted: the IOPM is never set and the IOIO intercept never enabled, `crates/hv-core/src/main.rs:623-652`); vendor 8086 device 10D3 (e1000e), class 01/08/02 (NVMe) |
| `PORTAL` | not discoverable after retirement; tests that need "a page L0 answers with the zero frame" use `CHUNK` |

#### 2.1.5 The probe's own execution environment

- **Modes of L1.** Trampolines switch the executing CPU between 64-bit mode,
  compatibility mode (CS.L = 0), 32-bit protected mode with paging off, 32-bit
  PAE paging, 32-bit legacy (2-level, PSE on) paging, 16-bit real mode and
  virtual-8086 mode, and back, with interrupts off during the switch. L1 code
  that executes `VMRUN` exists for each mode, so tests can execute `VMRUN`
  with a 32-bit effective address size (NE-3, gotcha 17), with L1 paging off
  (NE-18/C25), from L1 PAE or legacy paging (the L1 NPT formats, anchor E2),
  and from a non-64-bit L1 (VMSAVE-virt check from L1's view, CA120).
- **Interrupts.** x2APIC; the LAPIC timer in one-shot mode is the per-CPU
  watchdog (§2.1.7); fixed IPIs, NMI IPIs, INIT/SIPI through the ICR MSR
  (0x830). Self-IPIs use the ICR "self" shorthand.
- **Timing.** Start `lfence; rdtsc`, end `rdtscp; lfence`. DE_CFG
  (C001_1029h) bit 1 (LFENCE dispatch-serializing) is read at start-up and set
  on bare metal if clear (the MSR is not intercepted by pulzar,
  `crates/vcpu/src/vcpu.rs:87-96`); its value is in the result header.
- **Debug registers.** DR0–DR3 are shared live state between L1 and L2
  (anchor B6); tests that use them save and restore them.

#### 2.1.6 VMCB12 template, L2 payloads, L1 NPTs

**`T-VMCB` — the standard valid VMCB12.** Control area: intercepts VMRUN
(mandatory, NE-13), VMMCALL (the report channel), SHUTDOWN; no CR/DR/exception
intercepts; `MSR_PROT` = 1 with an all-zero MSRPM12 (L1 intercepts no MSR);
`IOIO_PROT` = 0 with an all-zero IOPM12 at a valid address; ASID = 1;
TLB_CONTROL = 0; V_INTR_MASKING = 1; V_TPR = 0; V_IRQ = 0; NP_ENABLE per
payload; clean = 0; EVENTINJ = 0; everything else 0. Save area: the payload's
state; EFER.SVME = 1; G_PAT = 0x0007_0406_0007_0406; DR6 = 0xFFFF_0FF0;
DR7 = 0x400; TSC_OFFSET = 0. The probe's own validator (independent of
`nested::validate`) confirms the template passes C1–C39 for the L1 view before
use.

**Standard L1 run sequence `RUN(v)`**: `cli; clgi; mov rax, v; vmrun rax;
[L1 reads the exit]; stgi`. L1's IF at `VMRUN` is 0 unless a test says
otherwise (so `route.l1_intr` is `Closed` by default, `architecture.md` §7.3).

**L2 payloads.** Each is built by `PayloadBuilder` into an "L2 image" inside the
caller's L2 arena: code (position-independent `global_asm!` snippets copied to
L2 VA 0x0010_0000), stack, GDT, IDT (256 gates), TSS, its own page tables, and
a *result page* mapped in L2 at VA 0x0020_0000 and known to L1 by its
L1-physical address.

| Payload | L2 state | Notes |
|---|---|---|
| `P64` | long mode, 4-level paging, CPL 0, IF = 0 | default |
| `P64U` | as `P64`, code at CPL 3 | user-mode stimuli |
| `PCMP` | long mode, compatibility code segment | `INTO`, `BOUND`, 32-bit address size |
| `PPAE` | 32-bit PAE paging | NE-19 PDPEs with NP = 0 |
| `PLEG` | 32-bit legacy paging, PSE | |
| `PP32` | 32-bit protected, paging off | task switches, `#TS`, `IRET` with NT |
| `PR16` | real mode (CR0.PE = 0) | CPL forced 0 (NE-23) |
| `PPR` | paged real mode (PE = 0, PG = 1) | NE-24; `#PF` intercept set as G10 requires |
| `PV86` | virtual-8086 (RFLAGS.VM = 1) | CPL forced 3 (NE-23) |

Every IDT gate points at a stub that appends `{vector, error code if the vector
pushes one, RIP, CS, RFLAGS, CR2 for #PF, sequence}` to the result page's event
log and then either returns (`IRET`, for tests that expect delivery and
continuation) or reports. **Report channel:** `vmmcall` with
RAX = `0x4E50_5242_0000_0000 | code` ("NPRB"; not the `PULZ` selector,
`crates/hypercall/src/lib.rs` `SELECTOR`, and RDX never a portal marker), L1
sees exit 81h. Tests that study VMMCALL itself report instead through an
intercepted `out 0x80, al` (IOIO, exit 7Bh) — always an intercept the test is
not studying.

**Stimulus snippets.** Named `stim_*` blocks (`stim_cpuid`, `stim_rdmsr`,
`stim_mov_cr_read`, `stim_int_n`, `stim_div0`, …) each followed by the report.
Tests pick the snippet and the registers.

**L1 NPTs (`NptBuilder`).** Formats `Long4`, `Long5` (when LA57 exists),
`Pae3`, `Legacy2`, with per-range leaf size (4 KiB/2 MiB/1 GiB, 4 MiB for
`Legacy2`+PSE), permissions (R/W/U/NX), PAT/PCD/PWT, not-present holes, and
remaps; default is the identity of the L2 arena, so for NP = 1 an L2-physical
address equals the L1-physical address unless a test remaps it. Table pages
come from the L1 NPT pool.

#### 2.1.7 Test registry, runner, verdicts, timeouts

**Registry.** Each suite module exports `pub const TESTS: &[Test]`;
`Test { id: &str, suite, phase: u8, kind: A|P|H, cpus: One|Two|All,
needs: &[Need], timeout_ms, destructive: bool, run: fn(&mut Ctx) -> Verdict }`.
`Need` = an advertised feature of L1's view (NP, VGIF, vNMI, VMSAVEvirt,
DecodeAssists, FlushByAsid, PauseFilter, TlbiCtl, INVLPGB, CET, LA57, …), a
hook, a platform item (`E1000E_BAR0`, `HOLE`, high memory), or `phase ≥ n`.
Selection: `suites`, `tests` glob, `phase` (tests with `phase ≤ N`), and in
hardware mode only kind A and `HW-*`.

**Runner.** The boot processor is the coordinator. Every CPU has a
cache-line-aligned mailbox `{command, test index, seed, state, heartbeat}`;
APs wait with `pause`, and `cpus: All` tests start on all CPUs at a
TSC-synchronized barrier. Destructive tests (they end with a stopped or reset
vCPU) run last, each on a different AP, never on the coordinator.

**Standard post-conditions.**
- *REFLECT-OK*, checked by the runner after every `VMRUN` that returned with an
  exit: L1 resumed at the instruction after its `VMRUN`, L1 RAX = the VMCB12
  GPA, L1 DR7 = 0x400 (B4, SA62), and 12.EXITCODE is one the test allowed.
- *INVALID-OK*: 12.EXITCODE = `0xFFFF_FFFF_FFFF_FFFF`; every other byte of the
  4 KiB VMCB12 equals its pre-`VMRUN` image (A-03, DEC-27, G-3); L1 resumed at
  the next instruction with RAX = GPA and DR7 = 0x400; L1's CR2, DR6 and PAT
  equal what L1 set before `VMRUN` (G-3: "CR2, DR6 and G_PAT are not
  touched"); **[H]** the census counter `invalid_by_rule[rule]` rose by one.
- *HEALTH* (after every test, when hooks exist): the census of every CPU
  shows no increase of `vmcb02_hw_invalid`, `sec_audit_violations`,
  `canary_violations`, `stops`, `l2_unarmed`, and `unarmed()` of `inject`
  (`crates/inject/src/lib.rs:624`); every started CPU answers its mailbox
  within 100 ms. Without hooks HEALTH is checked by xtask on pulzar's log
  (no `error`/`warn` line from `exits`/`nested`/`inject`).

**Verdicts.** PASS; FAIL (the first failed assertion ends the test and is
reported as `field`, `expected`, `got`); SKIP (a `Need` is absent — e.g. vNMI
on RM-2 or VGIF under a KVM that does not offer it — or `phase` too low);
TIMEOUT (counts as FAIL); ERROR (the probe's own setup failed, e.g. an
allocation — fails the run, not a row). There is no expected-failure verdict
in gates; the only accepted deviations are those listed in the last section.

**Timeouts.** Each test has a budget (default 2 s on bare metal) multiplied by
`timeout_scale` (30 under QEMU). A CPU's watchdog (LAPIC one-shot, 10 ms)
checks that the test's heartbeat advances (L1 bumps it on every exit it
handles; an L2 that runs longer than the test's L2 budget without exiting is
hung). On expiry the coordinator records TIMEOUT, sends INIT-SIPI-SIPI to the
hung AP — which also exercises pulzar's INIT path at L2 (`Nested::reset`,
BK1) — and continues if the AP comes back; otherwise the CPU is marked lost
and tests needing it are SKIP(lost). AP 1 watches the coordinator's
heartbeat; if the coordinator hangs it prints `ABORT coordinator-hung` and
ends the run (§2.1.8).

**Cleanup after each test.** STGI, IF = 0, DR7 = 0x400, DR0–DR3 = 0,
EFER.SVME = 1, VM_HSAVE_PA = the CPU's page, VM_CR = 0, the probe's IDT, TPR 0,
EOI for every in-service vector, pending self-IPIs drained. VMCB12 pages are
never reused across tests (slot identity is the VMCB12 GPA, DEC-02), except
where a test studies slot reuse.

**Determinism.** Every random choice derives from
`seed ^ hash(test id, cpu, iteration)` (xorshift128+); a failure line carries
the seed so `tests=<id> seed=<s>` replays it.

#### 2.1.8 Result reporting

**Channel.** The probe writes results to a 16550 UART by port I/O, never to
the port pulzar logs to:
- Pulzar's logger takes QEMU's debug console (port 0xE9) whenever it answers,
  and only otherwise the first of COM1–COM4 in the order 0x3F8, 0x2F8, 0x3E8,
  0x2E8 that answers (`crates/serial/src/lib.rs:252-270`,
  `crates/serial/src/debugcon.rs:24`, `crates/serial/src/uart.rs:14`).
- Guest port I/O reaches the hardware directly: the IOIO intercept is never
  enabled and no IOPM is set (`crates/hv-core/src/main.rs:623-652`). Two
  writers on one UART would interleave bytes and race on the line-status and
  holding registers — the result stream and pulzar's log would corrupt each
  other.
- Therefore: **under QEMU** pulzar gets the debug console and the probe COM1:
  `xtask` passes `--serial-log` twice, which maps the first file to the debug
  console and the second to COM1 (`crates/xtask/src/vm.rs:276-302`).
  **On bare metal** pulzar takes the first UART that answers; the probe uses
  `port` from `probe.cfg`: COM2 (0x2F8) when the board has two ports, or a
  PCIe serial card's I/O BAR (outside the four bases pulzar probes); on a
  machine with one UART, pulzar is built `--silent` (`quiet`, no log at all)
  and the probe uses COM1. Pulzar's diagnostics are then read through the
  hooks (§2.1.9) instead of its log.
- The GOP framebuffer (recorded in phase A) is a last-resort output: the
  probe draws the summary line and the first failure in large text.

**Format.** One line per event, ASCII, `\r\n`, each prefixed with a
monotonically increasing sequence number so that dropped lines are visible:

```
NP <seq> HEADER mode=l1 phase=3 seed=0x… cpus=8 pa=48 hooks=1 host.edx=0x… l1.edx=0x… chunk=0x… de_cfg1=1
NP <seq> BEGIN <test-id> cpu=<n>
NP <seq> PASS  <test-id> cpu=<n> us=<elapsed>
NP <seq> FAIL  <test-id> cpu=<n> seed=0x… at=<assertion> field=<name> expected=0x… got=0x…
NP <seq> SKIP  <test-id> reason=<need>
NP <seq> STAT  <bench-id> n=… median=… p99=… min=… max=… unit=cycles
NP <seq> SUMMARY pass=… fail=… skip=… timeout=… error=… lost_cpus=…
```

**Exit.** Under QEMU the probe ends the run through QEMU's `isa-debug-exit`
device (xtask adds `-device isa-debug-exit,iobase=0xf4,iosize=0x04`): it
writes 0x10 (all passed; QEMU exits with status 33) or 0x11 (status 35).
On bare metal it prints the summary, halts every CPU, and optionally resets
after 30 s (`reboot_after`) so an unattended stick run can continue with the
next configuration.

#### 2.1.9 L0 test hooks (`hv-core` feature `nested-test`)

Assertions about VMCB02, L0 bookkeeping and L0's own memory safety cannot be
made from L1 alone. Test builds of pulzar therefore enable a cargo feature
`nested-test` (never in release media) that adds commands to the existing
`PULZ` hypercall (`crates/hypercall/src/lib.rs`, today only `APIC_DUMP` = 1; a
host without the feature answers the new codes with the existing "unknown
command" status). They are VMMCALLs from L1, which L0 always serves first
(`exits/src/lib.rs:378-383`, DEC-21).

| Hook | Code | Answer / effect |
|---|---|---|
| H1 `NESTED_CENSUS(cpu)` | 0x10 | `NestedCensus` of `cpu` (any CPU; monotonic counters read without synchronization) and that CPU's lifetime L1 exit counts per code from `exits::census` (`crates/exits/src/census.rs`): route outcomes per exit code (reflect/handle/decide), emulated `VMEXIT_INVALID` per NE rule, `vmcb02_hw_invalid`, `stops`, `l2_unarmed` (L2 entries with an L1-level event owed and no window armed — the L2 analogue of `inject::unarmed`), `inject`'s `UNARMED_ENTRIES` (`crates/inject/src/lib.rs:634`), slot hits/misses/evictions, VMCB12 re-resolutions, `level`, BASE and N of the L2 ASID block, physical VM_HSAVE_PA of that CPU; partition-wide: nested-pool free/in-use/high-water, retired frames, reclamations, roots live/warm/created/zapped, tracked pages per tier, tracking-budget frames used and high-water, pending pages, batch barriers, flush points by kind, flush-on-flush roots, write-flood events, untracks, fills by composed leaf size, spurious NPFs, `sec_audit_violations` (+ first rule and field), `canary_violations` (+ first address and call site), portal notifications reflected from L2 (§3.6) |
| H2 `VMCB02_SNAPSHOT(which)` | 0x11 | copies of the calling CPU's VMCB02 (4 KiB) as it was immediately before the `VMRUN` of (a) the last nested entry or (b) the last L2 entry (captured on every L2 entry in `nested-test` builds), of VMCB01 as it was before the first L1 entry after the last emulated `#VMEXIT`/`VMEXIT_INVALID`, and of the slot record (slot index, route words, `l1_intr`, flags, `v_irq` owner, `l2_gif`, `l2_svme`, `last_asid`, `pending_tlb`, `l2_pending`, MSRPM physical address and source, IOPM mode) |
| H3 `COMPOSED_ENTRY(l2_gpa)` | 0x12 | the composed leaf that maps `l2_gpa` in the calling CPU's current root: raw bits, size, memory type, host-physical address, source L1 pages and their tiers |
| H4 `CANARY_VERIFY` | 0x13 | re-verifies every L0 canary frame (§2.6.3) and returns the violation count |
| H5 `INJECT(fault)` | 0x14 | one-shot L0 fault injection for tests of L0's own failure paths: `CorruptNextVmcb02` (clear the VMRUN intercept of the next merged VMCB02 after the SEC-10 check — produces a real hardware `VMEXIT_INVALID`), `OverrideNextExitCode(code)` (replace VMCB02.EXITCODE of the next L2 exit before routing), `ForceTighten` (a no-op `Change::Tightened` of the partition NPT through `Npt::barrier`, running the composer hook of `nested-npt.md` §6.6), `ForceReclaim`, `StarvePool(n)` (the next n fills see an empty pool) |
| H6 `MEASURE(op)` | 0x15 | `MEASURE_EXITS` control (only with `measure-exits`): reset, read histograms, arm the raw-sample ring for one path class (§4.1) |
| H7 `KICK(target, count, interval)` | 0x16 | L0 on the calling CPU sends `count` physical fixed IPIs of pulzar's own kick vector to `target`, `interval` TSC ticks apart — physical interrupts that concern no L1 controller (B3) |

**SEC audit.** In `nested-test` builds, after every merge (and after every
L2-entry change of VMCB02's dynamic bits) L0 checks SEC-2 (intercept words ⊇
`L0_REQUIRED_02` adjusted per `exit-routing.md` §A), SEC-3 (all 8 KiB of MSRPM02
⊇ MSRPM01), SEC-4 (N_CR3 ∈ {partition root, live composed roots}, NP_ENABLE = 1),
SEC-5, SEC-6 (every SEC-6 row of `state-mapping.md` Section C is 0), SEC-7,
SEC-8, SEC-10 (`invalid::check(VMCB02, Limits::host())`), and I-3 for every
composed leaf at install (SEC-9: re-walk L1's NPT and L0's map and compare);
a violation increments `sec_audit_violations`, logs the rule, and continues.

**Other build features** (all compile-time, DEC-23):

| Feature | Effect |
|---|---|
| `nested` | `config::NESTED = true` (`pub const NESTED: bool = cfg!(feature = "nested")` in `crates/config`, forwarded by `hv-core/nested`) |
| `measure-exits` | `config::MEASURE_EXITS = true` (phase-0 task 0.10) |
| `nested-test` | hooks H1–H7, the SEC audit, the canary map (§2.6.3) |
| `tiny-pool` | nested pool 64 frames, per-CPU reserve 4, tracking budget 32 frames, root table 4, warm roots 2, retire threshold 16 (forces reclamation, flush-on-flush and root LRU paths) |
| `fallbacks` | bring-up behaves as if the host lacked VGIF, vNMI, VMSAVE-virt and FlushByAsid (DEC-12(a), DEC-15 emulation, IRET-window NMIs, `01h` for `03h/07h`), and does not advertise them |
| `software-apic` | forces `AvicPolicy::software_only()` (`crates/hv-core/src/avic.rs:178`) — the AVIC-off half of R-8 on AVIC hardware |

#### 2.1.10 Phase awareness

`phase = N` in `probe.cfg` selects tests with `Ph ≤ N` and switches the
expectations of the temporary limitations: through phase 2 a VMCB12 with
NP_ENABLE = 1 or V_INTR_MASKING = 0 ends in INVALID-OK
(`phases/phase-02-nested-core.md`); through phase 3 VGIF and vNMI are not
advertised; the advertised Fn8000_000A_EDX set grows per phase (SURF-CPUID-02);
through phase 5 VMCB12 clean bits are ignored (every group re-read), from
phase 6 honored (CORE-CLEAN-02).

### 2.2 Suite "surface" (phase 1)

Everything L1 can do before an L2 exists: the CPUID and MSR personality, the
SVM instructions executed by L1, and every `VMRUN` fault and consistency check.
In phase 1 every `VMRUN` that passes its faults ends in the emulated
`VMEXIT_INVALID` (`phases/phase-01-svm-surface.md` task 1.9), so the negative
tests identify *which* rule fired through H1's `invalid_by_rule` counter; from
phase 2 on the same tests also run their positive control, which must enter
L2 and report.

**Advertisement table used by SURF-CPUID-02** (Fn8000_000A_EDX bits; each
∩ the host's bit from the feature record; bit positions per anchor V-03/V-04):

| From phase | Bits advertised |
|---|---|
| 1 | NRIPS (3), VmcbClean (5), FlushByAsid (6), DecodeAssists (7) |
| 2 | + VMSAVEvirt (15), TlbiCtl (24) |
| 3 | + NP (0) (task 3.10) |
| 4 | + VGIF (16), vNMI (25) (task 4.4) |
| 5 | + PauseFilter (10), PauseFilterThreshold (12) (task 5.3) |
| never | LbrVirt (1), SVML (2), TscRateMsr (4), AVIC (13), GMET (17), x2AVIC (18), SSSCheck (19), SpecCtrl (20, DEC-28), ROGPT (21), bit 23, IbsVirt (26), bit 27, NestedVirtVmcbAddrChk (28), BusLockThreshold (29), IdleHltIntercept (30, DEC-14), bits 8, 9, 11, 14, 22, 31 |

(The design names the advertisement phase only for NP, VGIF/vNMI and the pause
filter; the rows for phases 1 and 2 are this plan's reading — see the last
section.) With the `fallbacks` build VGIF, vNMI, VMSAVEvirt and FlushByAsid are
never advertised.

#### 2.2.1 CPUID (`architecture.md` §3.1, DEC-14, `exit-routing.md` §D 72h)

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| SURF-CPUID-01 | 1 | P | nested build | L1 `CPUID` Fn8000_0001 on every CPU | ECX[2] (SVM) = 1; ECX[12] (SKINIT) = 0; every other bit equal to the host record | §3.1, OQ-6, 72h (§D) |
| SURF-CPUID-02 | 1 | P | nested build; `host.*` from the feature record | `CPUID` Fn8000_000A on every CPU | EAX = host EAX (SvmRev); EBX = N = min(host NASID − 2, 32 767) (`modules.md` §12) and equal to H1's `l2_asid_count`; ECX = 0; EDX = host EDX ∩ the table above for the configured phase; identical on every CPU | DEC-14, DEC-08, §3.1 |
| SURF-CPUID-03 | 1 | P | nested build | `CPUID` Fn8000_001F | EAX bits 1–4 (SEV, SEV-ES, SNP, VMPL) = 0 | DEC-14 "SEV (Fn8000_001F) no" |
| SURF-CPUID-04 | 1 | P | nested build | `CPUID` Fn8000_0008 | PA width equals the host record (it bounds every L1 address check, §3.1) | §3.1 |

#### 2.2.2 L1-virtual SVM MSRs (`architecture.md` §3.2, `state-mapping.md` BK2–BK5)

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| SURF-EFER-01 | 1 | A | fresh CPU after start-up | `RDMSR EFER`; `WRMSR EFER` with SVME = 1; `RDMSR EFER` | first read SVME = 0 (the probe has not set it yet); after the write SVME = 1; LME/LMA/NXE/SCE unchanged; L1 keeps running (hardware SVME stays 1, C1) | BK2, §3.2 EFER |
| SURF-EFER-02 | 1 | A | SVME = 0; `WRMSR VM_CR` with SVMDIS = 1 | `WRMSR EFER` setting SVME | `#GP(0)`, EFER unchanged (`current-state.md` S3) | §3.2, gotcha 42, task 1.4 |
| SURF-EFER-03 | 1 | A | long mode | `WRMSR EFER` (a) clearing LMA only, (b) each bit outside the probe's `efer_valid_mask()` (computed from Fn8000_0001/Fn8000_0008/leaf 7 per APM2 §3.1.7), (c) EnhancedTlbi (bit 24) when not in L1's view | `#GP(0)` in each case, EFER unchanged | S3 fixes, task 1.4 |
| SURF-EFER-04 | 1 | A | SVME = 1, then `WRMSR EFER` clearing SVME | execute VMRUN, VMLOAD, VMSAVE, STGI, CLGI, INVLPGA, SKINIT (valid operands) | `#UD` for each (gotcha 1); **[H]** from phase 2: every slot's VMCB12 identity dropped (H2 slot records show no `vmcb12`) | BK2, BK16, §3.3, §D 7Ch EFER |
| SURF-VMCR-01 | 1 | A | fresh CPU | `RDMSR VM_CR` | DPD = R_INIT = DIS_A20M = LOCK = SVMDIS = 0 | MS2 (L1), §3.2 |
| SURF-VMCR-02 | 1 | A | SVME = 0 | `WRMSR VM_CR` with DPD, R_INIT, DIS_A20M = 1; read back; write with a reserved bit; write LOCK = 1 | the three bits read back 1; reserved bit → `#GP(0)`; LOCK write: no fault, LOCK reads 0 (§3.2 "LOCK never set") | BK3, §3.2 |
| SURF-VMCR-03 | 1 | A | SVME = 1 | `WRMSR VM_CR` with SVMDIS = 1 | `#GP(0)`; VM_CR unchanged (gotcha 42) | BK3 |
| SURF-HSAVE-01 | 0 | A | fresh CPU (also in suite `off`, §5) | `RDMSR VM_HSAVE_PA`; write a valid page P; read; write P+8; write `1 << PA` | initial 0; reads P; `#GP(0)` for bits 11:0 ≠ 0 and for ≥ 2^PA, value stays P; **[H]** H1's physical VM_HSAVE_PA of this CPU is pulzar's own host-save page, never P (DEC-03, S1) | BK4, phase-0 task 0.1 |
| SURF-KEY-01 | 1 | A | — | `RDMSR SVM_KEY`; `WRMSR SVM_KEY` 0x1234 | read 0; write no fault; read 0 | §3.2, MS4 (L1) |
| SURF-RATIO-01 | 1 | A | — | `RDMSR`/`WRMSR TSC_RATIO` (C000_0104h) | `#GP(0)` both (TscRateMsr not advertised) | §3.2 |
| SURF-MSRRESET-01 | 1 | A | AP sets SVME = 1, VM_CR.R_INIT = 1, VM_HSAVE_PA = P | coordinator sends INIT-SIPI-SIPI to the AP; the AP re-reads the three MSRs | SVME = 0, VM_CR = 0, VM_HSAVE_PA = 0 (§3.2 "reset on INIT/startup") | BK2–BK5 reset, §D "INIT/startup" |

#### 2.2.3 SVM instructions executed by L1 (`architecture.md` §4.1, `exit-routing.md` §D)

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| SURF-UD-01 | 1 | A | SVME = 0 | VMRUN, VMLOAD, VMSAVE, STGI, CLGI, INVLPGA, SKINIT (each with valid operands); VMMCALL with RAX/RDX not pulzar's | `#UD` at the instruction, RIP unchanged, no state change (gotcha 1, A2) | NE-1, §D 7Ah/80h–86h |
| SURF-UD-02 | 1 | A | SVME = 1; L1 switched to real mode (PE = 0), then to virtual-8086 mode | VMRUN with a valid VMCB12 | real mode: `#UD` (NE-2); virtual-8086 mode: the fault the oracle run (§2.7.6) records on the real CPU — v86 code runs at CPL 3, so hardware raises its own fault before any intercept and L0 never sees the instruction | NE-2 |
| SURF-GP-01 | 1 | A | SVME = 1; L1 code at CPL 3 | VMRUN, VMLOAD, VMSAVE, STGI, CLGI, INVLPGA | `#GP(0)` delivered by hardware before any intercept (A1, V-12); **[H]** H1 shows no 80h–85h/7Ah L1 exit for them | §4.1 (CPL>0) |
| SURF-VMRUN-01 | 1 | A | SVME = 1, valid VMCB12 at GPA V | (a) RAX = V + 0x10; (b) RAX = `1 << PA`; (c) compatibility mode, RAX = 0xDEAD_0000_0000_0000 \| V (V < 4 GiB); (d) 64-bit mode with a 67h prefix (`67 0F 01 D8`), same RAX | (a), (b): `#GP(0)`, no VMCB12 byte changed; (c), (d): the upper half is ignored — the `VMRUN` proceeds on V (phase 1: INVALID-OK with L1 RAX = V; phase ≥ 2: L2 runs and the reflect leaves L1 RAX = V, the truncated GPA) | NE-3, gotcha 17, BK6 |
| SURF-VMRUN-02 | 1 | P | valid VMCB12; `WRMSR VM_HSAVE_PA` 0 | VMRUN | per `expect.p1` (default DEC-27): `#GP(0)`, VMCB12 unchanged | NE-4, DEC-27 A-01, P-1 |
| SURF-VMRUN-03 | 1 | A | SVME = 0, RAX misaligned | VMRUN | `#UD` (step 1 precedes step 3, `architecture.md` §5) | §5 step 1 order, A-28 |
| SURF-VMRUN-04 | 1 | P | `T-VMCB` (`P64`, NP = 0) | `RUN(V)` | phase 1: INVALID-OK, **[H]** `invalid_by_rule[phase1]` + 1; phase ≥ 2: L2 reports (81h), REFLECT-OK | task 1.9, §6.4 |
| SURF-VMRUN-05 | 1 | A | valid VMCB12 made invalid by EFER.SVME = 0 (so the result is INVALID in every phase); L1 has a self-IPI of vector 0x41 pending, IF = 1 at VMRUN through `sti; vmrun` | `cli; clgi; send self-IPI 0x41; sti; vmrun; stgi; nop; nop` | INVALID-OK; the 0x41 handler runs once, with its frame RIP = the first `nop` — proving GIF = 0 until `stgi` (the interrupt did not arrive before `stgi`) and that the `sti` shadow did not survive the emulated exit (a surviving shadow would put the frame RIP on the second `nop`) | G-3, CA96 (01 ← 0), CA80 (V_GIF ← 0), BK5, SA64 |
| SURF-VMRUN-06 | 1 | A | as SURF-VMRUN-05; L1 RFLAGS.TF = 1 at `VMRUN` (set with `popf` two instructions earlier, TF handler counts) | VMRUN | INVALID-OK; exactly one `#DB` trap with DR6.BS = 1 and frame RIP = the instruction after `VMRUN` (A19) | G-3 (A19 `#DB`), BK9 |
| SURF-VMRUN-07 | 1 | A | two different invalid VMCB12s at V1, V2 | `RUN(V1)` from address X1, then `RUN(V2)` from X2 | first exit: L1 at X1+3, RAX = V1; second: X2+3, RAX = V2 | BK6, BK7 (`NestedHost` captured per VMRUN) |

#### 2.2.4 VMLOAD/VMSAVE, STGI/CLGI, INVLPGA, SKINIT, VMMCALL from L1

Each test in this group runs twice on hosts with the hardware accelerator:
once with the normal build (VMSAVE-virt / VGIF in VMCB01, no exit, **[H]** H1
shows zero 82h–85h L1 exits) and once with the `fallbacks` build (emulated,
H1 shows the exits).

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| SURF-VMLS-01 | 1 | A | SVME = 1; page A zeroed; L1 has FS/GS base, KernelGsBase, STAR, LSTAR, CSTAR, SFMASK, SYSENTER_CS/ESP/EIP, TR and LDTR (with a probe descriptor) set to known values | `VMSAVE A` | A's 12 VMLOAD-set items (selector, attributes, limit, base for FS/GS/TR/LDTR; the eight MSR fields) equal the live values; nothing else in A written | §4.1 VMSAVE, DEC-04, 83h (§D) |
| SURF-VMLS-02 | 1 | A | page B with different values for all 12 items | `VMLOAD B`; read the live state (`RDMSR` of the MSRs, `STR`, `SLDT`, an FS-relative load of a known pattern) | the live state equals B's items; CR/segment state outside the set unchanged | §4.1 VMLOAD, 82h (§D) |
| SURF-VMLS-03 | 1 | A | — | `VMLOAD`/`VMSAVE` with RAX misaligned; with RAX = `1 << PA`; in compatibility mode with RAX upper half garbage | `#GP(0)`, `#GP(0)`, the operand is EAX (V-08, V-13) | §4.1 |
| SURF-VMLS-04 | 1 | P | operand = a `CHUNK` page; a `HOLE` page; the `E1000E_BAR0` page (an interposed device) | `VMSAVE`, then read the page; `VMLOAD` from it; read the live state | no fault; the chunk and hole pages still read zeros (writes dropped); after VMLOAD every VMLOAD-set item is 0 (zeros read); for the device page the same zeros/dropped rule of §10, no L0 stop, and the device's receive-address registers unchanged (§10, DEC-15, `exit-routing.md` Issue 8; see the last section for the VMSAVE-virt case) | §10, SEC-1 |
| SURF-GIF-01 | 1 | A | IF = 1 | `clgi; send self-IPI 0x42; nop ×4; stgi; nop` | no 0x42 delivery before `stgi`; exactly one delivery with frame RIP = the `nop` after `stgi` | §7.2, task 1.6/1.7, 84h/85h (§D) |
| SURF-GIF-02 | 1 | A | IF = 1 | `clgi; send self-NMI; nop ×4; stgi; nop` | NMI handler runs once with frame RIP = the instruction after `stgi`; with vNMI hosts **[H]** no 84h exit; with `fallbacks` (no vNMI) **[H]** exactly one STGI exit (the STGI intercept set while the NMI was owed, DEC-12) | §7.2, DEC-12, task 1.7 |
| SURF-GIF-03 | 1 | P (destructive) | an AP: `clgi; sti`; a self-IPI pending | `hlt` | the AP stays halted: **[H]** H1(AP) exit count does not rise over 100 ms (no wake storm: `Exits::wakeable` has the GIF term, §7.2); the AP is then lost for the run (on hardware too, nothing but reset leaves this state) | §7.2 `wakeable`, 78h (§D) |
| SURF-INVLPGA-01 | 1 | A | SVME = 1; L1 maps VA X → page P1, touches X, then rewrites its own PTE to P2 without `invlpg` | `invlpga` with RAX = X, ECX = 0 | the next read of X returns P2's marker (ECX = 0 flushes L1's own translations, D3) | §4.1 INVLPGA, 7Ah (§D), DEC-08 |
| SURF-INVLPGA-02 | 1 | A | — | `invlpga` with ECX = 1, N − 1, N, 0xFFFF_FFFF; in compatibility mode with RAX upper half garbage | no fault in any case (a ≥ N is a no-op, §4.1); **[H]** H1 shows the exits; phase ≥ 3: each counts as an L1 flush point (`flush_points.invlpga` + 1) | §4.1, `nested-npt.md` §6.5 |
| SURF-SKINIT-01 | 1 | A | SVME = 1 | `skinit` (EAX = a page) | `#UD` (not advertised) | §4.1, 86h (§D), OQ-6 |
| SURF-VMMCALL-01 | 1 | P | nested build | on the coordinator and on an AP: `vmmcall` with RAX = 0x1234, RDX = 0x5678 | `#UD` in L1, RIP unchanged; the CPU keeps running (today such a call stops the vCPU, `crates/exits/src/lib.rs:396-404`) | §4.1 VMMCALL, 81h (§D), DEC-21 |
| SURF-VMMCALL-02 | 1 | P | nested build | `PULZ` `APIC_DUMP` from L1 | answered with status Ok and a filled buffer, as today | 81h (§D) |
| SURF-VMMCALL-03 | 1 | P | portal retired (phase B) | `vmmcall` with RDX = each portal `Notification` marker, on the coordinator and on an AP | `#UD` in L1, CPU keeps running (the portal no longer exists; see the last section for the ambiguity in `architecture.md` §4.1) | §4.1 |

#### 2.2.5 Consistency checks as negative tests (`architecture.md` §11)

Every row starts from `T-VMCB` with `P64` (NP = 0) unless noted and introduces
exactly one violation. **Expected:** INVALID-OK and **[H]**
`invalid_by_rule[NE-n]` + 1 (phase 1 and later). **Positive control** (Ph ≥ 2,
and for NP-dependent rows Ph ≥ 3): the same VMCB12 without the violation, or
with the boundary value given, enters L2 and reports. The oracle run (§2.7.6)
executes the architectural rows (kind A) on the real CPU with the same
VMCB12s.

| Id | Kind | Rule | Violations (one sub-case each) | Boundary / control that must be accepted | Covers |
|---|---|---|---|---|---|
| SURF-NE-05 | P | NE-5 | VMCB12 GPA = a `CHUNK` page; = a `HOLE` page; = the last page below `ABOVE_PA` when it is not RAM; = the `LAPIC` page (MMIO) | — | NE-5, BK16, SEC-1; for `CHUNK` the EXITCODE write is dropped (the page still reads 0; §5 step 3); for `LAPIC` only "L1 resumes after `VMRUN` with RAX = GPA, no L0 stop" is checked (the EXITCODE write goes to the emulated controller, as it would reach the device on hardware) |
| SURF-NE-06 | A | NE-6 | 12.EFER.SVME = 0 | — | NE-6, C1, gotcha 2, SA44 |
| SURF-NE-07 | A | NE-7 | CR0.CD = 0 ∧ NW = 1; CR0 bit 32; CR0 bit 63 | CR0.CD = 1 ∧ NW = 1 accepted | NE-7, C2, C3, SA61 |
| SURF-NE-08 | A | NE-8 | long-mode CR3 with bit b set, for every b in [PA, 63]; PAE CR3 (`PPAE`) with bit 32 set; legacy CR3 with bit 32 set | CR3 = the highest page below 2^PA | NE-8, C4, SA60 |
| SURF-NE-09 | A | NE-9 | CR4 with bit b set, for every b outside the probe's `cr4_valid_mask()` (from leaves 1, 7, Fn8000_0001; e.g. LA57 without LA57, CET without CET, PKE without PKU) | every valid CR4 bit individually (with the modes it needs) | NE-9, C5, SA59 |
| SURF-NE-10 | A | NE-10 | DR6 bit 32; DR7 bit 32 | DR6 = 0xFFFF_0FF0, DR7 = 0x400 | NE-10, C6, C7, SA62, SA63 |
| SURF-NE-11 | A | NE-11 | EFER with bit b set, for every b outside `efer_valid_mask()`; LMSLE/FFXSR/TCE/MCOMMIT/INTWB/UAIE/AIBRSE/EnhancedTlbi each when absent from L1's view | every valid EFER bit | NE-11, C8, SA44 |
| SURF-NE-12 | A | NE-12 | LME ∧ PG ∧ ¬PAE (C10); LME ∧ PG ∧ ¬PE (C11); LME ∧ PG ∧ PAE ∧ CS.L ∧ CS.D (C12) | LME ∧ PG ∧ PAE ∧ CS.L ∧ ¬CS.D | NE-12, C10–C12, SA6, SA44, SA59, SA61 (C9 untestable on a long-mode CPU) |
| SURF-NE-13 | A | NE-13 | VMRUN intercept bit clear | — | NE-13, C13, gotcha 3, CA38 |
| SURF-NE-14 | A | NE-14 | MSRPM base with base + 8 KiB − 1 ≥ 2^PA; IOPM base with base + 12 KiB − 1 ≥ 2^PA (with IOIO_PROT = 0 and = 1) | the highest bases that fit; bits 11:0 of both bases set (ignored) | NE-14, C14, CA70, CA71 |
| SURF-NE-15 | A/P | NE-15 | ASID = 0 (A); ASID = N, 0xFFFF_FFFF (P) | ASID = 1 and N − 1 | NE-15, C16, gotcha 4, CA73 |
| SURF-NE-16 | A | NE-16 | EVENTINJ.V = 1 with TYPE 1, 5, 6, 7; TYPE 3 vector 2; TYPE 3 vectors 32 and 255; TYPE 3 vector 5 (`#BR`) with `P64` (impossible in 64-bit mode); the A-05 cases per `expect.a05.*` from the oracle (EV = 1 for `#UD`, EV = 1 with TYPE 0/2/4, reserved vectors 9/15/20/22–27/31 as TYPE 3, TYPE 3 vectors 28–30) | TYPE 0 vector 0x40; TYPE 2 (vector field 0x55 ignored, gotcha 22); TYPE 3 vector 13 EV = 1; TYPE 4 vector 0x80 | NE-16, C15, C22–C24, A-05, CA117 |
| SURF-NE-17 | A | NE-17 | (needs CET in L1's view) CR4.CET = 1 ∧ CR0.WP = 0; S_CET reserved bit | CR4.CET = 1 ∧ WP = 1; SSP and ISST_ADDR non-canonical (canonicalized, accepted) | NE-17, C17, C18, SA71–SA73 |
| SURF-NE-18 | A | NE-18 | (NP = 1; counted as NE-18 from phase 1, before the phase-2 limitation applies) L1 executes `VMRUN` from 32-bit protected mode with paging off (C25); N_CR3 bit b for b ≥ PA; G_PAT with type 2, 3 or ≥ 8 in any entry; G_PAT reserved bits | NP = 0 with an invalid G_PAT is **accepted** (Ph 2, gotcha 39); NP = 1 valid (Ph 3) | NE-18, C25–C27, CA103, CA118, SA85 |
| SURF-NE-18L | P | temporary limitation | phases 1–2: NP = 1 with a valid N_CR3 | — | INVALID-OK (phase 2), accepted from phase 3 |
| SURF-NE-19 | A | NE-19 | `PPAE` with NP = 0 and a reserved bit in PDPE0, then in PDPE3 | PDPEs valid; PDPE page in `CHUNK` (reads zeros = not present, accepted) | NE-19, C21, A-06, SA60 |
| SURF-NE-20 | A | NE-20 | (Ph ≥ 4, vNMI advertised) V_NMI_ENABLE = 1 without the NMI intercept | with the intercept; phases < 4 or vNMI not advertised: the bit is **masked** (accepted, **[H]** 02.V_NMI_ENABLE = 0) | NE-20, C28, CA7, CA90 |
| SURF-NE-21 | P | NE-21 | — | VGIF_EN, VMSAVE-virt enable, INVLPGB enable, pause-filter threshold/count each set while not advertised: accepted; **[H]** the corresponding 02 field is 0 | NE-21, CA63, CA68, CA69, CA80, CA89, CA110, CA120 |
| SURF-NE-22 | P | NE-22 | SEV enable (090h b1); SEV-ES enable (090h b2) | each other NE-22 enable set alone (AVIC, x2AVIC with AVIC, GMET, SSSCheckEn, VTE, ROGPT, PML, LBR, IBS, PMC virtualization, bus-lock intercept, ALLOW_LARGER_RAP, VMSA pointer, GHCB address, EFER/CR write traps): accepted; **[H]** 02 field 0 | NE-22, C29–C39 not evaluated, CA53–CA57, CA64, CA75, CA92, CA93, CA104–CA109, CA112, CA114, CA116, CA119, CA121, CA122, CA129–CA160 |
| SURF-NE-23 | A | NE-23 | — | segment attributes with unobserved bits set; non-canonical ES/DS/CS/SS bases (canonicalized); 12.CPL = 3 with `PR16` (CPL forced 0: L2 executes `mov eax, cr0` without fault); 12.CPL = 0 with `PV86` (CPL forced 3: `cli` faults per IOPL) | NE-23, A18, gotcha 19, SA1–SA16, SA42 |
| SURF-NE-24 | A | NE-24 | — | `PPR` (PE = 0, PG = 1) with the `#PF` intercept: accepted; L2 reads through its page tables | NE-24, gotcha 18, SA61 |
| SURF-NE-25 | P | NE-25 | CR4.FRED (bit 32) = 1 | — (on a host without FRED the bit is also NE-9; **[H]** the counter names NE-25 only on FRED hosts) | NE-25, DEC-29 |

### 2.3 Suite "core" (phase 2)

L2 runs, without nested paging unless a row says NP = 1 (those rows join the
gate in phase 3). The suite covers the entry and exit machinery, every
intercept class reflected when L1 intercepts it and handled when it does not,
the L1-virtual MSRs as L2 sees them, the L2 SVM instructions, events at their
phase-2 depth, slots and clean bits, ASIDs, TLB control and TSC composition.
Rows marked Ph 4/5/6 belong to later gates but live here because they test the
same fields.

#### 2.3.1 Entry, writeback and the VMCB01 fix-up

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-RUN-01 | 2 | A | `T-VMCB`, `P64` | L2 computes a software CRC-32 over 1 MiB of its memory 16 times, stores it, reports | result equals L1's own computation; 12.EXITCODE = 81h; 12.RIP = the `vmmcall`; 12.nRIP = RIP + 3; 12.RAX = the report word; 12.EII.V = 0; REFLECT-OK | §5, §6.1, 81h reflect |
| CORE-RUN-02 | 2 | A | `T-VMCB` with each payload `P64U`, `PCMP`, `PPAE`, `PLEG`, `PP32`, `PR16`, `PPR` (+`#PF` intercept), `PV86` | the same computation in each mode | correct result in every mode; 12.CR0/CR4/EFER/CS.attributes after the reflect equal what was loaded (L2 changed none) | modes of SA44/SA59/SA61/SA6; NE-23/24 acceptance |
| CORE-RUN-03 | 2 | A | `T-VMCB`, `P64` | 10⁶ report/resume round trips (L1 resumes L2 with RIP = 12.nRIP each time) | L2's counter = 10⁶; after every reflect all VMCB12 bytes L1 did not change are unchanged except the defined outputs (EXITCODE, E1, E2, EII, nRIP, DA, EVENTINJ.V) and the save-area fields L2 changed (RIP, RAX); **[H]** the L1 exit census (H1) grew by exactly 10⁶ exits of code 80h and nothing for 81h — L2 exits never reach L1-only code | steady state, G-1, I-6 |
| CORE-SA-01 | 2 | A | `T-VMCB` with distinctive values: ES/SS/DS/CS selectors whose GDT descriptors differ from the VMCB12 hidden state (base, limit, attributes); GDTR, IDTR limits and bases; CR0, CR2, CR3, CR4, DR6 = 0xFFFF_0FF1, DR7 = 0x401 (L0 of DR0, DR0 = an unused address), RFLAGS with DF and AC, RIP, RSP, RAX; V_TPR = 7 | L2's first instructions: store RAX, RSP, `lea` of its RIP; `pushf`; `sgdt`, `sidt`; `mov` from CR0, CR2, CR3, CR4, DR6, DR7, CR8; segment-relative loads that reveal the hidden base; a load at the hidden limit + 1; a write through a read-only hidden DS attribute (`PP32`); `rdmsr` EFER; `rdmsr` PAT | every value equals VMCB12's (CR8 = V_TPR = 7); the DS-relative load returns memory at the VMCB12 base (not the GDT's); limit + 1 faults (`#GP`/`#SS`); the read-only write faults `#GP(0)`; EFER read = 12.EFER (SVME = 1, via MS1); PAT read = 01.G_PAT (L1's PAT) for NP = 0 and = 12.G_PAT for NP = 1 (Ph 3) | SA1–SA16, SA27, SA28, SA35, SA36, SA42, SA44, SA59–SA65, SA70, SA74, SA83, SA85, CA78 |
| CORE-SA-02 | 2 | A | `T-VMCB`, `P64`; VMCB12 pre-filled | L2 loads new ES/DS/SS (new descriptors), a new CS by far return, `lgdt`, `lidt`, toggles CR0.TS and CR0.AM, loads a new CR3, toggles CR4.PGE, writes CR2 = 0xC2C2_0000_0000_1000, DR6 = 0xFFFF_0FF2, DR7 = 0x404, `popf` with DF, sets RSP, `wrmsr` EFER toggling NXE, CR8 = 9, goes to CPL 3 by `iretq`, reports from CPL 3 | 12 holds every new value: segments (selector, attributes in VMCB format, limit, base), GDTR, IDTR, CR0, CR2, CR3, CR4, DR6, DR7, RFLAGS, RIP, RSP, RAX, CPL = 3 (byte 4CBh), EFER with the new NXE and SVME = 1, V_TPR = 9; **L1 after `VMRUN`**: CR2 = 0xC2C2_0000_0000_1000 and DR6 = 0xFFFF_0FF2 (L2's values persist, A-12), DR7 = 0x400, L1's CR0/CR3/CR4/EFER/GDTR/IDTR/segment selectors/RSP unchanged | SA1–SA16, SA27, SA28, SA35, SA36, SA42, SA44, SA59–SA65, SA70, SA74, SA83; CA78 writeback; G-4 |
| CORE-SA-03 | 2 | A | NP = 0 | L2 `wrmsr` PAT = 0x0006_0406_0007_0406, reports | 12.G_PAT bytes unchanged (no gPAT with NP = 0, SA85 Issue 8); L1 `rdmsr` PAT = the new value (E8); **[H]** VMCB01 snapshot G_PAT = new | SA85 (NP = 0), MS6 |
| CORE-SA-04 | 3 | A | NP = 1 | L2 `wrmsr` PAT = new value, reports | 12.G_PAT = new (A-11, P-4); L1's PAT unchanged; **[H]** H1 roots created unchanged (01.G_PAT is part of `RootKey` and did not change) | SA85 (NP = 1), MS6 |
| CORE-NW-01 | 2 | P | VMCB12: every byte not written by the emulated `#VMEXIT` pre-filled with `0xA5` (reserved ranges) or holding L1's value (fields) — control 000h–067h except the written V_TPR/V_IRQ bits of 060h, 068h bits 63:1, 090h–0C7h except EVENTINJ.V, 0E0h–3FFh; save area FS, GS, LDTR, TR (all four words), GDTR/IDTR selector and attribute words, 4A0h–4CAh, 4CCh–4CFh, 4D8h–53Fh, 540h–547h, 580h–5D7h, 5E0h–5F7h (when CET is not in L1's view), 600h–667h, 668h (NP = 0), 670h–FFFh | one reflect (81h) | every pre-filled byte unchanged (`architecture.md` §6.1 step 1 "reserved bytes left as L1 wrote them", B3; `hot-path.md` §3.3 CPL written as a byte). Also run in hardware mode, informational: the oracle reports what the real CPU does with reserved bytes | every "nw" cell of Table 1 and Table 2: CA1–CA77, CA81, CA84–CA95, CA97, CA98, CA103–CA116, CA118–CA125, CA129–CA161; SA17–SA41, SA43, SA45–SA58, SA66–SA69, SA71–SA73 (no CET), SA75–SA82, SA84, SA86–SA121 |
| CORE-FIX-01 | 2 | A | L1 sets DF = 1, a known CR2 and DR6 before `VMRUN` | one reflect | L1 RIP/RAX/DR7 per REFLECT-OK; DF still 1 (L1's RFLAGS restored); CR2/DR6 = L2's; **[H]** VMCB01 snapshot: RIP = next RIP, RAX = GPA, DR7 = 0x400, CR2 = 02.CR2, DR6 = 02.DR6, RFLAGS.RF = 0, INTERRUPT_SHADOW = 0, V_GIF = 0 (VGIF hosts), clean bits of DRx, CR2, TPR cleared; G_PAT unchanged with NP = 1; compared with a VMCB01 snapshot taken before the `VMRUN`, no other field differs except the VMLOAD set (I-4) | `architecture.md` §6.1 step 2, SA62–SA65, SA74, SA83, CA80, CA96, B4–B6, I-4, BK37 |
| CORE-GPR-01 | 2 | A | L1 loads RBX, RCX, RDX, RSI, RDI, RBP, R8–R15 with values A before `VMRUN` | L2 checks it sees A in all 14 at entry, sets them to B, reports | L2 saw A; after `VMRUN` L1 sees B in the 14 registers, RAX = GPA, RSP = its own | I-5, `hot-path.md` §7 |
| CORE-VMLS-L2-01 | 2 | A | L1 `VMLOAD`s set A; VMCB12's FS/GS/TR/LDTR/STAR/LSTAR/CSTAR/SFMASK/KernelGsBase/SYSENTER fields hold B ≠ A | L2 `rdmsr` of the eight MSRs, `str`, `sldt`, an FS-relative load; then `wrmsr` C into the MSRs, `lldt`/`ltr` new selectors, reports | L2 read A (the live registers, not VMCB12's B); after `VMRUN` L1 reads C live; 12's fields still B; L1 `VMSAVE` stores C; **[H]** VMCB01 snapshot holds C, VMCB02's copies are 0 | DEC-04, I-5, SA17–SA24, SA29–SA32, SA37–SA40, SA75–SA82 (shared rows), B6 |
| CORE-SPEC-01 | 2 | P (L1's view has no SpecCtrl while the reference CPU does, so the hardware oracle does not apply) | host with SPEC_CTRL (Fn8000_0008 EBX IBRS/STIBP/SSBD); L1 `wrmsr` SPEC_CTRL = STIBP | L2 `rdmsr` SPEC_CTRL; `wrmsr` SSBD; reports | L2 read STIBP; after `VMRUN` L1 reads SSBD; 12.SPEC_CTRL (6E0h) unchanged; no L2 7Ch exit (**[H]** H1); **[H]** VMCB02 at nested entry SPEC_CTRL = STIBP, VMCB01 snapshot after the reflect = SSBD; Fn8000_000A_EDX[20] = 0 | DEC-28 option (c), SA93, MS9 |
| CORE-ERAP-01 | 2 | P, H | ERAPS host (RM-3); on other hosts the same assertions with every bit 0 | `RUN` twice; second with 12.CLEAR_RAP = 1 and 12.ALLOW_LARGER_RAP = 1 | **[H]** 02.CLEAR_RAP = 1 on the first L2 entry after each nested entry, 0 on later L2 entries unless 12 requests it; 02.ALLOW_LARGER_RAP = 0; VMCB01 CLEAR_RAP = 1 on the first L1 entry after each reflect | DEC-30, CA75, CA76 |
| CORE-CET-01 | 5 | A | CET/SHSTK in L1's view; `T-VMCB` with CR4.CET, S_CET.SH_STK_EN, SSP, ISST_ADDR | L2 `rdmsr` S_CET, `rdsspq`, a `call`/`ret` pair, `incsspq 1`, reports | values equal 12's at entry; after the reflect 12.SSP = L2's new SSP, S_CET and ISST as loaded; L2 `wrmsr` PL0_SSP visible to L1 afterwards (shared live state) | task 5.7, SA71–SA73, NE-17 |

#### 2.3.2 Exits L1 intercepts: reflect, and the unintercepted counterpart

Common expectation for every reflected hardware exit ("std" in
`exit-routing.md`): 12.EXITCODE = the code; E1/E2 as stated; 12.EII.V = 0
unless an event was in delivery; 12.nRIP = the next instruction's address for
codes where NRIPS defines it ([APM2 §15.7.1 p.530]; confirmed per code by the
oracle run), else 0; 12.RIP = the intercepted instruction (fault-like
intercepts); REFLECT-OK. Common expectation for the unintercepted
counterpart: no reflect, the instruction's architectural effect happens in
L2, and **[H]** H1 shows no L2 exit for the code unless the code is in
`L0_REQUIRED_02`.

| Id | Ph | Kind | Setup (12 intercept) | Stimulus in L2 | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-X-CR-01 | 2 | A | one of CR0/2/3/4/8 read or write bits per sub-case (CR8 with V_INTR_MASKING = 1) | `mov rbx, crN` / `mov crN, rbx` (RBX = the current value) | EXITCODE 00h+N (read) / 10h+N (write); E1 = 0x8000_0000_0000_0003 when DecodeAssists is advertised (bit 63 = MOV, GPR 3), else 0 | 00h, 02h–04h, 08h, 10h, 12h–14h, 18h (reflect branch); CA1, CA2 |
| CORE-X-CR-02 | 2 | A | read and write bits of CR1, CR5–CR7, CR9–CR15 all set, plus the `#UD` intercept | `mov rax, cr1` (and each other number, `0F 20`/`0F 22` with REX.R for 8–15 except 8) | 46h (`#UD`) with RIP at the MOV — the `#UD` precedes the CR intercept [Tbl.15-7 p.534]; never 01h/05h–07h/09h–0Fh/11h/15h–17h/19h–1Fh | 01h, 05h–07h, 09h–0Fh, 11h, 15h–17h, 19h–1Fh |
| CORE-X-CR-03 | 2 | A | CR0 write bit | `lmsw ax`; `clts` | 10h with E1 bit 63 = 0 (LMSW/CLTS carry no GPR) | 10h |
| CORE-X-CR-04 | 2 | A | CR0 selective-write bit only (65h) | `mov cr0` changing TS and MP only; `mov cr0` changing CD; `clts`; `lmsw` | no exit; 65h; no exit (CLTS never triggers it); 65h (LMSW always does) — gotcha 34; with both bits set, a CD change gives 10h (non-selective wins) | 65h, CA11 |
| CORE-X-DR-01 | 2 | A | DR0–DR3, DR6, DR7 read/write bits per sub-case | `mov rbx, drN` / `mov drN, rbx` | 20h+N / 30h+N; E1[3:0] = 3 with DecodeAssists | 20h–23h, 26h, 27h, 30h–33h, 36h, 37h; CA3, CA4 |
| CORE-X-DR-02 | 2 | A | DR4/DR5 read/write bits; `#UD` intercept | with CR4.DE = 0: `mov rbx, dr4`; with CR4.DE = 1: the same | CR4.DE = 0: 24h (and 25h/34h/35h per sub-case); CR4.DE = 1: 46h | 24h, 25h, 34h, 35h |
| CORE-X-DR-03 | 2 | A | DR8–DR15 bits; `#UD` intercept | `mov rbx, dr8` (REX.R) | 46h, never 28h–2Fh/38h–3Fh | 28h–2Fh, 38h–3Fh |
| CORE-X-EXC-01 | 2 | A | one exception bit per sub-case (table §2.3.2a) | the stimulus of the table | reflect 40h+v with E1/E2 of the table; with the bit clear the L2 handler logs the vector, error code, RIP and (for `#PF`) CR2 = the faulting address, and no exit happens | 40h, 41h, 43h–48h, 4Ah–4Eh, 50h, 51h, 53h, 55h; CA5 |
| CORE-X-EXC-02 | 2 | P, H | exception bits 15, 20, 22–31 set | CORE-RUN-01's computation | L2 runs normally, never an exit with those codes; **[H]** 02's exception word has these bits as 12 has them (they cannot fire) | 4Fh, 54h, 56h–5Dh, 5Fh (never produced) |
| CORE-X-SWINT-01 | 2 | A | INTn intercept (75h); separately `#BP` only; ICEBP intercept (88h); separately `#DB` only | `int 0x40`; `int 3` (CD 03); `int3` (CC); `icebp` (F1) | `int 0x40` → 75h, E1 = 0x40 (DecodeAssists), nRIP = next; `CD 03` → 75h E1 = 3 with the INTn bit, and with only `#BP` set no exit (gotcha 33); `CC` → 43h with `#BP`; `icebp` → 88h with its bit, and with only `#DB` set no exit (L2's `#DB` handler runs) | 75h, 88h, 43h, CA27, CA46 |
| CORE-X-MISC-01 | 2 | A | one bit per sub-case (table §2.3.2b) | the stimulus of the table | the code of the table, E1/E2 as given | 66h–71h, 73h, 74h, 76h, 77h, 79h, 7Dh, 87h, 89h–8Eh, A0h–A4h; CA12–CA23, CA25, CA26, CA28, CA29, CA31, CA35, CA45, CA47–CA52, CA59–CA63 |
| CORE-X-UNINT-01 | 2 | A | every plain-row bit clear | each stimulus of §2.3.2b except INVD (never run unintercepted: it discards dirty lines of L0 as well) | no reflect; the effect happens (e.g. `sgdt` stores, `rdtsc` returns L2's TSC, `lgdt` loads, `rsm` gives `#UD`, `mwait` returns); **[H]** zero L2 exits with those codes | "iff 12" rows, route bitmap `reflect` = 0 |
| CORE-X-CPUID-01 | 2 | A | (a) CPUID intercept; (b) none | `cpuid` for every leaf 0…max, 8000_0000h…max (subleaves of 4, 7, 0Bh, 0Dh, 8000_001Dh, 8000_0026h) | (a) 72h, nRIP = next; (b) no reflect, and every answer equals L1's answer for the same leaf on the same CPU — including Fn8000_000A (L1's view, not the host's) and Fn8000_0001_ECX[12] = 0 — except OSXSAVE (1.ECX[27]) and OSPKE (7.0.ECX[4]), which follow L2's CR4 (L2 runs with CR4.OSXSAVE opposite to L1's to prove it) | 72h both branches, CA24, `architecture.md` §3.1 |
| CORE-X-L3-01 | 2 | A | `T-VMCB` (VMRUN intercept mandatory) | L2 executes `vmrun` with RAX = a page | 80h, nRIP = next, 12.RAX = that page; nothing else happens (L1 emulates L3, DEC-01) | 80h, CA38 |

**§2.3.2a Exception stimuli** (payload `P64` unless named):

| v | Stimulus | E1 | E2 | Notes |
|---|---|---|---|---|
| 0 `#DE` | `div` by 0 | — | — | RIP = `div` |
| 1 `#DB` | (a) TF single step over `nop`; (b) DR0 execute breakpoint (DR7.L0, R/W = 00) on a later instruction | — | — | (a) trap: 12.RIP = after the `nop`, 12.DR6.BS = 1; (b) fault: 12.RIP = the instruction, 12.DR6.B0 = 1 (DR6/DR7 reach VMCB12 through the save-area writeback) |
| 3 `#BP` | `int3` | — | — | RIP = `int3`, nRIP = next |
| 4 `#OF` | `into` with OF = 1 (`PCMP`) | — | — | RIP = `into`, nRIP = next |
| 5 `#BR` | `bound` out of range (`PCMP`) | — | — | nRIP = next |
| 6 `#UD` | `ud2` | — | — | |
| 7 `#NM` | CR0.TS = 1, `fninit` | — | — | |
| 8 `#DF` | IDT gate 13 not present, `mov ds, 0x1234` (invalid selector → `#GP` → `#NP` on delivery → `#DF`); only the `#DF` bit set | 0 | — | RIP not checked (G5) |
| 10 `#TS` | `PP32`: `jmp far` to a TSS whose limit < 67h | as the oracle records (A-10) | — | |
| 11 `#NP` | `mov ds, sel` with P = 0 | sel & 0xFFFC | — | |
| 12 `#SS` | `mov rax, [rsp]` with a non-canonical RSP | 0 | — | |
| 13 `#GP` | load from 0x8000_0000_0000_0000 | 0 | — | |
| 14 `#PF` | read of an unmapped VA; write to a read-only page; fetch from an NX page (EFER.NXE = 1); user read of a supervisor page (`P64U`) | 0; 3; 0x11 (P, I/D); 5 | the VA | 12.CR2 = L2's CR2 before the fault (not written, gotcha 32); DA count > 0 and bytes = the instruction for the data faults, count 0 for the fetch fault (DecodeAssists) |
| 16 `#MF` | CR0.NE = 1, unmask ZE, `fld1; fldz; fdivp; fwait` | — | — | FSW already written |
| 17 `#AC` | `P64U`, CR0.AM = 1, RFLAGS.AC = 1, misaligned load | 0 | — | |
| 19 `#XF` | CR4.OSFXSR/OSXMMEXCPT, MXCSR ZE unmasked, `divss` by 0 (byte-encoded in the payload) | — | — | |
| 21 `#CP` | CET in L1's view: shadow-stack mismatch on `ret` | 1 (NEAR-RET) | — | Ph 5 |
| 2, 9 | masked — CORE-MASK-01 | | | |
| 18 `#MC` | none (Appendix A.7) | | | |
| 30 `#SX` | EVT-INIT-02 | | | |

**§2.3.2b Plain instruction intercepts:**

| Code | Stimulus | E1 / E2 |
|---|---|---|
| 66h–69h | `sidt`, `sgdt`, `sldt`, `str` | — |
| 6Ah–6Dh | `lidt`, `lgdt`, `lldt`, `ltr` (valid operands) | — |
| 6Eh | `rdtsc` | — |
| 6Fh | `rdpmc` ECX = 0 | — |
| 70h, 71h | `pushf`, `popf` | — |
| 73h | `rsm` | — (the oracle confirms the intercept precedes `#UD`) |
| 74h | `iretq` to the next instruction | — |
| 76h | `invd` | — |
| 77h | `pause` with 12.PAUSE_FILTER_COUNT = 0 | — (first `pause` exits, A-09) |
| 79h | `invlpg [rbx]` | E1 = RBX (DecodeAssists) |
| 7Dh | `PP32`: `jmp far` to an available 32-bit TSS | E1 = TSS selector; E2 bit 38 (JMP) set, bit 36 (IRET) clear |
| 87h | `rdtscp` | — |
| 89h | `wbinvd` | — |
| 8Ah | `monitor` (RAX = a line) | — |
| 8Bh | `mwait` (unconditional bit) | — |
| 8Ch | armed bit only: `monitor` then `mwait` → 8Ch; `mwait` without `monitor` → no exit | — (gotcha 35) |
| 8Dh | CR4.OSXSAVE = 1, `xsetbv` ECX = 0 with the current XCR0 | — |
| 8Eh | `rdpru` ECX = 0 (only if Fn8000_0008_EBX[4]) | — |
| A0h | `invlpgb` (only if INVLPGB is in L1's view) | — |
| A1h | only the illegal-INVLPGB bit: `invlpgb` with an illegal operand → A1h; a legal one → no exit | — |
| A2h | `invpcid` type 2 (only with INVPCID) | — |
| A3h | `mcommit` (only with MCOMMIT; SKIP otherwise) | nRIP as the oracle records (A-27) |
| A4h | `tlbsync` (only with TlbiCtl advertised; otherwise CORE-MASK-01) | — |

**IOIO and MSR.**

| Id | Ph | Kind | Setup | Stimulus in L2 | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-X-IOIO-01 | 2 | A | IOIO_PROT = 1; IOPM12 bit 0x80 set | `out 0x80, al`; `in eax, dx` (DX = 0x80); `rep outsb` (DS default) | 7Bh; E1 = (port << 16) \| TYPE \| SZ \| A \| STR \| REP \| SEG per [APM2 §15.10.2 p.538] (e.g. `out 0x80, al` in 64-bit mode: 0x0080_0210), E2 = the next RIP, nRIP = next | 7Bh, CA33, CA70 |
| CORE-X-IOIO-02 | 2 | A | bit p clear, bit p + 1 set | 2-byte `in ax, dx` at p | 7Bh (every byte's bit is checked, gotcha 24) | 7Bh multi-byte |
| CORE-X-IOIO-03 | 2 | A | bits 0xFFFF clear, bit 0x10000 (the first trailing bit) set | 4-byte `in eax, dx` at 0xFFFE | 7Bh (the three trailing bits, C3) | 7Bh trailing bits |
| CORE-X-IOIO-04 | 2 | A | IOIO_PROT = 0, IOPM12 all ones | the three stimuli above | no exit (the IOPM is not consulted, CA70 "IOIO_PROT = 0 → 0") | CA33, CA70 |
| CORE-X-IOIO-05 | 2 | P | two CPUs; B's L2 loops `in al, 0x80` with its bit clear | A sets the bit in B's IOPM12 (Direct mode) while B's L2 runs; then A clears it | B's L2 starts exiting (7Bh) without any new `VMRUN` (Direct pointer: the edit takes effect as on hardware, A-23); **[H]** slot IOPM mode Direct | DEC-10, BK19, A-23 |
| CORE-X-IOIO-06 | 2 | P | IOPM12 whose 12 KiB straddle RAM and `HOLE`; separately IOPM12 in `CHUNK` | `in al, dx` at ports mapped by each part | **[H]** IOPM mode Copied; ports whose bits lie in the hole/chunk part never exit (the copy reads zeros), bits in the RAM part work | CA70 Copied, SEC-1 |
| CORE-X-MSR-01 | 2 | A | MSR_PROT = 0 | `rdmsr`/`wrmsr` of every MS1–MS20 MSR (per CORE-MSR-02) | no reflect; results per CORE-MSR-02 (L1 intercepts no MSR at all, C2) | 7Ch step (1), CA34 |
| CORE-X-MSR-02 | 2 | A | MSR_PROT = 1, MSRPM12 zero | `rdmsr` 0x4000_0000; `wrmsr` 0xC002_0000 | 7Ch, E1 = 0 / 1, nRIP = next (MSRs outside the three ranges are always intercepted, gotcha 23) | 7Ch step (2) |
| CORE-X-MSR-03 | 2 | A | MSR_PROT = 1; read bit of 0277h, write bit of C000_0080h, read bit of C001_0114h, read bit of C000_0100h (an MSR L0 does not intercept) | read/write each in both directions | 7Ch with E1 = 0/1 for the set bits; the clear direction: emulated (0277h, C000_0080h, C001_0114h, per CORE-MSR-02) or native (C000_0100h) | 7Ch step (3), bit arithmetic of the three ranges |
| CORE-X-MSR-04 | 2 | P | MSR_PROT = 1, MSRPM12 base in `CHUNK` | read/write of MS rows | no reflect for any MS row (the map reads zeros, §10); 0x4000_0000 still reflects | 7Ch, CA71, §10 |
| CORE-X-MSR-05 | 2 | A | MSR_PROT = 1, MSRPM12 zero; L1 TPR = 0x30 | `rdmsr 0x808` | 0x30 — L2 reached L1's controller through L0, never the physical APIC; **[H]** SEC-3 audit clean | SEC-3, CA71, MS10 |
| CORE-X-MSR-06 | 2 | P | two CPUs; B's MSRPM12 has the LSTAR read bit; B's L2 first `wrmsr` LSTAR = X natively (write bit clear), then loops `rdmsr` LSTAR (each reflected) | A clears the read bit in B's MSRPM12 while B's L2 runs | the next `rdmsr` in B's L2 is not reflected and returns X — MS20: VMCB01's field, never the host snapshot (`exit-routing.md` Issue 13) | 7Ch step (3) with a stale composed bit, MS20, A-23 |
| CORE-X-MSR-07 | 6 | P, H | MSRPM12 cached in a slot (phase-6 caching) | L1 sets a bit in MSRPM12 between runs without clearing the IOPM clean bit | the next nested entry recomposes (**[H]** tracked-page generation changed, recompositions + 1) and the new bit reflects | DEC-10 (b), BK18, CA71 |

**CORE-MSR-02 — Section A of `state-mapping.md` as L2 sees it** (L1 does not
intercept the MSR; one sub-case per row; faults are `raise_in_l2(#GP(0))`,
reflected as 4Dh when 12 intercepts `#GP` and delivered to L2's handler
otherwise — both variants run):

| Row | Stimulus | Expected | Ph |
|---|---|---|---|
| MS1 EFER | `rdmsr`; `wrmsr` toggling NXE; reserved bit; LME change with PG = 1; `wrmsr` SVME = 0, then an unintercepted `stgi` | read = 02.EFER with SVME = 1; NXE toggle visible in 12.EFER after the reflect; `#GP`; `#GP`; SVME write accepted, `stgi` gives `#UD`, 12.EFER.SVME = 0 after the reflect, L1's EFER.SVME still 1 | 2 |
| MS2 VM_CR | `rdmsr` (L1 set DPD = 1); `wrmsr` R_INIT = 1; `wrmsr` SVMDIS = 1 | DPD = 1; L1 reads R_INIT = 1 afterwards; `#GP` | 2 |
| MS3 VM_HSAVE_PA | `wrmsr` P'; `wrmsr` P' + 8 | L1 reads P' afterwards; `#GP` | 2 |
| MS4 SVM_KEY | `rdmsr`; `wrmsr` | 0; ignored | 2 |
| MS5 TSC_RATIO | `rdmsr`; `wrmsr` | `#GP` both | 2 |
| MS6 PAT | CORE-SA-03/04; invalid encoding | as there; `#GP` | 2/3 |
| MS7 TSC | 12.TSC_OFFSET = 10¹²; `wrmsr` TSC = V; `rdtsc` | L2 reads ≥ V and < V + 10⁶; after the reflect L1's `rdtsc` ≈ V − 10¹² (+ elapsed) and L1's TSC_ADJUST moved by the same delta; 12.TSC_OFFSET unchanged; **[H]** 02.TSC_OFFSET = 01 + 12 at the next entry | 5 |
| MS8 TSC_ADJUST | `rdmsr`; `wrmsr` old + 10⁹ | L1's value; L1's TSC advanced by 10⁹ and its TSC_ADJUST = old + 10⁹ | 5 |
| MS9 SPEC_CTRL | CORE-SPEC-01 | no exit | 2 |
| MS10 x2APIC | `rdmsr` 802h, 808h; `wrmsr` 808h = 0x40; `wrmsr` 830h fixed IPI 0x55 to another CPU | L1's APIC id and TPR; L1 reads TPR 0x40 afterwards; the other CPU's L1 handler 0x55 runs once | 2 |
| MS11 APIC_BASE | `rdmsr` 1Bh | L1's value | 2 |
| MS12 TSC_DEADLINE | L1's LVT timer in deadline mode; 12.TSC_OFFSET = 10¹²; L2 arms `L1_TSC + 10⁶` (computed as its TSC − 10¹²) | the L1-level timer interrupt arrives ≈ 10⁶ ticks later (an L2-domain arming would be 10¹² ticks off) | 2 |
| MS13 MTRRcap | `rdmsr`; `wrmsr` | L1's value; `#GP` | 2 |
| MS14–MS17 | `wrmsr` MTRRdefType, a variable pair, a fixed range, SYSCFG MTRR bits; `rdmsr` | L1 reads the same values afterwards | 2 |
| MS18 AVIC doorbell | `rdmsr`/`wrmsr` C001_011Bh | `#GP` both | 2 |
| MS19 outside the ranges | MSR_PROT = 0: `rdmsr` 0x4000_0000 | `#GP` (the physical register's answer, passed through) | 2 |
| MS20 VMLOAD-set | CORE-X-MSR-06 | — | 2 |
| MS21 not intercepted by L0 | `wrmsr` PERF_CTR0 (C001_0004h) = X with the counter disabled | no exit (**[H]** zero 7Ch L2 exits); L1 reads X afterwards (shared live state) | 2 |

#### 2.3.3 L2 SVM instructions and the other L0-required exits

| Id | Ph | Kind | Setup | Stimulus in L2 | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-L2SVM-01 | 2 | P | 12 intercepts none of 82h/83h; NP = 0; `l2_svme` = 1 | `vmsave [P]` (P L1-physical); change FS base; `vmload [P']` with distinct values; read the live state | P holds L2's live VMLOAD set; after `vmload` the live set is P''s (DEC-15 "as if VMSAVE-virt"); **[H]** VMCB01 snapshot holds P''s values | 82h/83h step (4), DEC-15, CA40, CA41 |
| CORE-L2SVM-02 | 2 | P | as -01; L2 first `wrmsr` EFER.SVME = 0 | `vmload`, `vmsave`, `stgi`, `clgi`, `invlpga` | `#UD` for each (46h when 12 intercepts `#UD`) | 7Ah (2), 82h–85h (2)/(3), BK32 |
| CORE-L2SVM-03 | 2 | P | as -01 | `vmsave` with RAX misaligned; RAX = `1 << PA`; RAX in `CHUNK` | `#GP(0)`, `#GP(0)`; the chunk page still reads zeros and `vmload` from it zeroes the set | 82h/83h (4), §10 |
| CORE-L2SVM-04 | 2 | P | VMSAVE-virt advertised; 12 enables it with NP = 0 (and, Ph 3, with NP = 1 but L1 executing `VMRUN` from compatibility mode); 12 does not intercept VMLOAD/VMSAVE | `vmsave`, `vmload` | reflected 82h/83h anyway, with 02's E1/E2/nRIP (nRIP = next) — the §15.33.1 check failure from L1's view | 82h/83h (2), CA120, BK30, `exit-routing.md` §E |
| CORE-L2SVM-05 | 3 | A | VMSAVE-virt advertised; 12 enables it, NP = 1, L1 in 64-bit mode; no intercept | `vmsave` to L2-physical g mapped by L1's NPT to p | no exit (**[H]** zero 83h L2 exits; 02 0B8h bit 1 = 1 and the VMLOAD/VMSAVE intercepts clear); p holds the set; with g unmapped in L1's NPT: reflected 400h with E1 bit 32 and RW = 1, E2 = g, nRIP = 0 | CA120, 82h/83h (4) NP = 1, SEC-2 exception |
| CORE-L2SVM-06 | 2 | P | (a) 12 intercepts STGI and CLGI; (b) neither, no `vgif_l2` | `clgi`; `stgi` | (a) 85h, then 84h reflected, nRIP = next; (b) no reflect; **[H]** slot `l2_gif` = 0 after `clgi`, 1 after `stgi` (the V_IRQ consequence is EVT-L2GIF-01) | 84h/85h (1), (3), BK23 |
| CORE-L2SVM-07 | 2 | P | (a) 12 intercepts INVLPGA; (b) it does not; L2 maps VA v → P1, touches it, rewrites its PTE to P2 | `invlpga` (RAX = v, ECX = 1), then read v | (a) 7Ah reflected, nRIP = next; (b) reads P2; **[H]** the next L2 entry publishes 02.TLB_CONTROL = 03h (01h without FlushByAsid) and the following one 00h | 7Ah (1), (3), BK34, CA32, CA74 |
| CORE-L2SVM-08 | 2 | A/P | (a) SKINIT intercept; (b) none, `#UD` intercept; (c) none | `skinit` | (a) 86h; (b) synthesized 46h with nRIP = 0, DA count 0; (c) L2 `#UD` handler | 86h, 46h synthesized |
| CORE-L2SVM-09 | 2 | P | (a) VMMCALL intercepted (the `T-VMCB` default); (b) not intercepted | `vmmcall` with the `PULZ` `APIC_DUMP` word; then with RAX = 0x1234 | (a) both reflected as 81h (the `PULZ` word in 12.RAX — L1's intercept is enforced, DEC-21); (b) `APIC_DUMP` answered with status Ok and the buffer written through L2's paging, RIP advanced; 0x1234 → `#UD` in L2 (46h if 12 intercepts `#UD`) | 81h (1)–(3), DEC-21, OQ-4 interim |
| CORE-SHUT-01 | 2 | A | SHUTDOWN intercept | L2 triple fault (IDT limit 0, `ud2`) | 7Fh reflected; only EXITCODE is checked (save area undefined, B9, G-5); L1 continues and can run another L2 | 7Fh reflect, CA37 |
| CORE-HLT-01 | 2 | A | HLT intercept | `hlt` | 78h, RIP = `hlt`, nRIP = next | 78h (1), CA30 |
| CORE-HLT-02 | 2 | P | no HLT intercept; INTR intercept; L1 IF = 1 at `VMRUN` (gate `Static`) | `hlt`; 5 ms later another CPU sends an L1-level IPI to this CPU | synthesized 60h; 12.RIP = the instruction after `hlt` (HLT retired); **[H]** H1 shows the CPU parked (at most 3 exits during the 5 ms) | 78h (3), DEC-20 (phase-2 park) |
| CORE-INTR-01 | 2 | P | gate `Static` (INTR intercept, V_INTR_MASKING = 1, L1 IF = 1) | L2 spins; another CPU sends vector 0x61 to this CPU's L1 | synthesized 60h: E1 = E2 = 0, nRIP = 0, DA count 0, EII.V = 0; the vector is not consumed: after the reflect L1's `stgi; sti` takes 0x61 exactly once | 60h, `architecture.md` §7.3 row 2, §E |
| CORE-INTR-02 | 2 | P | gate `Closed` (L1 IF = 0 at `VMRUN`) | the same IPI during a 20 ms L2 loop | no exit during the loop; L2 reports normally; L1 then takes 0x61 once | §7.3 row 1, A-16 |
| CORE-INTR-03 | 2 | P, H | gate `Closed` | H7 `KICK` 10⁴ physical IPIs to this CPU during a 50 ms L2 loop | L2's loop result correct; no reflect; **[H]** H1 "Handle 60h" ≥ 1 and the loop time within 2× its undisturbed time | 60h Handle, §6.3, §8.1 |
| CORE-NMI-01 | 2 | P | NMI intercept | another CPU sends an NMI IPI to this CPU's L1 | synthesized 61h (E1 = E2 = nRIP = 0); after the reflect L1's `stgi` delivers the NMI to L1's handler exactly once | 61h, §7.4 |
| CORE-A19-01 | 2 | P | gate `Static`; `cli; clgi; self-IPI 0x62; sti; vmrun`; 12.EVENTINJ = {V, TYPE 0, vector 0x40} | — | synthesized 60h before any L2 instruction (L2's first instruction increments a counter: 0); 12.RIP = the initial RIP; 12.EII = the EVENTINJ value; 12.EVENTINJ.V per `expect.p3c` (default 0, CA117) | A-19, §5 step 6, BK36, CA102, CA117 |
| CORE-A19-02 | 2 | P | as -01 with EVENTINJ.V = 0 | — | 60h; 12.EII.V = 0 | A-19 |

#### 2.3.4 Event injection, EXITINTINFO, exceptions raised by L0

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-INJ-01 | 2 | A | 12.EVENTINJ = {V, TYPE 0, vector 0x40}; L2 IF = 0 | `RUN` | the 0x40 handler runs first, frame RIP = 12.RIP (injection is unconditional, F2); after the report 12.EVENTINJ.V per `expect.p3a` (default 0) | CA117, A13, A-04 |
| CORE-INJ-02 | 2 | A | TYPE 2 with vector field 0x55 | `RUN` | the vector-2 handler runs (gotcha 22) | CA117 |
| CORE-INJ-03 | 2 | A | TYPE 3 vector 13, EV = 1, error 0x1234; TYPE 3 vector 6, EV = 0 | `RUN` | handler 13 sees error code 0x1234 on its stack; handler 6 sees none | CA117 |
| CORE-INJ-04 | 2 | A | TYPE 4 vector 0x80; 12.nRIP = RIP + 2 | `RUN` | handler's frame RIP = 12.nRIP (gotcha 21) | CA117, CA126 |
| CORE-INJ-05 | 2 | A | TYPE 3 vectors 3 and 4 with 12.nRIP = RIP + 1 | `RUN` | frame RIP = 12.nRIP (V-11) | CA126 |
| CORE-INJ-06 | 2 | A | TYPE 0 vector 0x41 with IDT gate 0x41 not present; `#NP` intercept | `RUN` | 4Bh; E1 = 0x20B (IDT, EXT); EII = {V, TYPE 0, vector 0x41}; 12.EVENTINJ.V per `expect.p3b` | B7, CA102, CA117 |
| CORE-EII-01 | 2 | A | `#PF` intercept; IDT gate 0x42's handler on an unmapped L2 page | L2 `int 0x42` | 4Eh; E2 = the handler address; EII = {V, TYPE 4, vector 0x42}; nRIP as the oracle records | B7, CA102 |
| CORE-EII-02 | 2 | P, H | gate `Closed`; IDT handler 0x43 counts and `iretq` | L2 executes `int 0x43` 10⁶ times while H7 `KICK` sends an IPI every 10 µs | handler count = 10⁶ exactly; every frame RIP is the instruction after its `int`; no reflect; **[H]** H1 `l2_pending` re-injections > 0 (physical INTR exits during soft-int delivery re-injected with their next RIP) | F1, I-7, BK21, `exit-routing.md` Issue 11 |
| CORE-RAISE-01 | 2 | P | (a) `#GP` intercept; (b) none | L2 `rdmsr` C000_0104h (TSC_RATIO) | (a) synthesized 4Dh: E1 = 0, E2 = 0, nRIP = 0, DA count 0, EII.V = 0, 12.RIP = the `rdmsr`; (b) L2's `#GP` handler, error 0, RIP = the `rdmsr` | `raise_in_l2`, §7.5, `exit-routing.md` §E 40h+v |
| CORE-RAISE-02 | 2 | P | L2 RFLAGS.TF = 1; CPUID not intercepted; (a) `#DB` intercept; (b) none | `cpuid` | (a) synthesized 41h after L0 emulated CPUID: 12.RIP = after `cpuid`, 12.DR6.BS = 1; (b) L2's `#DB` handler, frame RIP after `cpuid` | `Completion` owed `#DB` through `raise_in_l2`, 41h |

#### 2.3.5 Slots, clean bits, placement, ASIDs, TLB control, TSC, pause filter, decode assists

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-CLEAN-01 | 2 | P | fresh VMCB12 | `RUN`; then set 12.clean = 0xFFFF_FFFF and change 12.CR4.PGE without clearing the CRx bit; `RUN` | **[H]** first entry publishes 02.clean = 0; phases 2–5: L2 sees the new CR4 (every group re-read); phase ≥ 6: L2 sees the old CR4 (hint honored, G2/G17) | DEC-09, G-1, G-2, CA124, BK17 |
| CORE-CLEAN-02 | 6 | P | 12.clean = all ones after a first run | change, one per sub-case, each field no clean bit covers: RIP, RSP, RAX, RFLAGS, EVENTINJ, TLB_CONTROL, INTERRUPT_SHADOW, V_TPR/V_IRQ (060h), PAUSE threshold (03Ch), NP_ENABLE 0 → 1 with a valid N_CR3, VMSAVE-virt enable, CLEAR_RAP, VGIF_EN, V_NMI_ENABLE | each change takes effect on this entry (G-1, `state-mapping.md` Issue 11) | G-1 always-read set |
| CORE-CLEAN-03 | 6 | P, H | steady VMCB12 | nested entries that change exactly one group | **[H]** 02.clean published with exactly that group's bit clear; groups L0 did not write stay set | G-2, BK38 |
| CORE-SLOT-01 | 2 | P, H | VMCB12s A, B on one CPU | A, B, A, B … ×1 000 | all results correct; **[H]** slot misses = 2, hits = 998 | DEC-02, BK10 |
| CORE-SLOT-02 | 2 | P, H | five VMCB12s | round robin ×100 | all correct; **[H]** misses = 500, evictions = 496; 02.clean = 0 on every entry | DEC-02 (4 slots, LRU), BK10, BK16, BK17 |
| CORE-SLOT-03 | 2 | P | VMCB12 copied from V to V' | `RUN(V')` | correct; **[H]** a miss (new identity) with clean = 0 | BK16 |
| CORE-EPOCH-01 | 2 | P, H | cached slot | H5 `ForceTighten`, then `RUN` | correct; **[H]** VMCB12 re-resolutions + 1, composer epoch + 1, 02.TLB_CONTROL = 01h on that entry | BK16, `nested-npt.md` §6.6, CA74 (partition flush) |
| CORE-ASID-01 | 2 | P, H | 12.ASID = a for a ∈ {1, 2, N − 1} | `RUN` | **[H]** 02.ASID = BASE + a − 1 (BASE, N from H1); two CPUs with the same a get the same hardware ASID | DEC-08, SEC-5, CA73 |
| CORE-TLB-01 | 2 | P, H | 12.TLB_CONTROL ∈ {00h, 01h, 03h, 07h, 02h, 05h, FFh} | `RUN`, then a second L2 entry after an L0-handled exit (H7 `KICK`) | **[H]** first L2 entry 02.TLB_CONTROL = {00h, 01h, 03h, 07h, 01h, 01h, 01h} (03h/07h → 01h without FlushByAsid); later entries 00h | CA74, A-26, DEC-27 |
| CORE-TLB-02 | 2 | A | NP = 0; L2 maps v → P1 (non-global) and touches it; L1 rewrites that PTE (in L1 memory) to P2 | `RUN` with 12.TLB_CONTROL = 03h, then 01h, then 07h | L2 reads P2 in every case | CA74 behaviour, D2 |
| CORE-TLB-03 | 2 | A | as -02 | L1 `invlpga v, a` (a = 12.ASID), then `RUN` with TLB_CONTROL = 0 | L2 reads P2 | DEC-08 INVLPGA mapping, §4.1 |
| CORE-TSC-01 | 2 | A | 12.TSC_OFFSET = D (D = 10¹², then −10¹²) | L1 `rdtsc` (t0) just before `VMRUN`; L2 `rdtsc` (t2) first instruction; L1 `rdtsc` (t1) after the reflect | t0 + D ≤ t2 ≤ t1 + D; with RDTSC intercepted, 6Eh reflected instead; **[H]** 02.TSC_OFFSET = 01.TSC_OFFSET + D (wrapping) | DEC-19, SEC-8, CA20, CA72 |
| CORE-PAUSE-01 | 5 | A | PauseFilter advertised; PAUSE intercept; count C = 100 (and threshold T when PauseFilterThreshold is advertised) | L2 executes `pause` in a tight counting loop; then a loop with each `pause` separated by 10·T cycles | the number of `pause`s before 77h equals the oracle's for C (A-09); slow loop: no exit; 12.PAUSE_FILTER_COUNT unchanged after the exit (not written, gotcha 25) | CA29, CA68, CA69, 77h, task 5.3 |
| CORE-PAUSE-02 | 5 | P, H | count/threshold set but no PAUSE intercept | L2 pauses | no exit; **[H]** 02 count and threshold = 0 | CA68, CA69 |
| CORE-DA-01 | 5 | A | every reflected code of §2.3.2 | the same stimuli; plus, on one slot, a data-`#PF` intercept immediately followed by a synthesized exit (CORE-RAISE-01 (a), CORE-INTR-01) | 12.nRIP and 12.DA count/bytes equal the oracle's for each hardware exit (bytes compared up to the count; count 0 on every non-`#PF`/NPF exit, gotcha 20); the synthesized exits show nRIP = 0 and count 0 although the previous exit had non-zero values | task 5.4, CA126–CA128, G-6, `exit-routing.md` Issue 10 |

#### 2.3.6 Masking and the SEC rules

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-MASK-01 | 2 (5 for the full audit, task 5.6) | P, H | one masked bit per sub-case: exception bits 2 and 9; 8Fh–9Fh positions; A5h (bus lock), A6h (IDLE_HLT), A7h–BFh; A4h without TlbiCtl; 060h bit 10 and the reserved 060h/068h/090h/0B8h/0C0h bits; every NE-21/NE-22 enable | `RUN`; L2 executes the stimulus that would trigger the masked intercept where one exists (`hlt` for IDLE_HLT, `tlbsync`) | accepted (L2 reports); never an exit with a masked code; **[H]** the bit is 0 in VMCB02 and in the slot's route words | `exit-routing.md` §A `ACCEPTED`, 42h, 49h, 8Fh–9Fh, A4h (masked), A5h–BFh, CA5, CA53–CA58, CA64–CA67, CA81, CA84, CA87, CA91, CA95, CA97, CA98, CA111, CA113, CA123, CA125, SEC-6, G-7 |
| CORE-MASK-02 | 2 | P, H | 12's six intercept words random (10⁴ seeds) with V_INTR_MASKING = 1 (and = 0 from Ph 4), VGIF/VMSAVE-virt on and off | `RUN` | **[H]** 02's words = (12 ∩ `ACCEPTED` ∖ `STRIP_02`) ∪ `L0_REQUIRED_02` adjusted by `VMSAVE_VIRT_OFF`/`VGIF_OFF` ∪ `CR8_ACCESS` (when V_INTR_MASKING = 0) — the formula of `exit-routing.md` §A; route `reflect` = 12 ∩ `ACCEPTED` ∖ `L0_OWNED`, `decide` = `CONDITIONAL` ∪ dep | I-2, SEC-2, CA1–CA66 route cells, CA8, CA9 (stripped), BK12 |
| CORE-SEC-01 | 2 | P, H | every test of §2.3–§2.5 | — | HEALTH (SEC audit clean) plus the direct snapshot checks: 02.NP_ENABLE = 1; 02.N_CR3 = the partition root (NP = 0) or a live composed root (NP = 1); 02.V_INTR_MASKING = 1 even when 12's is 0; AVIC, VMSA, GHCB fields 0; 02.TSC_OFFSET = 01 + 12 | SEC-1–SEC-10, I-1, I-8 |

#### 2.3.7 Destructive L0-failure tests (each consumes one AP, run last)

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-DESTR-01 | 2 | P, H | valid VMCB12 | H5 `CorruptNextVmcb02`, `RUN` | hardware `VMEXIT_INVALID` on VMCB02: pulzar logs the `invalid::check(VMCB02, Limits::host())` verdict naming the VMRUN intercept and stops that vCPU; 12.EXITCODE never becomes −1 (L1 is not blamed, B10); **[H]** H1(AP) `vmcb02_hw_invalid` = 1, `stops` = 1; every other CPU healthy | −1 row, DEC-17, task 2.11 |
| CORE-DESTR-02 | 2 | P, H | valid VMCB12 | H5 `OverrideNextExitCode(0x401)`, then (another AP) `(0x62)`, then `(0x63)` | each: "unexpected exit code" diagnostic and the vCPU stops (never reflected, never resumed) | 401h (chain), 62h, 63h (hardware form), DEC-17, `architecture.md` §10 |
| CORE-DESTR-03 | 4 | P | no SHUTDOWN intercept in 12 | L2 triple fault | L1's vCPU shuts down (A-18, gotcha 14): the AP stops; pulzar logs the shutdown; other CPUs healthy | 7Fh unintercepted, CA37, task 4.8 |

### 2.4 Suite "npt" (phase 3)

VMCB12.NP_ENABLE = 1 unless noted. L1's NPT is built by `NptBuilder` (§2.1.6);
by default it is the `Long4` identity of the L2 arena with 4 KiB leaves, so an
L2-physical address g equals the L1-physical address p, and L2 runs `P64`
with its own identity page tables. Every L1 page carries its own address as a
marker in its first quadword, so any read proves which host page answered.

**Synthesized-NPF expectation** ("NPF-OK(bits)"), `nested-npt.md` §7.1: 12.EXITCODE =
400h; 12.E1 = P (bit 0, the failing L1 entry was present) | RW (bit 1, write or
walk-write) | US (bit 2, always 1) | RSV (bit 3) | ID (bit 4, fetch) | bit 32
(final translation) or bit 33 (L2 page-table walk) as hardware reported in
VMCB02; bit 37 and every other bit 0; 12.E2 = g; 12.nRIP = 0; DA count and
bytes = hardware's for data faults, count 0 for fetches (gotcha 43); 12.EII as
in delivery; REFLECT-OK.

#### 2.4.1 Faults that belong to L1

| Id | Ph | Kind | L1 NPT setup (per sub-case) | L2 stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| NPT-L1F-01 | 3 | A | entry for g not present at level k, for every level of every format (`Long4` 4 levels, `Long5` 5, `Pae3` 3, `Legacy2` 2) | read g | NPF-OK(US \| bit 32), P = 0 | 400h L1 class, E5 |
| NPT-L1F-02 | 3 | A | reserved bit (a bit ≥ L1's PA width; PS in a PML4E; NX with L1 EFER.NXE = 0) at each level | read g | NPF-OK(P \| US \| RSV \| bit 32) | E9, `nested-npt.md` §2.1 |
| NPT-L1F-03 | 3 | A | U/S = 0 at level k | read g | NPF-OK(P \| US \| bit 32) — every nested access is a user access (E4) | E4 |
| NPT-L1F-04 | 3 | A | leaf W = 0 | write g | NPF-OK(P \| RW \| US \| bit 32); DA bytes = the store | E4 |
| NPT-L1F-05 | 3 | A | L1 maps the page holding L2's own PTE for VA v read-only | L2 reads v (the walk sets A in L2's PTE: a nested write) | NPF-OK(P \| RW \| US \| bit 33), E2 = the L2-physical address of the L2 page-table entry being updated | walk-write, E4, E5 bit 33 |
| NPT-L1F-06 | 3 | A | leaf NX = 1 with L1 EFER.NXE = 1; the same with NXE = 0 | fetch from g | NXE = 1: NPF-OK(P \| US \| ID \| bit 32), DA count 0; NXE = 0: RSV fault (bit 63 reserved) | `RootKey.nxe`, E2, gotcha 43 |
| NPT-L1F-07 | 3 | A | L2's page table maps v → g, g not present in L1's NPT; separately L2's own PTE for v not present | L2 reads v | first case: NPF (bit 32) reflected, never an L2 `#PF`; second: L2 `#PF` (reflected 4Eh if intercepted) with no NPF — the architectural step order (E6, `nested-npt.md` §7.4) | E6 |
| NPT-L1F-08 | 3 | A | L1 NPT table page for g placed in `CHUNK`; separately in `HOLE` | read g | NPF-OK(US \| bit 32), P = 0 (the walk reads zeros = not present, `nested-npt.md` §2.1, `architecture.md` §10) | SEC-1 for NPT reads |

#### 2.4.2 Faults that belong to L0

| Id | Ph | Kind | Setup | L2 stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| NPT-L0-01 | 3 | A | fresh root | touch 4 096 pages once | no reflect; every read returns the page's marker; **[H]** fills = 4 096 minus the pages covered by larger composed leaves, spurious ≈ 0 | `nested-npt.md` §5, §7.2 |
| NPT-L0-02 | 3 | A | L1 leaves with D = 0 | read page x, then write x | both succeed without reflect; after the write L1 sees D = 1 in its leaf (and A = 1 on every entry of the chain); after only the read, D = 0 | §4 step 4 (W needs D), §4.3 |
| NPT-L0-03 | 3 | A | L1 clears A on its chain entries and D on a leaf, flushes (TLB_CONTROL = 03h) | L2 reads, then writes the page | A is set again on every entry, D again on the leaf — the observable behavior of hardware (E4) | §4.3, E4 |
| NPT-L0-04 | 3 | P | L1 NPT maps g → a `CHUNK` page (L1-physical) | read g; write 0x77 to g; read g | reads 0; the write is stepped over (RIP advanced, no fault, no reflect); read still 0 | §7.3 chunk write, `exits/src/nested.rs:215` `step_over` |
| NPT-L0-05 | 3 | P | L1 NPT maps g → `HOLE` | the same accesses from L2 and, separately, directly from L1 | L2 observes exactly what L1 observes for that L1-physical address (value, stepped-over write or fault) | §7.3 "nothing", `nested-npt.md` §2.2 |
| NPT-L0-06 | 5 | P | L1 NPT maps g → `E1000E_BAR0` (identity of the page) | L2 reads the receive-address registers RAL0/RAH0 (offsets 5400h/5404h); L1 reads the same registers | L2's values equal L1's — the spoofed MAC (the interposition answers L2 as it answers L1); no reflect; **[H]** the device model saw the L2 accesses | DEC-18, task 5.1, S3 (spoofing) |
| NPT-L0-07 | 3 | P | L1 NPT maps g → one of L1's own NPT table pages (tracked by L0), writable | L2 reads g; L2 writes g | read: the table page's contents, no reflect; write: performed (L1 sees it afterwards); **[H]** untrack + 1 and the root enters flush-on-flush mode (`nested-npt.md` §7.3, phase-3 rule); further L2 writes to g do not exit | §7.3 tracked page written by L2, 400h (see the last section) |
| NPT-L0-08 | 5 | P | `Long5` L1 NPT (LA57 host); L2 physical address ≥ 2⁴⁸ mapped by L1 | L2 touches it | destructive: handled as L0-unmappable with a diagnostic (R-9, DEC-26, task 5.10) — pulzar logs it and the vCPU stops as `unaddressable` does for L1 today (`crates/exits/src/nested.rs:116-122`); run last on an AP | R-9, DEC-26 |
| NPT-NP0-01 | 2 | P | NP = 0; L2's page tables map v → `CHUNK` (L1-physical) | read v; write v | reads 0; the write is stepped over — L0's `exits::npf` path in L2 context (`nested-npt.md` §10) | 400h with NP = 0 |

#### 2.4.3 Page sizes, formats, memory types

| Id | Ph | Kind | Setup | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| NPT-SIZE-01 | 3 | A | L1 leaf size ∈ {4 KiB, 2 MiB, 1 GiB} × the L0 run around the target ∈ {1 GiB identity RAM, a 2 MiB region split by a tracked page, a 4 KiB region next to `CHUNK`} (nine combinations; the 1 GiB L1 leaf needs the high arena or a 1 GiB-aligned low range) | L2 reads the marker of every 4 KiB page of the leaf at offsets 0, 8, 0xFF8 | every read returns the right marker; **[H]** H3 reports composed leaves of size min(L1 leaf, L0 run, tracking constraint) (`nested-npt.md` §4 step 3; E3 makes the choice invisible) | §4 step 3, E3 |
| NPT-FMT-01 | 3 | A | L1 switches itself to legacy paging (PSE on), PAE paging, 4-level, 5-level (if LA57) and executes `VMRUN` from that mode with a `Legacy2`/`Pae3`/`Long4`/`Long5` NPT (4 MiB, 2 MiB, 1 GiB leaves where the format has them) | NPT-L0-01's touches and NPT-L1F-01's faults | correct translation; faults reflected with the right bits in every format; **[H]** a distinct root per format (`RootKey.format`) | E2, DEC-26, §3 |
| NPT-MT-01 | 3 | A, H | L1 PAT entry 1 = UC; L1 leaf for g selects index 1 (PWT); 12.G_PAT default (WB) | L2 reads g 10⁴ times; the same for a WB page | **[H]** H3 memory type of g's composed leaf = UC encoded with the host `PAT_POLICY` index; the UC loop is ≥ 10× slower than the WB loop | §4.4, E7 |
| NPT-MT-02 | 3 | P, H | as -01 | L1 changes its PAT entry 1 to WT and resumes L2 | **[H]** a new root (roots created + 1, `RootKey.l1_pat`); the leaf now WT | §3 RootKey, §4.4 |

#### 2.4.4 Coherence: write tracking and flush points

| Id | Ph | Kind | Setup | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| NPT-TRK-01 | 3 | A | g → p1, touched by L2 | L1 remaps g → p2 in its NPT, `RUN` with TLB_CONTROL = 03h | L2 reads p2's marker | §6.4, §6.5 |
| NPT-TRK-02 | 3 | A | as -01 | L1 remaps without a flush (TLB_CONTROL = 0, same ASID), `RUN`; then `RUN` with 03h | first run: p1 or p2 (both allowed, I-3 clause 1); second: p2 only | I-3, D5 |
| NPT-TRK-03 | 3 | A | g not present, then made present; separately read-only then made writable | L1 upgrades without a flush, `RUN` | the access succeeds without any flush (D5: upgrades re-walk) | §6.7 upgrades |
| NPT-TRK-04 | 3 | A | the L1 edit is a `lock cmpxchg` (and, sub-cases, `xchg`, `lock or`, `cmpxchg16b` on an entry pair, a plain `mov`) on a tracked page | L1 edits, flushes | each instruction's architectural result on the L1 entry is exact (compare the whole 16 bytes around it), flags/RAX of `cmpxchg` correct, L2 sees the new mapping after the flush; **[H]** trapped writes = number of edits | R-3, §6.4, `nested::track`, `exit-routing.md` §D 400h Tracked |
| NPT-TRK-05 | 3 | P, H | a leaf table page takes 40 writes with no fill in between | L1 writes the same entry 40 times, then flushes | the mapping after the flush is the last one written; **[H]** a write-flood event: phase 3–5 the root goes to flush-on-flush; phase ≥ 6 the page goes Unsynced (§6.2) | §6.4 step 3, BN-5 |
| NPT-FLUSH-01 | 3 | P, H | shadowed pages pending protection (fresh root, 100 new table pages) | `RUN` with TLB_CONTROL = 03h; with ASID changed; L1 `invlpga` | **[H]** each is a flush point; the first after the pages were shadowed runs one batch barrier and resyncs (pending → 0, barriers + 1, resyncs = pending count); later flush points with nothing pending run no barrier | §6.3, §6.5, CA73, CA74, BK33 |
| NPT-FLUSH-02 | 3 | P, H | more than 64 pages become pending without any flush | L2 touches 80 new 2 MiB regions (80 new table pages) | **[H]** a batch barrier runs when `pending` passes 64 (§6.3 step 3) | §6.3 |
| NPT-FLUSH-03 | 3 | P, H | tracking budget exhausted (`tiny-pool` build) | L2 touches enough leaf tables to exceed 32 split frames | **[H]** root in flush-on-flush mode; a later L1 remap is visible after its flush (the root is zapped at the flush point); correctness unchanged | §6.2 fallback, task 3.9 |
| NPT-ROOT-01 | 3 | P, H | all CPUs run L2s with the same L1 NPT root | each touches a disjoint quarter | **[H]** one root live; fills from every CPU into it | M-2, `nested-npt.md` §3 |
| NPT-ROOT-02 | 3 | P, H | L1 alternates two L2 VMs (two N_CR3) on one CPU, 100 times | touches | **[H]** after warm-up no new fills (both roots stay warm: referenced or on the LRU of 16) | §3 warm roots |
| NPT-TIGHT-01 | 3 | P, H | L2 running on every CPU | H5 `ForceTighten` | **[H]** every root zapped, epoch + 1, 02.TLB_CONTROL = 01h on each CPU's next L2 entry; L2 keeps computing correctly (refills) | §6.6, M-8, I-3 clause 2 |
| NPT-EII-01 | 3 | P, H | L2 IDT gate 0x44's handler page and stack page are present in L1's NPT but not yet composed | L2 `int 0x44` | the handler runs exactly once with frame RIP = the instruction after `int`; no reflect; **[H]** an NPF fill with `l2_pending` set and a recorded next RIP | `architecture.md` §6.2 step 3, task 3.4b, BK21, CA126 |
| NPT-POOL-01 | 3 | P, H | `tiny-pool` build | L2 touches 1 GiB (4 KiB L1 leaves) three times while computing a checksum | checksums correct; **[H]** reclamations > 0, no allocation failure, fills resumed after each | §8.3, M-11, task 3.9 |
| NPT-POOL-02 | 3 | P, H | normal build; baseline H1 pool in-use | 100 cycles: build a new L1 NPT and VMCB12, run L2 over 64 MiB, abandon both; then L1 clears EFER.SVME and H5 `ForceReclaim` | **[H]** in-use returns to the baseline (the warm-root LRU and slot references drained — see the last section for the criterion) | phase-3 verification (no pool leak) |
| NPT-POOL-03 | 3 | P, H | `tiny-pool`, H5 `StarvePool(8)` | L2 touches 8 new regions | every fill completes from the per-CPU reserve (no failure, `nested-npt.md` §8.2) | §8.2 |

### 2.5 Suite "events" (phase 4)

Terms: *IPI to L1* = another CPU's L1 sends a fixed IPI to this CPU's L1 APIC id
(delivered by pulzar's controller model; the CPU at L2 is kicked, §8.2);
*gate* per `architecture.md` §7.3; a *ready loop* is an L2 loop that stores a
progress counter to the result page every iteration.

#### 2.5.1 The L1-level interrupt gate (`architecture.md` §7.3 table, row by row)

| Id | Ph | Kind | 12.INTR / 12.V_INTR_MASKING / L1 IF at `VMRUN` | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| EVT-GATE-01 | 2 | P | any / 1 / 0 (`Closed`) | IPI to L1 during a 20 ms ready loop with L2 IF = 1 | no exit, no injection; the vector is taken by L1 after it re-enables interrupts (A-16) | row 1, BK13 |
| EVT-GATE-02 | 2 | P | 1 / 1 / 1 (`Static`) | IPI to L1 | synthesized 60h at the next L2 entry (E1 = E2 = nRIP = DA = 0); vector still pending in L1 | row 2 (= CORE-INTR-01) |
| EVT-GATE-03 | 4 | P | 0 / 1 / 1 (`Static`) | IPI 0x63 to L1 while L2 runs with IF = 0 | L2's handler 0x63 runs (physical-level interrupts are not masked by L2's IF with V_INTR_MASKING = 1, [APM2 §15.21.1 p.554]); the handler's `wrmsr 80Bh` (EOI) retires it in L1's controller (L1 afterwards reads ISR 0x63 clear; L1's own handler 0x63 never runs) | row 3, task 4.2, MS10 EOI |
| EVT-GATE-04 | 4 | P | 1 / 0 / — (`Dynamic`) | L2: `cli`; ready loop; IPI to L1 sent; `sti; nop; nop` | no exit while IF = 0; synthesized 60h with 12.RIP = the second `nop` (after the STI shadow) | row 4, task 4.1, V_IRQ window |
| EVT-GATE-05 | 4 | P | 0 / 0 / — (`Dynamic`) | as -04 | L2's handler runs with frame RIP = the second `nop` | row 5 |

#### 2.5.2 Interrupt shadow across transitions

| Id | Ph | Kind | Setup | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| EVT-SHADOW-01 | 4 | P | gate `Static` without INTR intercept; an IPI to L1 already pending at `VMRUN`; 12.INTERRUPT_SHADOW = 1, L2 IF = 1 | `RUN` | the injection waits for the shadow: L2's handler frame RIP = the second L2 instruction | F6, CA96, `architecture.md` §7.3 "L2's interrupt shadow" |
| EVT-SHADOW-02 | 4 | P | gate `Static` with INTR intercept; the same pending IPI; 12.INTERRUPT_SHADOW = 1 | `RUN` | per `architecture.md` §7.3 the exit to L1 ignores the shadow: synthesized 60h before any L2 instruction, 12.INTERRUPT_SHADOW = 1 written back, 12.RIP = the initial RIP (the oracle run reports what hardware does; see the last section) | §7.3, CA96 writeback |
| EVT-SHADOW-03 | 2 | A | CPUID intercept | L2 `sti; cpuid` (IF was 0) | 72h with 12.INTERRUPT_SHADOW = 1 and 12.RFLAGS.IF = 1 | CA96 (← 02), F6 |
| EVT-SHADOW-04 | 2 | A | `cli; clgi; self-IPI; sti; vmrun` with a valid VMCB12 whose L2 reports at once | after the reflect: `stgi; nop; nop` | the self-IPI's frame RIP = the first `nop` (VMCB01's shadow cleared at the emulated exit, as SURF-VMRUN-05 for the INVALID case) | CA96 (01 ← 0), Issue 4 of `state-mapping.md` |

#### 2.5.3 V_IRQ from L1 to L2, the L0 window, GIF for L2

| Id | Ph | Kind | Setup (VMCB12) | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| EVT-VIRQ-01 | 2 | A | V_IRQ = 1, vector 0x50, V_INTR_PRIO = 5, V_TPR = 4, V_IGN_TPR = 0; L2 IF = 1 | `RUN` | handler 0x50 runs; after the report 12.V_IRQ = 0 (taken) and 12.V_TPR = 4 | CA78, CA79, CA85, CA86, CA94 |
| EVT-VIRQ-02 | 2 | A | prio 4, V_TPR = 4 | L2 spins, then `mov cr8, 3` | no delivery until CR8 = 3, then handler 0x50; 12.V_TPR = 3 | CA78 (CR8 = V_TPR), CA85 |
| EVT-VIRQ-03 | 2 | A | prio 0, V_TPR = 15, V_IGN_TPR = 1 | `RUN` | delivered | CA86 |
| EVT-VIRQ-04 | 2 | A | VINTR intercept; V_IRQ = 1; L2 IF = 0 | L2 `sti; nop` | 64h reflected with 12.V_IRQ = 1 (F4) | 64h (2), CA10 |
| EVT-VIRQ-05 | 2 | A | V_IRQ = 1 vector 0x51 whose IDT gate is not present; `#NP` intercept | `RUN` | 4Bh with EII = {V, TYPE 0, vector 0x51} and 12.V_IRQ = 0 (F4) | F4, CA79 |
| EVT-VMUX-01 | 4 | P | V_INTR_MASKING = 0, INTR intercept, V_IRQ = 1 (vector 0x52, prio 2, V_IGN_TPR = 0); L2 `cli` | IPI 0x64 to L1; L2 later `sti; nop; nop` | synthesized 60h after the shadow; 12 written back with V_IRQ = 1, vector 0x52, prio 2, V_IGN_TPR = 0 — L0's window never visible (F3); **[H]** during the window (every-entry snapshot) 02.V_IRQ = 1, V_IGN_TPR = 1, VINTR intercept set, slot `v_irq` = L0Window | DEC-11, 64h (1), CA79, CA10, BK22 |
| EVT-VMUX-02 | 4 | P | as -01 without INTR intercept | as -01 | L2 handler 0x64 runs after the shadow, then (after its `iretq`) handler 0x52 (L1's request restored) | 64h (1), BK22 |
| EVT-L2GIF-01 | 4 | P | no `vgif_l2`; 12 intercepts neither STGI nor CLGI; V_IRQ = 1 vector 0x53, L2 IF = 0 at entry | L2: `clgi; sti`; a 1 ms loop; `stgi; nop` | handler 0x53 runs only after `stgi` (frame RIP = the `nop`); **[H]** slot `v_irq` = Parked while `l2_gif` = 0; with host VGIF, 02.VGIF_EN = 1 internally and V_GIF = 0 during the wait, never written to 12 | DEC-15, `architecture.md` §4.2, CA79, CA82, BK22, BK23 |
| EVT-L2GIF-02 | 4 | P | as -01 plus a gate-`Static` L1-level IPI without INTR intercept | IPI while L2's GIF = 0 | the L1-level injection also waits for `stgi` | §4.2 last sentence |
| EVT-VGIF-01 | 4 | A | VGIF advertised; 12.VGIF_EN = 1, V_GIF = 0, V_IRQ = 1; no STGI intercept | L2 `stgi; nop` | handler after `stgi`; 12.V_GIF = 1 written back; with the STGI intercept set instead: 84h reflected (intercept precedence, gotcha 29) | CA80, CA89, CA42, 84h (1) |

#### 2.5.4 NMIs

| Id | Ph | Kind | Setup | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| EVT-NMI-01 | 2 | P | NMI intercept | NMI IPI to L1 | = CORE-NMI-01 | 61h synthesized |
| EVT-NMI-02 | 4 | P | no NMI intercept, no vNMI for L2 | NMI to L1; while L2's NMI handler spins, a second NMI to L1 | first: L2 NMI handler (vector 2); the second is held until that handler's `iretq` retires, then the handler runs again; **[H]** `l2_nmi_window` armed; 02 IRET intercept set by L0 until the IRET retires | 61h (clear branch), 74h (1), CA26, BK29, BK31, task 4.3 |
| EVT-NMI-03 | 4 | P | as -02 plus the IRET intercept in 12 | the same | L2's `iretq` first reflects 74h to L1 (RIP = the `iretq`); after L1 resumes, the IRET executes and the second NMI is injected | 74h (1) with 12's bit, DYN_IRET |
| EVT-NMI-04 | 4 | A | L1 executes `VMRUN` inside its own NMI handler (NMI-blocked); NMI intercept | NMI to L1 during a 10 ms L2 loop | no 61h during the loop; the NMI reaches L1 only after L1's `iretq` from its handler (A-17 as decided in §7.4) | §7.4, A-17 |
| EVT-NMI-05 | 4 | A | vNMI advertised; 12.V_NMI_ENABLE = 1 with the NMI intercept, V_NMI = 1 | L2 NMI handler reports from inside; later `iretq` and reports again | handler runs (hardware vNMI); first report: 12.V_NMI = 0, V_NMI_MASK = 1; second: V_NMI_MASK = 0; an EVENTINJ NMI with vNMI sets V_NMI_MASK (CA83) | CA82, CA83, CA90, NE-20 |

#### 2.5.5 INIT, startup, `#SX`

The coordinator sends INIT (and SIPI when the test expects a reset) to an AP
that runs L2.

| Id | Ph | Kind | Setup | Expected | Covers |
|---|---|---|---|---|---|
| EVT-INIT-01 | 4 | P | 12 intercepts INIT | synthesized 63h (E1 = E2 = nRIP = 0); L1 on the AP continues its handler; when it executes `stgi` the AP resets (INIT stays pending until GIF = 1, Tbl.15-12) and waits for SIPI; after SIPI its virtual SVM MSRs are reset (as SURF-MSRRESET-01) and **[H]** every slot identity is dropped, `level` = L1 | 63h (1), F9, BK1, BK2–BK5, BK16 |
| EVT-INIT-02 | 4 | P | 12 does not intercept INIT; L1 VM_CR.R_INIT = 1; (a) 12 intercepts `#SX`; (b) not | (a) synthesized 5Eh: E1 = 1, E2 = 0, nRIP = 0, DA count 0; (b) L2's vector-30 handler with error code 1; in both the AP does not reset (INIT consumed) | 63h (2), 5Eh, `exit-routing.md` Issue 3 |
| EVT-INIT-03 | 4 | P | no INIT intercept, R_INIT = 0 | the AP resets and waits for SIPI; **[H]** `Nested::reset` ran (slots dropped, level L1) | 63h (3), §D "INIT/startup", task 2.10 |
| EVT-INIT-04 | 4 | A | the AP runs L1 with GIF = 0 (after `clgi`), R_INIT = 0 | INIT held until the AP executes `stgi`, then the reset | §7.2 (INIT held while GIF = 0), F8 |
| EVT-INIT-05 | 4 | A | the AP runs L1 with GIF = 1 and R_INIT = 1 | `#SX` (vector 30, error 1) in L1; no reset | §3.2 R_INIT, F9 |

#### 2.5.6 HLT in L2 not intercepted (DEC-20)

Each: 12 does not intercept HLT; L2 executes `hlt` with IF = 1; the waker
arrives 5 ms later; **[H]** the CPU was parked (≤ 3 exits during the wait).

| Id | Ph | Kind | Waker | Expected | Covers |
|---|---|---|---|---|---|
| EVT-HLT-01 | 4 | P | L1-level IPI from another CPU, gate `Static` with the INTR intercept | synthesized 60h, 12.RIP = the instruction after `hlt` | DEC-20 "something that must exit to L1" |
| EVT-HLT-02 | 4 | P | L1-level IPI, gate `Static`, no INTR intercept | L2's handler runs, frame RIP after `hlt` | DEC-20 "deliverable to L2" |
| EVT-HLT-03 | 4 | P | 12.V_IRQ = 1 with prio > V_TPR, L2 IF = 0; L2 executes `sti; hlt` (the STI shadow lets `hlt` execute with the request pending; no 5 ms wait) | the HLT exit is not parked because L1's V_IRQ request is deliverable: the handler for V_IRQ's vector runs at once with frame RIP after `hlt` (**[H]** 0 parks) | union predicate "L1's V_IRQ request" |
| EVT-HLT-04 | 4 | P | L1-level NMI without NMI intercept | L2's NMI handler, frame RIP after `hlt` | "an L2 NMI" |
| EVT-HLT-05 | 4 | P | INIT, no INIT intercept, R_INIT = 0 | the AP resets | "INIT/startup for L1's vCPU" |

#### 2.5.7 Debug traps around `VMRUN`, CR8

| Id | Ph | Kind | Setup | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| EVT-DBG-01 | 4 | A | L1 RFLAGS.TF = 1 at `VMRUN` | `RUN` of an L2 that reports | after the reflect, one `#DB` trap in L1 with DR6.BS = 1 and frame RIP = the instruction after `VMRUN` (A19) | BK9, `architecture.md` §6.1 step 3, task 4.7 |
| EVT-DBG-02 | 4 | A | 12.RFLAGS.RF = 1, DR0 execute breakpoint on L2's first instruction (DR0–DR3 are shared live state), 12.DR7 enabling it; `#DB` intercept | `RUN` | no `#DB` at the first instruction (RF suppresses it); with RF = 0: 41h with 12.RIP = the first instruction | A19 (L2 RF), SA64 |
| EVT-DBG-03 | 4 | A | 12.RFLAGS.TF = 1; `#DB` intercept | `RUN` | 41h after exactly one L2 instruction, 12.DR6.BS = 1 | A19 (L2 TF) |
| EVT-DBG-04 | 4 | P | `fallbacks` build (software GIF); L1 `clgi`, DR0 execute breakpoint on the next instruction, DR7 enabling it | execute the instruction; `stgi`; execute it again | no `#DB` while GIF = 0 (discarded, Tbl.15-10), one `#DB` after `stgi`; on VGIF hosts the normal build delivers the first `#DB` (hardware cannot discard it; accepted deviation, last section) | §7.2, F8, task 4.7 |
| EVT-CR8-01 | 2 | A | V_INTR_MASKING = 1; L1 TPR 0x20 | L2 `mov cr8, 5`; `mov rax, cr8` | no exit; reads 5; 12.V_TPR = 5 after the reflect; L1's TPR still 0x20 | CA78, F5 |
| EVT-CR8-02 | 4 | P | V_INTR_MASKING = 0; L1 TPR 0x20 | L2 `mov rax, cr8`; `mov cr8, 5`; `mov cr8` with bit 4 set | read 2 (L1's TPR[7:4]); after the write L1 reads TPR 0x50 and 12.V_TPR = 5; the third write → `#GP(0)` (`raise_in_l2`) | 08h (2), 18h (2), CA1, CA2, CA78, `state-mapping.md` Issue 15 |
| EVT-CR8-03 | 4 | P | V_INTR_MASKING = 0 with 12's CR8 write intercept | `mov cr8, 5` | 18h reflected, E1 bit 63 with the GPR (the conditional bit is reflected when L1 asked) | 18h (1), `CR8_ACCESS` |

#### 2.5.8 Storms

| Id | Ph | Kind | Setup | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| EVT-STORM-01 | 4 | P | CPU 0 runs L2 with gate `Static` and INTR intercept; L1 on CPU 0 handles each 60h (`stgi; sti`, takes the vector, EOI, `VMRUN`) | CPUs 1…n−1 send 10⁶ fixed IPIs in total, each sender on its own vector and sending its next IPI only after CPU 0 has acknowledged the previous one in memory (so no two IPIs of one vector can legitimately coalesce in the IRR) | CPU 0 counts exactly the number each sender sent (no loss, no duplication); HEALTH | M-10, §8.2 |
| EVT-STORM-02 | 4 | P | as -01 without INTR intercept | the same | L2's handlers count exactly the number sent; L1's ISR empty at the end | §7.3 row 3 under load |
| EVT-STORM-03 | 4 | P | as -01 and -02 | run on RM-1 with the normal build (AVIC on) and with `software-apic` | the same exact counts in both | R-8 |

### 2.6 Fuzzing (phase 5, task 5.9)

#### 2.6.1 Campaigns

Every campaign is a probe suite (`suites=fuzz`) whose iterations are
independent, deterministic from `(seed, cpu, iteration)`, and run on all CPUs
at once. An iteration builds its inputs, executes one `VMRUN` (or a short
sequence), lets L2 execute a bounded random program, answers every reflected
exit minimally (advance RIP by nRIP or decode length, resume up to 16 times),
and then checks the oracles of §2.6.2.

| Id | Generates | Share of 10⁸ | Notes |
|---|---|---|---|
| FUZZ-VMCB | every VMCB12 field: 70 % of iterations mutate 1–8 fields of `T-VMCB` with values from a dictionary (0, all ones, sign bits, each single bit, PA-width boundaries, canonical boundaries, reserved-bit patterns, every EVENTINJ TYPE × vectors 0–31, 255), 30 % fully random pages | 4 × 10⁷ | the probe's own reference validator (independent of `nested::validate`) predicts INVALID or not |
| FUZZ-MAPS | MSRPM12/IOPM12 content (random, all ones, sparse) and placement: RAM, `CHUNK`, `HOLE`, straddling RAM/hole, overlapping the VMCB12 page, the last page below 2^PA; L2 random `rdmsr`/`wrmsr`/`in`/`out`/string I/O | 1 × 10⁷ | reflected-or-not predicted from the maps and C2/C3 rules |
| FUZZ-NPT | random L1 NPT graphs in all formats: loops (a table entry pointing to itself or an ancestor), shared subtrees, the same table page at two levels, table pages in `CHUNK`/`HOLE`/`E1000E_BAR0`, huge leaves over holes and over the chunk, reserved bits, random A/D/PAT bits; L2 random loads/stores/fetches over the L2-physical space including ≥ 2^PA | 3 × 10⁷ | prediction: the probe walks its own NPT with an independent walker and predicts L1-fault vs success (and the NPF bits) |
| FUZZ-CONC | CPUs pairwise: one runs L2 over a shared root while the other mutates that L1 NPT (every instruction kind of NPT-TRK-04), the VMCB12 of the running L2 (A-23) and its MSRPM/IOPM, and flushes at random | 1 × 10⁷ | only safety oracles (results may legitimately be stale until a flush) |
| FUZZ-SEQ | random sequences of L1 actions: EFER.SVME toggles, VM_CR/VM_HSAVE_PA writes, `VMLOAD`/`VMSAVE`/`INVLPGA` with random operands, `STGI`/`CLGI`, `VMRUN` with random rAX, INIT to a CPU at L2 | 1 × 10⁷ | architectural outcome of each action predicted per §2.2 |

#### 2.6.2 Oracles (every iteration)

1. *No L0 failure*: HEALTH (§2.1.7) — no stop, no panic line, no hardware
   `VMEXIT_INVALID` on VMCB02, `sec_audit_violations` = 0, `canary_violations`
   = 0, `l2_unarmed` = 0; checked through H1 every 10⁴ iterations and at the
   end, and through H4 `CANARY_VERIFY` at the same points.
2. *No hang*: every iteration completes within 50 ms (bare metal); the watchdog
   of §2.1.7 turns a hang into a TIMEOUT with the seed.
3. *Differential*: the observed outcome (INVALID or entered; reflected code;
   NPF E1 bits for FUZZ-NPT) equals the probe's reference model; a mismatch is
   a failure of pulzar or of the model, triaged by the hardware-mode replay of
   the same seed (§2.7.6) on RM-1.
4. *No leak to L2*: L2's random reads of L2-physical addresses that L1's NPT
   does not map to them never return an L1 canary pattern (§2.6.3), and reads
   that resolve to `CHUNK` return 0.
5. *No L1 corruption*: after each iteration a random 1 % sample of L1 canary
   pages (and all L1 NPT pages the iteration did not intend to change) are
   intact.

#### 2.6.3 The L0 canary map

Built into `nested-test` builds (the "canary page map in L0 debug builds" of
task 5.9):

- **The map.** One bit per 4 KiB frame of the chunk (128 MiB in `nested`
  builds, DEC-25 → 32 768 bits, 4 KiB), set for every frame that is L0-private — everything in the chunk
  except the shared zero frame (which L1 and L2 may *read*) — plus a
  per-partition list of device apertures that only the device model may touch.
- **Software accesses.** Every host-physical frame L0 produces for an access
  made *on behalf of* L1 or L2 — `memory::Physical` and `memory::Composed`
  resolutions, the VMCB12 and IOPM host pointers, the MSRPM12 reads, VMLOAD/
  VMSAVE operand copies, tracked-write emulation, the L1-NPT walker, A/D
  updates, hypercall buffer writes — is checked against the map at the point
  of resolution; a hit increments `canary_violations`, records the address and
  the call site, and the access is refused.
- **Canary frames.** At bring-up L0 reserves 64 otherwise unused chunk frames
  plus one guard frame before and after the nested pool, each slot's MSRPM
  run and the tracker table, and fills them with
  `0xCAFE_0000_0000_0000 ^ host_physical_address` per quadword. H4 verifies
  them; a changed quadword is a violation (it catches stray writes by L0 code
  that bypassed the resolution check, and by hardware through a wrong VMCB02
  pointer or composed leaf).
- **Hardware-reachable pointers** are covered by the SEC audit (§2.1.9): every
  VMCB02 address field and every composed leaf is compared with the partition
  map when it is written.
- **L1 canaries** (the probe's side): every arena page not given to L2 in
  fuzz mode holds `0xC1C1_0000_0000_0000 ^ l1_physical_address`; oracle 4 and
  5 use them.

#### 2.6.4 Counting, throughput, reproduction

The 10⁸ of S6 are counted on RM-1 over all campaigns (16 CPUs; expected
20–200 µs per iteration → about 1–4 h per campaign). Under QEMU the same
campaigns run 10⁶ iterations per phase gate. A failure prints the seed,
iteration, campaign and the mutated fields; `tests=FUZZ-* seed=… iteration=…`
replays one iteration with full field dumps, and the generator's field list is
bisected (revert half the mutations, replay) to a minimal VMCB12/NPT, which
becomes a CORE/NPT regression test.

### 2.7 Hardware probes P-1…P-5 and oracle runs

#### 2.7.1 Where they run: the probe's hardware mode

**Decision.** P-1…P-5 run in `nested-probe.efi` hardware mode (`mode = hw`,
§2.1.1), booted by firmware directly on the bare-metal machine with no pulzar;
the probe enables SVM itself and acts as L0. Phase 5.8 allows "the probe's L0
mode or a debug build of hv-core"; the probe is chosen because:

1. The probes deliberately make `VMRUN` fault (`#GP(0)` with VM_HSAVE_PA = 0)
   or fail (`VMEXIT_INVALID`). In hv-core that `#GP` would be a host exception
   on pulzar's own IDT, needing special cases in its fault handlers; the probe
   owns its IDT and records the fault.
2. P-1 lets the CPU write a host-save area at physical page 0 if it does not
   fault; after `ExitBootServices` the probe owns all memory and can sacrifice
   that page, hv-core cannot (page 0 is guest memory).
3. P-5 needs two CPUs running guests with chosen ASIDs and shared page tables;
   hv-core has one partition ASID and one partition NPT
   (`crates/partition/src/asid.rs`), the probe builds whatever it wants.
4. The same test bodies that run as L1 under pulzar run as L0 on the CPU:
   the hardware mode is a differential oracle for every kind-A test for free —
   the "paired native/Pulzar probes" `docs/instruction-memory-resolution.md`
   asks for.
5. No experimental SVM behavior is ever compiled into the hypervisor image.

In hardware mode the probe first checks VM_CR.SVMDIS = 0 (else it reports
`ABORT svm-disabled-by-firmware`), sets EFER.SVME and VM_HSAVE_PA on each CPU,
and produces the machine's feature record (§1.2). The same mode under QEMU
with `--no-hypervisor` runs on KVM's nested SVM; those results are labelled
`kvm-oracle` and are informational only (they help to tell a pulzar bug from a
KVM one in QEMU runs).

#### 2.7.2 P-1 — `VMRUN` with VM_HSAVE_PA = 0 (A-01, DEC-27, NE-4)

Setup: physical page 0 saved and filled with `0x5A`; a valid VMCB whose guest
executes `vmmcall` at once (VMMCALL intercepted); IDT `#GP` handler records.
Stimulus: `wrmsr VM_HSAVE_PA, 0`; `vmrun`. Observation: `#GP` with error code
0 and RIP = `vmrun` → `p1 = gp`; or a `#VMEXIT(VMMCALL)` → `p1 = runs`, plus
whether page 0 changed (bytes that differ from 0x5A). Five repetitions per
CPU; all CPUs must agree. Consumer: SURF-VMRUN-02's expectation
(`expect.p1`); if `runs`, DEC-27's A-01 row is escalated (pulzar keeps the
`#GP` only if the architect confirms it as policy).

#### 2.7.3 P-2 — the VMCB after `VMEXIT_INVALID` (A-03)

Setup: a VMCB built from `T-VMCB` whose every byte that is not an input the
check needs is a distinct pattern (control outputs 070h–08Fh, 0C8h, 0D0h–0DFh
filled with sentinels; save-area fields with values that would be
canonicalized if loaded, e.g. non-canonical segment bases). Stimulus: one
consistency violation per sub-case — C1 (SVME = 0), C2, C4, C8, C13, C14,
C16, C21 (PAE PDPE), C22/C23/C24 (EVENTINJ), C25, C27 — then `vmrun`.
Observation: the list of bytes that changed. Expected (DEC-27): only EXITCODE
(070h–077h). Consumer: INVALID-OK (§2.1.7) and G-3; any other changed byte is
escalated.

#### 2.7.4 P-3 — EVENTINJ.V after injection (A-04, A-19, OQ-9)

Sub-cases, each read after the `#VMEXIT`:

| Case | Setup | Records | Consumer |
|---|---|---|---|
| p3a | EVENTINJ = {V, TYPE 0, vector 0x40}; the guest's handler executes `vmmcall` | EVENTINJ.V; EII | CORE-INJ-01, CA117 |
| p3b | the same event whose IDT gate is not present; `#NP` intercepted | EVENTINJ.V; EII = the event | CORE-INJ-06 |
| p3c | host `clgi`, a self-IPI pending (host IF = 1, INTR intercept), EVENTINJ = {V, TYPE 0, vector 0x40}, `vmrun` | exit code (INTR before any guest instruction, or after the injection), guest RIP, EII, EVENTINJ.V | CORE-A19-01, EVT-SHADOW-02, DEC-27 A-19 row |
| p3d | vNMI host: V_NMI_ENABLE = 1, EVENTINJ NMI | V_NMI_MASK after the exit | EVT-NMI-05, CA83 |
| p3e | as p3c without EVENTINJ, but INTERRUPT_SHADOW = 1 and guest IF = 1 | whether the INTR exit is taken before the first guest instruction (shadow ignored) or after it | EVT-SHADOW-02 (supplementary to DEC-27; settles the conflict listed in the last section) |

The recorded outcomes become `expect.p3a…e`; DEC-27's default (clear V when
delivered or reported) holds unless the reference machine disagrees, in which
case CA117's rule is changed to match it (DEC-27 "mirror what the host
processor does").

#### 2.7.5 P-4 — G_PAT writeback (A-11) and P-5 — guest INVLPGB scope (A-32, R-6)

**P-4.** (a) NP = 1, G_PAT = X, the guest `wrmsr` PAT = Y (not intercepted),
`vmmcall`: record VMCB.G_PAT (expected Y) and the host PAT (expected
unchanged). (b) NP = 0: the guest `wrmsr` PAT = Y: record the host PAT MSR
after the exit (expected Y, E8) and VMCB.G_PAT (expected unchanged).
(c) NP = 1: the guest `rdmsr` PAT returns X. Consumer: CORE-SA-03/04, SA85,
MS6.

**P-5** (needs INVLPGB). CPUs A and B each run a guest with ASID 5, NP = 1 with
one shared host NPT, the guests sharing one guest page-table page that maps
VA v → page P1. Protocol, 10⁴ trials: B's guest touches v (caches P1) and
spins reading v; A (host) rewrites the guest PTE of v to P2 *without* any
flush; A's guest executes `invlpgb` for v with (i) the ASID-valid bit and
ASID 5, (ii) ASID 7, (iii) ASID 0/not valid, each followed by `tlbsync`; B's
guest reports the first P2 read. Controls: (0) no `invlpgb` at all — shows that
staleness is observable on this machine (if B never keeps P1 in the control,
the trial set is inconclusive and repeated with a larger working set);
(iv) B's guest runs ASID 6 instead of 5. Records: per variant the fraction of
trials where B saw P2 within 1 µs of `tlbsync` completing. Expected (DEC-08,
`crates/vcpu/src/vcpu.rs:280-289`): in guest mode the processor substitutes
the running VMCB's ASID, so (i), (ii), (iii) all invalidate B's ASID-5 entry
and (iv) is not invalidated. Consumer: R-6/OQ-12 (whether pulzar must
intercept INVLPGB), MP-05.

#### 2.7.6 Oracle runs

Every kind-A test of §2.2–§2.5 also runs in hardware mode on RM-1 and RM-2
(the probe is then the host; hook sub-assertions and policy rows are
skipped). A kind-A test that fails there has a wrong expectation or has found
a place where the design disagrees with the hardware; either way it is
escalated with the recorded values before the phase gate closes. Results that
parameterize expectations (`expect.a05.*` for the EVENTINJ corner cases of
A-05, per-code nRIP and DA values for CORE-DA-01, the `#TS` error code for
A-10, the PAUSE count semantics of A-09, the reserved-byte writeback of
CORE-NW-01) are stored in the machine's feature record and passed to `l1`
runs through `probe.cfg`.

### 2.8 Multi-CPU and stress tests

| Id | Ph | Kind | Situation (`architecture.md` §9) | Stimulus | Expected |
|---|---|---|---|---|---|
| MP-01 | 2 | P | M-1: every CPU runs its own L2s | all CPUs run CORE-RUN-03 and CORE-X-MISC-01 concurrently for 60 s | all PASS; HEALTH on every CPU; **[H]** no slot is shared between CPUs |
| MP-02 | 3 | P | M-2: one L1 NPT root on all CPUs | = NPT-ROOT-01 at 16 CPUs for 60 s | one root; correctness |
| MP-03 | 3 | A | M-3: L1 edits on CPU A while CPU B runs L2 | B's L2 continuously touches entries of table T (fills); A remaps entries of T between p1/p2 with every instruction kind of NPT-TRK-04, then signals B; B's L1 resumes L2 with TLB_CONTROL = 03h; B's L2 reads the remapped g — **10⁷ iterations** (phase-3 exit criterion) | after each flush point on B, B reads the current mapping's marker, never the previous one; **[H]** trapped writes = edits, zero audit violations |
| MP-04 | 3 | P, H | M-4: flush points are per CPU; pending protection completes before any flush | A shadows new tables (pending > 0) and B executes a flush point | **[H]** B's flush point runs the batch barrier before completing (barriers + 1, pending → 0) |
| MP-05 | 4 | A | M-5: L2 `invlpgb` broadcast (INVLPGB in L1's view, TlbiCtl advertised or implicit) | P-5's protocol one level down: two L2s with the same L1 ASID on A and B share a page-table page; A's L2 `invlpgb v; tlbsync` after rewriting the PTE | B's L2 sees P2 after A's `tlbsync`, in the same fractions P-5 measured on hardware for variant (i) |
| MP-06 | 2 | P | M-6: one VMCB12 migrated between CPUs | L1 runs VMCB12 V on CPU A, then on CPU B, then on A again, 1 000 times | correct; **[H]** the first entry on each CPU after a move publishes clean = 0 |
| MP-07 | 2 | P | M-7: one VMCB12 on two CPUs at once (an L1 bug) | A and B `VMRUN` the same V concurrently 10⁵ times | no L0 failure (HEALTH); each CPU's L2 runs; the VMCB12 writebacks race only in L1 memory |
| MP-08 | 3 | P, H | M-8: L0 tightens its NPT while L2 runs everywhere | = NPT-TIGHT-01 repeated 1 000 times under MP-01 load | every CPU publishes 01h on its next entry after each barrier; correctness |
| MP-09 | 2 | P | M-9: APs join after the boot processor used nested | the coordinator runs L2 before starting any AP, then starts the APs and each runs CORE-RUN-01 at once | all PASS (`Exits::joining` built `Nested` for them) |
| MP-10 | 4 | P | M-10: L1-level IPIs to CPUs in L2 | = EVT-STORM-01/02 | exact counts |
| MP-11 | 3 | P, H | M-11: reclamation under load | `tiny-pool` build, MP-02 load for 10 min | **[H]** reclamations > 0; correctness; I-9 (no audit violation, no canary violation) |
| STRESS-01 | 4 | P | mixed | all non-destructive tests of §2.2–§2.5 in random order with random seeds on all CPUs, 1 h | all PASS, HEALTH |
| STRESS-02 | 5 | P | soak | STRESS-01 plus FUZZ-* at 10 % duty, 8 h (RM-1) | all PASS, HEALTH, pool high-water < 90 % |
| STRESS-03 | 4 | P | R-8 | EVT-STORM-01/02 for 1 h with the normal build (AVIC for L1) and with `software-apic` | exact counts; no `unarmed()` |
| STRESS-04 | 4 | P | INIT/startup at L2 | 10⁴ INIT-SIPI-SIPI cycles to APs that are at L2 (random phase of their L2 run) | every AP restarts; **[H]** every reset dropped the slots; HEALTH |

---

## 3. Real-L1 validation

### 3.1 Common setup

| Item | Setup |
|---|---|
| pulzar build | release, `nested`, logging on (UART on bare metal, debug console under QEMU); `nested-test` only for runs whose criteria need H1 from inside an L1 (never for timing) |
| boot | bare metal: the USB stick of §7.3 without the probe; the loader boots the L1's own `\EFI\Microsoft\Boot\bootmgfw.efi` (`crates/hv-loader/src/firmware.rs:58`) — for Windows the installed boot manager; for Linux L1s the distribution's EFI loader copied to that path on the Linux ESP. QEMU: `cargo xtask run --os linux --nested` or `--os windows --nested` (§7.1) |
| Linux L1 | Debian (the `cargo xtask disk linux` image under QEMU; an installed Debian on RM-2), two kernel generations (the current LTS and the latest mainline, phase-7 matrix); `kvm_amd` defaults; the module parameters (`/sys/module/kvm_amd/parameters/*`: `nested`, `npt`, `vgif`, `vnmi`, `vls`, `avic`) and KVM's feature lines in `dmesg` recorded — they show what KVM made of pulzar's advertisement |
| Linux L2 | a Debian cloud image with a pinned kernel source tarball, `fio`, `iperf3`, `hackbench`, `stress-ng`; started by L1's QEMU: `-enable-kvm -cpu host -smp 1 or 4 -m 4G -drive if=virtio,file=l2.qcow2 -netdev tap/user -device virtio-net-pci -nographic` |
| Windows L1 | Windows 11 (RM-1's installed system; `cargo xtask disk windows` under QEMU for smoke only — four levels of hardware virtualization under QEMU are too slow for anything else); `bcdedit /set hypervisorlaunchtype auto`, Memory Integrity (HVCI) on, VBS on, Credential Guard on, WSL2 installed |
| census from inside | `tools/nested-census` (new, like `tools/apic-dump`): an ordinary program issuing H1 through `PULZ` from an L1 OS (Linux with KVM; Windows with Hyper-V off). From the Windows root partition under Hyper-V the `VMMCALL` is intercepted by Hyper-V and reflected to it (DEC-21), so those runs rely on pulzar's log |
| log census | every nested build prints one `NestedCensus` summary line per CPU every 2²⁰ L2 exits and whenever the nested-pool high-water mark rises by 5 %: top-6 codes per route outcome, pool in-use/high-water, tracking budget used/high-water, flush points, batch barriers, flush-on-flush roots, reclamations, emulated `VMEXIT_INVALID` by rule, `l2_unarmed`, `vmcb02_hw_invalid` |

**Diagnostics captured by every run** (archived per §7.4): pulzar's full log
and the parsed census time series; guest logs (Linux: `dmesg`, journal, the
workload's output; Windows: System and Hyper-V-Hypervisor/Worker event logs,
WHEA-Logger, Kernel-Power 41, `C:\Windows\Minidump`, DeviceGuard status,
Diagnostics-Performance event 100); the pool, tracking-budget and flush-point
counters at start, every hour and end; the list of flush-on-flush roots.

**Common pass criteria** (in addition to each row's): no `error`/`warn` line
from `exits`, `nested`, `inject`, `npt` in pulzar's log (write-flood and
reclamation are `info`); `vmcb02_hw_invalid` = 0; no vCPU stop; `l2_unarmed`
= 0 and no `inject: … no window armed` warning; nested-pool high-water
< 90 % and tracking budget < 100 % unless the row expects flush-on-flush;
guest: no kernel oops/BUG/`soft lockup`/`rcu … stall`/`hung_task`, no Windows
bugcheck and no unexpected reboot.

### 3.2 Milestones before phase 7

| Id | Phase | Setup | Workload / duration | Pass |
|---|---|---|---|---|
| RL-KVM-0 | 1 | Linux L1, QEMU (QH-1) and RM-2 | `modprobe kvm_amd`; start a minimal L2 (`qemu -enable-kvm -kernel bzImage`) | module loads, `/dev/kvm` exists, the VM start fails with `KVM_EXIT_FAIL_ENTRY` (QEMU prints "KVM: entry failed, hardware error 0xffffffffffffffff" — the emulated `VMEXIT_INVALID`); L1 keeps running for 10 min of `stress-ng --cpu`; common criteria |
| RL-KVM-S | 2 (recommended, not gating) | Linux L1 with `kvm_amd npt=0` (KVM shadow-pages L2 — the NP = 0 path with a real L1) | boot L2 to login, 30 min `stress-ng --cpu --vm` | L2 boots and runs; common criteria |
| RL-KVM-1 | 3 | Linux L1 (both kernels) on RM-2 and on RM-1 (Linux installed on a second disk of RM-1), NP advertised | L2 with 1 vCPU, then 4 vCPUs: boot, kernel build (`make -j$(nproc) defconfig bzImage`), then 100 L2 start/stop cycles | build exits 0 and produces `bzImage`; after the 100 cycles, `rmmod kvm_amd` (L1 clears EFER.SVME) and `nested-census --reclaim` (H5 `ForceReclaim`): pool in-use back to its pre-run value (NPT-POOL-02 criterion); common criteria |
| RL-KVM-2 | 4 | as RL-KVM-1, L2 with 4 vCPUs | 1 h each: `hackbench -g 20 -l 10000` in a loop, `stress-ng --timer 4 --timer-freq 100000`, `stress-ng --futex 4`, `perf bench sched pipe` | no lost interrupts: L2 `dmesg` clean of stall/lockup/clocksource-watchdog messages, `/proc/interrupts` LOC per CPU advances continuously (no 1 s gap), every workload exits 0; H1 `l2_unarmed` = 0 |
| RL-HV-1 | 4 | RM-1 Windows 11 with Hyper-V, VBS, HVCI, Credential Guard, WSL2 | boot to desktop; `wsl -e uname -a`; `wsl -e make -j16` of a small project | `Win32_DeviceGuard`: `VirtualizationBasedSecurityStatus` = 2, `SecurityServicesRunning` ∋ 1 and 2; `systeminfo` reports a hypervisor; WSL2 works; R-2 determined (§3.6); common criteria |
| RL-HV-2 | 5 | as RL-HV-1 with the NVMe and Ethernet spoofing drivers active | inside the root partition: `Get-PhysicalDisk \| select SerialNumber`, `Get-NetAdapter \| select MacAddress` | both equal the values the same machine shows under pulzar with Hyper-V off (baseline boot) and differ from the bare-metal ones; under QEMU the spoofed forms of `S4XPNV0K8123456` and `52:54:00:12:34:56`/`52:54:00:98:76:54` (`crates/xtask/src/vm.rs:51,58,61`) |
| RL-REG-n | 5, 6 | the RL-KVM-1/2 and RL-HV-1/2 set | shortened to 1 h each | still green after every phase-5 and phase-6 task (phase-6 verification "KVM and Hyper-V matrices: green after each task") |

### 3.3 The phase-7 matrix

Runs on RM-1 and RM-2 (task 7.1); durations are minimums; "concurrent" rows run
their L2s at the same time.

| Id | L1 | L2 workload | Duration | Row-specific pass |
|---|---|---|---|---|
| RL-7.1 | Windows 11 + Hyper-V (VBS, HVCI, Credential Guard) | the root partition itself: desktop, Edge browsing a scripted page cycle, a Visual Studio or `cargo` build loop, a game with an anti-cheat driver (if licensed), sleep/resume if pulzar supports it | 24 h | no bugcheck, no L0 error; DeviceGuard status unchanged at the end |
| RL-7.2 | Windows 11 + WSL2 | Linux kernel build in WSL2 in a loop; `docker run` of a build container | 8 h | every build exits 0 |
| RL-7.3 | Windows 11 + Windows Sandbox and Hyper-V Manager | one Windows and one Linux child VM (4 vCPUs each) running MB-5/MB-1 loops beside the root partition | 8 h, concurrent | children and root healthy |
| RL-7.4 | Windows Server + Hyper-V role | 4 child VMs with mixed load (no live migration) | 8 h | all healthy |
| RL-7.5 | Linux + KVM (LTS and latest) | Linux L2 (4 vCPUs, virtio) running MB-1, MB-2, MB-3 in a loop; a Windows L2 running MB-5 | 8 h each kernel | all workloads exit 0 |
| RL-7.6 | Linux + KVM running KVM inside L2 (L3) | boot an L3 to login | smoke | L3 boots (L2's `VMRUN`s all reflect, 80h) |
| RL-7.7 | VirtualBox (native SVM on Linux; Hyper-V backend on Windows) | Linux guest boot + 10 min load | smoke | boots |
| RL-7.8 | VMware Workstation (Windows, with and without Hyper-V) | Linux guest boot + 10 min load | smoke | boots |

Every row records the `NestedCensus` totals, composed-pool high-water mark,
tracking-budget use, flush-point counts and flush-on-flush roots (phase-07
"Each run records"). Every failure becomes a probe regression test (task 7.2)
before the fix.

### 3.4 Order and triage

A new real-L1 failure is first reproduced with `nested-test` pulzar to get H1/H2
data; then the probe gets a regression test with the smallest VMCB12/NPT that
reproduces it (from the H2 snapshot of the failing slot where possible); the
fix is accepted when the regression test and the real L1 both pass.

### 3.5 What real L1s add that the probe cannot

R-2 (below); Hyper-V's enlightened use of VMMCALL and its assumptions about
nRIP/decode assists (R-17: phase-4 boot is the first check); KVM's use of
VMCB clean bits across vCPU migration (M-6 in practice); HVCI's 4 KiB SLAT
granularity (R-1: pool and tracking-budget high-water under RL-7.1 is the
evidence for OQ-1's chunk size decision).

### 3.6 The portal-notification risk R-2

**Status (2026-09-30).** Closed by decision: every supported L1 hypervisor,
Hyper-V included, launches after ExitBootServices (OQ-4), and DEC-31 refuses a
nested `VMRUN` before the portal has reported `Handed` (NE-26). What remains is
verification, not risk handling:

- **RL-R2** (each Windows configuration of RL-HV-1/2 and each KVM run): the
  first emulated `VMRUN` of the boot is logged in `Handed` or `Gone`, the
  DEC-31 guard never fires, and the "ExitBootServices succeeded" notification
  arrives from L1. A guard hit in a supported configuration is a failure of the
  assumption and is reported to the user.
- **SURF-PREEBS** (probe `mode = l1-preebs`, phase 1): the probe executes
  `VMRUN` before calling ExitBootServices and must receive `VMEXIT_INVALID`
  with no L2 instruction executed; it then calls ExitBootServices and pulzar
  must reach `Handed` normally (APs started, drivers adopted).

The original analysis follows for reference.

**Question.** Does Windows launch Hyper-V before or after it calls
`ExitBootServices`? If before, the portal wrapper's notification `VMMCALL`
runs in L2 and, with VMCB12 intercepting VMMCALL (Hyper-V's hypercall ABI), is
reflected to Hyper-V (DEC-21): pulzar would never learn that boot services
ended (no APs, no NVMe/Ethernet adoption, no portal retirement).

**Instrumentation** (all `nested` builds, one branch on rare paths): at the
first emulated `VMRUN` of the boot pulzar logs the firmware stage (`Portal`,
`LoaderHandled`, `Handed`, `Gone`); at the `ExitSucceeded` notification it logs
the level it came from (L1, or L2 with VMMCALL not intercepted by VMCB12);
the 81h reflect path counts reflected VMMCALLs whose L2 RDX holds a portal
`Notification` marker (`portal_notifications_reflected`, H1 and the census
line).

**Procedure (RL-R2).** Boot RM-1's Windows 11 under pulzar with Hyper-V,
VBS/HVCI and Credential Guard on, then again with Windows Sandbox enabled, with
Credential Guard off, with Secure Boot on and off, and on the latest Windows 11
build. Classify each boot:

| Outcome | Evidence | Consequence |
|---|---|---|
| A — launch after EBS | first `VMRUN` logged in `Handed` or `Gone` | R-2 does not apply to that Windows configuration |
| B — launch before EBS, notification served from L2 | first `VMRUN` in `Portal`/`LoaderHandled`, `ExitSucceeded` logged from L2 | works only through the OQ-4 interim rule; recorded as a dependency |
| C — R-2 materializes | first `VMRUN` before EBS and `portal_notifications_reflected` > 0, or no "ExitBootServices succeeded" line within 120 s of the first `VMRUN` | RL-HV-1 fails; the OQ-4 doorbell becomes a prerequisite (user decision) |

**Synthetic reproduction (probe `mode = l1-preebs`, Ph 4).** Before calling
`ExitBootServices`, the probe runs an L2 that is a copy of itself (NP = 0, L2's
CR3 = the probe's CR3, L2 state copied from L1, L1 IF = 0 at `VMRUN`) and makes
L2 call `ExitBootServices` through the firmware table (the portal wrapper).
Two boots: (a) VMCB12 intercepts VMMCALL — expected: the notifications arrive at
the probe as reflected 81h exits with RDX = the portal markers (L1's intercept
is enforced), `portal_notifications_reflected` = 2, and no AP ever answers
INIT-SIPI (outcome C reproduced — this is the documented behavior, the test
passes when exactly this happens); (b) no VMMCALL intercept — the notifications
are served by L0 from L2, the APs start, and the rest of the configured suites
run normally (outcome B).

---

## 4. Benchmarks

### 4.1 Measurement method

**L0 cycle probes (`MEASURE_EXITS`, phase-0 task 0.10).** In `measure-exits`
builds `Vcpu::run` takes `t_exit` as its first statement after the world
switch returns and `t_entry` as its last statement before it calls the switch
(the assembly is not touched; the switch's own ≈ 57 host instructions around
`VMLOAD`/`VMRUN`/`VMSAVE` are part of B0 instead — see the last section). The
L0 window of an exit is `t_entry(next) − t_exit`, attributed to a path class
chosen by the router/handler that ran:

| Class | Window |
|---|---|
| `L1(code)` | an ordinary L1 exit of that code (today's path) |
| `L2Reflect(code)` | L2 exit → reflect → today's L1 entry path → `VMRUN` VMCB01 |
| `L2Handle(code)`, `L2Decide(code)` | L2 exit handled by L0 → L2 entry path → `VMRUN` VMCB02 |
| `NestedEntry`, `NestedEntryFlush`, `NestedInvalid` | L1 exit 80h → emulated `VMRUN` → L2 entry path → `VMRUN` VMCB02 (without/with an L1 flush point; the INVALID completion) |
| `L2Npf(Fill \| Reflect \| Serve \| Spurious)` | L2 NPF by outcome |
| `L1Npf(Tracked)` | L1 NPF on a write-tracked page (emulation + zap) |

Per class and CPU: count, sum, min, max and a histogram (256 buckets of 16
cycles for 0–4 095, 240 buckets of 256 cycles to 65 535, one overflow);
median and p99 are read from it at 16-cycle resolution. For exact statistics
H6 arms a raw ring of 65 536 32-bit samples for one class on one CPU.

**L2-side timing.** `rdtsc` in L2 returns host TSC + 02.TSC_OFFSET, and
02.TSC_OFFSET = 01 + 12 (DEC-19). Intervals measured entirely in L2 need no
correction while neither offset changes, so the benchmark sets 12.TSC_OFFSET
= 0 and never writes the TSC, and a run in which H1 reports a change of
VMCB01's offset is discarded. An interval from an L1 timestamp t1 to an L2
timestamp t2 is `(t2 − 12.TSC_OFFSET) − t1` (01's offset is in both).

**L1-side timing.** `lfence; rdtsc` before `VMRUN`, `rdtscp; lfence` after it
returns; L1's handler cost is from the return of one `VMRUN` to the next
`VMRUN`.

**Noise control (bare metal only).** Pinning is inherent: pulzar runs one
vCPU per physical CPU and never migrates it (`crates/vcpu/src/vcpu.rs:41-47`),
and the probe runs every measured loop on one fixed CPU (CPU 2, never the
coordinator). Firmware setup: Core Performance Boost off, global C-states
off, fixed memory clock. Probe: HWCR[25] (CpbDis,
C001_0015h, not intercepted) set on every CPU; the measured CPU's SMT sibling
is not started (it stays parked in pulzar's wait-for-startup); all other probe
CPUs sit in `hlt` (parked by L0); the measured CPU's LAPIC timer is off and L1
runs with IF = 0 except where the benchmark needs interrupts. APERF/MPERF
(E7h/E8h) are sampled around every run; a run whose effective frequency ratio
differs by more than 1 % from the median of the runs is discarded and
repeated; a run in which H1 shows host interrupts on the measured CPU for more
than 0.1 % of the iterations is discarded. TSC ticks equal core cycles at P0
with boost off on these parts; the TSC/P0 ratio is measured and recorded.

**Statistics and pass rule.** 10⁴ warm-up iterations discarded; 5 runs of 10⁵
iterations unless a row says otherwise; the value is the median of the five
run medians, p99 is pooled; the run-to-run spread (max − min of run medians,
relative) must be ≤ 3 %, else the benchmark is repeated up to three times and
then reported as unstable (gate fails). **Pass: value ≤ budget on RM-1.**
p99 > 2 × budget is reported as a warning. RM-2 values are reported, not
gated. Phase 2 records first values (not gated), phase 6 gates (S5).

### 4.2 B0–B8

| Id | Measured | Stimulus loop | Timestamps | Budget (`hot-path.md` §6) |
|---|---|---|---|---|
| B0 | hardware round trip `VMRUN` + `#VMEXIT` | probe hardware mode, bare metal: the guest executes `vmmcall; jmp back`; host variant (i) `vmrun` only; variant (ii) pulzar's shape: `vmload; vmrun; vmsave; vmload host; stgi` | host `rdtsc` before `vmrun`, after the `#VMEXIT` | measured (reference); B0 := variant (i); variant (ii) − (i) = the switch's fixed cost, reported. Cross-check under pulzar: L1 `cpuid` round trip (L1-side) − `L1(72h)` window ≈ variant (ii) |
| B1 | reflect | L2 `cpuid` loop; 12 intercepts CPUID; L1 handler: 12.RIP ← 12.nRIP, `VMRUN` | `L2Reflect(72h)` | ≤ 600 |
| B2 | nested entry, clean VMCB12 | same loop; L1 sets 12.clean to all ones after the first run (it changes only RIP, which no clean bit covers) | `NestedEntry` | ≤ 450 (B2 with clean = 0 reported alongside, not gated) |
| B3 | L0-handled physical INTR during L2 | L2 spin loop, gate `Closed`; H7 `KICK` from another CPU every 20 µs, 10⁵ kicks per run | `L2Handle(60h)` | ≤ 250 |
| B4 | composed NPF fill, intermediate tables present | L1 NPT with 4 KiB leaves; per run 64 fresh 2 MiB regions: one untimed touch per region creates the composed tables, then the 511 remaining pages are touched (32 704 fills per run) | `L2Npf(Fill)` | ≤ 900 |
| B5 | trapped L1 NPT write | 4 096 tracked leaf-table pages; L1 writes one entry in each, then L2 touches one page under each (a fill between writes keeps pages below the flood threshold); 25 rounds per run | `L1Npf(Tracked)` | ≤ 3 000 |
| B6 | L1 flush point, all tables tracked, nothing pending | B1/B2 loop with 12.TLB_CONTROL = 03h on every `VMRUN` | `NestedEntryFlush` | ≤ B2 + 50 (B2 of the same session) |
| B7 | non-nested exit regression | L1 `cpuid` (leaf 0) loop with nothing nested: (a) L1-side round trip, `measure-exits` off; (b) `L1(72h)` window, `measure-exits` on | as named | ≤ +5 cycles (median) versus the pre-phase-0 baseline of §5.2, for (a) and (b) |
| B8 | end to end | L2 loop `lfence; rdtsc; cpuid; rdtscp; lfence` with the CPUID intercept and the minimal L1 handler of B1 | L2-side t1 − t0; L1 handler cost L1-side | ≤ 2 × B0 + 1 100 + L1 handler |

### 4.3 NPT and coherence benchmarks (reported; gating only where stated)

| Id | Phase | Measured | Method | Rule |
|---|---|---|---|---|
| BN-1 | 3 | flush point with pending pages | P ∈ {1, 16, 64} pending pages × {2, 8, 16} CPUs inside the guest; `NestedEntryFlush` | reported (R-4); expected one IPI round + 512 compares per page (`nested-npt.md` §12) |
| BN-2 | 3 | L0 tightening | H5 `ForceTighten` with L2 on all CPUs; barrier latency (initiator) and refill cost of a 1 GiB working set | reported |
| BN-3 | 3 | L2 warm-up | L2 touches 1 GiB fresh with 4 KiB and with 2 MiB L1 leaves: wall time, fills, barriers, trapped writes | phase 6: ≤ 1 batch barrier per 64 new table pages |
| BN-4 | 3 | reclamation | `tiny-pool`, cost per reclamation and per retired frame | reported |
| BN-5 | 6 | write flood | 10⁴ writes to one leaf-table page with and without the phase-6 Unsynced tier | phase 6 not slower than phase 5 |
| BN-6 | 6 | targeted barrier (task 6.5) | pending-protection barrier with k of 16 CPUs in L2 | phase 6: latency independent of k (CPUs in L2 are not kicked) |
| BN-SPEC | 6 | DEC-28 (b) vs (c) (task 6.6b) | B8 with a real KVM L1, and MB-1, for both options | switch to (b) only on a win ≥ 3 % |

### 4.4 Macro benchmarks

| Id | Workload | Metric |
|---|---|---|
| MB-1 | kernel build in a KVM L2 (4 vCPUs, 4 GiB, pinned kernel version, `defconfig bzImage`, page cache dropped between runs) | wall time |
| MB-2 | `fio` in the KVM L2: 4 KiB random read and write QD32 60 s, 1 MiB sequential read QD8 | IOPS, MB/s |
| MB-3 | `iperf3` L2 → L1 over virtio-net/tap, TCP 30 s, and L2 → a second machine where available | Gbit/s |
| MB-4 | Windows boot time | Diagnostics-Performance event 100 `BootTime` (ms) |
| MB-5 | Windows CPU-bound: `7z b -mmt=16` total rating in the root partition | rating |
| MB-6 | WSL2 kernel build | wall time |

Configurations: **C0** bare metal (KVM directly on hardware for MB-1–3;
Windows with Hyper-V on for MB-4–6, and with Hyper-V off as C0-off);
**C1** pulzar with `NESTED = false` (Hyper-V off for Windows; for MB-1–3 the
Linux L1's KVM cannot start VMs, so only C0/C3 apply); **C2** pulzar with
`NESTED = true` while L1 does not use SVM (Hyper-V off) — the non-nested cost
of enabling the feature; **C3** nested (KVM or Hyper-V under pulzar). Each
metric: one discarded warm-up, 5 runs, median with min/max, same disk image
and firmware settings (SMT on, boost as shipped for macro runs, recorded).
Reported ratios: C3/C0 (nested overhead), C2/C1 and C1/C0-off (§5). Gate:
phase-6 and phase-7 medians not worse than phase-5 medians by more than 3 % in
the same configuration; the absolute C3/C0 ratios are the input to the
`NESTED` default decision (OQ-2, task 7.4).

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

The runner is the existing `cargo xtask run` subcommand (`vm.rs` is its
module, `crates/xtask/src/main.rs`), so the additions are flags on `run` plus
three new subcommands:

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
| 2 | + `merge`, `reflect`, `slot`, `events` (gate Closed/Static), `handle`, route ROUTE-2/3 | + `core` (Ph ≤ 2), NPT-NP0-01, and the Ph-2 rows of `events` (EVT-GATE-01/02, EVT-SHADOW-03/04, EVT-VIRQ-*, EVT-CR8-01, EVT-NMI-01); destructive CORE-DESTR-01/02 | oracle of kind-A `core` tests | MP-01, 06, 07, 09 | RL-KVM-S (recommended) | first B0, B1, B2, B3, B7, B8 recorded (not gated); `disasm --router` ≤ 12 | REG |
| 3 | + `npt` (UT-NPT-*), `memory` walk_nested/Composed, `npf`, `track`, `emulate` UT-EMU-1/3 | + `npt`; `core` NP = 1 rows (CORE-SA-04, CORE-L2SVM-05), `tiny-pool` build for NPT-POOL-01/03, NPT-FLUSH-03 | oracle of kind-A `npt` tests | MP-02, MP-03 (10⁷), 04, 08, 11 | RL-KVM-1 | B4, B5, B6, BN-1…4 recorded | REG |
| 4 | + `nested::events` complete (UT-NST-EVT-*), `inject` NMI/INIT paths | + `events` (all), CORE-DESTR-03; `l1-preebs` synthetic R-2 (both boots) | oracle of kind-A `events` tests; P-3c/p3e early if EVT-SHADOW-02 or CORE-A19 disagree | MP-05, 10; STRESS-01, 03, 04 | RL-KVM-2, RL-HV-1, RL-R2 | — | REG |
| 5 | + `emulate` UT-EMU-2, CET/pause/DA merge rows | + Ph-5 rows (CORE-CET-01, CORE-PAUSE-*, CORE-DA-01, CORE-MSR-02 MS7/MS8, CORE-MASK-01 full audit, NPT-L0-06, NPT-L0-08) | P-1…P-5 complete on RM-1 and RM-2; oracle of every kind-A test; `expect.*` final | FUZZ-* 10⁸ on RM-1, 10⁶ on QH-1; STRESS-02 | RL-HV-2; RL-REG after each task | — | REG |
| 6 | + phase-6 merge skipping (UT-NST-MERGE-2), MSRPM caching, Unsynced tier, targeted barrier, `vlapic` UT-VLAPIC-1 | all suites after **each** task 6.1–6.7; + CORE-CLEAN-02/03, CORE-X-MSR-07, NPT-TRK-05 (Unsynced) | — | FUZZ-* 10⁷ smoke after each task | RL-REG after each task | **B0–B8 gated on RM-1 (S5)**; BN-5, BN-6, BN-SPEC; `disasm --hot` checklist | REG against `phase-0-pre` and `phase-5-end` |
| 7 | all | all suites on the release candidate on QH-1, RM-1, RM-2 | — | FUZZ-* 10⁸ on the release candidate | RL-7.1…RL-7.8 on RM-1 and RM-2 | final report: B0–B8, BN-*, MB-1…MB-6 in C0–C3 | final regression report (S4); `NESTED` default decided with the user (task 7.4) |

---

## Appendix A — Coverage matrix

Row ids are those of `exit-routing.md` (exit codes) and `state-mapping.md`
(CA, SA, MS, BK, NE/SEC). "UT" = host unit tests of §6 only.

**Totals.**

| Source | Rows | Covered by probe/real-L1 tests | Covered by unit tests only | Deliberately untested |
|---|---|---|---|---|
| `exit-routing.md` main table | 181 | 169 | 10 (unproducible by construction) | 2 (no safe stimulus) — both still covered by UT-NST-ROUTE-2 |
| `state-mapping.md` Table 1 (CA) | 161 | 161 (CA36 structurally only) | — | — |
| Table 2 (SA) | 121 | 121 | — | — |
| Section A (MS) | 21 | 21 | — | — |
| Section B (BK) | 38 | 36 | 1 (BK15 release path) | 1 (BK14) |
| Section C (NE-1…NE-24, SEC-1…SEC-10) + NE-25 | 35 | 35 | — | — |
| `architecture.md` §1 invariants | 9 | 9 (Appendix B) | — | — |

### A.1 Exit codes (`exit-routing.md`)

| Codes | Tests |
|---|---|
| 00h, 02h–04h, 10h, 12h–14h | CORE-X-CR-01, CORE-X-CR-03 (10h), CORE-X-UNINT-01 |
| 01h, 05h–07h, 09h–0Fh, 11h, 15h–17h, 19h–1Fh | CORE-X-CR-02 (`#UD` precedes the intercept) |
| 08h, 18h | CORE-X-CR-01 (reflect), EVT-CR8-02 (conditional branch), EVT-CR8-03 (conditional bit reflected) |
| 20h–23h, 26h, 27h, 30h–33h, 36h, 37h | CORE-X-DR-01 |
| 24h, 25h, 34h, 35h | CORE-X-DR-02 |
| 28h–2Fh, 38h–3Fh | CORE-X-DR-03 |
| 40h, 43h–45h, 47h, 4Ah–4Ch, 50h, 51h, 53h | CORE-X-EXC-01, CORE-DA-01 |
| 41h | CORE-X-EXC-01, CORE-RAISE-02, EVT-DBG-02, EVT-DBG-03 |
| 46h | CORE-X-EXC-01, CORE-X-CR-02, CORE-X-DR-02/03, CORE-L2SVM-02, CORE-L2SVM-08 |
| 48h | CORE-X-EXC-01 (hardware), UT-NST-EVT-3 (synthesized combination) |
| 4Dh | CORE-X-EXC-01, CORE-RAISE-01, CORE-MSR-02 |
| 4Eh | CORE-X-EXC-01, CORE-EII-01 |
| 55h | CORE-X-EXC-01 (Ph 5, CET hosts) |
| 42h, 49h | CORE-MASK-01 |
| 4Fh, 54h, 56h–5Dh, 5Fh | CORE-X-EXC-02 (never produced; 02 bits as 12's) |
| 52h | **untested** (§A.7) — UT-NST-ROUTE-2 |
| 5Eh | EVT-INIT-02 |
| 60h | CORE-INTR-01…03, CORE-HLT-02, CORE-A19-01/02, EVT-GATE-01…05, EVT-SHADOW-01/02, EVT-VMUX-01, EVT-HLT-01, EVT-STORM-01, B3 |
| 61h | CORE-NMI-01, EVT-NMI-01…04, EVT-HLT-04 |
| 62h | CORE-DESTR-02 |
| 63h | EVT-INIT-01…03 (synthesized), CORE-DESTR-02 (hardware form) |
| 64h | EVT-VIRQ-04, EVT-VMUX-01/02 |
| 65h | CORE-X-CR-04 |
| 66h–71h, 73h, 76h, 79h, 7Dh | CORE-X-MISC-01, CORE-X-UNINT-01 (not 76h) |
| 72h | CORE-X-CPUID-01, B1, B2, B8 |
| 74h | CORE-X-MISC-01, EVT-NMI-02, EVT-NMI-03 |
| 75h | CORE-X-SWINT-01 |
| 77h | CORE-X-MISC-01, CORE-PAUSE-01/02 |
| 78h | CORE-HLT-01/02, EVT-HLT-01…05, CORE-MASK-01 (IDLE_HLT masked), SURF-GIF-03 (L1 side) |
| 7Ah | CORE-L2SVM-02, CORE-L2SVM-07; L1 side SURF-INVLPGA-01/02 |
| 7Bh | CORE-X-IOIO-01…06 |
| 7Ch | CORE-X-MSR-01…07, CORE-MSR-02 |
| 7Eh | **untested** (§A.7) — UT-NST-ROUTE-2 |
| 7Fh | CORE-SHUT-01, CORE-DESTR-03, UT-NST-EVT-3 (synthesized) |
| 80h | CORE-X-L3-01, RL-7.6; L1 side SURF-VMRUN-*, SURF-NE-* |
| 81h | CORE-L2SVM-09, CORE-RUN-01 (report channel); L1 side SURF-VMMCALL-01…03 |
| 82h, 83h | CORE-L2SVM-01…05; L1 side SURF-VMLS-01…04 |
| 84h, 85h | CORE-L2SVM-02, CORE-L2SVM-06, EVT-L2GIF-01/02, EVT-VGIF-01; L1 side SURF-GIF-01/02 |
| 86h | CORE-L2SVM-08; L1 side SURF-SKINIT-01 |
| 87h, 89h–8Eh | CORE-X-MISC-01 |
| 88h | CORE-X-SWINT-01 |
| 8Fh–9Fh, A5h, A6h, A7h–BFh | CORE-MASK-01 |
| A0h–A3h | CORE-X-MISC-01 (SKIP where the feature is absent) |
| A4h | CORE-X-MISC-01 (TlbiCtl advertised) / CORE-MASK-01 (not advertised) |
| 400h | NPT-L1F-01…08, NPT-L0-01…08, NPT-NP0-01, NPT-EII-01, CORE-L2SVM-05, FUZZ-NPT, B4 |
| 401h | CORE-DESTR-02 (injected) |
| 402h, 403h, 404h, 406h, 407h, F000_0000h, VMEXIT_VC, −4, −3, −2 | UT-NST-ROUTE-3 only (§A.7) |
| −1 | CORE-DESTR-01 |

### A.2 `state-mapping.md` Table 1 (control area)

| Rows | Tests |
|---|---|
| CA1, CA2 | CORE-X-CR-01…03, EVT-CR8-02/03, CORE-MASK-02, CORE-NW-01 |
| CA3, CA4 | CORE-X-DR-01…03, CORE-NW-01 |
| CA5 | CORE-X-EXC-01/02, CORE-MASK-01 |
| CA6 | CORE-INTR-01…03, EVT-GATE-*, CORE-MASK-02 |
| CA7 | CORE-NMI-01, EVT-NMI-01…05, SURF-NE-20 |
| CA8, CA9 | CORE-MASK-02 (stripped from 02), EVT-INIT-01…03 (CA9 decides the L1-level INIT) |
| CA10 | EVT-VIRQ-04, EVT-VMUX-01 |
| CA11 | CORE-X-CR-04 |
| CA12–CA19, CA21–CA23, CA25, CA28, CA31, CA35 | CORE-X-MISC-01, CORE-X-UNINT-01 |
| CA20 | CORE-X-MISC-01, CORE-TSC-01 |
| CA24 | CORE-X-CPUID-01 |
| CA26 | CORE-X-MISC-01, EVT-NMI-02/03 |
| CA27 | CORE-X-SWINT-01 |
| CA29 | CORE-X-MISC-01, CORE-PAUSE-01 |
| CA30 | CORE-HLT-01/02, EVT-HLT-* |
| CA32 | CORE-L2SVM-07 |
| CA33 | CORE-X-IOIO-01…04 |
| CA34 | CORE-X-MSR-01…05 |
| CA36 | CORE-MASK-02 and CORE-NW-01 (bit carried; the exit itself untested, §A.7) |
| CA37 | CORE-SHUT-01, CORE-DESTR-03 |
| CA38 | SURF-NE-13, CORE-X-L3-01 |
| CA39 | CORE-L2SVM-09 |
| CA40, CA41 | CORE-L2SVM-01…05 |
| CA42, CA43 | CORE-L2SVM-06, EVT-L2GIF-01, EVT-VGIF-01 |
| CA44 | CORE-L2SVM-08 |
| CA45, CA47–CA52 | CORE-X-MISC-01 |
| CA46 | CORE-X-SWINT-01 |
| CA53–CA58 | CORE-MASK-01, SURF-NE-22 |
| CA59–CA62 | CORE-X-MISC-01 |
| CA63 | CORE-X-MISC-01 / CORE-MASK-01, SURF-NE-21 |
| CA64–CA67 | CORE-MASK-01, SURF-NE-22 |
| CA68, CA69 | CORE-PAUSE-01/02, SURF-NE-21, CORE-NW-01 |
| CA70 | CORE-X-IOIO-01…06, SURF-NE-14, CORE-NW-01 |
| CA71 | CORE-X-MSR-01…07, SURF-NE-14, CORE-NW-01 |
| CA72 | CORE-TSC-01, CORE-MSR-02 (MS7, MS8), CORE-SEC-01 |
| CA73 | CORE-ASID-01, SURF-NE-15, NPT-FLUSH-01 |
| CA74 | CORE-TLB-01…03, CORE-L2SVM-07, CORE-EPOCH-01, NPT-TIGHT-01 |
| CA75, CA76 | CORE-ERAP-01 |
| CA77, CA81, CA84, CA87, CA91, CA95, CA97, CA98, CA111, CA113, CA123, CA125 | CORE-MASK-01, CORE-NW-01 |
| CA78 | CORE-SA-01/02, EVT-VIRQ-01/02, EVT-CR8-01…03 |
| CA79 | EVT-VIRQ-01…05, EVT-VMUX-01/02, EVT-L2GIF-01 |
| CA80 | EVT-VGIF-01, CORE-FIX-01, SURF-VMRUN-05 |
| CA82, CA83 | EVT-NMI-05, EVT-L2GIF-01 |
| CA85, CA86, CA94 | EVT-VIRQ-01…03 |
| CA88 | CORE-SEC-01, EVT-GATE-04/05, EVT-CR8-02 |
| CA89 | EVT-VGIF-01, SURF-NE-21 |
| CA90 | SURF-NE-20, EVT-NMI-05 |
| CA92, CA93, CA104–CA109, CA112, CA114, CA116, CA119, CA121, CA122, CA129–CA160 | SURF-NE-22, CORE-NW-01 |
| CA96 | EVT-SHADOW-01…04, SURF-VMRUN-05 |
| CA99–CA102 | every reflect (REFLECT-OK), INVALID-OK, CORE-EII-01/02, CORE-A19-01, CORE-RAISE-01 |
| CA103 | SURF-NE-18, SURF-NE-18L, CORE-SEC-01 |
| CA110 | SURF-NE-21, MP-05 |
| CA115 | CORE-NW-01 |
| CA117 | CORE-INJ-01…06, SURF-NE-16, CORE-A19-01 |
| CA118 | SURF-NE-18, CORE-SEC-01, NPT-FMT-01, NPT-ROOT-* |
| CA120 | CORE-L2SVM-04/05, SURF-NE-21 |
| CA124 | CORE-CLEAN-01…03 |
| CA126 | CORE-INJ-04/05, CORE-DA-01, NPT-EII-01 |
| CA127, CA128 | CORE-DA-01, CORE-X-EXC-01 (`#PF` bytes) |
| CA161 | CORE-NW-01 |

### A.3 Table 2 (state-save area)

| Rows | Tests |
|---|---|
| SA1–SA16 | CORE-SA-01/02, SURF-NE-12 (SA6), SURF-NE-23 |
| SA17–SA24, SA29–SA32, SA37–SA40 | CORE-VMLS-L2-01, CORE-NW-01 |
| SA25, SA26, SA33, SA34, SA41, SA43, SA45, SA58, SA66, SA84, SA92, SA94, SA112, SA121 | CORE-NW-01 |
| SA27, SA28, SA35, SA36 | CORE-SA-01/02 |
| SA42 | CORE-SA-02, SURF-NE-23 |
| SA44 | CORE-SA-01/02, CORE-MSR-02 (MS1), SURF-NE-06/11/12 |
| SA46–SA57, SA67–SA69 | CORE-NW-01, CORE-MSR-02 (MS21: PMC shared live state) |
| SA59–SA61 | CORE-SA-01/02, SURF-NE-07/08/09/12/19/24 |
| SA62, SA63 | CORE-SA-01/02, CORE-FIX-01, SURF-NE-10 |
| SA64 | CORE-SA-01/02, EVT-DBG-02/03, SURF-VMRUN-05/06 |
| SA65, SA70, SA74 | CORE-SA-01/02, CORE-FIX-01, SURF-VMRUN-01 (SA74) |
| SA71–SA73 | CORE-CET-01, SURF-NE-17, CORE-NW-01 (no CET) |
| SA75–SA82 | CORE-VMLS-L2-01, CORE-X-MSR-06 (MS20) |
| SA83 | CORE-SA-01/02, CORE-FIX-01, CORE-X-EXC-01 (`#PF` CR2 rules) |
| SA85 | CORE-SA-01, CORE-SA-03, CORE-SA-04, SURF-NE-18, NPT-MT-01 |
| SA86–SA91, SA95–SA111, SA113–SA120 | CORE-NW-01, SURF-NE-22 (LBR/IBS masked) |
| SA93 | CORE-SPEC-01 (DEC-28 option (c)) |

### A.4 Section A (MSRs) and Section B (bookkeeping)

| Rows | Tests |
|---|---|
| MS1–MS19, MS21 | CORE-MSR-02 (one sub-case each), CORE-X-MSR-01/03/04/05 |
| MS9 | CORE-SPEC-01 |
| MS20 | CORE-X-MSR-06 |
| BK1 | REFLECT-OK everywhere, EVT-INIT-01/03, STRESS-04, UT-NST-LVL-1 |
| BK2–BK5 | SURF-EFER-01/04, SURF-VMCR-02/03, SURF-HSAVE-01, SURF-MSRRESET-01, SURF-GIF-01/02 (`fallbacks`), CORE-MSR-02 (MS2, MS3) |
| BK6, BK7 | SURF-VMRUN-01, SURF-VMRUN-07, REFLECT-OK |
| BK8, BK13 | EVT-GATE-01…05, CORE-INTR-01/02 |
| BK9 | SURF-VMRUN-06, EVT-DBG-01 |
| BK10 | CORE-SLOT-01/02 |
| BK11 | SURF-CPUID-02, HEALTH |
| BK12 | CORE-MASK-02 |
| BK14 | **untested** (§A.7) |
| BK15 | MP-09 (allocation at join); release path UT-VCPU-1 only |
| BK16 | CORE-SLOT-02/03, CORE-EPOCH-01, SURF-EFER-04, EVT-INIT-01 |
| BK17 | CORE-CLEAN-01…03, SURF-VMRUN-04 |
| BK18 | CORE-X-MSR-04, CORE-X-MSR-07 |
| BK19 | CORE-X-IOIO-05/06 |
| BK20 | NPT-ROOT-01/02, NPT-POOL-02 |
| BK21 | CORE-EII-02, NPT-EII-01 |
| BK22 | EVT-VMUX-01/02, EVT-L2GIF-01 |
| BK23 | CORE-L2SVM-06, EVT-L2GIF-01/02 |
| BK24 | CORE-SA-03/04, NPT-* |
| BK25 | EVT-GATE-04/05, EVT-CR8-02 |
| BK26 | EVT-VGIF-01 |
| BK27 | EVT-NMI-05 |
| BK28 | CORE-X-CR-01 (E1 with/without DecodeAssists), CORE-DA-01 |
| BK29, BK31 | EVT-NMI-02/03 |
| BK30 | CORE-L2SVM-04/05 |
| BK32 | CORE-MSR-02 (MS1), CORE-L2SVM-02 |
| BK33 | NPT-FLUSH-01 |
| BK34 | CORE-L2SVM-07 |
| BK35 | CORE-SPEC-01 (under option (c) the fold is never armed; the fold itself only if task 6.6b adopts option (b), then BN-SPEC) |
| BK36 | CORE-A19-01 |
| BK37 | CORE-FIX-01 (H2 snapshots of both blocks), UT-VCPU-2 |
| BK38 | CORE-CLEAN-03, CORE-TLB-01 |

### A.5 Section C (nested-entry rules) and SEC rules

| Rule | Tests |
|---|---|
| NE-1 | SURF-UD-01 |
| NE-2 | SURF-UD-02 |
| NE-3 | SURF-VMRUN-01, SURF-VMRUN-03 |
| NE-4 | SURF-VMRUN-02, HW-P1 |
| NE-5 … NE-25 | SURF-NE-05 … SURF-NE-25 (one test per rule; NE-18 also SURF-NE-18L) |
| SEC-1 | SURF-NE-05, SURF-VMLS-04, CORE-X-IOIO-06, CORE-L2SVM-03, NPT-L1F-08, FUZZ-* with the canary map |
| SEC-2 | CORE-MASK-02, CORE-SEC-01 |
| SEC-3 | CORE-X-MSR-05, SEC audit |
| SEC-4 | CORE-SEC-01, SEC audit |
| SEC-5 | CORE-ASID-01 |
| SEC-6 | SURF-NE-21/22, CORE-MASK-01 |
| SEC-7 | CORE-SEC-01 |
| SEC-8 | CORE-TSC-01, CORE-MSR-02 (MS7) |
| SEC-9 | SEC audit at every install, NPT-SIZE-01, NPT-TRK-*, FUZZ-NPT |
| SEC-10 | SEC audit, CORE-DESTR-01 (the verdict names the rule) |

### A.6 Phase-document items without a state-mapping or exit-routing row

| Item | Tests |
|---|---|
| phase 0.1 (VM_HSAVE_PA in all configurations) | SURF-HSAVE-01, OFF-05 |
| phase 0.4 (switch), 0.5 (auxiliary blocks), 0.6 (caller audit) | REG-2, UT-VCPU-*, CORE-FIX-01, CORE-VMLS-L2-01, CORE-MSR-02 (MS10/MS12 use L1's TSC domain) |
| phase 1.7 / §7.2 (GIF terms) | SURF-GIF-01…03, EVT-INIT-04 |
| DEC-18 / task 5.1 (interposed MMIO from L2) | NPT-L0-06, RL-HV-2 |
| DEC-20 (HLT park) | CORE-HLT-02, EVT-HLT-* |
| DEC-25 / `nested-npt.md` §8 (pools) | NPT-POOL-01…03, MP-11 |
| R-2 | RL-R2, the `l1-preebs` synthetic reproduction |
| R-6 / OQ-12 | HW-P5, MP-05 |
| R-8 | EVT-STORM-03, STRESS-03 |

### A.7 Rows deliberately left without an integration test

| Row | Why | What covers it instead |
|---|---|---|
| 52h `#MC` | no stimulus exists that is safe on a live machine (no architectural machine-check injection; vendor error-injection MSRs differ per family and poison real state); L0 intercepts no `#MC` (§8.5), so the path is the plain bitmap | UT-NST-ROUTE-2; CORE-MASK-02 shows the bit carried |
| 7Eh FERR_FREEZE | needs the legacy FERR#/IGNNE# external logic with CR0.NE = 0, which the reference platforms do not provide; plain bitmap row | UT-NST-ROUTE-2; CORE-MASK-02 |
| 402h–404h, 406h, 407h, F000_0000h, VMEXIT_VC, −2, −3, −4 | cannot be produced by construction: VMCB02 never enables AVIC, SEV-ES, SNP or PML (SEC-6) and F000_0000h is never written by hardware; forcing each through H5 `OverrideNextExitCode` would cost one AP per code for the same compare-chain branch that 401h already exercises end to end (CORE-DESTR-02) | UT-NST-ROUTE-3 (every code), CORE-DESTR-02 (401h as the representative) |
| BK14 `route.high` | the field was removed (`exit-routing.md` Issue 1, resolved in `architecture.md` §2); the row describes nothing | — |
| BK15 release of VMCB02 frames | a vCPU is never released while the machine runs | UT-VCPU-1 |
| "L2 walk write into the chunk → `raise_in_l2(#PF)`" (`nested-npt.md` §7.3, 400h) | unreachable while the chunk reads as zeros: a zero entry is not present, so the walk faults before any write (see the last section) | UT-NST-NPF-2 |

---

## Appendix B — Invariants (`architecture.md` §1)

| Invariant | Tests |
|---|---|
| I-1 hardware runs only VMCB01 or L0-built VMCB02; no L1 address used as host-physical except a proven IOPM | SEC audit (SEC-1, SEC-4), CORE-X-IOIO-06, SURF-NE-05, FUZZ-* (canary map) |
| I-2 VMCB02 intercepts ⊇ required; MSRPM02 ⊇ MSRPM01 ∪ (MSR_PROT ? MSRPM12 : ∅) | CORE-MASK-02, CORE-X-MSR-05, SEC audit |
| I-3 composed leaves ⊆ both levels | SEC audit at install, NPT-SIZE-01, NPT-TRK-01…05, MP-03, NPT-TIGHT-01, FUZZ-NPT/CONC |
| I-4 VMCB01 changes during L2 only in the named ways | CORE-FIX-01 (snapshot comparison), CORE-VMLS-L2-01, CORE-MSR-02 (MS7/MS8) |
| I-5 one GPR set and one VMLOAD set | CORE-GPR-01, CORE-VMLS-L2-01 |
| I-6 L2 exits never reach L1-only code | CORE-RUN-03 (L1 census unchanged), UT-EXITS-1 |
| I-7 L1's and L2's event records exchange only architecturally | CORE-EII-02, CORE-INTR-01 (vector not consumed), EVT-GATE-03, EVT-STORM-01/02 |
| I-8 V_INTR_MASKING = 1 in every VMCB hardware runs | CORE-SEC-01 |
| I-9 composed table pages never reused while reachable | UT-NPT-12, NPT-POOL-01, MP-11, SEC audit, canary map |

---

## Issues found in the design documents

Each item names where the documents disagree with each other, with the code,
or with what testing needs, and how this plan specifies the test meanwhile.
Nothing here was changed in the design documents.

| # | Document / section | Issue | How the tests are specified |
|---|---|---|---|
| 1 | `hot-path.md` §2 ("Net: +3 instructions"), DEC-04 ("three instructions more"), README goal 4 and S4 ("+3"), `phases/phase-00-scaffolding.md` task 0.4 and its verification ("exactly the three added instructions"), `hot-path.md` §6 B7 | Against today's switch (`crates/vcpu/src/switch.rs:184-256`: `vmload rax; vmrun rax; vmsave rax; pop rax`) the sequence §2 prints adds **four** instructions: `push rax`, `push qword ptr [rcx + VMRUN]`, `pop rax` before `vmrun`, and `pop rax` between `vmrun` and `vmsave` (the text itself says the exit-side pop "replaces nothing"). DEC-04's sketch omits the `push rax` its later `pop` needs. | REG-2 checks the exact four-instruction sequence of §2. The count in DEC-04, README, S4, phase 0 and B7's basis should say four, or the sequence must change. |
| 2 | `phases/phase-03-composed-npt.md` Verification ("Benchmarks B5–B7 (NPF fill cost, write-tracking cost, flush-point cost)") vs `hot-path.md` §6 | In §6 those are B4, B5, B6; B7 is the non-nested regression. | §4.2 uses `hot-path.md` numbering; phase 3 records B4–B6. |
| 3 | `phases/phase-02-nested-core.md` Verification ("first benchmark numbers for the nested round trip B1–B4") | B4 (composed NPF fill) cannot exist before phase 3. | Phase 2 records B0, B1, B2, B3, B7, B8 (§7.5). |
| 4 | `hot-path.md` §6 ("RDTSC probes … at the instruction after `vmrun` returns and immediately before the next `vmrun`") vs `phases/phase-00-scaffolding.md` task 0.10 (probes in `vcpu/src/vcpu.rs`) and DEC-16 (no assembly beyond the switch change) | Taking timestamps at the `vmrun` instruction means adding `rdtsc` to the assembly (and it clobbers RAX/RDX there). In Rust around `switch::enter` they exclude the switch's ≈ 57 host instructions and its `VMLOAD`/`VMSAVE`/`STGI`. B7's "+5 vs phase 0" is then invisible to the L0 window, since the added instructions are inside the switch; and "phase 0" does not say whether the baseline is before or after the switch change. | §4.1 takes the probes in Rust; the switch's fixed cost is B0 variant (ii); B7 is measured L1-side against `phase-0-pre` (before 0.4). The budgets B1–B6 should be read as excluding the switch. |
| 5 | `phases/phase-00-scaffolding.md` Verification ("`MEASURE_EXITS` per-code cycle means within noise of the pre-phase baseline") | `MEASURE_EXITS` is created by task 0.10 of the same phase, so no pre-phase baseline of it can exist unless 0.10 lands and is measured before 0.4. | §5.2: `phase-0-pre` = the pre-phase commit plus task 0.10 only; 0.10 must be ordered first. |
| 6 | `exit-routing.md` 60h and 61h rows ("both only when L2 is not in an interrupt shadow") vs `architecture.md` §7.3 "L2's interrupt shadow" (the resolution of `exit-routing.md` Issue 4: the `#VMEXIT(INTR/NMI)` to L1 ignores L2's shadow; only an injection into L2 waits) | The main table was not updated to the resolution. Hardware behavior for a physical interrupt during a guest shadow with the INTR intercept set is not stated by the anchor. | EVT-SHADOW-02 follows `architecture.md` §7.3; hardware probe case p3e (§2.7.4) measures what the CPU does and settles it. |
| 7 | `exit-routing.md` 400h row ("write-tracked page ∧ write → perform the write on the real page + `written`", and Issue 9's resolution cell) vs `nested-npt.md` §7.3 (the named resolution: phase 3 untracks, zaps, puts the roots into flush-on-flush and installs a writable leaf; phase 5 *may* emulate) | Two different behaviors for an L2 write to a tracked L1 page. | NPT-L0-07 tests `nested-npt.md` §7.3 (untrack count, flush-on-flush, later writes do not exit). |
| 8 | `exit-routing.md` 81h row (2) "open (OQ-4 interim, not in DEC-21)" vs DEC-21 as amended (resolution #5 of `exit-routing.md`) | The row still calls the interim rule open. | CORE-L2SVM-09 tests DEC-21 as amended: pulzar's selectors served from L2 only when VMCB12 does not intercept VMMCALL. |
| 9 | `state-mapping.md` SA93, MS9, BK35 and CA71's fold clause ("Host with SpecCtrl (advertised, DEC-14)", the fold, `l1_spec_ctrl`/`l2_spec_ctrl`) vs DEC-28 (option (c): not advertised, pass-through) and DEC-14 (SpecCtrl "no") | The mapping rows describe the rejected option (b); only the resolution footnote says so. | CORE-SPEC-01 tests option (c); the fold is tested only if task 6.6b adopts (b) (BN-SPEC). |
| 10 | `state-mapping.md` SA41/SA43 (bytes 4C8h–4CAh and 4CCh "copied from 02, i.e. 0" by a qword copy) and CA98 (068h bits 63:2 "written as 0") vs `hot-path.md` §3.3 (CPL written as a byte, 4C8h–4CAh stay as L1 wrote them) and `architecture.md` §6.1 step 1 (only architecturally defined bits written; reserved bytes left as L1 wrote them) | Contradictory writeback of reserved bytes; §3.3 also still counts 068h as one written quadword. What real hardware does with them is unspecified. | CORE-NW-01 (kind P) expects every reserved byte unchanged, per `architecture.md` §6.1; its hardware-mode run reports the CPU's behavior. |
| 11 | `state-mapping.md` row-count table and Section C ("NE-1…NE-24, SEC-1…SEC-10", 34 rules) vs `architecture.md` §11 (NE-25, CR4.FRED → `VMEXIT_INVALID`, DEC-29) | NE-25 has no Section C row. | SURF-NE-25 covers it and maps it to SA59. |
| 12 | `state-mapping.md` BK2 ("1 → 0 drops every slot's VMCB12 identity") vs BK20 (a slot's composed-root reference is released only at eviction, VMCB12.NP = 0 or reset) and `phases/phase-03-composed-npt.md` Verification ("no L0 pool leak across 100 L2 VM start/stop cycles (census accounting returns to baseline)") | After an L1 hypervisor stops its VMs or unloads (`rmmod kvm_amd` clears EFER.SVME), slots keep their roots referenced and the warm-root LRU keeps up to 16 more, so the pool cannot return to its baseline; "returns to baseline" is undefined. | NPT-POOL-02 and RL-KVM-1 require the roots to be released when EFER.SVME is cleared plus an explicit reclaim (H5 `ForceReclaim`). If the design keeps the references, the criterion must become "baseline + the tables of the roots still referenced by slots + ≤ 16 warm roots". |
| 13 | `phases/phase-04-events.md` Verification ("census: no `unarmed()` warnings") | `inject::unarmed()` (`crates/inject/src/lib.rs:624`) observes only L1 entries; the L2 entry path has no equivalent, so a lost L1-level event while L2 runs would be invisible. | `NestedCensus` gets `l2_unarmed` (an L2 entry with an L1-level event owed and no window armed); HEALTH and RL criteria require 0. |
| 14 | DEC-14 and the phases | The advertisement phase is given only for NP (task 3.10), VGIF/vNMI (4.4) and the pause filter (5.3); NRIPS, VmcbClean, FlushByAsid, DecodeAssists, VMSAVEvirt and TlbiCtl have none. | SURF-CPUID-02's table: the first four from phase 1, VMSAVEvirt and TlbiCtl from phase 2 — to be confirmed. |
| 15 | DEC-14 ("SEV/SEV-ES/SNP (Fn8000_001F) no") vs `architecture.md` §3.1 and phase task 1.3 (only Fn8000_000A and Fn8000_0001_ECX[SKINIT] are rewritten) | Nothing clears the SEV bits of Fn8000_001F, so L1 would see SEV offered while a VMCB12 enabling it gets `VMEXIT_INVALID` (NE-22). | SURF-CPUID-03 expects Fn8000_001F EAX[4:1] = 0; the CPUID task must include it. |
| 16 | `architecture.md` §4.1 VMMCALL ("pulzar's own selectors and the portal notifications are served first, exactly as today") | Today a portal marker on a processor without a portal, or after the portal is gone, stops the vCPU (`crates/exits/src/lib.rs:396-404`, `crates/exits/src/firmware.rs:80-111`). With nested on this remains an L1-triggerable stop for an instruction that is architecturally `#UD` for L1. | SURF-VMMCALL-03 expects `#UD`; the design should state that stale/out-of-place notifications are `#UD` with nested on. |
| 17 | `architecture.md` §7.2 ("breakpoint `#DB`s are discarded" while L1's GIF = 0), `phases/phase-04-events.md` task 4.7 ("only relevant without VGIF, where L0 injects") | With VGIF the real GIF is 1 while L1 runs, so hardware delivers an instruction-breakpoint `#DB` to L1 during L1's virtual GIF = 0 — unlike bare metal (Tbl.15-10, F8). The design does not say this deviation is accepted. | EVT-DBG-04 checks discarding in the `fallbacks` build and records the delivery on VGIF hosts as the accepted deviation; needs an explicit statement in the design. |
| 18 | `architecture.md` §10 and DEC-15 (VMLOAD/VMSAVE operand in a device region: zeros / dropped writes) vs §3.3 (hardware VMSAVE-virt for L1) | With VMSAVE-virt the access to an interposed region reaches L0 as an NPF on VMCB01; that path (`crates/exits/src/nested.rs:56-73` → `Partition::dispatch`) decodes the instruction for the device model and cannot perform a `VMLOAD`/`VMSAVE`. How the NPF path recognizes and applies the §10 rule is not specified. | SURF-VMLS-04 includes the `E1000E_BAR0` operand and expects the §10 behavior with no stop and no device side effect. |
| 19 | `modules.md` §13 ("stage `nested-probe.efi` as the guest's boot target") vs the code | `crates/xtask/src/esp.rs:16-19` stages hv-core at `EFI/Microsoft/Boot/bootmgfw.efi`, while `crates/hv-loader/src/firmware.rs:55,58` loads the hypervisor from `\pulzar.efi` and the *guest* from `\EFI\Microsoft\Boot\bootmgfw.efi` (both from commit 3f25ab7) — as staged the loader finds no hypervisor image. And on a machine with Windows installed a probe at the guest path is a second match, which `load_guest` refuses (`GuestImageAmbiguous`, `:105`). | §2.1.2: hv-core at `\pulzar.efi`; an hv-loader feature `probe-guest` points the guest path at `\EFI\pulzar\nested-probe.efi`. The staging bug needs a fix independent of nesting. |
| 20 | `phases/phase-00-scaffolding.md` Verification ("`cargo xtask vm`"), task 1.10 and `modules.md` §13 ("`xtask vm --probe`") | The subcommand is `cargo xtask run` (`crates/xtask/src/main.rs`); `vm.rs` is its module. | §7.1 specifies `cargo xtask run --probe` (alias `cargo xtask probe`). |
| 21 | `modules.md` §14 (`hypercall`, `hv-loader` unchanged), DEC-23 and `modules.md` §1 (`pub const NESTED: bool = false;`), phase task 0.10 (`MEASURE_EXITS` "in `config`"), R-8 ("probe IPI storms with AVIC on and off") | Testing needs: test-only `PULZ` commands (H1–H7), the hv-loader `probe-guest` feature, and a way to build the "test builds" phase 1 speaks of — a literal `false` constant cannot be switched without editing source; there is also no way to turn AVIC off for R-8 (`crates/hv-core/src/avic.rs` decides alone). | §2.1.9: `NESTED`/`MEASURE_EXITS` as `cfg!(feature = …)` constants (still compile-time, DEC-23), features `nested-test`, `tiny-pool`, `fallbacks`, `software-apic`; `tools/nested-census`. |
| 22 | `nested-npt.md` §7.3 and `exit-routing.md` 400h ("L2 walk write into the chunk → `raise_in_l2(#PF)`") | Unreachable while the chunk reads as zeros: a zero entry is not present, so the walk faults before any write. | Unit test only (UT-NST-NPF-2, §A.7). |
| 23 | `state-mapping.md` CA74 ("03h/07h → 01h when FlushByAsid is not advertised") vs DEC-14 (FlushByAsid "yes", not "if the host has it") and R-15 (older CPUs without it) | Whether FlushByAsid is advertised on hosts without it is contradictory. | Advertised iff the host has it (SURF-CPUID-02); CORE-TLB-01 expects 01h for 03h/07h when it is not. |
| 24 | `phases/phase-02-nested-core.md` task 2.6 ("HLT (reflect or simple park)") vs DEC-20 (the union wake predicate, task 4.6) | The phase-2 park's wake condition is not stated. | CORE-HLT-02 requires only that an L1-level interrupt with gate `Static` and the INTR intercept wakes it into a synthesized 60h; the rest is EVT-HLT-* in phase 4. |
| 25 | DEC-27 table (A-19 row "—") vs `state-mapping.md` CA117/Issue 14 and `architecture.md` §5 step 6 (the A-19 outcome and EVENTINJ.V "subject to probe P-3") | The A-19 ordering itself (does the INTR exit precede the injection?) has no probe although the design depends on it. | P-3 gains case p3c (A-19) and p3e (shadow, item 6); CORE-A19-01 takes its expectation from them. |
| 26 | `architecture.md` §3.2 VM_CR citation (`exits/src/msr.rs:382`) | The `DISABLED` constant is at `crates/exits/src/msr.rs:384` (as `current-state.md` has it). | Cited as `:384` (OFF-02). |

### Resolution in the design documents (2026-09-30)

| # | Resolved in |
|---|---|
| 1 | DEC-04 (sketch now has `push rax`; +4 instructions; the 3-instruction variant rejected with reason), `hot-path.md` §2 (regions (a) 31, (e) 30) and §4 arithmetic, README goal 4 and S4, phase 0 task 0.4, `modules.md` §2.2, R-12, `current-state.md` addendum |
| 2, 3 | phase 3 verification → B4–B6; phase 2 verification → B0–B3, B7, B8 |
| 4, 5 | `hot-path.md` §6 (probes in Rust around `switch::enter`, budgets B1–B6 exclude the switch, B7 L1-side vs `phase-0-pre`); phase 0 "Order" (0.10 first) and task 0.10 |
| 6, 7, 8 | `exit-routing.md` rows 60h, 61h, 81h, 400h aligned with `architecture.md` §7.3, DEC-21 and `nested-npt.md` §7.3 |
| 9, 10, 11 | `state-mapping.md` SA93, MS9, BK35, CA71, CA98, SA41, SA43 rewritten; NE-25 added to Section C |
| 12 | `architecture.md` §3.2 (clearing EFER.SVME releases root references); phase 3 verification (defined criterion) |
| 13 | `modules.md` §10 `NestedCensus.l2_unarmed`; phase 4 verification |
| 14, 23 | DEC-14 ("When each is advertised"; FlushByAsid only if the host has it, 03h/07h → 01h otherwise) |
| 15 | DEC-14 SEV row, `architecture.md` §3.1 Fn8000_001F row, phase 1 task 1.3 |
| 16 | `architecture.md` §4.1 VMMCALL row; phase 1 task 1.8 |
| 17 | `architecture.md` §7.2 (accepted deviation), R-18 |
| 18 | `architecture.md` §4.1 new row (VMSAVE-virt operand outside RAM via `exits::npf`); phase 1 task 1.5 |
| 19 | separate task offered to the user (xtask/loader path mismatch is independent of nesting) |
| 20 | `cargo xtask run` in phases 0/1, `modules.md` §13, OQ-11, `current-state.md` |
| 21 | `modules.md` §1, §13, §14; DEC-23 (features behind the compile-time constants) |
| 22 | `nested-npt.md` §7.3 and `exit-routing.md` 400h (defensive, unreachable) |
| 24 | phase 2 task 2.6 (wake condition stated) |
| 25 | DEC-27 rows (A-19 → probe P-3 case p3c; shadow → p3e) |
| 26 | `architecture.md` §3 citations → `msr.rs:384` |
