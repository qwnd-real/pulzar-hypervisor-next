# Phase 0 task 0.6 — caller audit of `Vcpu::control()/save()`

Every use of the per-block accessors outside `vcpu` and `svm`, classified
against the three accessor families of `architecture.md` §2 (2026-10-01,
after tasks 0.4/0.5 landed). Behavior is identical in phase 0 because only the
primary block is ever selected.

Categories:

- **L1** — state that belongs to the guest pulzar runs, whichever block is
  selected: switched to `primary_control/_mut`, `primary_save/_mut`,
  `soil_block(BlockId::Primary, …)`.
- **Running** — the guest whose exit is being handled (the instruction, its
  registers, its exit information): kept on `control()/save()`, `soil()`.
- **Level-independent** — one per vCPU at every level: the VMLOAD set
  (`vmload_set()`) and L1's timestamp domain (`tsc_offset()`,
  `guest_timestamp()`, `set_tsc_offset()`, all pinned to VMCB01). The 14 GPRs
  in the switch `Block` are level-independent by construction and are not
  listed.

## Inside `vcpu` (`crates/vcpu/src/vcpu.rs`)

| Function | Category | Change |
|---|---|---|
| `create` (intercepts, NP, nCR3, ASID, AVIC pointers) | L1 | `primary_control_mut()` |
| `run`: entry publication (`clean`, `tlb_control`), INVALID check | Running | publishes the selected block's `Entry` (`Entries::take(selected)`), checks the selected block's exit code |
| `validate` | Running | unchanged: judges the selected block (what `run` is about to enter / just got refused) |
| `avic_refusal` | L1 | `primary_control()` (AVIC is never enabled in an auxiliary block) |
| `soil` / `flush` | Running | act on the selected block; `flush()` becomes `01h` once any auxiliary block exists |
| `soil_block` / `flush_block` | — | new: name a block explicitly |
| `tsc_offset`, `guest_timestamp`, `set_tsc_offset` | Level-independent | pinned to VMCB01; `set_tsc_offset` soils the primary's INTERCEPTS group |
| `vmload_set` | Level-independent | new: `FS`/`GS` out of VMCB01 |
| `guest_pat`, `set_guest_pat` | Running | unchanged (L2's PAT with VMCB12.NP=1 is VMCB02's; the NP=0 case is `nested`'s, `state-mapping.md` MS6) |
| `protection_key_rights`, `reason`, `gpr`, `set_gpr` | Running | unchanged |
| `intercept_msrs`, `passthrough_msrs`, `permission_map` | L1 | the primary's MSRPM; soil the primary's PERMISSION_MAPS group |
| `start_at`, `restart`, `reborn` | L1 | `primary_save_mut()`, primary soiled, primary flushed |
| `vmcb` | L1 | the primary's address (unchanged meaning) |
| `describe` | L1 | `primary_control()` for the ASID / nCR3 line |

## Other crates

| Site | Category | Change |
|---|---|---|
| `inject/src/lib.rs` — every site (`harvest`, `owed`, `intercepted_iret`, `complete_iret`, `commit`, `raise_*`, `window_open`, `interrupts_unmasked`, `arm`, …: 132, 154, 175–184, 210–217, 244–255, 323, 357–358, 368–391, 456–493, 580–611, 673–685) | L1 | `primary_*`, `soil_block(Primary, …)` — `inject::Pending` is L1's event record (I-6, I-7) |
| `vlapic/src/avic/activation.rs` 995–1000, 1067, 1189–1204, 1296–1307, 1398–1407 (reconcile, hand-over, observe, arm/disarm) | L1 | `primary_*`, `soil_block(Primary, …)` — L1's interrupt controller |
| `vlapic/src/avic/activation.rs` 1207, 1308, 1408 `vcpu.flush()` | Running | kept: a change to the partition's view of L1 memory, so the partition-wide flush (`01h` once auxiliaries exist) |
| `exits/src/lib.rs` 266 (`Exits::exit` exit code), 279 (TPR observation), 509 (entry trace), 611 (`wakeable`), 657–662 (`mirror_task_priority`) | L1 | `primary_*` — `Exits::exit`/`enter`/`halted` are the L1 path; an L2 exit never reaches them (DEC-05, I-6) |
| `exits/src/census.rs` 115, 181 | L1 | `primary_*` — the census counts L1 exits only |
| `exits/src/avic.rs` 48, 84 | L1 | `primary_control()` — AVIC exits occur only on VMCB01 |
| `exits/src/firmware.rs` 97, 125, 168 | L1 | `primary_save()` — portal notifications and retirement are L1's (DEC-31) |
| `hv-core/src/main.rs` 634–635 (`virtualize`), 670–673 (`seed`) | L1 | `primary_*` — bring-up of VMCB01 |
| `exits/src/cpuid.rs` 95–152 | Running | kept — an unintercepted L2 `CPUID` is answered on L2's registers with L1's view (`exit-routing.md` 72h) |
| `exits/src/hypercall.rs` 70, 82, 225, 398 | Running | kept — pulzar selectors are served on the calling level's registers (DEC-21) |
| `exits/src/instruction.rs` 42 | Running | kept |
| `exits/src/msr.rs` 170, 202, 299, 471–481, 533, 556, 593, 619, 625 (exit info, EFER, `answer`/`written`) | Running | kept — the access being answered |
| `exits/src/msr.rs` 207, 506 (`guest_pat`, `set_guest_pat`) | Running | kept (see `vcpu` table) |
| `exits/src/msr.rs` 319, 331, 338, 350–352, 558–560 (`guest_timestamp`, `tsc_offset`, `set_tsc_offset`) | Level-independent | unchanged call sites; the accessors are now pinned to VMCB01, so the x2APIC timer and TSC writes stay in L1's domain (`state-mapping.md` MS7, MS10, MS12) |
| `exits/src/npf.rs` 22–23, 200–201, 219 | Running | kept — the faulting access and the instruction stepped over |
| `emulate` — `Cpu for Vcpu` (`machine.rs`: `save`, `save_mut`, `fetched`), `lib.rs` 244, `retire.rs` 66–222, and every generic `cpu.save()` | Running | kept — emulation of the instruction that exited |
| `emulate/src/segment.rs` `check` — the cached `FS`/`GS` segment | Level-independent | `Cpu::segment()`: default out of the save area; `Vcpu` answers `FS`/`GS` from `vmload_set()` |
| `memory/src/addressing.rs` 97 `Addressing::from_vcpu` | Running + level-independent | mode, CRs, CPL from the selected block; `FS`/`GS` bases from `vmload_set()` |
| `partition/src/lib.rs` 215 (`Addressing::from_vcpu`) | Running | kept |
| `npt/src/lib.rs` 506 `vcpu.flush()` (coherence barrier in `before_entry`) | Running | kept: the partition-wide flush, published on the entry about to happen |
