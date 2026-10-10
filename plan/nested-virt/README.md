# Nested SVM for pulzar — specification and phased plan

pulzar is a pass-through AMD-SVM type-1 hypervisor: one partition (the
firmware-booted OS), one virtual processor pinned to each physical processor,
identity nested paging with the hypervisor's own 64 MiB chunk hidden behind a
zero frame, and SVM presented to the guest as disabled by firmware. This plan adds **nested
virtualization**: the guest (L1) may execute `VMRUN` and run guests of its own
(L2) — which is what Windows needs for Hyper-V/VBS/HVCI/WSL2 and what Linux
needs for KVM.

Terminology used everywhere: **L0** pulzar, **L1** its guest, **L2** L1's
guest; **VMCB01** the block pulzar runs L1 with, **VMCB12** the block L1 builds
for L2 in L1 memory, **VMCB02** the block pulzar builds and hardware runs L2
with. *Reflect* = deliver an L2 exit to L1 as an emulated `#VMEXIT`;
*handle* = L0 resolves it and resumes L2.

## Goals

1. **Architectural fidelity.** L1 observes the behavior APM Vol. 2 defines for
   every SVM instruction, every intercept it sets, every field L1 reads back.
2. **Isolation.** L0 enforces every intercept L1 requests; L2 never gets more
   access than L1 has; nothing L1 writes in VMCB12, its permission maps or its
   nested page tables can compromise L0 or change L0's own intercepts.
3. **Speed.** The fastest nested round trip this hardware allows: an O(1)
   reflect-or-handle decision taken before any other work, a reflect path that
   touches L1's control block in a handful of stores, a nested entry that for an
   unchanged VMCB12 copies a few quadwords, and composed nested page tables
   whose coherence never costs a rebuild when L1 merely flushes its TLB.
4. **No regression.** With nested disabled, today's behavior is unchanged; with
   it enabled, the L1-only path pays four extra switch instructions plus one
   predictable level test per exit; with the `nested` feature off the level test
   is compiled out (`config::NESTED` is a `cfg!` constant), leaving only the
   four switch instructions.

## Success criteria

| # | Criterion | How it is measured |
|---|---|---|
| S1 | Synthetic L1 suite (`nested-probe.efi`) passes: every SVM instruction, every consistency check, every intercept class, event and NPF case | `testing-and-benchmarks.md` §2 |
| S2 | Linux/KVM as L1 boots a Linux L2 with NP, SMP (4 vCPUs), virtio disk and network; kernel build inside L2 completes | §3 |
| S3 | Windows 11 with Hyper-V enabled (VBS + HVCI + WSL2) boots under pulzar with `nested` on; the root partition (L2) is stable for 24 h of mixed load; the NVMe/Ethernet spoofing drivers still answer | §3 |
| S4 | Non-nested regression: exit-path instruction count +4 in the switch (+1 predictable branch when the `nested` feature is compiled in), boot/QEMU/CPU benchmarks within noise | §5 |
| S5 | Cycle budgets of `hot-path.md` §6 met on the reference machine | §4 |
| S6 | Fuzzed VMCB12 / MSRPM / NPT content from L1 never crashes, hangs or leaks L0 (10⁸ iterations) | §2.6 |

## Scope

In scope: nested `VMRUN` with and without nested paging in VMCB12; VMLOAD,
VMSAVE, STGI, CLGI, INVLPGA emulation or hardware virtualization; the full
intercept surface; EFER.SVME, VM_CR, VM_HSAVE_PA, SVM_KEY; event injection,
EXITINTINFO, V_IRQ, VGIF, vNMI, interrupt shadow, TPR; ASIDs and every
TLB_CONTROL encoding; decode assists and nRIP; pause filtering; TSC offsets;
multi-vCPU L1 running multi-vCPU L2; interposed device regions reached from
L2; memory bounds and reclamation.

## Non-goals (explicit)

