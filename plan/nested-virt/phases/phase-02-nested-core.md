# Phase 2 — Nested core (L2 without nested paging)

**Goal.** Real nested entry and exit, in their final fast-path shape, for
VMCB12s with NP_ENABLE = 0 (L1 shadows L2's paging). L2 runs on the
partition's own NPT (`nested-npt.md` §10), so no composed tables are needed.
This is where the hot path is built, once.

**Prerequisites.** Phase 1.

**Temporary limitations** (each removed by the phase named, and each
answered with an emulated `VMEXIT_INVALID`, which is a legal outcome of
`VMRUN` for L1): VMCB12.NP_ENABLE = 1 (phase 3); VMCB12.V_INTR_MASKING = 0
(phase 4); VGIF/vNMI for L2 are not advertised yet (phase 4).

## Tasks

| # | Task | Files |
|---|---|---|
| 2.1 | Slots: 4 per CPU, each an auxiliary block + composed MSRPM frames; LRU; VMCB12 identity and host pointer with L0 epoch | `nested/src/slot.rs` |
| 2.2 | Merge (`state-mapping.md`): every group, organized per clean group from the start (skipping clean groups comes in phase 6), intercepts `(VMCB12 ∩ ACCEPTED ∖ STRIP_02) ∪ L0_REQUIRED_02`, TSC offset sum, ASID map, TLB_CONTROL map, interrupt control with V_INTR_MASKING = 1, EVENTINJ + nRIP, NP = partition root, G_PAT = L1 PAT, SPEC_CTRL pass-through (DEC-28), CLEAR_RAP on level changes (DEC-30), CR4.FRED refusal (DEC-29), `l2_svme` | `nested/src/merge.rs` |
| 2.3 | `L0_MSRS`: canonical 8 KiB map built once at bring-up from `INTERCEPTED_MSRS`, `vlapic::intercepted()` and `mtrr::intercepted()` (DEC-10); MSRPM composition `(MSR_PROT ? MSRPM12 : 0) | L0_MSRS` (full OR on every nested entry for now); IOPM direct pointer or copy; probe test with x2AVIC active for L1 proving L2's WRMSR 808h/80Bh/830h/83Fh exit (R5-01) | `nested/src/slot.rs`, `hv-core/src/main.rs` |
| 2.4 | Route tables built at nested entry; router in the `Exits::run` closure, before `Exits::exit` is ever called for an L2 exit, with `after_exit` first (`hot-path.md` §3.1) | `nested/src/route.rs`, `exits/src/lib.rs` |
| 2.5 | Reflect path: writeback to VMCB12, VMCB01 fix-up, level switch (`architecture.md` §6.1) | `nested/src/reflect.rs` |
| 2.6 | Handle path for every code `exit-routing.md` marks L0 or conditional, except those depending on phase-3/4 features: CPUID (L1 view), MSR (L0-owned registers with L2 semantics, `state-mapping.md` §MSR), HLT (reflect, or park until one of: a deliverable L1-level interrupt/NMI/INIT under the phase-2 gates `Closed`/`Static` → synthesized exit; L1's V_IRQ for L2 deliverable (L2 IF = 1, no shadow, priority above V_TPR); a valid `l2_pending` — the phase-2 subset of the DEC-20 predicate), VMMCALL (`#UD`), INTR/NMI (nothing), SHUTDOWN, L2 SVM instructions (DEC-15), INVLPGA from L2 | `nested/src/handle.rs`, `svm_insn.rs` |
| 2.7 | Events: `L2Pending` re-injection, EXITINTINFO → VMCB12, `raise_in_l2`, L1-level gate `Closed`/`Static` with `#VMEXIT(INTR/NMI)` synthesis at L2 entry, A-19 ordering at VMRUN | `nested/src/events.rs` |
| 2.8 | L2 entry path in `Exits::enter` (`architecture.md` §5.1); `after_exit`/`before_entry` on L2 transitions; `01h` for partition flushes | `exits/src/lib.rs`, `nested/src/lib.rs` |
| 2.9 | `VMRUN` steps 6–8; `VMEXIT_INVALID` for the temporary limitations | `nested/src/vmrun.rs` |
| 2.10 | L1 vCPU reset while at L2 (INIT/startup) drops slots' identities (`Nested::reset`) | `exits/src/lib.rs` |
| 2.11 | Hardware `VMEXIT_INVALID` on VMCB02 → diagnostics + stop; debug-build `invalid::check(VMCB02, host)` after each merge (SEC-10) | `nested/src/vmrun.rs` |
| 2.12 | `NestedCensus` counters per route outcome and per code | `nested/src/census.rs` |
| 2.13 | Probe suite "core": L2 without NP running arithmetic; every exit class reflected when intercepted and handled when not (CPUID, MSR incl. out-of-range MSRs with and without MSR_PROT, IOIO multi-byte and the three trailing bits, CR/DR, every exception vector with and without intercept incl. `#PF` CR2 rules, INTn/INT3/INTO/ICEBP, VMMCALL, HLT, PAUSE, SVM instructions in L2, shutdown); EVENTINJ of every type incl. soft-int with nRIP; EXITINTINFO for a fault during delivery; clean = 0 handling; two VMCB12s alternating; five VMCB12s (slot eviction); VMCB12 in the chunk / MMIO; 2+ CPUs running L2 concurrently | `tools/nested-probe/src/core/*` |

## Verification

- Probe "surface" + "core" pass on QEMU and on the reference machine.
- `hot-path.md` §3 instruction counts verified by disassembly (routing ≤ 12
  instructions from exit-code load to branch; reflect writeback straight-line).
- First benchmark numbers B0–B3, B7 and B8
  (`testing-and-benchmarks.md` §4) recorded in `analysis/`.
- `NESTED = false` regression set unchanged.

## Exit criteria

A shadow-paging L1 (the probe) runs L2 correctly on every CPU; the hot path's
structure matches `hot-path.md` and will not be rearranged later.
