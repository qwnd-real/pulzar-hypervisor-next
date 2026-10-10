# Hot-path baseline — compiled-code measurements

## What was measured, and against what

- **Binary:** `target/x86_64-unknown-uefi/release/hv-core.efi` (PE32+, image
  base `0x1_4000_0000`, `.text` RVA `0x1000`). Release profile is fat LTO +
  `codegen-units = 1` (root `Cargo.toml [profile.release]`), so the whole
  hot path is inlined across crate boundaries into two functions:
  `exits::Exits::run` (RVA `0x47250`, 14330 B — holds the switch and the whole
  Enter path) and `exits::Exits::exit` (RVA `0x4b710`, 32973 B).
- **Staleness:** all RVAs below are image-relative (add the image base for a
  linked address). `cargo build --release -p hv-core` over the current working
  tree reported `Finished` in 0.26 s with no recompilation
  (`scratch/release-build.log`), so the measured `.efi` (mtime 2026-09-28
  21:59) corresponds to the sources on disk, including the uncommitted
  `retire.rs` / `Completion` / two-feature-bit edits.
- **Source attribution:** the release `.pdb` beside the image carries only 63
  procedures (no line table). A parallel image was built with line tables into
  a separate target dir (`CARGO_PROFILE_RELEASE_DEBUG=limited`, LLVM `clang` on
  PATH for `uacpi-sys`; `scratch/lines-build.log`). Its `.text` differs from the
  measured image only by per-function base shifts; every function used below was
  verified to have a **byte-identical instruction stream** in both images via
  `scratch/compare.py` (e.g. `Exits::run` 2491/2491 instructions match at shift
  `+0x100`; `Exits::exit` 5565/5565 at shift `-0x60`; `next_rip`, `commit`,
  `nominate`, `settle`, `from_vcpu`, `Retirement::capture` all 100 %). So
  **instruction counts come from the measured image and source lines from the
  line-table image**, and the two describe the same code.
- **Method:** `scratch/annotate.py` (capstone + `llvm-symbolizer --inlining`)
  produced per-instruction source chains (`scratch/*-annotated.txt`);
  `scratch/walk.py` traced one concrete execution through each region with the
  branch decisions in `scratch/dec-*.txt` (documented per file). Counts are for
  the traced path (steady state: guest running, no interrupt owed, log level
  Info so `trace!` sites fall through). Loop bodies are noted where a path
  contains one. Tools: python 3.14 + capstone 5.0.7; LLVM 21 `llvm-symbolizer`.

The world-switch instructions sit at these RVAs (`scratch/fn.py find-bytes`):
`clgi` `0x48280`; `vmload` `0x49ca6` (pre-VMRUN) and `0x49ceb` (host snapshot);
`vmrun` `0x49ca9`; `vmsave` `0x49cac`; `stgi` `0x49cee` (in-loop return) and
`0x4a8d6` (aborted-entry path). All are inside `vcpu::switch::enter` inlined
into `exits::Exits::run` (`crates/vcpu/src/switch.rs:210-253`).

## Summary table (steady-state guest, per traced path)

| Region | instrs | calls | ind.calls | locked/xchg | fences | gs loads | push/pop | cond br |
|---|---|---|---|---|---|---|---|---|
| (a) VMRUN return → Exit callback | 30 | 1 | 0 | 0 | 0 | 0 | 3 | 1 |
| (b) Exits::exit pre-dispatch — software | 95 | 1 | 0 | 1 | 0 | 3 | 8 | 12 |
| (b) Exits::exit pre-dispatch — AVIC | 166 | 3 | 0 | 2 | 0 | 4 | 8 | 25 |
| (c) dispatch match | 6–10 | 0 | 1 | 0 | 0 | 0 | 0 | 1–5 |
| (d) Exits::enter body — software | 132 | 2 | 0 | 2 | 0 | 6 | 0 | 24 |
| (d) Exits::enter body — AVIC | ~336 + loop | 5 | 0 | 3 | 0 | 8 | 0 | 46 |
| (e) callback return → VMRUN | 27 | 0 | 0 | 0 | 0 | 0 | 3 | 0 |

"ind.calls" = indirect calls. The `push/pop` on (a)/(e) are the switch's own
`push rbp/rbx/rcx` + `pop rax/rbx/rbp` (`switch.rs:184-186,226,255-256`); the 8
on (b) are the `Exits::exit` prologue callee-saves. No SSE/AVX or x87 anywhere
(soft-float target). No `mfence/lfence/sfence` on any path — the one fence is a
`lock or dword [rsp], 0` (see (d)).

