# Skeptic review — nested-SVM plan (agent 5)

Scope: the whole plan under `.tmp/nested-virt/` checked against the hardware
anchor (`hardware-anchor/`, `apm/`), `analysis/codebase-notes.md`,
`analysis/hot-path-baseline.md`, and the live source under `crates/`. Findings
already handled by the appended "Resolution" tables in `state-mapping.md`,
`exit-routing.md` and `testing-and-benchmarks.md` were excluded. Everything
below was verified against code or the anchor before reporting.

## Summary (counts by severity)

| Severity | Count | IDs |
|---|---|---|
| Critical | 1 | R5-01 |
| Major | 3 | R5-02, R5-03, R5-06 |
| Minor | 3 | R5-04, R5-05, R5-07 |

One-line list:
- **R5-01 (Critical)** — the MSRPM02 composition base (VMCB01's live MSRPM) has
  the x2APIC TPR/EOI/ICR/SELF_IPI bits *cleared* whenever L1's own APIC runs
  under hardware x2AVIC, so composed VMCB02 lets L2 reach the physical x2APIC.
- **R5-02 (Major)** — phase 4's headline exit criterion (Windows+Hyper-V boots
  to desktop) depends on phase-5 task 5.1 (interposed MMIO reached from L2).
- **R5-03 (Major)** — the L1→L2 transition unpublishes L1's AVIC but never
  harvests L1's AVIC backing-page IRR/ISR into the software model, so the
  model-based L1-level interrupt gate used while L2 runs can miss interrupts
  hardware already delivered to L1's page.
- **R5-06 (Major)** — the chunk-size decision (OQ-1, 64→128 MiB) is deferred to
  phase 7, but the composed-table pool that phases 3–4 (KVM, and Windows/HVCI
  4 KiB SLAT) exercise lives in the un-grown 64 MiB chunk.
- **R5-04 (Minor)** — a hardware `VMEXIT_INVALID` on VMCB02 is caught by
  `Vcpu::run` before the nested router, so `exit-routing.md` §C's "−1" row and
  the router's high-code compare chain for it are unreachable.
- **R5-05 (Minor)** — README goal 4 / S4 "+4 instructions" omits the per-exit
  `self.nested` level test on the non-nested path (R-12/B7 count it).
- **R5-07 (Minor)** — `Vcpu::run`'s pre-`RunPhase::Exit` INVALID check reads the
  *selected* block; interaction with the nested exit path deserves an explicit
  note.

---

## R5-01 — Critical — composed MSRPM inherits L1's AVIC MSR pass-through, exposing the physical x2APIC to L2

