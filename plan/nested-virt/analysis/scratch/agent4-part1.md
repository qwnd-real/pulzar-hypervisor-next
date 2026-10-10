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

Two personalities, chosen by the configuration file (§2.1.2):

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
  machine's feature record: `expect.p1`, `expect.p2`, `expect.p3a…d`,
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
| H1 `NESTED_CENSUS(cpu)` | 0x10 | `NestedCensus` of `cpu` (any CPU; monotonic counters read without synchronization) and that CPU's lifetime L1 exit counts per code from `exits::census` (`crates/exits/src/census.rs`): route outcomes per exit code (reflect/handle/decide), emulated `VMEXIT_INVALID` per NE rule, `vmcb02_hw_invalid`, `stops`, `l2_unarmed` (L2 entries with an L1-level event owed and no window armed — the L2 analogue of `inject::unarmed`), slot hits/misses/evictions, VMCB12 re-resolutions, `level`, BASE and N of the L2 ASID block, physical VM_HSAVE_PA of that CPU; partition-wide: nested-pool free/in-use/high-water, retired frames, reclamations, roots live/warm/created/zapped, tracked pages per tier, tracking-budget frames used and high-water, pending pages, batch barriers, flush points by kind, flush-on-flush roots, write-flood events, untracks, fills by composed leaf size, spurious NPFs, `sec_audit_violations` (+ first rule and field), `canary_violations` (+ first address and call site), portal notifications reflected from L2 (§3.6) |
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
