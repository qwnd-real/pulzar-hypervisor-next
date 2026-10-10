# Hot paths

The two halves of the nested round trip, instruction by instruction, grounded
in the compiled code of today's exit path
(`analysis/hot-path-baseline.md`, measured on the release image with fat LTO:
the whole path is inlined into `exits::Exits::run` and `exits::Exits::exit`).

Contents:
1. Baseline: what one exit costs today
2. The world switch (assembly)
3. Exit: from `#VMEXIT` to reflect-or-handle
4. Entry: emulated `VMRUN` and the L2 entry path
5. Assembly vs Rust, per component
6. Cycle budgets
7. Exactly which state moves on each transition

---

## 1. Baseline

Steady state, software-driven interrupt controller, no interrupt owed
(`hot-path-baseline.md` summary table):

| Region | Instructions | Calls | Locked | gs loads |
|---|---|---|---|---|
| (a) `vmrun` return → Exit callback (`call Exits::exit`) | 30 | 1 | 0 | 0 |
| (b) `Exits::exit` prologue + pre-dispatch (`lib.rs:263-314`) | 95 (AVIC: 166) | 1 (`__chkstk`) | 1 | 3 |
| (c) dispatch jump table | 6–10 | 1 indirect | 0 | 0 |
| (d) `Exits::enter` (+ `nominate` 101, `commit` 43) | 132 + 144 (AVIC: ~336 + loop) | 2 | 2 | 6 |
| (e) Enter callback → `vmrun` | 27 | 0 | 0 | 0 |

Two facts shape the nested design:
- **`Exits::exit` is expensive to enter**: it is a real `call` from the loop
  with 8 callee-saved pushes and a **5 304-byte frame** probed by `__chkstk`
  (`hot-path-baseline.md` (b)). Anything that must be fast cannot live behind
  that call.
- **The only full fence on the round trip** is the coherence handshake in
  `before_entry` (`lock or [rsp], 0`, `coherence.rs:447`); the only other
  locked operations are `set_away`'s `xchg` and the AVIC running-bit updates.
  The nested paths must not add any.

---

## 2. The world switch (assembly)

Today (`crates/vcpu/src/switch.rs:184-256`, 30 + 27 instructions around the
three SVM instructions). New sequence — the only assembly change in the whole
plan (DEC-04, DEC-16):

```asm
    ; RAX = VMCB01 physical (unchanged operand), RCX = &Block
    push rbp
    push rbx
    push rcx                         ; block pointer, popped after the exit
    push rax                         ; NEW (1): VMCB01, for the VMSAVE after the exit
    push qword ptr [rcx + VMRUN]     ; NEW (2): VMCB01 or VMCB02, chosen by Vcpu::run
    mov  rdx, [rcx + RDX]            ; … 13 guest GPR loads, RCX last (unchanged)
    …
    mov  rcx, [rcx + RCX]
    vmload rax                       ; VMCB01's VMLOAD set (L1's or L2's live values)
    pop  rax                         ; NEW (3): the block hardware runs
    vmrun rax
    ; #VMEXIT: RAX = the block hardware ran (host RAX restored by #VMEXIT)
    pop  rax                         ; CHANGED: VMCB01 (was: none — RAX already right)
    vmsave rax                       ; VMCB01 again (same meaning as today)
    pop  rax                         ; block pointer (unchanged)
    mov  [rax + RCX], rcx            ; … 14 GPR stores (unchanged)
    …
    mov  rax, [rax + SNAPSHOT]
    vmload rax                       ; host snapshot (unchanged)
    stgi
    pop  rbx
    pop  rbp
```

Net: **+4 instructions per exit**, for every guest: on entry `push rax`,
`push [rcx+VMRUN]` and the `pop rax` between `vmload` and `vmrun` (3); on the
exit side the `pop rax` before `vmsave` (1), which today needs nothing
because RAX already holds the operand. So region (a) of §1 grows from 30 to 31
instructions and region (e) from 27 to 30. All four touch the stack line that
the existing `push rcx`/`pop rax` already own. For a non-nested guest
`[rcx+VMRUN]` = VMCB01, so the behavior is identical. (A three-instruction
variant that issues `vmload` earlier is rejected in DEC-04.)