## (a) VMRUN return → Exit callback — 30 instructions

`scratch/path-a-vmrun-to-exit-call.txt`. From `vmrun rax` (`0x49ca9`) to the
`call 0x4b710` that invokes the Exit callback (`0x49d16`). Notable:

- `0x49ca9 vmrun` → `0x49cac vmsave rax` (save guest FS/GS/TR/LDTR/syscall MSRs
  to the VMCB) → 14 GPR stores into the `Block` → `0x49ceb vmload rax` (host
  snapshot) → `0x49cee stgi` (`switch.rs:217-253`).
- `pop rbx/rbp`; `mov r15,[rsp+0xa8]` reloads `self`; `mov rdx,[r15+0x98]`
  (`Vcpu::control` `vcpu.rs:632`) → `cmp qword [rdx+0x70], -1` = the
  `exit_code == INVALID` check (`vcpu.rs:409`), branch not taken.
- `call 0x4b710` = `Exits::exit` via the `run` closure (`lib.rs:197`,
  `vcpu.rs:417`). 1 call, 0 gs loads, 0 locked ops, 0 fences.

## (b) Exits::exit before the dispatch match

`Exits::exit` prologue: `push r15/r14/r13/r12/rsi/rdi/rbp/rbx` (8 callee-saves),
`mov eax, 0x14b8; call 0xbfc10 (__chkstk); sub rsp, rax` — **stack frame 0x14b8
= 5304 bytes** probed a page at a time (`lib.rs:263`). The one `call` on the
software path is this `__chkstk`.

### Software path (no AVIC) — 95 instructions, `scratch/path-exit-pre-dispatch-sw.txt`
Per inlined call, in program order (`lib.rs:263-315`):

| call site | source | instrs | notes |
|---|---|---|---|
| `exit_code` load | `lib.rs:264` (`Vcpu::control`) | 2 | `mov rax,[rdx+0x98]; mov r9,[rax+0x70]` |
| `partition.after_exit()` | `lib.rs:269` → `npt::coherence::Station::left` | ~10 | **1 gs load** (`0x4b749`, `cpu::current` `block.rs:136`), relaxed `mov byte [..],0` (not locked) |
| `census.record(vcpu)` | `lib.rs:270` → `census.rs:114-131` | ~20 | dense counter `saturating_add`; `cmp rcx,0x7d0` interval check falls through |
| `observe_task_priority` | `lib.rs:275` → `vlapic exits.rs:120` | ~35 | **2 gs loads** (`0x4c69a`, `0x4c772`); software arm = `TaskPriority::Block` → writes class into the vlapic model |
| `set_away(false)` | `lib.rs:282` → `startup.rs:68` | 3 | **`xchg byte [rax+rcx+0x194], dl`** (SeqCst store, the 1 locked op) |
| `avic_unpublish_running` | `lib.rs:290` → `activation.rs:1551` | 2 | early return: `ACTIVATED` not provisioned |
| `complete_iret` | `lib.rs:291` → `inject/lib.rs:216` | 6 | `awaiting_iret` None |
| `needs_next_rip` / `harvest` | `lib.rs:292-308` → `inject/lib.rs:131-159` | ~12 | EXITINTINFO invalid → nothing harvested |
| `firmware.retire` | `lib.rs:312` → `firmware.rs:167` | ~5 | AP has no portal (`firmware == None`) → returns |

Total: **3 gs loads, 1 locked (`xchg`), 0 fences, 1 call (`__chkstk`), 12 cond
branches.** (On the boot CPU, `firmware.retire` adds the portal-conceal path —
one `RwLock` acquire (`lock cmpxchg`) + `Change`/barrier — only until the guest
leaves the portal; not on the steady AP path.)

### AVIC path — 166 instructions, `scratch/path-exit-pre-dispatch-hw.txt`
Same skeleton with three differences that add ~71 instructions, 2 calls, 1
locked op and 1 gs load:

- `observe_task_priority` takes `TaskPriority::Backing` → `sync_task_priority`,
  which `call 0x7ecb0` (`DirectMap::reach`, `direct.rs:180`) to read the guest
  TPR byte out of the backing page (`activation.rs:2619`).
