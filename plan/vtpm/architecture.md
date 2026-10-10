# vTPM architecture

Everything stated about existing pulzar code was read on 2026-10-08 at
`5237539`. Everything stated about ms-tpm-20-ref or IPP must be re-verified
against the pinned submodule revisions in phase 0/1; such claims are marked
*(verify at pin)*.

## 1. Components

| Where | What | New/changed |
|---|---|---|
| `third_party/ms-tpm-20-ref`, `third_party/cryptography-primitives` | Pinned submodules | new |
| `crates/tpm-guest` | `build.rs` compiles TPM + IPP + our C (platform, IPP backend, entry) twice: the enclave image (freestanding, fixed-base PE) and, for host targets, a static library for tests. Exposes the image bytes + segment table and (host only) FFI for tests | new |
| `crates/vtpm` | Host side: enclave loader and runner, scheduler policy, CRB register model and poller, PCR import orchestration | new |
| `crates/drivers/tpm` | pulzar's driver for the *physical* CRB TPM (commands over the firmware-described CRB, ACPI start) | new |
| `crates/vcpu` | XSAVE/XCR0 primitives (`xstate` module), a way to enter a block that is not one of the vCPU's own (`switch::enter` with a foreign `Block`) | changed |
| `crates/vlapic` | Host deadlines multiplexed onto the guest's timer; a counter of guest-IPI arrivals | changed |
| `crates/npt`, `crates/partition` | "Backed" pages: a guest page mapped RW onto a frame pulzar reads back; a fixed, eagerly built tree for the enclave | changed |
| `crates/partition/src/asid.rs` | One ASID reserved for the enclave outside the guest's and the nested block | changed |
| `crates/acpi` | TPM2 table parse; find the `MSFT0101` device and evaluate `_DSM` through uACPI | changed |
| `crates/exits` | Safe points, HLT park → idle window, MWAIT exit arm, takeover call in `Firmware::handed` | changed |
| `crates/nested` | L0's dynamic MWAIT intercept merged into VMCB02 and routed (reflect if L1 intercepts) | changed |
| `crates/hv-core` | Feature plumbing, CR4 bits at bring-up, enclave bring-up | changed |
| `crates/config` | `pub const VTPM: bool = cfg!(feature = "vtpm")` | changed |

## 2. The service guest

### 2.1 Image and memory

One image, built by `tpm-guest/build.rs`: TPM reference + TpmBigNum + our IPP
backend + IPP (`k1` and `l9`, §8.3) + our platform layer + a 30-line entry
stub. Linked with `lld-link /FIXED /BASE:<ENCLAVE_BASE> /ALIGN:4096` and
`/OPT:REF` over `-ffunction-sections -fdata-sections`; `build.rs` reads the
section table (`object` as a build-dependency) and emits a Rust table of
segments: guest address, file bytes, size, permission (RX / R / RW).

Enclave guest-physical layout (identity: enclave GPA = enclave VA):

| Range | Content | NPT permission |
|---|---|---|
| `ENCLAVE_BASE` … | image segments | text RX, rodata R+NX, data/bss RW+NX |
| next page | unmapped guard | — |
| stack (default 256 KiB, sized by measurement) | stack | RW+NX |
| next page | unmapped guard | — |
| mailbox (1 page) | host ↔ enclave protocol, §2.7 | RW+NX |
| `CRB_WINDOW` | aliases of the CRB frames (§6.2), same frames the guest sees | RW+NX |

Frames come from the chunk once at bring-up and are never released. NV
memory, PCR banks and all TPM state are the image's `.bss` — fully volatile
(U2).

### 2.2 Nested page tables

A fixed tree built eagerly at bring-up from `npt`'s existing entry types
(no lazy fill, no tracker, no coherence epochs): PML4 + PDPT + PD + one PT per
2 MiB the layout touches (4 KiB leaves, because segment permissions differ
page by page). Nothing else is mapped, so an enclave access outside its own
memory is an NPF, which is a failure (§2.8). The tree never changes after
bring-up, so the enclave's ASID never needs a flush after its first entry on
each CPU, and migrating the VMCB costs no TLB work.

### 2.3 Paging inside the enclave

CR3 → one PML4 page → one PDPT page with a single 1 GiB identity leaf
(RWX, WB). Long mode needs paging; protection is not its job here — the NPT
above is where code is RX and data NX, and the guest-crafted bytes the TPM
parses can never change it.

