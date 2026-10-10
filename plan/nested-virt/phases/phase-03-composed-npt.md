# Phase 3 — Composed nested page tables

**Goal.** VMCB12.NP_ENABLE = 1 works: L2 runs on composed tables built on
demand from L1's NPT and L0's map, kept coherent by write-tracking, bounded in
memory. First real L1: Linux/KVM running a Linux L2.

**Prerequisites.** Phase 2.

## Tasks

| # | Task | Files |
|---|---|---|
| 3.0 | Chunk size: `CHUNK_SIZE` = 128 MiB whenever the `nested` feature is compiled in, 64 MiB otherwise (DEC-25, OQ-1); the loader's reservation (`hv-loader/src/firmware.rs:288`, chunk + 2 MiB alignment slack) and every const assertion in `paging/src/chunk.rs` follow; pool 32 MiB and tracking budget 2 048 frames carved from it. Verified by booting with the feature on and off | `paging/src/chunk.rs`, `hv-loader`, `hv-core` |
| 3.1 | Tree entry memory-type field (PAT/PCD/PWT); partition leaves keep WB (identical encoding) | `npt/src/tree/entry.rs` |
| 3.2 | `Protection::WriteTracked`, `Outcome::Tracked`, `Npt::track/untrack`, barrier hook `on_tightened` | `npt/src/lib.rs`, `map/`, `coherence.rs` |
| 3.3 | `npt::nested::Composer`: pool (carved at bring-up), per-CPU reserve, root table + LRU, shadow metadata, tracker, `install` with the generation protocol, `written`, `resync`, `pending`/`settle_pending`, `zap_root`, `reclaim` (`modules.md` §5.2) | `npt/src/nested/*` |
| 3.4 | `memory::walk_nested` (legacy/PAE/long/five-level with the nested policy, A/D via atomic replace, chain visitor) | `memory/src/walk/*` |
| 3.4b | `memory::Composed` (L2-physical view: L1-NPT walk + partition view) and `Linear`/`emulate::next_rip` generic over `GuestPhysical`, so an L2 software interrupt/INT3/INTO interrupted mid-delivery gets its next RIP for re-injection (`architecture.md` §6.2 step 3). `Mmio::dispatch` stays L1-only until phase 5 | `memory`, `emulate` |
| 3.5 | `nested::npf`: composition rule (`nested-npt.md` §4), classification (§7), synthesized NPF EXITINFO1 | `nested/src/npf.rs` |
| 3.6 | `nested::track`: trapped L1 writes on tracked pages (emulate incl. atomic RMW; `Composer::written`); write-flood → flush-on-flush mode for the root | `nested/src/track.rs`, `exits/src/npf.rs` (`Outcome::Tracked` arm) |
| 3.7 | L1 flush points (`nested-npt.md` §6.5) at nested entry; ASID-change detection per slot | `nested/src/vmrun.rs` |
| 3.8 | Root selection at nested entry (`RootKey` from VMCB12.N_CR3 and L1's mode/NXE/PAT), refcounts, VMCB02.N_CR3/G_PAT | `nested/src/merge.rs` |
| 3.9 | Tracking budget and flush-on-flush fallback; reclamation triggers; accounting exposed in `NestedCensus` | `npt/src/nested/*`, `nested/src/census.rs` |
| 3.10 | Remove the NP = 1 temporary limitation; advertise NP | `nested/src/advertise.rs`, `vmrun.rs` |
| 3.11 | Probe suite "npt": every L1 fault class (not present at each level, RSV, U/S = 0, W for data and for walk, NX with and without NXE) reflected with the right EXITINFO1/2 and bits 32/33; every L0 class (first touch, D-bit upgrade, chunk read/write, portal region, missing memory); page-size combinations 4K/2M/1G × 4K/2M/1G; legacy and PAE L1 formats (probe switches its own mode); A/D bits observed by L1; L1 PAT/G_PAT memory types; write-tracking: edit/flush/observe cycles, edit without flush (stale allowed until flush, then gone), upgrade without flush (visible), two CPUs racing fill vs edit (10⁷ iterations); tiny pool forcing reclamation during a stress run | `tools/nested-probe/src/npt/*` |
| 3.12 | Linux/KVM as L1: Linux L2 with NP, 1 and 4 vCPUs; kernel build in L2 | `testing-and-benchmarks.md` §3 |

## Verification

- Probe suites "surface", "core", "npt" pass; KVM L2 boots and completes a
  kernel build; no L0 pool leak across 100 L2 VM start/stop cycles: after the
  last VM stops and L1 clears EFER.SVME (which drops every slot's VMCB12 identity
  and root reference), a forced reclaim returns the pool to its baseline;
  while roots are still referenced the bound is baseline + their tables + at
  most 16 warm roots (census accounting).
- Benchmarks B4–B6 (NPF fill cost, write-tracking cost, flush-point cost)
  recorded.

## Exit criteria

KVM runs NP guests stably; composed-table memory stays within its pool under
stress; no correctness failure in 10⁷ race iterations.