- `avic_unpublish_running` now runs to the end: a second `call 0x7ecb0` to reach
  the physical-ID table entry and a **`lock and qword [rax], rcx`** clearing
  `IS_RUNNING` (`activation.rs:1560`).
- Extra gs load for `current()` inside the AVIC helpers.

## (c) The dispatch match — jump table, 1 indirect call

`lib.rs:315`. Codes `0x60–0x86` go through a **jump table** of 0x27 signed
rel32 offsets at RVA `0xf98a0` (`cmp rbp,0x3ff; jg …; lea rax,[rbp-0x60];
cmp rax,0x26; ja default; movsxd rax,[table+rax*4]; add rax,tablebase; jmp rax`
at `0x4cf52-0x4cf7b`) — 8 instructions, **one indirect `jmp rax`**. Decoded
targets (`scratch/`, decoder in analysis notes):

| target | codes |
|---|---|
| `0x4cf7d` | INVLPGA, VMRUN, VMLOAD, VMSAVE, STGI, CLGI, SKINIT → `hidden_svm::refuse` |
| `0x4cfea` | CPUID, HLT, MSR, VMMCALL → `instruction` sub-dispatch |
| `0x4d536` | IRET |
| `0x4d839` | SMI, INIT and every undocumented code → error + Leave |
| `0x4ec2d` | INTR, NMI, VINTR → Resume |

Codes `0x400–0x402` (NPF / AVIC_INCOMPLETE_IPI / AVIC_NOACCEL) are a 3-way
compare chain after the `jg` (`0x4d11e-0x4d13f`). The CPUID/MSR/VMMCALL/HLT
handlers reached through `instruction` have their own second jump table over
`code-0x72` at `0xf9df8` (`lib.rs:372`, `0x4d423-0x4d43f`), a second indirect
`jmp`.

## (d) Exits::enter body

`Exits::enter` is inlined into `Exits::run`; its body runs after `clgi`
(`0x48280`, `switch.rs:301` via `vcpu.rs:380`) and returns to `vcpu::run` at
`0x49c30`. No prologue of its own (it shares `run`'s frame: `sub rsp, 0x1e8` =
488 B + 8 callee-save pushes).

### Software-driven — 132 instructions, `scratch/path-enter-sw.txt` (0x48280→0x49c30)
- `0x48280 clgi`.
- `shutdown()` check (`lib.rs:417`); `set_away(true)` → **`xchg byte
  [..+0x194]`** (`0x482bf`, 1 gs load + 1 locked, `lib.rs:421`).
- `avic_reconcile` (`lib.rs:427`) — `ACTIVATED` not provisioned → returns fast.
- `Driving::of(false)` = Software → `mirror_task_priority` (`lib.rs:453`): 1 gs
  load, steady state (class already equal) so no write.
- `take_nmi` loop (`lib.rs:458`): 1 gs load + a `lock cmpxchg` guard, none owed.
- `running()` (`lib.rs:466`): 1 gs load.
- `nominate()` (`lib.rs:492`): `call 0xb76e0` — see (d-aux).
- `commit()` (`lib.rs:497`): `call 0x686a0` — see (d-aux).
- `before_entry` (`lib.rs:527`): 1 gs load + `mov byte [..],1` (inside store)
  then **`lock or dword [rsp], 0`** (`0x49b6d`) = the SeqCst fence in
  `npt::coherence::Station::entering` (`coherence.rs:447`), then epoch acquire
  load; epoch unchanged → no flush.
- `publishes_running()` = false on the software path → skipped.

Totals: **2 calls, 2 locked ops (`xchg` set_away + the coherence fence-store),
0 real fences, 6 gs loads, 24 cond branches.** (`take_nmi`'s `lock cmpxchg` only
executes when an NMI is actually drained; the traced path takes the empty arm.)

### AVIC-driven — ~336 instructions + a bounded loop
`scratch/path-enter-hw-part1.txt` (0x48280→0x48af2, 170 instr, to the
`hand_over` loop) and `path-enter-hw-part2.txt` (0x494cc→0x49c30, 166 instr,
after it). Additions over software:
- `avic_reconcile` runs in full: two `call 0x4aa50` (`activation::settle`,
  `activation.rs:735,788`) around the register-page description; steady `Move`
  arm rebuilds nothing (`scratch/path-settle-steady.txt`: 29 instr, 0 calls).