Why not keep VMLOAD/VMSAVE on VMCB02 while L2 runs: it would need the 12-item
VMLOAD set copied VMCB01 → VMCB02 on every nested entry and back on every
reflect (~16 quadwords each way) — 30–40 memory operations per round trip
instead of 4 stack operations, and a second copy of state that the
architecture says is one (DEC-04).

`Block.vmrun_target` sits after `snapshot`, inside the block's second cache
line (asserted), which the 14 exit stores already bring in.

---

## 3. Exit: from `#VMEXIT` to reflect-or-handle

### 3.1 Placement

The router runs **in the `Exits::run` closure, before `Exits::exit` is
called** (`crates/exits/src/lib.rs:195-198`):

```rust
unsafe {
    vcpu.run(|vcpu, phase| match phase {
        RunPhase::Enter => self.enter(vcpu),
        RunPhase::Exit => match self.nested.as_mut() {
            Some(nested) if nested.level() == Level::L2 => nested.exit(vcpu, &mut l1ctx!(self)),
            _ => self.exit(vcpu),
        },
    })
}
```

- A reflected or handled L2 exit never pays `Exits::exit`'s 8 callee-saves,
  5.3 KB frame and `__chkstk`, nor its L1 prologue (census, TPR observation,
  `set_away(false)`, AVIC unpublish, IRET completion, harvest, firmware
  retirement — all L1-specific, I-6).
- `Nested::exit` is `#[inline]` for the routing part (it shares `run`'s
  already-allocated frame, `sub rsp, 0x1e8`), and calls out-of-line only for
  the reflect writeback and the individual handlers.
- The non-nested path gains one load + compare + predictable branch
  (`self.nested` is `None` when `config::NESTED` is off, and `level` is `L1`
  almost always when it is on).

### 3.2 The routing sequence

```rust
#[inline(always)]
fn exit(&mut self, vcpu: &mut Vcpu, l1: &mut L1Context) -> Flow {
    l1.partition.after_exit();                 // coherence: this CPU left the guest (all levels)
    let slot = self.active_slot();             // index held in `level`
    let code = vcpu.control().exit_code;       // VMCB02 (selected)
    match route(&slot.route, code) {
        Routed::Reflect   => self.reflect(vcpu, l1, code),        // out of line, §3.3
        Routed::Handle(c) => self.handle(vcpu, l1, c),            // out of line per class
        Routed::Decide(c) => self.decide(vcpu, l1, c),            // out of line, exit-routing.md
    }
}

#[inline(always)]
fn route(route: &Route, code: ExitCode) -> Routed {
    match code.index() {                       // Some((word, bit)) for code < 0xC0
        Some((w, bit)) if route.decide[w] & bit == 0 =>
            if route.reflect[w] & bit != 0 { Routed::Reflect } else { Routed::Handle(code) },
        Some(_) => Routed::Decide(code),
        None => Routed::Decide(code),          // 0x400+ (NPF first) and the negative codes
    }
}
```

Expected code (x86-64, no calls, no gs loads, no locked ops):

```asm
    mov   rdx, [r15 + SELECTED_VMCB]      ; already loaded for the INVALID check in (a)
    mov   rax, [rdx + 0x70]               ; exit_code
    cmp   rax, 0xBF
    ja    .high                           ; NPF and friends
    mov   ecx, eax
    shr   ecx, 6                          ; word
    mov   r8,  [rsi + DECIDE + rcx*8]     ; rsi = &slot.route (one cache line)
    bt    r8,  rax                        ; bt masks the index to 0..63
    jc    .decide
    mov   r8,  [rsi + REFLECT + rcx*8]
    bt    r8,  rax
    jc    .reflect
    ; fallthrough: handle(code) — every code VMCB02 can produce that is neither
    ; conditional nor wanted by L1: the L0-owned INTR and NMI (SMI and INIT
    ; cannot occur, STRIP_02), and the L0_REQUIRED_02 codes L1 left
    ; unintercepted — CPUID (answer with L1's view), SHUTDOWN (L1 shutdown),
    ; and the other unconditional rows of exit-routing.md
```

