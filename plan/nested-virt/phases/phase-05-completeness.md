# Phase 5 — Completeness and hardening

**Goal.** Close every remaining functional gap and prove robustness against a
hostile L1: interposed devices reached from L2, TSC and pause composition,
decode assists, all consistency checks, the hardware-behavior probes that
settle the manual's ambiguities, and fuzzing.

**Prerequisites.** Phase 4.

## Tasks

| # | Task | Files |
|---|---|---|
| 5.1 | (moved to phase 4, task 4.0: interposed MMIO from L2 is a prerequisite of the phase-4 Windows + Hyper-V milestone, because the root partition runs as L2 and reads the interposed NVMe/Ethernet regions) | — |
| 5.2 | TSC: composed offset; L2 TSC/TSC_ADJUST MSRs not intercepted by L1 answered with composed values; VMCB02 offset recomputed when L0 changes VMCB01's | `nested/src/merge.rs`, `handle.rs` |
| 5.3 | Pause filter count/threshold pass-through (advertise PauseFilter/Threshold) | `nested/src/merge.rs`, `advertise.rs` |
| 5.4 | Decode assists and nRIP fidelity on every reflected code (copy VMCB02's; count byte cleared where hardware clears it; nRIP = 0 on non-instruction exits) | `nested/src/reflect.rs` |
| 5.5 | Remaining consistency checks in `vcpu::invalid` (mode-dependent CR3/CR4/EFER bits, CET/SSP, PAE PDPEs, EVENTINJ mode rules) and their negative probes | `vcpu/src/invalid.rs`, probe |
| 5.6 | Feature masking audit of every VMCB12 bit (NE-21/22) with a probe that sets each unadvertised enable and checks the documented outcome | `nested/src/validate.rs`, probe |
| 5.7 | CET state mapping per `state-mapping.md`; decision on LBR virtualization (advertise or keep masked) recorded in `decisions.md` (SPEC_CTRL is pass-through since phase 2, DEC-28) | `nested/src/merge.rs`, `reflect.rs` |
| 5.8 | Hardware probes P-1…P-5 at L0 level on the reference machine; align the emulation to the measured behavior (DEC-27) | `tools/nested-probe` L0-mode or a debug build of `hv-core` |
| 5.9 | Fuzzer mode in the probe: random VMCB12 (every field), random MSRPM/IOPM content and placement, random L1 NPT graphs (loops, shared pages, pages in the chunk, huge pages over holes), random concurrent edits; 10⁸ iterations; any L0 panic, hang, VMEXIT_INVALID on VMCB02, or read/write outside L1 memory (checked with a canary page map in L0 debug builds) is a failure | `tools/nested-probe/src/fuzz/*` |
| 5.10 | 5-level L1 NPT and L2 physical addresses ≥ 2⁴⁸ (R-9): handled as L0-unmappable with a diagnostic | `nested/src/npf.rs` |
| 5.11 | Windows + Hyper-V with the NVMe and Ethernet spoofing drivers active: the root partition (L2) reads the spoofed identities | `testing-and-benchmarks.md` §3 |

## Verification

All probe suites incl. fuzzing; KVM and Hyper-V matrices of phase 3/4 still
green; spoofing verified from inside the Hyper-V root partition.

## Exit criteria

No open functional item in `exit-routing.md` or `state-mapping.md`; 10⁸ fuzz
iterations clean.

## Done (2026-10-07)

User asked for full phase 5 minus the probe harness (5.8, 5.9, the probe
halves of 5.5/5.6) and testing (5.11); one commit per task, supporting crate
changes separate. Gates OK (build ± nested, clippy, fmt, host tests).

| Task | Result |
|---|---|
| 5.2 | already complete before phase 5 (merge sums offsets; `exits::msr::write_timestamp` moves L1's domain and recomputes 02; only `rebase_timestamp` calls `set_tsc_offset`) — no commit |
| 5.3 | d57de11 — PauseFilter/PauseFilterThreshold advertised; count/threshold from 12 iff 12 intercepts PAUSE and the part is advertised (`Context::pause_filter`) |
| 5.4 | e290d4f — a `#PF` raised into L2 while answering a hardware NPF, intercepted by L1, carries 02's fetched bytes (`events::intercepted_exit`); everything else was already exact |
| 5.5 | 3badf44 (vcpu: `Invalid::ShadowStackInVirtual8086`, `vcpu::user_shadow_stack`) + 032a736 (nested: asked at VMRUN with live U_CET via `probe::read`, nested gains probe dep). User decision: only APM-stated C19 added; unstated mode rules (PCIDE outside long mode, CR3 low bits, EV error-code rules, A-05) left to hardware; hardware VMEXIT_INVALID on VMCB02 keeps stopping the vCPU (DEC-17 unchanged) |
| 5.6 | 9b8cccb — audit as tests (all-ones VMCB12 → VMCB02 holds only carried fields, both areas; every NE-22 enable leaves validation Ok). No masking bug found |
| 5.7 | CET mapping already complete (S_CET/SSP/ISST merged and written back; U_CET/PLx_SSP shared live). LBR: user decided keep masked (DEC-14 row, OQ-7) — no commit |
| 5.10 | b34ce86 — L2 NPF ≥ 2^48 with a Long5 L1 NPT still reflected (5617f8f), now counted in census (`Counts::beyond_reach`, window summary) and warned once per processor. User decision: diagnostic + keep reflecting. Not added to NESTED_DUMP |

Known limitations: L0-handled L2 exits re-enter VMCB02, which reloads the
processor's internal pause-filter counter from the block's count, so a guest's
guest spinning across L0-handled exits takes a PAUSE exit later than on L1's
own machine (never earlier).