**Location.** `decisions.md` DEC-10 ("VMCB02's map must be `(VMCB12.MSR_PROT ?
MSRPM12 : 0) | MSRPM01`", "Composition is done in place: `slot_map[i] =
l1_map[i] | l0_map[i]`"); `state-mapping.md` CA71; `architecture.md` §5 step 7
(MSRPM bullet); `exit-routing.md` §B 7Ch and the 7Ch evaluator.

**Problem.** DEC-10 argues isolation is preserved because "VMCB02's map ⊇
MSRPM01", and MSRPM01 "intercepts … the APIC registers (`vlapic::intercepted()`,
`crates/hv-core/src/main.rs:645`)". That is only true when L1's APIC is *not*
hardware-accelerated. A vCPU has exactly one MSR permission page,
`msrpm_phys` (`crates/vcpu/src/vcpu.rs:189,278`). When L1's own controller is
brought up in **x2AVIC** mode (`crates/vlapic/src/avic/activation.rs:1179,1388`
→ `Vcpu::passthrough_msrs`, `vcpu.rs:693`), pulzar *clears* the intercept bits
for `TASK_PRIORITY` (808h), `END_OF_INTERRUPT` (80Bh), `COMMAND_LOW` (830h) and
`SELF_IPI` (83Fh) in that same physical page (`crates/vlapic/src/face/msr.rs:179`).
Unpublishing AVIC while L2 runs (`architecture.md` §5.1 step 2) clears only the
running bit; it does **not** re-intercept those MSRs (`disable()` re-intercepts,
but that path is not taken on an L1→L2 transition).

So when the composer builds MSRPM02 as `MSRPM12 | MSRPM01` from the live
`msrpm_phys`, the four x2APIC MSRs are 0 in both operands (L1 does not intercept
them either, since its own AVIC handles them). VMCB02 runs L2 with **AVIC = 0**
and V_INTR_MASKING = 1, neither of which intercepts an MSR. L2's `WRMSR 830h`
therefore issues a **real IPI on the physical APIC**, `WRMSR 80Bh` acknowledges
a real interrupt, `RDMSR/WRMSR 808h` reads/writes the physical TPR. This is a
direct isolation breach: L2 reaches L0's/other guests' interrupt hardware,
"beyond what L1 granted". It is reachable on the stated reference machine
(Zen 4 has x2AVIC, `testing-and-benchmarks.md` §1.2) with the default
(non-`software-apic`) build, and Windows/Hyper-V (the primary L1, OQ-3) runs
x2APIC.

**Why it matters.** Requirement 4 ("nothing L1 writes … can compromise L0 or
other guests"; "L2 never reaches L0's resources … APIC … beyond what L1
granted"). The plan's SEC-3 ("MSRPM02 ⊇ MSRPM01") is stated over the *static*
intercept set but implemented over a page that AVIC mutates at runtime.

**Fix.** State in DEC-10 / CA71 / §5 step 7 that the L0 contribution to MSRPM02
is the **logical** intercept set — `INTERCEPTED_MSRS` ∪ `vlapic::intercepted()`
∪ `mtrr::intercepted()` — computed independently of VMCB01's live MSRPM, i.e.
OR the canonical intercept bits into the composed map rather than OR-ing the
`msrpm_phys` page. Equivalently: after `slot_map = MSRPM12 | MSRPM01`, force the
`vlapic::intercepted()` and `INTERCEPTED_MSRS`/`mtrr` positions to 1
unconditionally. Add a probe (a "core"/"npt" case: L1 with AVIC on, L2 writes
830h/808h/80Bh, assert an MSR exit and no physical-APIC effect) and add the
rule to SEC-3.

---

## R5-02 — Major — phase 4's Windows+Hyper-V boot depends on a phase-5 deliverable

**Location.** `phases/phase-04-events.md` (task 4.10, "Windows 11 with Hyper-V
enabled: boot to desktop with VBS + HVCI; WSL2 starts"; Exit criterion "Windows
with VBS boots on the reference machine") vs `phases/phase-05-completeness.md`
task 5.1 (interposed MMIO from L2), DEC-18, `nested-npt.md` §2.2/§7.3,
`exit-routing.md` 400h.

**Problem.** DEC-18's own rationale: "The spoofing drivers must keep answering
when the OS becomes L2 under Hyper-V". Under Hyper-V with VBS/HVCI the Windows
OS runs as VTL0 — an L2 from pulzar's view — and reaches the physical NVMe and
Ethernet register regions pulzar interposes in the partition NPT
(`crates/drivers/nvme/src/controller.rs:154,160` `Trap::Writes`;
`crates/drivers/ethernet/src/intel.rs:103` `Trap::Everything`; adopted
unconditionally at `crates/exits/src/firmware.rs:250,259`). For an interposed
region the composed table installs **no leaf** and *every* L2 access (reads
included) faults to L0 (`nested-npt.md` §2.2), which must be served by
`Partition::dispatch` decoding L2 through the `Composed` view — and both
`exit-routing.md` 400h and `nested-npt.md` §7.3 mark that serve path as **phase
5, task 5.1**. Phase 4 has no interposed-from-L2 capability (its task list is
entirely events/interrupts). So once the Windows OS runs as L2 it cannot read
its NVMe/Ethernet registers, and phase 4's boot-to-desktop criterion cannot be
met with only phase-1..4 code.

**Why it matters.** Requirement 5 ("every phase … is verifiable on its own").
Phase 4's headline verification silently requires a phase-5 task; an implementer
who finishes phase 4 as written will find Windows hangs on disk access.

**Fix.** Either move a minimal interposed-MMIO-from-L2 serve (the read path at
least) into phase 4 as an explicit prerequisite of task 4.10, or restate phase
4's exit criterion to "Windows+Hyper-V reaches the point where the OS becomes
L2" and move the full boot-to-desktop gate to phase 5 (where RL-HV-2 already
lives). `testing-and-benchmarks.md` already lists RL-HV-1 under phase 4 and S3
under "phases 4, 5, 7" — align phase 4's stated exit criterion with that split.

---

## R5-03 — Major — L1's AVIC backing-page state is not harvested into the model at the L1→L2 transition

**Location.** `architecture.md` §5.1 step 2 and §8.2; `risks-and-open-questions.md`
R-8; `modules.md` §8.

**Problem.** While L2 runs, L1-level interrupt delivery is decided from the
software model: the gate calls `vlapic::nominate()` (`architecture.md` §5.1
step 4) and peers deposit into the model via the software doorbell
(`crates/vlapic/src/delivery/avic.rs` "accepts into the target's model"). But if
L1's own controller was running under hardware AVIC, its pending interrupts and
in-service/TPR state live in the **backing page**, and the plan's transition
merely *unpublishes* the running bit (§5.1 step 2) — it does not demote-with-
harvest. `Exits::exit`'s L1 prologue syncs only the task priority
(`observe_task_priority`, `crates/exits/src/lib.rs:275`); `avic_hand_over` moves
model→page and runs on *entry*, not exit. Nothing specified moves the page's
IRR/ISR back into the model at L1→L2. R-8 addresses the running bit and
`avic_reconcile`/publish, but not this page→model harvest.

**Why it matters.** Requirement 4/1 and the review's explicit "AVIC running bit
while L2 runs" target. An L1-level interrupt that hardware AVIC already deposited
in L1's backing page before L1 executed VMRUN would be invisible to the
model-based gate for the whole L2 residence — a lost/delayed interrupt, exactly
the failure R-8 names but does not close.

**Fix.** Specify, in `architecture.md` §5 (nested entry) or §5.1, that the
L1→L2 transition harvests L1's AVIC backing-page IRR/ISR/TPR into the software
model (the existing demotion harvest, or an explicit `avic` call) so the model
is authoritative for the L1-level gate while L2 runs; extend R-8's mitigation
accordingly and add a probe that arms L1 AVIC interrupts, enters L2, and checks
they are still delivered to L1.

---

## R5-06 — Major — the composed-table pool budget for phases 3–4 rests on a chunk-size decision deferred to phase 7

**Location.** `decisions.md` DEC-25; `risks-and-open-questions.md` R-1, OQ-1;
`phases/phase-03-composed-npt.md` (KVM L2, "no L0 pool leak"),
`phases/phase-04-events.md` (Windows+Hyper-V, HVCI).

**Problem.** DEC-25 sizes the nested pool at "8 MiB (2 048 frames) with the
64 MiB chunk", and R-1 rates it "high / performance" that 64 MiB "cannot hold
composed tables + tracking splits for a large L2 at 4 KiB granularity (e.g. a
Windows root partition with HVCI's 4 KiB SLAT regions …)". The remedy is OQ-1
(grow the chunk to 128 MiB, pool 32 MiB), but OQ-1 is a **phase-7** decision
("Decide … the chunk size (OQ-1) with the user", `phase-07` task 7.4). Phase 3
(KVM L2) and phase 4 (Windows+Hyper-V with HVCI's 4 KiB SLAT) run and are gated
*before* that decision, on the un-grown 64 MiB chunk. `CHUNK_SIZE` is a
compile-time loader/core constant (`crates/paging/src/chunk.rs:48`), so it is
not something phase 7 can flip without rebuilding and re-running phases 3–4.

**Why it matters.** Requirement 5 (each phase verifiable on its own) and the
memory-budget check. Phase 4's Windows/HVCI verification is the *worst case* for
the pool but runs on the smallest chunk; pool exhaustion → reclamation thrash or
flush-on-flush storms during the very run that is supposed to prove phase 4.

**Fix.** Make the chunk-size choice a prerequisite of phase 3 (or gate phases
3–4 on the 128 MiB build), and move OQ-1 to a phase-0/3 decision; phase 7 then
only confirms it. State the 64 MiB-vs-128 MiB expectation for each of phases
3, 4, 5 explicitly.

---

## R5-04 — Minor — VMCB02 hardware `VMEXIT_INVALID` never reaches the nested router

**Location.** `exit-routing.md` §C ("−1 … `vmcb02_invalid()`: log
`invalid::check(VMCB02, Limits::host())`; stop") and the "−1" main-table row;
`hot-path.md` §3.2 (high-code compare chain). Code: `crates/vcpu/src/vcpu.rs:409`.

**Problem.** `Vcpu::run` checks `self.control().exit_code == ExitCode::INVALID`
*between* the Enter and Exit callbacks and returns `Err(VcpuError::Invalid(…))`
before `RunPhase::Exit` runs. With `control()` returning the *selected* block
(the plan's DEC-06 change), an L2 hardware `VMEXIT_INVALID` on VMCB02 short-
circuits here and never enters `Nested::exit`/the router. The outcome is the
same (validate against host limits, stop), and `self.validate()` already uses
`processor::physical_address_bits()` + host `AvicLimits` — i.e. exactly
`invalid::check(VMCB02, Limits::host())` — so behavior is correct, but the
router path `exit-routing.md` §C and `hot-path.md` §3.2 describe for "−1" is
dead code.

**Why it matters.** Misleads implementers into writing an unreachable arm and
mis-locating the diagnostic. Low risk (behavior is right).

**Fix.** Note in `exit-routing.md` §C and `hot-path.md` §3.2 that a hardware
VMCB02 `VMEXIT_INVALID` is caught by `Vcpu::run` (`vcpu.rs:406-415`) before the
router and reported through `Vcpu::validate()`; the router's "−1" arm is a
belt-and-braces path that in practice never fires.

---

## R5-05 — Minor — the "+4 instructions" claim omits the non-nested level test

**Location.** README goal 4 ("the L1-only path pays at most four extra
instructions per exit") and S4 ("exit-path instruction count +4"); vs
`hot-path.md` §3.1, R-12, B7 (which do count "+4 switch instructions and a level
test").

**Problem.** The `Exits::run` closure adds `self.nested.as_mut()` matching on
`RunPhase::Exit` (and the symmetric test on `enter`) on every exit. Unless the
arm is gated on the `config::NESTED` *const* (so it compiles out when nested is
off), the non-nested build pays this load+compare+branch in addition to the four
switch instructions. README goal 4 and S4 say "+4"; R-12 and B7 say "+4 plus a
level test". These disagree.

**Why it matters.** A stated hard regression bound (S4) that the design's own
hot-path notes contradict; small but it is a success criterion.

**Fix.** Either state "+4 plus one predictable branch" in README goal 4 and S4,
or specify that the closure arm is gated on the compile-time `config::NESTED`
constant so the branch is eliminated when nested is off (then "+4" holds and the
branch appears only in test/`NESTED` builds).

---

## R5-07 — Minor — the `Vcpu::run` selected-block INVALID check deserves an explicit statement for L2

**Location.** `architecture.md` §6, `hot-path.md` §3; code `vcpu.rs:406-415`.

**Problem.** Related to R5-04: the pre-`Exit` INVALID check now reads the
selected block for both levels. The plan never states that this check runs for
L2 entries too and is the actual place a VMCB02 INVALID stops the vCPU. It is a
correctness-adjacent invariant (L2 never resumed on an INVALID) that should be
named where I-6/routing are described so the audit of "which existing loop code
runs for L2" (phase-0 task 0.6) covers it.

**Fix.** Add a line to `architecture.md` §6 (or I-6) noting `Vcpu::run`'s
INVALID check runs for the selected block on every entry and is the enforced
"L2 never resumed on VMEXIT_INVALID" point.

---

## Requirement checklist

**1. Performance first (early O(1) reflect-or-handle, lean entry, minimal reflect
state).** Met. DEC-05's 192-bit routing bitmap precomputed at nested entry, the
router in the `Exits::run` closure before `Exits::exit`
(`hot-path.md` §3, DEC-06), the ~12-instruction routing sequence, the reflect
writeback and the state-move table (`hot-path.md` §7) are concrete and grounded
in the measured baseline. Remaining gap: the "+4" regression figure (R5-05) and
the note that R5-04's dead router arm is not on the hot path.

**2. Nested NPT.** Met in structure (composed/on-demand/shared/write-tracked,
`nested-npt.md`), coherence (tiers, batch barrier + resync, generation protocol,
L0-tightening zap), TLB/ASID (affine map), NPF classification, and the I-3
"L2 ≤ L1" invariant. Gap: R5-06 (the pool budget is only adequate under a
phase-7 decision, but exercised in phases 3–4). No correctness hole found in the
coherence protocol itself.

**3. Assembly vs Rust per component.** Met. `hot-path.md` §5 and DEC-16 justify
each component with live-register and instruction-count reasoning; only the
world switch (+4 instructions) is assembly.

**4. Hard constraints (L1 fidelity, every intercept enforced, L2 can't escape,
nothing L1 writes compromises L0, every entry check specified).** **Not met**
because of **R5-01** (an L1-controlled configuration — L1 using its own APIC
under x2AVIC — lets an L1-supplied VMCB12 that does not intercept the x2APIC MSRs
reach the physical x2APIC from L2). Also weakened by **R5-03** (an L1-level
interrupt can be dropped). Entry checks (NE-1..NE-25, SEC-1..SEC-10) are
otherwise complete and validated against L1's view.

**5. Deliverable completeness (every exit/field/event mapped, phases buildable
and independently verifiable, fast path from the start, no TBD).** Mostly met:
exit-routing (181 rows), state-mapping (161+121+MSR/bookkeeping rows) and the
event rules are exhaustive, and no "TBD" remains. Gaps: **R5-02** and **R5-06**
(phase 4 not independently verifiable as written; phase-3/4 memory rests on a
phase-7 decision) violate "every phase … verifiable on its own"; R5-04 is a dead
documented path.

## Resolution in the design documents (2026-09-30)

| Finding | Resolved in |
|---|---|
| R5-01 (Critical) | DEC-10 (`L0_MSRS`, canonical map, never VMCB01's live page); `architecture.md` I-2, §5 step 7, SEC-3; `state-mapping.md` CA71 and SEC-3; phase 2 task 2.3 (map + x2AVIC probe test); `modules.md` §12 |
| R5-02 (Major) | interposed MMIO from L2 moved to phase 4 task 4.0 (prerequisite of 4.10); phase 5 task 5.1 marked moved; `exit-routing.md` 400h phase column |
| R5-03 (Major) | `architecture.md` §7.3 ("Deliverable" includes the backing page under AVIC) and §5.1 step 4; `hot-path.md` §4.2; `modules.md` §8 (`pending_hint` covers the backing page); R-8 (new test) |
| R5-06 (Major) | phase 3 prerequisites (OQ-1 decided before phase 3); OQ-1 marked; phase 7 task 7.4 |
| R5-04, R5-07 (Minor) | `architecture.md` §10 and `exit-routing.md` −1 row and §C chain (caught by `Vcpu::run`) |
| R5-05 (Minor) | README goal 4 and S4 (level test counted; compiled out with the feature off) |