**12 instructions** from the exit-code load to the branch, 2 loads from the
slot's routing line, 0 calls, 0 fences. Plus `after_exit` (~10 instructions,
1 gs load, 1 plain store — unchanged cost). The route line is written only at
nested entry (DEC-05), so it stays in L1 cache across the whole L2 run.

### 3.3 The reflect writeback

Straight-line field copies, VMCB02 → VMCB12, through the slot's cached host
pointer (no translation, no lock, no allocation), then the VMCB01 fix-up
(`architecture.md` §6.1):

| Part | Quadwords | Notes |
|---|---|---|
| ES, CS, SS, DS (0x400–0x43F) | 8 | contiguous; segment selector/attribute/limit/base only — no reserved bytes in this range |
| GDTR (0x460), IDTR (0x480) | 4 | LDTR (0x470) and TR (0x490) are *not* written |
| CPL (byte 0x4CB), EFER (0x4D0) | 1 byte + 1 | CPL as a byte, so VMCB12's reserved bytes 0x4C8–0x4CA stay as L1 wrote them; EFER.SVME from `l2_svme` |
| CR4, CR3, CR0, DR7, DR6, RFLAGS, RIP (0x548–0x57F) | 7 | contiguous |
| RSP (0x5D8), RAX (0x5F8), CR2 (0x640) | 3 | |
| G_PAT (0x668) | 0–1 | only when VMCB12.NP = 1 |
| S_CET/SSP/ISST (when mapped) | 0–3 | SPEC_CTRL is not written (DEC-28) |
| V_TPR/V_IRQ merge into VMCB12 0x60 | 1 (+4 ALU) | L1-visible bits only; L0's internal VGIF use never written (DEC-11, DEC-15) |
| interrupt shadow 0x68; EXITCODE, EXITINFO1/2, EXITINTINFO (0x70–0x8F); nRIP 0xC8; decode bytes 0xD0–0xDF | 8 | from `ExitInfo`: VMCB02's for hardware exits, explicit (nRIP 0, count 0) for synthesized ones |
| **VMCB12 total** | **≈ 33–37** | ≈ 70 instructions (load + store) |
| VMCB01: RIP, RAX, DR7, CR2, DR6, SPEC_CTRL, (G_PAT), RFLAGS.RF, interrupt shadow, V_GIF, ERAP; soil DRx/CR2/NP/INTERRUPT | ≈ 10 + 3 | |
| level/selection/slot bookkeeping | ≈ 5 | |

**≈ 100 instructions**, 0 calls, 0 locked, 0 gs loads. Then `Flow::Resume`,
and the next `RunPhase::Enter` is an ordinary L1 entry (today's path, (d) +
(e)), which is required because L1 is about to run and may be owed events.

### 3.4 L0-handled L2 exits

`Handle(INTR|NMI)` — the most frequent L0-owned exit (host interrupts while L2
runs): move VMCB02.EXITINTINFO into `slot.l2_pending` if valid (≈ 5
instructions), `Flow::Resume`, then the **L2 entry path** (§4.2). Total L0
software for a physical interrupt during L2: ≈ 31 + 3 + 10 + 12 + 5 + 40 + 30
≈ **130 instructions**, versus ≈ 440 for the same exit from L1 today.

---

## 4. Entry

### 4.1 Emulated `VMRUN` (L1 exit 0x80), steady state

L1's `VMRUN` exit is an L1 exit, so it takes today's (a) + (b) + (c) (≈ 135
instructions incl. the `Exits::exit` prologue) — that work is L1 bookkeeping
that is due whenever L1 stops. Then `Nested::l1_instruction(VMRUN)`:

