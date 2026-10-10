---

## 3. Real-L1 validation

### 3.1 Common setup

| Item | Setup |
|---|---|
| pulzar build | release, `nested`, logging on (UART on bare metal, debug console under QEMU); `nested-test` only for runs whose criteria need H1 from inside an L1 (never for timing) |
| boot | bare metal: the USB stick of §7.3 without the probe; the loader boots the L1's own `\EFI\Microsoft\Boot\bootmgfw.efi` (`crates/hv-loader/src/firmware.rs:58`) — for Windows the installed boot manager; for Linux L1s the distribution's EFI loader copied to that path on the Linux ESP. QEMU: `cargo xtask run --os linux|windows --nested` (§7.1) |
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
| RL-KVM-0 | 1 | Linux L1, QEMU (QH-1) and RM-2 | `modprobe kvm_amd`; start a minimal L2 (`qemu -enable-kvm -kernel bzImage`) | module loads, `/dev/kvm` exists, the VM start fails with KVM's "entry failed, hardware error 0xffffffff" (the emulated `VMEXIT_INVALID`); L1 keeps running for 10 min of `stress-ng --cpu`; common criteria |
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

**Noise control (bare metal only).** Firmware setup: Core Performance Boost
off, global C-states off, fixed memory clock. Probe: HWCR[25] (CpbDis,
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
