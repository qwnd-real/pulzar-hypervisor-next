# Phase 6 — Performance

**Goal.** Meet the cycle budgets of `hot-path.md` §6 with measured evidence.
The hot-path *structure* is final since phase 2; this phase removes remaining
per-transition work and adds the coherence refinements that were deferred.

**Prerequisites.** Phase 5 (correctness first: every optimization here is
checked against the full probe suite).

## Tasks

| # | Task | Files |
|---|---|---|
| 6.1 | Clean-bit merge skipping (DEC-09): per-group skip when VMCB12's bit is set and the slot copy is current; always-copied set only | `nested/src/merge.rs` |
| 6.2 | MSRPM composition cached per slot with tracked-page generations (DEC-10); recompose only on base or generation change | `nested/src/slot.rs`, `npt::nested` |
| 6.3 | `vlapic::pending_hint()` and its use on `Static` L2 entries | `vlapic`, `nested/src/lib.rs` |
| 6.4 | Unsynced tier + write-flood detection (`nested-npt.md` §6.2) replacing flush-on-flush for leaf pages over budget | `npt::nested`, `nested/src/npf.rs` |
| 6.5 | Targeted barrier: pending-protection barriers kick only CPUs in L1 mode (a per-CPU level word beside `inside`) | `npt/src/coherence.rs`, `nested` |
| 6.6 | Reflect writeback trimmed to groups hardware can change on the exit (e.g. skip GDTR/IDTR/segment writeback when the exit could not have changed them — only when proven by the exit code; otherwise copy) — measured, kept only if it wins | `nested/src/reflect.rs` |
| 6.6b | SPEC_CTRL: measure DEC-28 option (b) (advertise SpecCtrl with the fold, `state-mapping.md` SA93/MS9) against the pass-through of option (c) for KVM and Hyper-V L1s; switch only on a measured win | `nested/src/merge.rs`, `advertise.rs` |
| 6.7 | Profile-guided fixes from B1–B8 (`testing-and-benchmarks.md` §4) and disassembly review of every hot function (no unexpected calls, spills, bounds checks, or panics) | all |

## Verification

- Every probe suite, KVM and Hyper-V matrices: green after each task.
- Benchmarks B1–B8 meet `hot-path.md` §6 on the reference machine; the
  non-nested regression bench is within noise of phase 0.
- Disassembly checklist for the hot functions committed in `analysis/`.

## Exit criteria

Budgets met or the gap explained with a measured cause that is outside L0's
control (hardware world-switch latency).

## Done (2026-10-07)

User asked for full phase 6 minus the probe harness and testing; one commit
per task, supporting crate changes separate. Gates OK after every commit
(build ± nested, clippy, fmt, host tests of nested/vcpu/svm/exits/inject/
processor/npt/vlapic/memory/partition: 618). No measurement was possible: no
QEMU/hardware, no probe harness.

| Task | Result |
|---|---|
| 6.1 | 2cff31f (vcpu::controls split from check) + 0060bde: register groups read per field from VMCB12 (VmcbView) straight into VMCB02, skipped where VMCB12's clean bit is set and the slot holds the group as of the last entry/exit (`Slot::registers`, `Slot::stale`); register rules judged only when a ruled group was read; refused VMRUN forgets; CRx reread when L2 cleared its SVME. Control groups are always read (the control area is read whole anyway; honoring their bits gains nothing). |
| 6.2 | 7bf28c6 (npt: holders on tracker slots, `Composer::hold/unhold/rewritten`, tier Unwatched for forsaken held pages) + f0b04ca (partition wrappers, `Partition::tightened`) + 19a2b67 (slot keeps `Built` maps keyed by MSRPM/IOPM bases, tightened, rewritten; holds L1's MSRPM pages, settles if pending; copied IOPM not kept; survives slot reuse, dropped at reset). |
| 6.3 | c4fcc97 (vlapic `news` count: accept, register writes, held TPR, AVIC kick/arrive) + bb30f3c (nested `quiet` cell, reset at every VMRUN and reset). |
| 6.4 | 7801c86 (npt tier Unsynced, list of 128, `Composer::sync` resync + rewatch when unchanged; flood/budget unsync; held pages never; fallback flush-on-flush when full) + 576af62 + 2ca0fd6 (flush points sync before settling). Applies to all levels, not only leaf pages; every unsynced page is compared at every flush point (correctness when rewatched). |
| 6.5 | d37bd11 (coherence `Tables::{Own,Composed}` from the selected block's N_CR3, second epoch, `Npt::settle_watching` kicks only CPUs on the partition's own tables — L1 and L2 without NP; settle for recycling stays full) + 609f491 (doc). Bonus: `Npt::epoch` no longer moves for watching barriers, so Vmcb12/Remembered caches survive settles. |
| 6.6 | User decision: no group trim (no exit code proves a group unchanged); writeback mechanics fixed instead — dfbc935 (svm VmcbPlace) + f7a4bce. |
| 6.6b | User decision: keep DEC-28 (c); measurement still owed. No commit. |
| 6.7 | Disassembly review, `analysis/phase6-disassembly.md`; fixes 59e115e (control area lent, masked in place), cabfba3 (settle_pending lock-free fast path), c4fd6e1 (DirectMap::virt panic-free), 477b3b8 (Vmcb12::at panic-free), 304032a (MSRPM compose quadword-wise). Profile-guided part (B1–B8) not possible. |

Known limitations: a W composed leaf onto a page that later becomes watched
(pre-existing gap) also lets L2 write a held MSRPM page unseen; the slot
recomposes only on reported writes. Holders do not flood-protect: an L1 that
writes its MSRPM continuously traps on every write. Clean-bit skipping trusts
L1 to clear its bits when moving a VMCB between its vCPUs (APM rule; KVM does).