| Step (`architecture.md` §5) | Steady-state work (VMCB12 unchanged except the uncached fields) | ≈ instr |
|---|---|---|
| 1 faults | SVME/PE flags from `VirtualSvm`, `nRIP − RIP == 3` ⇒ no prefix ⇒ default address size (else the decoder, cold), alignment/width | 15 |
| 2 capture | `NestedHost` 4 stores | 4 |
| 3 resolve | slot hit by GPA (4 compares), L0 epoch unchanged | 10 |
| 5 validate | only groups whose VMCB12 clean bit is clear + the always-read set: EVENTINJ rules, RFLAGS, TLB_CONTROL mapping, V_IRQ fields | 30 |
| 7 merge | RIP, RSP, RAX, RFLAGS, EVENTINJ(+err), nRIP, TLB_CONTROL, shadow, V_IRQ fields; route/MSRPM/IOPM/root untouched (their groups are clean); MSRPM generations compared (phase 6) | 30 |
| flush point | `TLB_CONTROL ≠ 0 || ASID changed` → `composer.pending()` load | 5 |
| 8 select | aux block, level, vmcb02 `Entry` soil for the uncached fields (none needed: RIP/RSP/RAX/RFLAGS/EVENTINJ/TLB/shadow are uncached) | 5 |
| **total** | | **≈ 100** |

Then the L2 entry path (§4.2) and (e).

### 4.2 L2 entry path

Replaces `Exits::enter` for L2 (`architecture.md` §5.1):

| Step | Work | ≈ instr |
|---|---|---|
| L1 shutdown / `running()` | as today | 8 (1 gs) |
| `set_away(true)` | as today | 3 (1 gs, 1 `xchg`) |
| L1-level gate | `Closed`: nothing. `Static`: `vlapic::pending_hint()` (phase 6) — one relaxed load covering the model *and*, when VMCB01's AVIC is on, a backing-page summary; only if set, `nominate` + `take_nmi` (+ `avic_deliverable`) (≈ 110–150, as today's L1 paths) | 3 |
| L2 re-injection | `slot.l2_pending` → EVENTINJ if valid | 4 |
| `before_entry` | as today (the one fence) | 10 (1 gs, 1 locked) |
| publish VMCB02 `Entry`, `vmrun_target` | (e) | 30 |
| **total, nothing pending** | | **≈ 57** |