SEV / SEV-ES / SEV-SNP guests at L2 and the nested-SNP MSRs; AVIC or x2AVIC
*for L2* (L1's own AVIC keeps working); PML, GMET, SSS, ROGPT for L2; LBR
virtualization for L2 (revisited in phase 5); TSC ratio for L1; SKINIT;
L1 virtual SMM; hardware-accelerated L3 (L3 works by recursion through L1);
Hyper-V enlightenments (pulzar stays an unidentified hypervisor); stealth
against timing analysis; live migration of L1.

## Key decisions at a glance

| Decision | Choice | Ref |
|---|---|---|
| Control blocks | Persistent VMCB01 + 4 VMCB02 slots per CPU keyed by VMCB12 GPA | DEC-02 |
| L1 host-save area | L0-private (VMCB01 *is* the saved host state); L1's hsave page never written | DEC-03 |
| World switch | Same inline asm; VMLOAD/VMSAVE always target VMCB01, VMRUN targets VMCB02 (+4 instructions) | DEC-04 |
| Reflect-or-handle | 192-bit routing bitmap = VMCB12's intercept words, precomputed at nested entry; ~12 instructions | DEC-05 |
| Loop | One loop; `nested` crate hooked at the top of `Exits::enter/exit` | DEC-06 |
| Nested NPT | Composed on demand, shared per L1 NPT root, L1 table pages write-tracked, batched protection with resync, zap-on-write without IPI | DEC-07 |
| ASIDs | Static affine map: hardware ASID = L1 ASID + BASE | DEC-08 |
| Clean bits | L1's honored as merge hints (safe), VMCB02's maintained exactly | DEC-09 |
| MSRPM / IOPM | MSRPM02 = (MSR_PROT ? MSRPM12 : ∅) ∪ `L0_MSRS` (canonical map, never VMCB01's live page) cached per slot; IOPM pointed at L1's page directly | DEC-10 |
| Events | Separate L2-pending record; L1-level interrupt predicate precomputed per nested entry | DEC-11 |
| L1 GIF | Hardware VGIF where present | DEC-12 |
| Advertised features | NP, NRIPS, VmcbClean, FlushByAsid, DecodeAssists, PauseFilter(+Threshold), VGIF, VMSAVEvirt, vNMI, TlbiCtl — host permitting | DEC-14 |
| SPEC_CTRL / FRED / RAP | SPEC_CTRL passes through VMRUN like the VMLOAD set; FRED L2s refused; predictor cleared on level changes | DEC-28, DEC-29, DEC-30 |
| Assembly | Only the existing world switch | DEC-16 |
| Rollout | compile-time `NESTED` constant in `config` (cargo feature `nested`), off until phase 7, then on by default | DEC-23 |
| Memory | chunk 128 MiB whenever `nested` is compiled in; nested pool 32 MiB, tracking budget 8 MiB | DEC-25 |
| Launch order | nested `VMRUN` refused until the portal has handed over (ExitBootServices); every supported L1 launches after it | DEC-31 |

## Index

| File | Content |
|---|---|
| `hardware-anchor/` | Cited digest of APM Vol. 2 ch. 15 + appendices B/C; the ground truth for every hardware claim |
| `current-state.md` | What the existing code does, with citations, and what must change |
| `architecture.md` | The design: per-vCPU state, advertisement, every SVM instruction, nested entry/exit step by step, events, host events, multi-vCPU |
| `state-mapping.md` | Field-by-field VMCB12 ↔ VMCB02 ↔ VMCB01 mapping with validation |
| `exit-routing.md` | Every exit code: always-L0, reflect-if-intercepted, or conditional, with the exact condition |
| `hot-path.md` | Entry and exit fast paths, instruction-level, the assembly/Rust decisions, cycle budgets |
| `nested-npt.md` | Composed nested page tables: structure, fill, coherence, TLB/ASID, NPF classification, memory |
| `modules.md` | New and modified crates/modules, data structures, interfaces, dependencies |
| `decisions.md` | Every significant decision with options, trade-offs and rationale |
| `phases/` | One file per phase: prerequisites, tasks, files, verification, exit criteria |
| `testing-and-benchmarks.md` | Synthetic L1 suite, real L1s, stress, fuzzing, benchmarks, regression checks |
| `risks-and-open-questions.md` | Risks with mitigations; open questions with recommended answers |
| `apm/` | Text extraction of APM Vol. 2 used to build the anchor |
| `analysis/` | Disassembly helpers, raw notes, measured baseline of today's exit path, and `review.md` (the skeptic review and where each finding was resolved) |

## Phases

| Phase | Name | Result |
|---|---|---|
| 0 | Scaffolding | `nested`/`svm` types, dual-operand switch, config flag, census counters; behavior unchanged |
| 1 | SVM surface for L1 | CPUID/MSR advertisement, VMLOAD/VMSAVE/STGI/CLGI/INVLPGA; VMRUN answers `VMEXIT_INVALID` after full validation |
| 2 | Nested core, L2 without NP | Full entry/exit, routing, reflect, events basics, MSRPM/IOPM, ASIDs — in their final fast-path shape |
| 3 | Composed nested page tables | L2 with NP; KVM as L1 runs a Linux L2 |
| 4 | Events and interrupts at full fidelity | interposed MMIO reached from L2; L1-level interrupts during L2, VGIF, vNMI, V_IRQ multiplexing, HLT, INIT/shutdown, multi-vCPU; Windows with Hyper-V boots |
| 5 | Completeness and hardening | TSC, pause, decode assists, every consistency check, hardware probes, fuzzing |
| 6 | Performance | Clean-bit merge skipping, MSRPM caching, targeted barriers, budgets met |
| 7 | Real-L1 validation | Hyper-V/VBS/HVCI/WSL2, KVM, VirtualBox; `nested` default decision |