- `hand_over` (`lib.rs:443`, `activation.rs:1715`): a `SLOTS`-iteration loop over
  the model's IRR/ISR banks copying pending vectors into the backing page; each
  taken slot does a `DirectMap::reach` and a write. Empty slots skip. The traced
  steady path takes the all-empty branch.
- `mirror_task_priority` / `arm_window` are **not** run (Hardware `Driving`
  arms no software window).
- `publish_running` (`lib.rs:533`, `activation.rs:1493`): `call 0x7ecb0`
  (`DirectMap::reach`) + **`lock or qword [rax], IS_RUNNING`** (`0x49e24`).

Totals across both halves: **5 calls, 3 locked ops (set_away xchg, coherence
fence-store, publish_running `lock or`), 8 gs loads, 46 cond branches**, plus
the hand_over loop.

### (d-aux) callees on the enter path
- `nominate` (`registers/interrupts.rs`, RVA `0x686a0`… no: `0xb76e0`),
  `scratch/path-nominate-empty.txt`: 101 instrs, **0 calls, 0 gs loads, 0
  locked**, 16 push/pop (8 callee-saves each way), frame `0xd8`. It is a straight
  scan of the 8 IRR/ISR bank words with `bsr`; trace disabled at runtime.
- `commit` (`inject/lib.rs`, RVA `0x686a0`), `scratch/path-commit-nothing.txt`:
  43 instrs, **0 calls, 0 gs loads, 0 locked**, 10 push/pop, frame `0xb0`.
  Nothing owed → falls through `choose` and `arm_window` early-returns.

## (e) Enter callback → VMRUN — 27 instructions

`scratch/path-e-entry-to-vmrun.txt`, `0x49c30`→`0x49ca9`. After the callback
returns Resume, `vcpu::run` publishes the accumulated clean/tlb and enters:
- `mov eax,[r15+0xa8]; movzx ecx,[r15+0xac]` read `entry.clean`/`entry.tlb`
  (`vcpu.rs:390`); `mov [r15+0xa8],0x1fff; mov [r15+0xac],0` reset to
  ALL_CACHED/DoNothing (`vcpu.rs:391`); `mov [rdx+0xc0],eax` (clean into VMCB
  `0xc0`), `mov [rdx+0x5c],cl` (tlb_control into VMCB `0x5c`) (`vcpu.rs:393-394`).
- `mov rax,[r15+0x80]` = guest VMCB PA; then the switch prologue
  (`push rbp/rbx/rcx`, 13 GPR loads, `mov rcx,[rcx]`) up to `vmload rax`
  (`0x49ca6`) and `vmrun rax` (`0x49ca9`).
- **0 calls, 0 gs loads, 0 locked ops, 0 fences, 3 pushes, 0 cond branches.**
  This is the minimal tail: two field stores publish clean-bits + TLB control,
  everything else is register marshalling.

## Cross-cutting observations for the nested design

- **gs-relative per-CPU loads** recur because `cpu::current` (`block.rs:136`,
  `mov rcx, gs:[0]`) is re-derived at each `vlapic::current()` /
  `partition::here()` / coherence call rather than cached: 3 on exit-sw, 6 on
  enter-sw, 8 on enter-AVIC. A nested world switch that adds VMCB12 translation
  and merge work per L2 entry/exit will multiply these unless a per-CPU cursor is
  threaded through.
- **Locked instructions** on the steady round trip: 1 (exit) + 2 (enter) on the
  software path, 2 + 3 with AVIC. All are SeqCst per-CPU stores
  (`set_away` `xchg`, the coherence fence `lock or [rsp],0`, AVIC
  `IS_RUNNING`/`IS_VALID` `lock or/and`) — none is cross-CPU contended in steady
  state, but each is a full barrier. The one architectural fence on the path is
  the coherence `lock or [rsp],0` in `before_entry` (`coherence.rs:447`), which
  every entry pays to make the NPT-change handshake sound.
- **No allocation, no `paging::with` lock** on the steady exit/enter round trip
  (the frame-list `replenish` in `Npt::fault` only reaches the allocator when a
  per-CPU list runs low). A nested implementation that walks/merges NPTs on the
  L2 NPF path must keep that property or it serialises every CPU's first touch.
- **`Exits::exit`'s 5304-byte stack frame** already probes with `__chkstk`; the
  VMCB12/VMCB02 working state a nested exit needs should not be a second large
  on-stack blob per exit.