No AVIC reconcile, no hand-over, no running-bit publication, no TPR mirroring
(`architecture.md` §5.1; they concern L1's controller, which is not running).

### 4.3 Summary of one nested round trip (L2 exit that L1 intercepts)

| Segment | L0 instructions |
|---|---|
| L2 `#VMEXIT` → router → reflect → L1 entry path → `VMRUN` VMCB01 | 31 + 13 + 10 + 100 + 276 + 30 ≈ 460 |
| (L1 handles the exit, executes `VMRUN`) | — |
| L1 `#VMEXIT(VMRUN)` → emulated VMRUN → L2 entry path → `VMRUN` VMCB02 | 31 + 102 + 100 + 58 ≈ 290 |
| **L0 total per round trip** | **≈ 750 instructions**, 3 locked ops, 1 fence, ~8 gs loads, 0 allocations |

For comparison, today one ordinary L1 exit costs ≈ 440 L0 instructions; the
nested round trip is two hardware round trips (four world switches) plus
≈ 1.7× one L1 exit's software.

---

## 5. Assembly vs Rust, per component

| Component | Choice | Justification |
|---|---|---|
| World switch (VMLOAD/VMRUN/VMSAVE/VMLOAD/STGI + 14 GPRs) | **assembly** (existing inline asm in the loop, +4 instructions) | *Required*: the SVM instructions and the GPR swap cannot be expressed in Rust. It is already inline in the loop with every guest-clobbered register declared, so the compiler spills only what is live (3 values) instead of 8 callee-saves (`switch.rs:47-66`), and the return address is never pushed, so there is no RSB mispredict per exit. At `#VMEXIT` only RAX (host value) and RSP are the host's; every other GPR holds the guest's and must be stored before any Rust code runs — the asm already does exactly that. |
| Router | Rust (`#[inline(always)]`) | compiles to the 12 instructions of §3.2 (`bt` on a loaded word); assembly cannot improve on it and would add a boundary |
| Reflect writeback / merge | Rust straight-line `u64` moves | no SSE/AVX in the image (soft-float target, `switch.rs:37-45`), so no wide moves exist; `rep movsq` has a start-up cost of tens of cycles, exceeding runs of 2–8 quadwords, and the field set is not contiguous (the VMLOAD-set fields sit between copied fields). Plain moves are what the compiler emits |
| VMCB12 reads | Rust `read_volatile` per field (`VmcbView`) | L1 may write VMCB12 concurrently (A-23); volatile reads make each field one load, no torn re-reads; no fence needed |
| Composed-table fill, walks, generation protocol | Rust atomics (`AtomicU64::compare_exchange` = `lock cmpxchg`, `fence(SeqCst)`) | exactly the existing `npt::tree` technique |
| Tracked-page write emulation (incl. `CMPXCHG16B`) | Rust atomics / `core::arch` intrinsic | the real atomic instruction on the real page; no hand-written asm |
| `INVLPGA` issued by L0 | one-instruction `unsafe` wrapper in `svm`'s low-level module (`asm!("invlpga rax, ecx")`) | required (no ecosystem crate provides it; `x86_64` has `invlpg` only); confined per AGENTS.md §4 |
| Cycle probes | `core::arch::x86_64::_rdtsc` | intrinsic |

What calling into Rust forces: nothing beyond today's calls. The only new
calls on the hot paths are `Nested::reflect` (once per reflect) and the
per-class handlers; each is a leaf-heavy function whose frame the compiler
sizes to its locals (target: ≤ 4 callee-saves, ≤ 256-byte frame, no
`__chkstk`, verified by disassembly in phase 6).

---

## 6. Cycle budgets

L0 software cycles only, steady state, on the reference machine. The probes
of phase 0.10 are taken **in Rust**, immediately after `switch::enter`
returns and immediately before it is called (DEC-16: no assembly beyond the
switch change), so the switch's own ≈ 60 host instructions and its
VMLOAD/VMSAVE/STGI are outside the window; they belong to B0, which also
covers the hardware world-switch cost outside L0's control. The per-path
instruction counts above include the switch regions (a) and (e); the cycle
budgets B1–B6 exclude them. Task 0.10 lands and is measured **before** task
0.4, giving the `phase-0-pre` baseline B7 is compared with
(`testing-and-benchmarks.md` §5).

| # | Path | Budget | Basis |
|---|---|---|---|
| B0 | Hardware round trip (`VMRUN` + `#VMEXIT`, empty handler) | measured | reference for the rest |
| B1 | Reflect: L2 exit → `VMRUN` VMCB01 (incl. today's L1 entry path) | ≤ 600 | ≈ 460 instructions, one fence |
| B2 | Nested entry: L1 VMRUN exit → `VMRUN` VMCB02, clean VMCB12 | ≤ 450 | ≈ 290 instructions |
| B3 | L0-handled physical INTR during L2 | ≤ 250 | ≈ 130 instructions + the fence |
| B4 | Composed NPF fill, intermediate tables present | ≤ 900 | walk ≤ 5 cached loads + map lookup + CAS + generation checks |
| B5 | Trapped L1 NPT write (decode + atomic perform + zap) | ≤ 3 000 | decoder-dominated, like today's MMIO emulation |
| B6 | L1 flush point, all tables Tracked | ≤ B2 + 50 | one atomic load |
| B7 | Non-nested exit regression, measured L1-side (round trip seen by the guest) | ≤ +5 cycles vs `phase-0-pre` | 4 switch instructions + 1 branch; they sit inside the switch, outside the L0 probe window, so only an L1-side measurement sees them |
| B8 | End-to-end: L2 `CPUID` intercepted by a minimal L1 handler, measured in L2 | ≤ 2 × B0 + 1 100 + L1's handler | four world switches + B1 + B2 |

Budgets are targets for phase 6; phase 2 records the first measurements and
phase 6 closes the gap or documents the measured cause.

---

## 7. Exactly which state moves on each transition

"—" = nothing moves (the state is already where it must be).

| State | L1 `VMRUN` → L2 (nested entry) | L2 exit reflected → L1 | L2 exit handled by L0 → L2 | `VMEXIT_INVALID` → L1 |
|---|---|---|---|---|
| 14 GPRs (Block) | — (L1 loaded L2's before VMRUN) | — (L1 sees L2's, B6) | — | — |
| RAX | VMCB12.RAX → VMCB02.RAX | VMCB01.RAX ← VMCB12 GPA | — | VMCB01.RAX ← VMCB12 GPA |
| RSP, RIP, RFLAGS | VMCB12 → VMCB02 | VMCB02 → VMCB12; VMCB01.RIP ← next_rip, VMCB01.RFLAGS.RF ← 0 | handler edits VMCB02 (e.g. RIP += len) | VMCB01.RIP ← next_rip, RF ← 0 |
| SPEC_CTRL | VMCB01 → VMCB02 (DEC-28) | VMCB02 → VMCB01 | — | — |
| ERAP CLEAR_RAP (host with ERAPS) | set in VMCB02 for the first L2 entry | set in VMCB01 for the next L1 entry | — | — |
| VMLOAD set (FS, GS, TR, LDTR, KernelGsBase, STAR, LSTAR, CSTAR, SFMASK, SYSENTER×3) | — (VMCB01 is the target for both levels) | — | — | — |
| ES, CS, SS, DS, GDTR, IDTR, CPL, EFER, CR0, CR3, CR4, DR7 | VMCB12 → VMCB02 (clean groups skipped) | VMCB02 → VMCB12; VMCB01 unchanged except DR7 ← 0x400 | — | — (DR7 ← 0x400) |
| CR2, DR6 | VMCB12 → VMCB02 | VMCB02 → VMCB12 **and** → VMCB01 (L2 values persist, A-12) | — | — |
| G_PAT | NP=1: VMCB12 → VMCB02; NP=0: VMCB01 → VMCB02 | NP=1: VMCB02 → VMCB12; NP=0: VMCB02 → VMCB01 only | — | — |
| Intercepts, TSC offset, pause | VMCB12 (∪ L0) → VMCB02 + route tables (only when the intercept group is dirty) | — | — | — |
| MSRPM / IOPM | composed / pointed (only when base or generation changed) | — | — | — |
| ASID, TLB_CONTROL | mapped; flush command | — | partition flush → `01h` | — |
| N_CR3 | root lookup (NP group dirty) | — | — | — |
| V_TPR, V_IRQ, prio, vector, IGN_TPR | VMCB12 → VMCB02 (V_INTR_MASKING forced 1) | VMCB02 → VMCB12 (L1-owned slot only) | — | — |
| VGIF/vNMI fields (when advertised) | VMCB12 → VMCB02 | VMCB02 → VMCB12 | — | — |
| L1 GIF | (architecturally 1 while L2 runs; nothing written) | VMCB01.V_GIF ← 0 | — | VMCB01.V_GIF ← 0 |
| EVENTINJ (+err, nRIP) | VMCB12 → VMCB02 | VMCB12.EVENTINJ per A-04 | `l2_pending` → VMCB02 | — |
| EXITINTINFO | — | VMCB02 (or undelivered L2 event) → VMCB12 | VMCB02 → `l2_pending` | — |
| EXITCODE, EXITINFO1/2, nRIP, decode bytes | — | VMCB02 → VMCB12 (NPF EXITINFO1 synthesized) | — | EXITCODE ← −1 only |
| Interrupt shadow | VMCB12 → VMCB02 | VMCB02 → VMCB12; VMCB01's cleared | — | VMCB01's cleared |
| L0 bookkeeping | `NestedHost`, slot, level ← L2, selected ← aux | level ← L1, selected ← primary, `l2_pending` cleared | — | level stays L1 |