### 2.4 Block state and intercepts

- 64-bit mode: `EFER = LME|LMA|NXE|SVME`, `CR0 = PE|MP|NE|WP|PG` (TS/EM
  clear), `CR4 = PAE|OSFXSR|OSXMMEXCPT|OSXSAVE`, flat CS (L=1)/SS/DS/ES,
  GDTR/IDTR limit 0 (no interrupt or exception is ever delivered inside),
  `RFLAGS = 0x2`, `G_PAT` = WB default, TSC offset 0, `NP_ENABLE`,
  `nested_cr3` = §2.2 root, ASID = reserved enclave ASID, `V_INTR_MASKING`.
- Intercepted: every exception vector, `INTR`, `NMI`, `SMI`, `INIT`,
  `SHUTDOWN`, `HLT`, `VMMCALL`, all of SVM's own instructions, `MONITOR`/
  `MWAIT(X)`, `XSETBV`, `INVD`/`WBINVD`, `RDPRU`, `TASK_SWITCH`, CR/DR writes,
  `MSR_PROT` and `IOIO_PROT` with one all-ones MSRPM (8 KiB) and IOPM
  (12 KiB) shared by nothing else.
- Not intercepted: `CPUID` (IPP's dispatcher reads features), `RDTSC(P)`,
  `RDRAND`/`RDSEED`, `XGETBV`.

### 2.5 Running a slice

`vtpm::Enclave::run_slice(&mut self, until: Stop) -> Ended` is called from a
safe point (§4.5) on whichever CPU owns the enclave for this slice:

1. Claim: CAS the global owner from `None` to this CPU (fails → someone
   else is running it; return).
2. If the enclave last ran on another CPU, zero the VMCB clean field.
3. Extended state in (§3).
4. Loop: clear GIF, `switch::enter(enclave_block, enclave_vmcb)` — the
   existing world switch with the enclave's own `Block` (its 14 GPRs) whose
   snapshot field is set to *this* CPU's host snapshot; `VMLOAD`/`VMSAVE`
   name the enclave VMCB, so the guest's FS/GS/TR/LDTR/syscall MSRs in VMCB01
   are untouched. On return GIF=1 and any interrupt that caused the exit has
   already run its host handler. Classify the exit (§2.6); continue while
   `until` says so.
5. Extended state out, release owner, record the CPU.

The guest's VMCB, its `Block`, `after_exit` publication and AVIC "running"
withdrawal were all done by the guest's exit before the safe point, so the
guest is fully parked while the enclave runs: NPT barriers do not wait for
this CPU, AVIC senders take the kick path, physical interrupts land in the
host's handlers and from there in the guest's controller as they do today.

### 2.6 Exit classification

| Exit | Meaning | Next |
|---|---|---|
| `INTR`, `NMI` | preemption point; host handler already ran | ask `until` (§4) whether to continue |
| `HLT` | enclave idle: the request in the mailbox is answered, nothing queued | slice ends, work state → idle |
| `VMMCALL` | service call: `LOG` (drain ring in the mailbox page) | resume |
| exception, `NPF`, `SHUTDOWN`, anything else | enclave fault | failure mode (§2.8) |

### 2.7 Mailbox protocol (one page, host-written header, enclave-written status)

| Field | Writer | Meaning |
|---|---|---|
| `request` kind + sequence | host | `Init`, `AllocatePcrs`, `ImportPcrs`, `Lockdown`, `Execute` |
| `command[]`, `command_len` | host | snapshot of the guest's command (≤ CMD_SIZE) |
| `rsp_offset`, `rsp_capacity` | host | where in `CRB_WINDOW` the response goes |
| `cancel` | host (poller) | mirrors CTRL_CANCEL while a command is in flight |
| `tsc_hz`, `entropy_hint` | host | init parameters |
| `status` + sequence | enclave | done / failure, response length |
| `log` ring | enclave | text, drained by host on `VMMCALL LOG` (behind the `log` level) |

The enclave main loop: read request → act → publish status → `HLT`.
For `Execute` it runs `ExecuteCommand` on the private copy, writes the
response into the CRB response buffer, `sfence`, then a release store of
`CTRL_START = 0` — the moment the guest's driver sees completion.

### 2.8 Failure

A faulting enclave is never resumed. The host marks the vTPM failed, stops
scheduling it, and the poller answers every subsequent START itself with a
fixed `TPM_RC_FAILURE` response header (the guest's driver sees a TPM in
failure mode rather than a hang). Logical failures inside the reference
implementation use its own failure mode (`FAIL` → `_plat__Fail` →
`__builtin_longjmp` to the command loop), which keeps `GetTestResult` and
`GetCapability` working as the specification requires.

## 3. Extended state across a slice

The image's own target is soft-float, and nothing in pulzar saves FP state —
the guest's lives in the registers the whole time. `XSETBV` is not
intercepted, so the guest's XCR0 is the live XCR0 in the host too.

- **Host prerequisite:** `CR4.OSFXSR | OSXMMEXCPT | OSXSAVE` on every
  processor before its first `VMRUN` (BSP in bring-up, APs in
  `establish_processor_state`), only when `vtpm` is built. `CPUID.1:ECX[27]`
  already reflects the guest's own CR4 (`exits/src/cpuid.rs`), so the guest
  cannot observe the host bit.
- **Mask:** `M = x87|SSE|AVX` for `l9`, `M = x87|SSE|AVX|opmask|ZMM_Hi256|Hi16_ZMM`
  for `k1` — exactly what enclave code can modify (no PKRU, CET, AMX, MPX).
- **In:** `g = XGETBV(0)`; if `g & M != M` then `XSETBV(g | M)` (never clear a
  bit the guest enabled); `XSAVEC(guest_area[cpu], M)`; `XRSTOR(enclave_area, M)`.
- **Out:** `XSAVEC(enclave_area, M)`; `XRSTOR(guest_area[cpu], M)`; if
  changed, `XSETBV(g)`.
- Guest state is saved under `g | M`, so components the guest had disabled
  are preserved too and become unreachable again when `g` is restored.
- Areas: one per CPU for the guest (size from `CPUID.0DH.1:EBX` for the mask,
  64-byte aligned, in the per-CPU block), one for the enclave. The enclave's
  initial area is `XRSTOR` of an init header (MXCSR = 0x1F80, FCW = 0x37F).
- `XSAVEC`/`XRSTOR` and `XGETBV`/`XSETBV` live behind safe wrappers in
  `vcpu::xstate`, the one place with the `unsafe`, `SAFETY` comments stating
  the CR4 and alignment preconditions.

Cost: two `XSETBV` (only when the guest lacks bits of M), two `XSAVEC`, two
`XRSTOR` per slice — a few hundred cycles, small next to `VMRUN`/`#VMEXIT`.

## 4. Scheduler

### 4.1 Work state (machine-wide, atomics only)

`Idle` → `Pending { since }` → `Running { cpu, kind }` → back. `Pending` is
set by the poller when it snapshots a command (or by the takeover sequence's
requests); `Idle` when the enclave halts with nothing queued. A global
`wants_idle_windows` epoch flips with `Pending/Running` vs `Idle`.

### 4.2 Idle windows (opportunistic, never steal)

- **HLT** — already intercepted, already parks the host in `exits::park`.
  While work is pending, `park` runs `run_slice(until = !wakeable())`
  instead of `wait_until`. Any host interrupt exits the enclave; the loop
  re-evaluates `wakeable()` and either re-enters the enclave or lets `park`
  return to the guest. No time cap: the guest asked to sleep.
- **MWAIT / MWAITX** — not intercepted today. Every CPU, at its next safe
  point after the epoch flips, sets or clears `MWAIT`/`MWAIT_ARMED` (and the
  MWAITX counterpart) in its VMCB01 and soils the intercept clean bit. An
  intercepted MWAIT runs `run_slice(until = quantum elapsed || guest
  arrival)` with a host deadline at `now + Q_MWAIT` (default 100 µs), then
  steps over the instruction — a spurious wake, which the architecture allows
  and every idle loop handles. The quantum bounds how late a wake-by-write to
  the monitored line is noticed.
- I/O-port C-state reads are a possible third hint (needs an IOPM per vCPU,
  none exists today) — open question OQ4.

### 4.3 Forced slices and round robin

- The duty CPU's tick checks: `Pending` for ≥ `T_STARVE` (default 1 ms) and
  no slice running → choose a victim.
- Victim = next CPU after a global round-robin cursor that is running its
  guest (not parked — a parked one would already be taking the work — not
  held, online) and whose guard has expired. A CPU's guard expires once it has
  run its guest for ≥ `S_FORCED` since its last forced slice, which caps any
  one CPU at a 50 % duty cycle even on a one-processor guest.
- Victim is the duty CPU itself → slice now; else send the `vtpm` IPI
  (`ipi::register`), whose handler only sets a per-CPU flag; the victim's
  `#VMEXIT(INTR)` reaches its safe point, which runs the slice.
- A forced slice runs `run_slice(until = now < slice_end && !urgent && work)`
  with a host deadline at `slice_end = now + S_FORCED` (default 2 ms).
- At slice end with work left, the slice CPU advances the cursor and kicks
  the next victim itself — no tick-granularity gap; the guard is what keeps
  the rotation fair.

### 4.4 What ends a forced slice early (U8)

Guest IPIs and NMIs. `vlapic` gains a per-controller counter of
inter-processor deliveries accepted for this CPU (bumped where an ICR-sourced
or AVIC-kick delivery is accepted, distinct from device arrivals) and the
existing NMI path (`raise_nmi`). The slice loop compares the counter and the
NMI flag across each enclave exit. Device and timer interrupts are recorded
by the existing arrival path and injected when the guest resumes.

### 4.5 Safe points and interplay

- **Safe point** = end of the `RunPhase::Exit` callback in `Exits::run`, for
  both `self.exit` and `inner::exit` (L2 exits), only when the flow is
  `Resume`; plus `park` and the MWAIT arm. GIF and IF are set there, nothing
  is locked, and the guest is fully saved. One predictable branch on a
  per-CPU "anything for vtpm?" byte when idle.
- **Nested:** L0's dynamic MWAIT intercept is part of what VMCB02 is merged
  with; an L2 MWAIT is reflected when L1 intercepts it, handled by L0
  (quantum + step over) otherwise. HLT routing is unchanged.
- **INIT/SIPI, shutdown:** a slice never spans `Flow::Leave`; a startup
  message ends the slice through the same "guest wants the CPU" check.
- **AVIC:** unchanged — the CPU has withdrawn its running bit at the exit, so
  deliveries during a slice arrive as kicks.

### 4.6 Tunables (constants in `vtpm`, defaults to be measured in phase 9)

| Name | Default | Meaning |
|---|---|---|
| `POLL` | 1 ms | duty tick period |
| `T_STARVE` | 1 ms | pending time before a forced slice |
| `S_FORCED` | 2 ms | forced slice budget and per-CPU guard |
| `Q_MWAIT` | 100 µs | MWAIT idle quantum |

## 5. Timer multiplexing (`vlapic`)

Today the guest's divide, count, mode and vector are programmed onto the real
timer and read back from it (`hardware/timer`). The addition is a per-CPU
**host deadline** (physical TSC):

- `vlapic::set_host_deadline(Option<u64>)` on the calling CPU, plus a vector
  claimed with `descriptors::claim` whose handler marks "host deadline due"
  for the safe point and answers `Consumed`.
- **Guest-owned** (no host deadline, or the guest's next expiry is earlier):
  exactly today's code path. Zero added cost.
- **Host-owned** (host deadline earlier): the guest's timer is captured into
  a software model — mode, divide, initial count, LVT, next expiry in TSC
  (counting modes convert remaining bus ticks with the calibrated timer
  frequency and the clock's TSC rate; deadline mode keeps the guest's
  deadline) — and the hardware is armed at the host deadline with the claimed
  vector. While host-owned, `TMCCT` and `TSC_DEADLINE` reads are answered from
  the model and guest writes update the model and recompute the minimum.
- **Hand back** at the host expiry: if the guest's expiry has passed, its
  vector is requested in the emulated controller (unless masked) exactly as an
  arrival would be. Then: deadline mode → write the guest deadline with the
  guest's vector; one-shot → reload the remaining count (rounded up, existing
  floors applied); periodic → stay host-owned until the guest's next expiry
  edge and reprogram the periodic timer there, so its phase is kept.
- All conversions and decisions are pure functions over values with host
  tests, the way `vlapic` already tests its timer decisions.

Users: the duty tick (§6.4), forced-slice ends, MWAIT quanta.

## 6. The CRB device

### 6.1 Geometry, as firmware described it (U3)

From the TPM2 table: control area address and start method (2 = ACPI start,
7 = CRB, 8 = CRB + ACPI start). From the physical control area, read once at
takeover: `CMD_SIZE`, `CMD_LADDR/HADDR`, `RSP_SIZE`, `RSP_ADDR`, `INTF_ID`.

- **PTP layout** (control area = locality-0 page + 0x40, e.g. 0xFED40040 on
  QEMU `tpm-crb`): all five locality pages are taken (locality 0 live, 1–4
  inert, so the physical TPM is unreachable through any of them).
- **Control-area-only layout** (typical of start method 2): the page(s)
  holding the control area and every page the command and response buffers
  span.

The vTPM's canonical `CMD_*`/`RSP_*` are the physical values — buffers stay
inside the `_CRS` ranges firmware published (Linux insists), and every page
they span is backed (§6.2), so the guest can always reach them. Effective
buffer size = min(physical size, profile `MAX_COMMAND_SIZE`/`MAX_RESPONSE_SIZE`),
and `TPM_PT_MAX_COMMAND_SIZE`/`RESPONSE_SIZE` report the same.

### 6.2 Backed pages and memory types

New NPT region kind next to `sink`: a page mapped RW onto a frame pulzar
allocated *and reads back*, recorded in the map so a neighbour's fault never
lays a large page over it. Frames are initialized with the current bytes of
the physical pages, then canonicalized. The guest maps the range UC; per APM
Vol. 2 "Memory Consistency Issues" and Tables 15-19/15-20, guest UC over host
WB is UC, and UC over a WB MTRR range (our frame is DRAM) is **CD** — uncached
*and snooping* — so the host's WB direct-map accesses and the enclave's WB
alias are coherent with the guest's.

### 6.3 Register model (pure, host-tested)

Offsets relative to the locality page (control-area-only layout: minus 0x40).

| Off | Register | Guest access | Poller each tick |
|---|---|---|---|
| 0x00 | LOC_STATE | RO | rewrite: `tpmRegValidSts`, `locAssigned`, `activeLocality`, `tpmEstablished` from the model |
| 0x08 | LOC_CTRL | WO | atomic `xchg 0`, act on requestAccess / relinquish / seize / resetEstablishment |
| 0x0C | LOC_STS | RO | rewrite: granted, beenSeized |
| 0x30 | INTF_ID | RO | rewrite: physical value with CRB-only capability bits forced (CapCRB=1, CapFIFO=0, selector CRB, IntfSelLock, idle bypass, xfer size) |
| 0x40 | CTRL_REQ | RW | atomic `fetch_and` clearing processed cmdReady / goIdle |
| 0x44 | CTRL_STS | RO | rewrite: tpmIdle, tpmSts (fatal) |
| 0x48 | CTRL_CANCEL | RW | read; forwarded to `mailbox.cancel` while in flight |
| 0x4C | CTRL_START | RW | read; 1 with Ready + nothing in flight → start a command |
| 0x50/0x54 | INT_ENABLE / INT_STS | RW | rewrite 0: no interrupt is offered |
| 0x58–0x6F | CMD/RSP size and addresses | RO | rewrite canonical values |

Read-only registers are rewritten every tick (a guest store to one is
undone within 1 ms); guest-writable ones are only touched with atomic
read-modify-writes, so a guest store landing mid-tick is never lost.

### 6.4 The tick

Duty CPU (the BSP after takeover), host deadline every `POLL`; at the next
safe point: poll (§6.3), then the starvation check (§4.3). Roughly a dozen
CD accesses, ~1–2 µs. Inert locality pages are canonicalized on the same
tick.

### 6.5 Command lifecycle

1. Guest: (request locality) → `cmdReady` → writes command → `START = 1`.
2. Tick: state Ready, START=1, none in flight → copy `min(commandSize,
   CMD_SIZE)` bytes into `mailbox.command` (the only read of guest-written
   command bytes), request `Execute`, state → `Pending`.
3. Scheduler runs the enclave (§4); it executes the snapshot and writes the
   response + `START = 0` (§2.7).
4. Guest polls START, reads the response, `goIdle`.

Cancel: tick sees `CTRL_CANCEL = 1` while in flight → `mailbox.cancel`;
`_plat__IsCanceled` reads it. `goIdle`/relinquish during a command are
honoured after it completes.

### 6.6 Localities

Locality 0 only. Requests for 1–4 are never granted; their pages show the
global `LOC_STATE` and ignore writes. DRTM localities cannot be served
(pulzar intercepts `SKINIT` already).

## 7. Physical TPM, PCR import, lockdown (U4, U5)

`drivers/tpm`, used once, at `ExitBootServices`, on the only running CPU,
before the pages are remapped:

1. Parse TPM2; refuse anything but start methods 2/7/8 (P10) — the guest
   keeps its physical TPM.
2. Map the control area (and PTP locality registers when present) UC with
   `map_physical`.
3. Protocol: request locality 0 if the layout has locality registers (keep
   it if firmware left it assigned), `cmdReady`, write command, `START = 1`;
   for 2 and 8 also evaluate `_DSM(6BBF6CAB-5463-4714-B7CD-F0203C0368D4,
   rev 1, fn 1)` on the `MSFT0101` device through uACPI (the convention Linux's
   `tpm_crb` follows); poll START with the PTP timeouts; read the response;
   `goIdle`.
4. Commands: `GetCapability(TPM_CAP_PCRS)` (allocated banks),
   `GetCapability(TPM_PT_STARTUP_CLEAR)` (ph/sh/eh enables), then
   `PCR_Read` until every allocated PCR of every bank is read (≤ 8 digests per
   response).
5. Leave the physical TPM idle with a read-only command last in its buffer,
   so a later `_DSM` start the guest's driver triggers on the physical side
   re-executes something harmless.

Enclave side, as mailbox requests in order: `Init` (manufacture with
RDSEED entropy, `_TPM_Init`, `Startup(CLEAR)`) at bring-up;
`AllocatePcrs(banks)` → `Shutdown`/`_TPM_Init`/`Startup(CLEAR)` so the
allocation takes effect; `ImportPcrs` (writes digests through the
reference's PCR storage accessor — `GetPcrPointer` *(verify at pin)*);
`Lockdown` (random platformAuth, and ph/sh/eh enables as the physical TPM
reports). Only then are the pages remapped, the tick armed, and the APs
started.

Failure anywhere in 1–5 → no takeover, warning logged, guest keeps the
physical TPM (fail open).

## 8. TPM core

### 8.1 Reference configuration

`TpmBuildSwitches.h`: `SIMULATION 0`, `CRYPTO_LIB_REPORTING 0`, library
compatibility check on in debug builds only. `TpmProfile`: PC Client
defaults (OQ1): RSA 2048/3072, ECC NIST P-256/P-384, SHA-1/256/384/512,
AES-128/256 (CFB required; CTR/OFB/CBC/ECB), HMAC, KDFs, ECDH/ECDSA/
ECSchnorr, RSASSA/PSS/OAEP; no SM2/SM3/SM4, Camellia, TDES. PCR banks at
manufacture: everything implemented, reallocated to the physical TPM's set at
takeover. Max command/response sizes per §6.1.

### 8.2 Platform layer (our C, replacing the simulator's `Platform/`)

*(function list to verify against `Platform_fp.h` at pin)*

| Function | Implementation |
|---|---|
| `_plat__GetEntropy` | RDSEED, RDRAND fallback, bounded retries |
| `_plat__TimerRead` & friends | RDTSC ÷ `mailbox.tsc_hz` (ms since init), never reset/stopped |
| NV (`_plat__NvMemory*`, `_plat__NvCommit`, ready state) | RAM array in `.bss`; commit succeeds and persists nothing (U2) |
| `_plat__IsCanceled` | `mailbox.cancel` |
| `_plat__LocalityGet` | 0 |
| `_plat__PhysicalPresenceAsserted` | false |
| `_plat__Fail` | `__builtin_longjmp` to the command loop (frame still live; the compiler spills MS-ABI callee-saved XMM6–15 around `__builtin_setjmp`) |
| ACT | not implemented |
| vendor/version properties | the reference's defaults (OQ2) |

### 8.3 IPP backend (`cryptolibs/Ipp`, mirroring the user's `ref/` OpenSSL files)

| TPM seam | IPP *(verify at pin)* |
|---|---|
| `TpmToIppHash.h`: state types, start/data/end | `ippsHashGetSize_rmf`, `ippsHashInit_rmf`, `ippsHashUpdate_rmf`, `ippsHashFinal_rmf` with `ippsHashMethod_SHA1_TT/SHA256_TT/SHA384/SHA512` (SHA-NI selected inside IPP) |
| state copy / export / import | `ippsHashDuplicate_rmf`, `ippsHashPack_rmf`/`Unpack_rmf` — **not** `memcpy`: IPP contexts align themselves internally |
| `TpmToIppSym.h`: AES key schedule, block encrypt/decrypt | `ippsAESGetSize`, `ippsAESInit`, one-block `ippsAESEncryptECB`/`DecryptECB` (bulk-mode override is a phase 9 option) |
| `BnModMult`, `BnMult`, `BnDiv`, `BnGcd`, `BnModInverse` | `ippsMul_BN`, `ippsDiv_BN`, `ippsMod_BN`, `ippsGcd_BN`, `ippsModInv_BN` on `IppsBigNumState` built over the TPM's limbs |
| `BnModExp` | constant-time Montgomery exponentiation for secret exponents (RSA CRT halves); a faster path is allowed only where the exponent is public (Miller–Rabin, public-key ops) |
| `BnCurveInitialize/Free`, `BnEccModMult`, `BnEccModMult2`, `BnEccAdd` | `ippsGFpECInitStd256r1/384r1` (generic `ippsGFpECInit` for others), `ippsGFpECSetPoint`, `ippsGFpECMulPoint` (with scratch buffer), `ippsGFpECAddPoint`, `ippsGFpECGetPoint`, `ippsGFpECTstPoint` |
| `BnSupportLibInit` | `ippcpInit`, choose the dispatch table |

Every IPP context lives in fixed-size static buffers sized by
`_Static_assert` against compile-time maxima and checked once against the
runtime `GetSize` answers in `BnSupportLibInit` (failure → TPM failure mode).

**Dispatch (P4, U6):** IPP sources compiled twice with IPP's merged-build
arch selection (`k1`, `l9`), which prefixes their symbols; our backend calls
IPP only through a struct of function pointers filled from either prefix once,
from CPUID (AVX-512 F/BW/DQ/VL/IFMA/VBMI2 + VAES + VPCLMULQDQ + GFNI → `k1`,
else AVX2 + BMI2 + ADX → `l9`, else no vTPM). The extended-state mask (§3)
follows the same choice. Fallback if prefixing proves incomplete for
internal symbols: `llvm-objcopy --prefix-symbols` per variant archive.

### 8.4 Build (U7)

`tpm-guest/build.rs`, modeled on `uacpi-sys`: `cc` with clang,
`--target=x86_64-unknown-windows-coff` for the image (`-ffreestanding
-fno-stack-protector -mno-stack-arg-probe` — the enclave stack is fully
backed and guarded in NPT — `-ffunction-sections -fdata-sections`,
per-variant `-march` flags for IPP), `x86_64-pc-windows-msvc` for host tests;
NASM `-f win64` for IPP's kernels, found through `NASM` env or `PATH`
(documented as a Windows host prerequisite with `C:\NASM`). Mem functions
for the image come from a small C file of our own (the enclave links no Rust).

## 9. Costs and memory

| Item | Size |
|---|---|
| enclave VMCB | 4 KiB |
| enclave NPT (PML4/PDPT/PD + PTs over ~4 MiB) | ~16–24 KiB |
| enclave paging | 8 KiB |
| MSRPM + IOPM (all-ones) | 20 KiB |
| mailbox | 4 KiB |
| guest XSAVE area per CPU (k1 mask, compacted) | ~2.6 KiB × CPUs |
| enclave XSAVE area | ~2.6 KiB |
| CRB frames | 4–5 pages |
| stack | 256 KiB (to be measured) |
| image (TPM + 2 IPP variants after `/OPT:REF`) + `.bss` | estimate 3–5 MiB — measured in phase 2 against the chunk budget |
| ASID | 1 |

| Event | Cost |
|---|---|
| no TPM work | duty tick: 1 exit/ms on one CPU; everything else unchanged |
| idle-window switch in/out | ~2–3 µs (XSAVE/XRSTOR ×2, XSETBV ≤2, VMRUN/#VMEXIT) |
| interrupt during a slice | one extra enclave `#VMEXIT` + resume, ~1 µs |
| forced slice | ≤ `S_FORCED` of steal on one CPU, rotating |
