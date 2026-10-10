# Architecture

This document specifies *what* the nested implementation does and *in what
order*. The field-level detail of the merge lives in `state-mapping.md`, the
per-exit-code rules in `exit-routing.md`, the instruction-level fast paths in
`hot-path.md`, and the composed page tables in `nested-npt.md`. Decisions are
cited as `DEC-NN` (`decisions.md`), hardware facts as anchor items
(`hardware-anchor/15-implications-for-nested.md`, e.g. "A8", "gotcha 14") or
`[APM2 §x p.N]`, and existing code as `path:line`.

Contents:
1. Invariants
2. Per-vCPU nested state
3. How SVM is advertised to L1, and what L2 sees
4. Every virtualization instruction L1 (and L2) can execute
5. Nested entry (emulated `VMRUN`) step by step
6. Nested exit step by step (reflect, handle, `VMEXIT_INVALID`)
7. Event and exception delivery across transitions
8. Host events while L2 runs
9. Multi-vCPU concerns
10. Failure handling
11. Every check L0 performs on nested entry

---

## 1. Invariants

These hold at every instant; each is enforced by construction at the place
named, and each has a test in `testing-and-benchmarks.md`.

| # | Invariant | Enforced by |
|---|---|---|
| I-1 | Hardware only ever runs VMCB01 or a VMCB02 L0 built; no L1-supplied address is ever used by hardware as a host-physical address, except L1's IOPM when proven to be ordinary guest RAM (DEC-10). | §5 step 7, SEC-1/SEC-4 |
| I-2 | VMCB02's intercepts ⊇ (VMCB12's intercepts ∩ `ACCEPTED` ∖ `STRIP_02`) ∪ `L0_REQUIRED_02`, where `STRIP_02` = {SMI, INIT} are evaluated in software instead (§7.6) and bits outside `ACCEPTED` belong to unadvertised features and are masked (`exit-routing.md` §masks); VMCB02's MSRPM ⊇ (VMCB12.MSR_PROT ? VMCB12's MSRPM : ∅) ∪ `L0_MSRS`, the canonical map of every MSR L0 virtualizes for L1 — never VMCB01's live map, which AVIC activation edits (DEC-10). Every intercept L1 requested is enforced — in hardware, or in software for the stripped bits. | `nested::merge::intercepts`, `nested::msrpm` |
| I-3 | Every composed NPT leaf grants ⊆ (L1's NPT permission) ∩ (L0's permission for the L1-physical page), maps the host-physical page L0's NPT maps the L1-physical page to, and is no larger than either level's page. | `nested-npt.md` §4 |
| I-4 | While `level = L2`, hardware never runs VMCB01, and VMCB01's VMRUN-loaded state (everything VMRUN loads from it) is modified only by the nested exit path. Two kinds of VMCB01 fields do change while L2 runs, by design: the VMLOAD set, which is the vCPU's live register state shared by both levels (DEC-04, DEC-15), and L1-level state that L0 edits when it emulates on L2's behalf an access L1 did not intercept (TSC offset, DEC-19; PAT with VMCB12.NP=0; SPEC_CTRL, DEC-28). | `Vcpu` block selection |
| I-5 | Exactly one set of general-purpose registers and one set of VMLOAD-set registers exists per vCPU, and it belongs to whichever level is running (architectural pass-through, DEC-04). | switch + `Block` |
| I-6 | An exit taken from VMCB02 is never processed by L1-only code (`inject::Pending`, firmware retirement, census of L1, TPR observation). | routing in the `Exits::run` closure, which never calls `Exits::exit` for an L2 exit (DEC-05) |
| I-7 | L1's event bookkeeping (`inject::Pending`) and L2's (`L2Pending`) never exchange events except through the architectural paths (EXITINTINFO → VMCB12 on reflect; EVENTINJ from VMCB12 on entry). | §7 |
| I-8 | V_INTR_MASKING is 1 in every VMCB hardware runs, so no guest at any level can mask L0's interrupts. | SEC-7 |
| I-9 | A composed table page is never reused while any CPU could hold a walk or TLB entry through it. | batch reclamation under barrier with `TLB_CONTROL=01h` (`nested-npt.md` §8) |

---

## 2. Per-vCPU nested state

All nested state is per physical CPU (one vCPU per CPU, never migrated,
`crates/vcpu/src/vcpu.rs:41-47`) and lives in `exits::Exits` beside today's
`Pending`, `Virtualization` and `Mtrrs` (`crates/exits/src/lib.rs:103-111`),
so no locking is needed for any of it. The shared pieces — composed tables and
write-tracking — live in the partition (§9). Types are sketched in Rust; the
exact module placement is in `modules.md`.

```rust
/// One per physical CPU; owned by `Exits`.
pub struct Nested {
    /// Which level the next entry runs. Mirrors the block `Vcpu` has selected.
    level: Level,                  // L1 | L2 { slot: SlotIndex }
    /// L1's virtual SVM registers (§3.2).
    svm: VirtualSvm,               // efer_svme, vm_cr, vm_hsave_pa, svm_key, gif (software GIF fallback)
    /// Valid while level == L2: what the emulated #VMEXIT restores/reports (DEC-03).
    host: NestedHost,
    /// VMCB02 cache (DEC-02).
    slots: [Slot; SLOTS],          // SLOTS = 4
    lru: [SlotIndex; SLOTS],
    /// L1's CPUID/feature view, fixed after bring-up (DEC-14).
    view: &'static Advertised,
    /// Shared composed-NPT pool and tracker for the partition (nested-npt.md).
    tables: &'static npt::nested::Composer,
    /// Counters for benchmarks and diagnostics.
    census: NestedCensus,
}

pub struct NestedHost {
    vmcb12: PhysAddr,              // L1-physical address L1 passed in rAX (becomes L1's RAX on exit)
    next_rip: u64,                 // L1 RIP after its VMRUN
    l1_if: bool,                   // L1 RFLAGS.IF at VMRUN (V_INTR_MASKING semantics, anchor A15)
    l1_tf: bool,                   // L1 RFLAGS.TF at VMRUN: #DB after the emulated #VMEXIT (A19)
}

pub struct Slot {
    /// Hot: read on every L2 exit; one cache line (hot-path.md §3).
    route: Route,
    /// The VMCB02 block, allocated and entered through `vcpu` (auxiliary block).
    block: vcpu::BlockId,
    /// Identity of the cached VMCB12 and the host view of its page.
    vmcb12: Option<Vmcb12Ref>,     // { gpa, host: NonNull<Vmcb>, l0_epoch }
    /// Merge state for clean-bit honoring (DEC-09).
    merged: MergedGroups,
    /// Composed MSRPM (8 KiB frame run) and its source identity (DEC-10).
    msrpm: ComposedMsrpm,          // { phys, source_gpa, source_generation }
    /// IOPM: L1's page used directly, or a private copy.
    iopm: IoMap,                   // Direct(PhysAddr) | Copied { phys, source_gpa, generation }
    /// Composed nested-page-table root, when VMCB12.NP_ENABLE=1.
    npt: Option<npt::nested::RootRef>,
    /// L2 event interrupted by an exit L0 handled, with the next RIP a software
    /// event needs for re-injection (computed like `Pending::needs_next_rip`);
    /// re-injected on the next L2 entry.
    l2_pending: L2Pending,         // Option<{ event: Event, next_rip: Option<u64> }>
    /// Who owns VMCB02's V_IRQ slot right now (DEC-11).
    v_irq: VIrqOwner,              // L1 | L0 { l1_request } | Parked { l1_request } (L2 GIF = 0, DEC-15)
    /// Virtual GIF for L2 when L2 executes STGI/CLGI that L1 does not intercept (DEC-15).
    l2_gif: bool,
    /// L2's EFER.SVME as L2 sees it: VMCB02's hardware bit must stay 1 to be
    /// runnable, so an L2 WRMSR clearing it (not intercepted by L1) is kept here.
    l2_svme: bool,
    /// ASID this slot last entered with — an L1 flush point when it changes (nested-npt.md §6.5).
    last_asid: u32,
    /// Flags captured at nested entry that exits consult.
    flags: SlotFlags,              // np, v_intr_masking, vgif_for_l2, vnmi_for_l2, vmsave_virt_l2, decode_assists, …
}

#[repr(C, align(64))]
pub struct Route {
    reflect: [u64; 3],             // exit codes 0x00–0xBF L1 intercepts unconditionally
    decide:  [u64; 3],             // exit codes needing evaluation
    l1_intr: IntrGate,             // Closed | Static | Dynamic (DEC-11, §7.3)
}
```

The sketch shows the fields the hot paths touch. The authoritative, complete
list of per-slot and per-vCPU bookkeeping fields — with where each is set and
cleared — is `state-mapping.md` section B (rows BK1–BK38). Codes 0x400 and
above need no routing bits: NPF is always evaluated and the others are either
L0's or cannot occur in VMCB02 (`exit-routing.md` §c).

`vcpu::Vcpu` changes (DEC-06, `modules.md` §2): it can own auxiliary control
blocks besides VMCB01, each with its own clean/TLB publication state
(`Entry`, `vcpu.rs:826-851`); `select(BlockId)` chooses which one the next
entry runs; `control()`/`save()` return the *selected* block;
`primary_control()`/`primary_save()` always return VMCB01. The switch's
`Block` gains `vmrun_target` (DEC-04).

Two kinds of state are **not** per-block and get level-independent accessors,
because reading them from the selected block during an L2 exit would be wrong:
- the VMLOAD set (FS/GS/TR/LDTR incl. bases, KernelGsBase, STAR, LSTAR, CSTAR,
  SFMASK, SYSENTER_*), which always lives in VMCB01 (DEC-04):
  `Vcpu::vmload_set()` / `vmload_set_mut()`. Every consumer that computes an
  FS/GS-relative linear address or emulates one of those MSRs uses it —
  never the physical register, which holds the host snapshot while any exit is
  handled, and never VMCB02's copy, which is unused;
- L1's timestamp domain: `Vcpu::tsc_offset()`/`guest_timestamp()` are L1's
  (VMCB01), and L2's composed offset is read explicitly from the slot. L1-level
  timer emulation (the APIC timer deadline) always runs in L1's domain.
The phase-0 caller audit (task 0.6) classifies every existing caller against
these three accessor families.

---

## 3. How SVM is advertised to L1, and what L2 sees

With nested disabled nothing below applies and L1 keeps today's personality:
a machine whose firmware disabled SVM — CPUID reports SVM and passes leaf
Fn8000_000A through unchanged (the SVM bit stopped being masked in commit
`8e40080`; `current-state.md`), VM_CR reads SVMDIS=1 with LOCK=1
(`exits/src/msr.rs:384`), EFER.SVME reads 0 (`msr.rs:188`), and every SVM
instruction raises `#UD` (`exits/src/hidden_svm.rs:14`). That combination is
exactly what real hardware shows with SVM disabled in firmware setup.

### 3.1 CPUID

| Leaf | L1 sees with nested enabled | Today |
|---|---|---|
| Fn8000_0001_ECX[2] SVM | 1 | 1 (passed through) |
| Fn8000_0001_ECX[12] SKINIT | 0 | passed through (not cleared — audit M08) |
| Fn8000_000A_EAX | host SvmRev | passed through |
| Fn8000_000A_EBX | `N` = L2 ASID block size (DEC-08) | host NASID |
| Fn8000_000A_ECX | 0 (no PML, no x2AVIC extension) | passed through |
| Fn8000_000A_EDX | host EDX ∩ `ADVERTISABLE` (DEC-14) | passed through |
| Fn8000_0008 PA width | unchanged (it bounds L1's addresses in every check below) | unchanged |
| Fn8000_001F (memory encryption) | SEV family absent: EAX bits 1–4 and every later SEV-related bit cleared; SME (bit 0) unchanged | passed through |

Leaf Fn8000_000A has to be rewritten even though L1 already sees it, because
today it advertises every host feature (AVIC, SEV-related bits, LBR
virtualization, …) and a count of ASIDs that L0 cannot honor once L2 exists.

The answer is computed once at bring-up into `Advertised` and never depends
on runtime state. L2's CPUID is L1's business (reflected if L1 intercepts
CPUID; otherwise L0 answers **with L1's view**, because L2 must not see more
of the host than L1 does — CPUID is always intercepted in VMCB02,
`L0_REQUIRED_02`).

### 3.2 MSRs (virtual, per vCPU, reset on INIT/startup like `Virtualization::reset`, `msr.rs:107`)

| MSR | L1 read | L1 write | Notes |
|---|---|---|---|
| EFER (C000_0080) | VMCB01.EFER with SVME replaced by `svm.efer_svme` | SVME stored in `svm.efer_svme`; hardware SVME stays 1 (required to run L1, C1); clearing SVME while `level = L2` cannot happen (L1 is not running); clearing it drops all slots' `vmcb12` identities and releases their composed-root references (warm roots stay reclaimable) | today's `write_efer`, `msr.rs:429` keeps SVME forced and hides it |
| VM_CR (C001_0114) | `svm.vm_cr`: DPD, R_INIT, DIS_A20M as last written; LOCK=0; SVMDIS=0 | writable bits stored; SVMDIS=1 while `efer_svme`=1 → `#GP` (gotcha 42); LOCK never set (no SVM-Lock advertised) | today returns DISABLED/locked (`msr.rs:384`) |
| VM_HSAVE_PA (C001_0117) | `svm.vm_hsave_pa` | `#GP` if bits 11:0 ≠ 0 or ≥ 2^PA-width; else stored; never written to hardware (DEC-03) | **today not intercepted at all** — the physical register is guest-reachable (fixed in phase 0) |
| SVM_KEY (C001_0118) | 0 | ignored (write-only register, no lock advertised) | |
| TSC_RATIO (C000_0104) | `#GP` (not advertised) | `#GP` | unchanged |
| IGNNE (C001_0115) | per today (not intercepted) | | |

`R_INIT` is honored: an INIT to L1 while `vm_cr.r_init = 1` and GIF=1 becomes
`#SX` in L1 (anchor F9, [APM2 §15.21.8 p.556]).

### 3.3 Hardware features enabled in VMCB01 when nested is on

- VMSAVE/VMLOAD virtualization (0B8h bit 1) if the host has it (DEC-15), with
  the VMLOAD/VMSAVE intercepts **cleared** while L1's `efer_svme` = 1 and
  **set** while 0 (so that L1 gets `#UD` from L0, gotcha 1).
- VGIF (already enabled together with vNMI, `inject/src/lib.rs:678-684`),
  with the STGI/CLGI intercepts cleared while `efer_svme` = 1.
- INVLPGA stays intercepted (it names hardware ASIDs, DEC-08).
- VMRUN stays intercepted (mandatory). SKINIT stays intercepted (`#UD`).

---

## 4. Every virtualization instruction L1 (and L2) can execute

"Fault" means the architectural exception the instruction raises before any
effect. Every entry here is also a row in `exit-routing.md` for the L2 case.

### 4.1 Executed by L1

| Instruction | Exit? | L0 action |
|---|---|---|
| `VMRUN` | always (0x80) | §5. Faults first: `#UD` if `efer_svme`=0 or L1 not in protected mode; `#GP(0)` for CPL>0 (hardware already delivered it without an exit), rAX misaligned/beyond PA width, or virtual VM_HSAVE_PA invalid/zero (DEC-27) |
| `VMLOAD` | none with VMSAVE-virt (hardware loads the VMLOAD set from L1-physical rAX through L0's NPT); else 0x82 | emulated: `#UD`/`#GP` rules as VMRUN (`#GP(0)` only for misalignment or rAX ≥ 2^PA); rAX is read through L0's view of L1 memory — ordinary RAM normally; any other region (the chunk's zero frame, a device, nothing) reads as zeros, exactly the §10 rule; copy the 12 VMLOAD-set items into **VMCB01's** save area (DEC-04) and soil nothing (these fields are loaded by `vmload` in the switch, not by VMRUN) |
| `VMSAVE` | none with VMSAVE-virt; else 0x83 | emulated: copy VMCB01's VMLOAD-set fields into the page (hidden segment state included) through L0's view of L1 memory; writes to anything but ordinary RAM are dropped (§10) |
| `VMLOAD`/`VMSAVE` via VMSAVE-virt, operand not in ordinary RAM | hardware exits with `NPF` on VMCB01 (the translation through L0's NPT fails for a trapped or unbacked page, [APM2 §15.33.1 p.610]) | `exits::npf` checks, before handing an interposed/unaddressable fault to the device path, whether L1's instruction at RIP is `VMLOAD` (0F 01 DA) or `VMSAVE` (0F 01 DB); if so it calls `nested::svm_insn` to perform the §10 rule (VMLOAD: zeros into VMCB01's VMLOAD set; VMSAVE: writes dropped) and steps L1 — never `Partition::dispatch`, which cannot perform either instruction |
| `STGI` | none with VGIF (sets V_GIF); else 0x84 | emulated: `svm.gif = 1`; re-evaluate owed events |
| `CLGI` | none with VGIF; else 0x85 | emulated: `svm.gif = 0` |
| `INVLPGA` | always (0x7A) | `#UD`/`#GP` rules; `ecx` = L1 ASID `a`: `a = 0` → `INVLPGA rax, partition_asid`; `1 ≤ a < N` → `INVLPGA rax, BASE + a − 1`; `a ≥ N` → no-op (no such ASID exists for L1); rAX width by effective address size |
| `SKINIT` | always (0x86) | `#UD` (SKINIT not advertised) |
| `VMMCALL` | always (0x81) | pulzar's own selectors and the portal notifications are served first, exactly as today (`exits/src/lib.rs:378-383`, `396-404`), whatever L1's virtual SVME says — they are pulzar's interface, not the architecture's. Any other VMMCALL from L1 gets `#UD`, which is what an un-intercepted VMMCALL (or one with SVME=0) does on hardware ([APM2 §15.4 p.521; §15.18 p.552]). Today such a call stops the vCPU (`lib.rs:400-401`), and so does a portal notification that is stale or out of place — on a processor without a portal, or after the portal is gone (`exits/src/firmware.rs:80-111`); with `nested` enabled both become `#UD`, so no L1 instruction can stop its own vCPU |
| `INVLPGB`/`TLBSYNC` | per today (INVLPGB enabled for L1 in VMCB01, `vcpu.rs:290-292`) | unchanged; see R-6 for L1 targeting L2 ASIDs with it |
| `RDMSR`/`WRMSR` of the §3.2 MSRs | 0x7C | §3.2 |
| `CPUID` | 0x72 | §3.1 |

### 4.2 Executed by L2

All six SVM instructions and VMMCALL are intercepted in VMCB02
(`L0_REQUIRED_02`), except:
- VMLOAD/VMSAVE when VMSAVE-virt is advertised, VMCB12 enables it, **and the
  §15.33.1 conditions hold from L1's point of view** — VMCB12.NP_ENABLE = 1
  and L1 was in 64-bit mode at its VMRUN (SEV is never enabled). Then
  hardware translates L2's rAX through the composed tables, confined to L2
  memory. If VMCB12 enables it but a condition fails, VMCB02 keeps the
  intercepts and the exit is reflected as `#VMEXIT(VMLOAD/VMSAVE)` even though
  VMCB12 did not set the intercept — what hardware does for L1 on bare metal
  ([APM2 §15.33.1 p.610]);
- STGI/CLGI when VMCB12 enabled VGIF (then they act on VMCB02's V_GIF, which
  is L1's view of L2's GIF).

`SVME` below means L2's view (`slot.l2_svme`).

| Instruction | L1 intercepts it | L1 does not |
|---|---|---|
| `VMRUN` | reflect (L1 emulates L3) | impossible: VMCB12 without the VMRUN intercept is refused at nested entry (C13) |
| `VMLOAD`/`VMSAVE` | reflect | VMSAVE-virt enabled in VMCB12 but its conditions fail (above) → reflect; SVME=0 → inject `#UD`; else emulate against L2-physical rAX through the composed view (DEC-15) — the VMLOAD set is the shared one in VMCB01 (DEC-04) |
| `STGI`/`CLGI` | reflect | SVME=0 → `#UD`; else `slot.l2_gif = 1/0`. While `l2_gif = 0`, L1's virtual interrupts for L2 must be held: if the host has VGIF, VMCB02 runs with VGIF_EN = 1 internally and V_GIF = `l2_gif` (hardware then holds V_IRQ/V_NMI; STGI/CLGI stay intercepted, which takes precedence over VGIF), and these VGIF fields are never written back to VMCB12; without host VGIF, L1's V_IRQ/V_NMI requests are parked in the slot (`v_irq = Parked`) and restored by the emulated STGI. L0-injected L1-level events into L2 (§7.3) also wait for `l2_gif = 1`; EVENTINJ from L1 is unaffected (it bypasses GIF) |
| `INVLPGA` | reflect | SVME=0 → `#UD`; else flush L2's hardware ASID (`TLB_CONTROL=03h` on the next entry; conservative superset of the single-address invalidation) |
| `SKINIT` | reflect | `#UD` |
| `VMMCALL` | reflect | pulzar's own selectors are served by L0 (DEC-21); portal notifications cannot occur from L2 (DEC-31) and are `#UD` like any other VMMCALL → `#UD` in L2 (gotcha 27) |

Exceptions L0 decides to raise in L2 while handling any L2 exit go through
`raise_in_l2` (§7.5), which reflects them as exception intercepts when VMCB12
intercepts the vector.

---

## 5. Nested entry (emulated `VMRUN`) step by step

Trigger: VMCB01 exit code 0x80. `Exits::exit` runs its L1 prologue unchanged
(the exit is an L1 exit: `after_exit`, census, TPR observation, AVIC
unpublish, IRET completion, harvest of VMCB01.EXITINTINFO, firmware
retirement), then dispatches 0x80 to `Nested::vmrun`.

**Step 1 — instruction faults.** In this order (A-28 leaves #UD/#GP order open;
this order matches the Vol3 pseudocode, anchor V-09):
1. `svm.efer_svme = 0` or L1 CR0.PE = 0 → inject `#UD` into L1; done.
2. Effective address size from L1's CS.L/CS.D and a 67h prefix (decoded by
   `emulate`'s prefix decoder from the instruction bytes at L1's RIP; the
   length also yields `next_rip`, cross-checked with VMCB01.nRIP when NRIPS is
   present). `gpa = rAX` truncated to that size.
3. `gpa` not 4 KiB aligned or `gpa ≥ 2^PA` → `#GP(0)`.
4. `svm.vm_hsave_pa = 0` → `#GP(0)` (DEC-27/A-01).
5. The boot processor's firmware stage has not reached `Handed` (the OS has
   not yet called ExitBootServices) → `VMEXIT_INVALID` (§6.4, DEC-31): every
   supported L1 hypervisor launches after the portal hands over, and an earlier
   one would move the portal's notification `VMMCALL` into L2.

**Step 2 — capture L1's host context.** `NestedHost { vmcb12: gpa,
next_rip, l1_if: RFLAGS.IF, l1_tf: RFLAGS.TF }`. VMCB01 itself is the rest of
the saved host state (DEC-03) and is not touched.

**Step 3 — resolve VMCB12.** Look `gpa` up in L0's map for L1
(`Partition::region`/the NPT map, `crates/partition/src/lib.rs:184`): it must
be ordinary guest RAM, readable and writable by L1. If not (hypervisor chunk
shown as the zero frame, an interposed or sunk region, or no memory) the
entry fails as `VMEXIT_INVALID` (§6.4), whose EXITCODE write goes through the
normal L1-physical write path (dropped where L1 could not have written). The
host pointer is `direct_map(gpa)` (identity, `npt/src/lib.rs:10-14`), cached
with the partition's NPT epoch so an L0 NPT change forces a re-resolve.

**Step 4 — select a slot.** Hit on `gpa` → reuse (clean-bit hints valid, DEC-09).
Miss → LRU victim: drop its composed-root reference, reset `merged` to
"nothing cached", soil every VMCB02 group (clean = 0; the block may have been
cached by hardware for a different VMCB12). The victim's hardware ASID state
needs no action (DEC-08: TLB contents per L1 ASID persist exactly as on bare
metal).

**Step 5 — read and validate VMCB12** (full list in §11). Groups whose VMCB12
clean bit is set and whose slot copy is current are not re-read (DEC-09);
the always-read set is every field no clean bit covers: the architecturally
uncached ones (RIP, RSP, RAX, RFLAGS, EVENTINJ(+nRIP), TLB_CONTROL, interrupt
shadow) and the ones Figure 15-4 leaves out (the 090h and 0B8h enable words,
pause threshold, VGIF/vNMI enable bits, the ERAP byte, SPEC_CTRL, …; A-13) —
the exact list is the "uncached/not covered" rows of `state-mapping.md`. Validation reuses
`vcpu::invalid::check` (`crates/vcpu/src/invalid.rs:317`), which already takes
the physical-address width and feature limits as parameters, called with
**L1's advertised view** rather than the host's. Any failure → §6.4
`VMEXIT_INVALID`.

**Step 6 — L1-level interrupt at the VMRUN boundary** (A-19). If an L1-level
interrupt/NMI is deliverable under the post-VMRUN conditions (GIF=1, §7.3
gate) *and* VMCB12 intercepts it, the architectural outcome is an immediate
`#VMEXIT(INTR/NMI)` with no L2 instruction executed and VMCB12.EVENTINJ
reported in EXITINTINFO — the event counts as having entered delivery, so
VMCB12.EVENTINJ.V follows the same rule as a delivered event (DEC-27/A-04);
L1 re-injects from EXITINTINFO as it does after any interrupted delivery.
L0 performs steps 7–8 (so the writeback reports the freshly loaded L2 state)
and then goes straight to §6.1 without entering L2.

**Step 7 — build VMCB02** (field-by-field in `state-mapping.md`):
- intercepts: `(VMCB12 ∩ ACCEPTED ∖ STRIP_02) | L0_REQUIRED_02` (I-2), plus
  CR8 read/write when VMCB12.V_INTR_MASKING = 0 (F5), plus IRET when L0 tracks
  an L2 NMI window (§7.4). `ACCEPTED` masks intercepts of unadvertised
  features (e.g. IDLE_HLT, INVLPGB/TLBSYNC without TlbiCtl); `STRIP_02` = SMI
  and INIT, which L0 evaluates in software (§7.6). The exact words are in
  `exit-routing.md`.
- VMCB12.CR4.FRED = 1 → `VMEXIT_INVALID` (FRED state is not mapped, DEC-29);
  FRED save fields and EXITINTDATA/EVENTINJDATA are masked.
- ERAP: CLEAR_RAP is set on the first entry of each level after a level
  change when the host has ERAPS, plus whenever VMCB12 requests it (DEC-30).
- routing tables (DEC-05) and `SlotFlags` from the same words.
- TSC_OFFSET = VMCB01 + VMCB12 (DEC-19); pause filter count/threshold from
  VMCB12 if L1 intercepts PAUSE, else 0.
- MSRPM: composed map `(VMCB12.MSR_PROT ? MSRPM12 : 0) | L0_MSRS` (DEC-10;
  `L0_MSRS` is the canonical bring-up map, not VMCB01's live page),
  recomposed if MSR_PROT, the source base or its write-tracking generation
  changed. IOPM: direct or copy (only meaningful when VMCB12 sets IOIO_PROT;
  otherwise VMCB02 has no IOIO intercept and the IOPM is not consulted).
- ASID = `BASE + VMCB12.ASID − 1`; TLB_CONTROL = map(VMCB12.TLB_CONTROL)
  (00h→00h, 01h→01h, 03h→03h, 07h→07h, reserved→01h) OR'd with the vCPU's
  pending partition flush (DEC-08); if L1 requested any flush and composed
  write-protection is pending, run the batch barrier + resync first
  (`nested-npt.md` §6.3).
- interrupt control: V_TPR, V_IRQ, V_INTR_PRIO, V_IGN_TPR, V_INTR_VECTOR from
  VMCB12; **V_INTR_MASKING = 1** (I-8); VGIF_EN/V_GIF from VMCB12 when VGIF is
  advertised, else VGIF_EN = 0 and `slot.l2_gif = 1`; vNMI fields likewise;
  AVIC = 0.
- interrupt shadow, EVENTINJ (+ `next_rip` for software-interrupt/INT3/INTO
  injection, gotcha 21).
- nested paging: NP_ENABLE = 1 always. VMCB12.NP = 1 → N_CR3 = composed root
  for (VMCB12.N_CR3, L1 NPT format from L1's CR0/CR4/EFER now, L1's EFER.NXE,
  L1's PAT) (`nested-npt.md` §3), G_PAT = VMCB12.G_PAT. VMCB12.NP = 0 →
  N_CR3 = the partition root (`Partition::nested_cr3`), G_PAT = L1's PAT
  (VMCB01.G_PAT, anchor E8). INVLPGB enable = VMCB12's bit if TlbiCtl is
  advertised, else 0.
- virtualization control: VMSAVE-virt = VMCB12's if advertised **and** the
  §15.33.1 conditions hold from L1's view (VMCB12.NP_ENABLE = 1, L1 in 64-bit
  mode at VMRUN; §4.2); LBR, IBS, PMC = 0.
- save area: ES, CS, SS, DS, GDTR, IDTR, CPL, EFER, CR0, CR2, CR3, CR4, DR6,
  DR7, RFLAGS, RIP, RSP, RAX, G_PAT (above), CET state as mapped.
  SPEC_CTRL ← VMCB01's live value (SpecCtrl is not advertised, so L1 switches
  the register itself and it passes through VMRUN like the VMLOAD set,
  DEC-28). FS/GS/TR/LDTR/KernelGsBase/STAR/LSTAR/CSTAR/SFMASK/SYSENTER_* are
  **not** copied (DEC-04). `slot.l2_svme` ← 1 (C1 guarantees VMCB12 has it).
- soil exactly the groups written.

**Step 8 — switch level.** `vcpu.select(slot.block)`; `nested.level = L2`;
return `Flow::Resume`. The loop's next `RunPhase::Enter` takes the L2 entry
path (§5.1). L1's virtual GIF is architecturally 1 from here until the
emulated `#VMEXIT` (anchor A14); nothing needs to be written for that because
VMCB01 is not running.

### 5.1 L2 entry path (every `RunPhase::Enter` while `level = L2`)

Replaces `Exits::enter` (`exits/lib.rs:416-536`) for L2 entries; the steps
that remain from it are the ones about L1's vCPU as a processor:

1. `pending.shutdown()` of L1 → leave (unchanged semantics).
2. `vlapic::set_away(true)` — peers must kick this CPU to reach L1's
   controller while L2 runs (§8.2). The AVIC running bit stays **unpublished**
   (it was withdrawn at the exit, `exits/lib.rs:290`); VMCB02 never has AVIC.
3. `vlapic::running()` false (INIT/startup for L1's vCPU) → §7.6.
4. L1-level events (§7.3): per `route.l1_intr`:
   - `Closed` → nothing (no query at all).
   - `Static` → one query of the controller (the same `nominate` +
     `take_nmi` L1 entries already make, plus `avic_deliverable()` when
     VMCB01's AVIC is enabled, §7.3); deliverable → synthesize
     `#VMEXIT(INTR/NMI)` (§6.1), switch to L1 and fall through to the L1 entry
     path in the same callback.
   - `Dynamic` (VMCB12.V_INTR_MASKING = 0) → as `Static` but additionally
     gated by L2's `RFLAGS.IF`/shadow; if the only obstacle is L2's IF, arm
     L0's V_IRQ window (§7.3).
5. L2 event re-injection from `slot.l2_pending` into VMCB02.EVENTINJ.
6. `partition.before_entry(vcpu)` — the coherence handshake
   (`crates/npt/src/coherence.rs:28-57`); its flush request is turned into
   `TLB_CONTROL=01h` because L2 ASIDs are a range (DEC-08).
7. `Vcpu::run` publishes VMCB02's clean field and TLB_CONTROL and enters with
   `vmrun_target = VMCB02`, `vmload_target = VMCB01` (DEC-04).

---

## 6. Nested exit step by step

### 6.1 Reflect (emulated `#VMEXIT` to L1)

Entered from the router (DEC-05) or synthesized (§5 step 6, §5.1 step 4,
§7.5). Input: an `ExitInfo { code, info1, info2, intinfo, nrip, decode }`.
For a hardware exit it is copied from VMCB02; for a **synthesized** exit it is
constructed explicitly — nRIP = 0 and decode count = 0 unless the synthesized
code defines them (never the stale values VMCB02 holds from an earlier exit,
gotcha 20).

1. **Writeback to VMCB12** through the slot's host pointer
   (`state-mapping.md` "→ VMCB12 on #VMEXIT" column):
   - guest state from VMCB02: ES, CS, SS, DS (full segment incl. hidden
     state), GDTR, IDTR, CPL (the byte, not its quadword), EFER (with SVME
     from `l2_svme`), CR0, CR2, CR3, CR4, DR6, DR7, RFLAGS, RIP, RSP, RAX;
     G_PAT only when VMCB12.NP = 1 (A-11; with NP = 0 there is no gPAT);
     CET/vNMI/VGIF fields when mapped (VGIF fields only when L1 enabled VGIF —
     never L0's internal use of them, §4.2); only architecturally defined bits
     are written (reserved bytes of VMCB12 are left as L1 wrote them);
   - interrupt control: V_TPR always; V_IRQ (+prio/vector) only if
     `slot.v_irq` = L1 (if L0 owns the slot, the saved L1 request is written
     back instead, F3); interrupt shadow;
   - EXITCODE, EXITINFO1, EXITINFO2 (NPF: synthesized, `nested-npt.md` §7),
     EXITINTINFO = VMCB02's, or the L2-pending/undelivered event (B7);
     nRIP (VMCB02's; 0 when hardware wrote 0); decode-assist byte count and
     bytes (VMCB02's — hardware already cleared the count on non-#PF/NPF
     exits, gotcha 20);
   - EVENTINJ per DEC-27/A-04;
   - nothing else (B3: TLB_CONTROL, pause count, N_CR3, intercepts are not
     written).
2. **L1 host-state fix-up in VMCB01** (B4/B5/B6):
   `rip = host.next_rip`; `rax = host.vmcb12`; `dr7 = 0x400` (breakpoints
   disabled); `cr2 = VMCB02.cr2` and `dr6 = VMCB02.dr6` (L2's values persist,
   A-12); if VMCB12.NP = 0, `g_pat = VMCB02.g_pat` (L2's PAT writes were L1's,
   E8); `spec_ctrl = VMCB02.spec_ctrl` (pass-through, DEC-28);
   `RFLAGS.RF = 0` (VMRUN completed, A19) and the interrupt shadow cleared (an
   `STI; VMRUN` shadow does not extend past the completed VMRUN); `V_GIF = 0`
   (or `svm.gif = 0` without VGIF); ERAP CLEAR_RAP armed for L1's next entry
   when the host has ERAPS (DEC-30). CR0/3/4, EFER, segments, GDTR/IDTR, RSP,
   CPL and the rest of RFLAGS are VMCB01's own and unchanged. GPRs and the
   VMLOAD set already hold L2's values (I-5). Soil DRx, CR2, NP (if G_PAT
   changed), interrupt control.
3. If `host.l1_tf` → queue `#DB` (trap) into L1 through `inject::Pending`
   (A19).
4. `slot.l2_pending` and an L0-owned V_IRQ are cleared (their content was
   reported in step 1). `vcpu.select(Primary)`; `level = L1`.
5. Return `Flow::Resume`. The L1 exit prologue is **not** run for this exit
   (I-6); the next `RunPhase::Enter` is an ordinary L1 entry, which delivers
   anything owed to L1 subject to L1's GIF=0 (§7.2).

### 6.2 Handle (L0 resolves an L2 exit and resumes L2)

1. The exit's handler runs against the selected block (VMCB02) — existing
   handlers are reused where the semantics are "answer as L1 would see it"
   (CPUID with L1's view, L0-owned MSRs, HLT parking), new ones otherwise
   (`exit-routing.md` "L0 action" column).
2. Any exception the handler raises goes through `raise_in_l2` (§7.5).
3. VMCB02.EXITINTINFO, if valid, is moved into `slot.l2_pending` for
   re-injection (F1) — never into `inject::Pending` (I-7). A software
   interrupt, INT3 or INTO needs its next RIP for re-injection: it is
   computed at this point exactly as `Pending::needs_next_rip` +
   `emulate::next_rip` do for L1 (`exits/src/lib.rs:292-307`), decoding L2's
   instruction through L2's paging (NP = 0: the partition view; NP = 1: the
   composed view of DEC-18), and stored with the event.
4. Return `Flow::Resume` → §5.1.

### 6.3 Physical INTR/NMI exits from L2

These are "handle" with an empty handler: the host already took the interrupt
at the `stgi` in the switch (`switch.rs:222-226`), routing it to L1's
controller model or to L0's own users. EXITINTINFO is moved to
`slot.l2_pending` as in §6.2, and the L1-level consequence is decided at the
next entry (§5.1 step 4). This keeps the physical-interrupt path free of any
nested-specific work.

### 6.4 Emulated `VMEXIT_INVALID`

No L2 instruction runs. VMCB12.EXITCODE ← −1 (only; A-03); L1 resumes
exactly as in §6.1 step 2–5 with its host state (RIP = next_rip, RAX = VMCB12
address, GIF = 0, DR7 disabled); `level` stays L1. The slot, if one was
allocated, keeps what was merged but marks every group dirty, so a corrected
VMCB12 is fully re-read.

---

## 7. Event and exception delivery across transitions

### 7.1 Event records

| Record | Owner | Holds |
|---|---|---|
| `inject::Pending` (`inject/src/lib.rs:104-111`) | L1 | L1's interrupted event, owed NMIs, NMI blocking, IRET window, shutdown |
| `slot.l2_pending` | L2 (per slot) | at most one L2 event interrupted by an L0-handled exit |
| VMCB12.EVENTINJ / V_IRQ / V_NMI | L1 → L2 requests | read at nested entry |
| VMCB02.EXITINTINFO | hardware | event in L2 delivery at the exit |
| `vlapic` model | L1's APIC | L1-level interrupts, NMIs, INIT/SIPI |

### 7.2 L1's GIF

Emulated `#VMEXIT` sets L1's GIF to 0; L1's `STGI` sets it to 1 (VGIF: no exit;
otherwise emulated). While L1's GIF = 0, INTR/vINTR, NMI, INIT and SMI for L1
are held pending, and breakpoint `#DB`s are discarded (Tbl.15-10; anchor F8).
Changes to existing code (`current-state.md` has the call sites):
- `inject::window_open` and `interrupts_unmasked` add `gif(vcpu)` (VMCB01
  V_GIF when VGIF_EN, else `svm.gif`); the NMI injection in
  `Pending::commit` adds the same term.
- The V_IRQ doorbell (VINTR intercept) already fires only when V_GIF=1 and
  IF=1 (§15.13.5/§15.21.4), so an interrupt owed while GIF=0 is delivered at
  the VINTR exit that L1's `STGI; STI` produces.
- NMI owed while GIF=0: with vNMI, posted as V_NMI (hardware waits for VGIF);
  without vNMI, the STGI intercept is set until it is delivered.
- `Exits::wakeable` (`exits/lib.rs:607-616`) adds the GIF term, so a halted
  L1 with GIF=0 is not woken by an interrupt it cannot take (NMI/INIT still
  count once GIF opens).
- **Accepted deviation with VGIF.** While L1's virtual GIF = 0 the physical GIF
  is 1, so hardware delivers an instruction- or data-breakpoint `#DB` (DR0–DR3
  match) to L1 instead of discarding it as Table 15-10 requires for GIF = 0.
  L0 cannot suppress it without intercepting `#DB` in VMCB01 for every L1
  instruction. The deviation is accepted: an L1 hypervisor does not arm
  breakpoints over its own CLGI…STGI window, and hardware VGIF itself has
  exactly this behavior on bare metal when L1 is a guest of any VGIF-using
  hypervisor. Without VGIF (software GIF, the `fallbacks` build) L0 discards
  them as the table requires (task 4.7). Recorded as R-18.

### 7.3 L1-level interrupts while L2 runs

At nested entry `route.l1_intr` is computed:

| VMCB12.INTR intercept | VMCB12.V_INTR_MASKING | L1 IF at VMRUN | Gate | Meaning |
|---|---|---|---|---|
| any | 1 | 0 | `Closed` | no L1-level maskable interrupt can be recognized until L1 runs again (A-16) |
| 1 | 1 | 1 | `Static` | any deliverable L1 interrupt → `#VMEXIT(INTR)` at the next L2 entry |
| 0 | 1 | 1 | `Static` | any deliverable L1 interrupt is delivered **into L2's IDT** (EVENTINJ type INTR, vector from L1's controller, which is then committed as in-service) — physical interrupts are not masked by L2's IF under V_INTR_MASKING=1 ([APM2 §15.21.1 p.554]) |
| 1 | 0 | — | `Dynamic` | recognized only while L2's IF=1 and no shadow → `#VMEXIT(INTR)` |
| 0 | 0 | — | `Dynamic` | recognized only while L2's IF=1 and no shadow → inject into L2 |

"Deliverable" means the controller nominates a vector against L1's task
priority — the same `vlapic::nominate()` answer L1 entries use
(`exits/lib.rs:492`) — **or**, when L1's controller is hardware-driven
(VMCB01's AVIC enable bit set), a vector the backing page holds: the same
`avic_accelerated(vmcb01) && vlapic::avic_deliverable()` term `Exits::wakeable`
already uses (`exits/lib.rs:612-615`). Under AVIC the authority for L1's
pending interrupts is the backing page, not the model: interrupts hardware
posted there before L1's `VMRUN`, and IRR bits a peer's hardware sets while
the running bit is withdrawn (the peer then exits with AVIC_INCOMPLETE_IPI and
kicks this CPU), are only visible there. Nothing is harvested into the model
at the L1→L2 transition; the page is simply consulted, read-only, at each L2
entry, and L1 takes the vector through hardware when it runs again. An intercepted INTR does not consume the vector: it
stays requested and L1 takes it through its own entry path after it
re-enables interrupts (Tbl.15-12/13: "still pending").

**L2's interrupt shadow.** An exit to L1 (`#VMEXIT(INTR/NMI)`) is taken
whatever L2's shadow says: the exit is not a delivery into L2, and the shadow
is written back in VMCB12's interrupt-state field, so L1 resumes L2 inside it.
An L1-level interrupt *injected into L2* (rows with INTR intercept = 0) waits
for the shadow to end — EVENTINJ ignores the shadow ([APM2 §15.20 p.552]), so
L0 arms its V_IRQ window instead of injecting while it is set. The same holds
for `slot.l2_gif = 0` (§4.2).

`Dynamic` with L2's IF=0: L0 needs VMCB02's V_IRQ as a window. If VMCB12's
V_IRQ is 0, L0 takes the slot (V_IGN_TPR=1, VINTR intercept) and releases it
at the VINTR exit. If VMCB12's V_IRQ is 1, L0 still takes precedence
(physical-level interrupts outrank virtual ones, [APM2 §15.21.4 p.555]): L1's
request is parked in `slot.v_irq = L0 { l1_request }`, restored at the VINTR
exit or written back to VMCB12 if a reflect happens first.

### 7.4 NMIs

- Physical NMI while L2 runs: always an L0 exit (§6.3). pulzar's host NMI
  handler decides whether it is owed to L1 (`Pending::raise_nmi`,
  `inject/src/lib.rs:197`).
- L1-level NMI while L2 runs (owed via `Pending` or `vlapic::take_nmi`):
  VMCB12 intercepts NMI → `#VMEXIT(NMI)` at the next L2 entry, the NMI stays
  owed to L1 and is delivered when L1's GIF opens and L1 is not NMI-blocked;
  not intercepted → injected into L2 (EVENTINJ type NMI) if L2 is not
  NMI-blocked (VMCB02 V_NMI_MASK when vNMI is used for L2; otherwise L0 tracks
  L2's blocking with an IRET intercept in VMCB02, `slot.flags.l2_nmi_window`).
- L1's own NMI blocking survives its `VMRUN` (A-17): an NMI owed to L1 while
  L1 was NMI-blocked at VMRUN stays blocked until L1's IRET after the
  emulated exit.
- VMCB12 vNMI (if advertised): V_NMI/V_NMI_MASK/V_NMI_ENABLE copied; the
  NMI-intercept requirement (gotcha 11/F7) checked at entry.

### 7.5 Exceptions

- Raised by L2's own execution: hardware delivers to L2's IDT unless VMCB02
  intercepts the vector, which it does exactly when VMCB12 does (L0 needs no
  exception intercept) → reflect with hardware's EXITINFO (B8).
- Raised by L0 while handling an L2 exit (`raise_in_l2(event)`): if VMCB12
  intercepts the vector → synthesize `#VMEXIT(0x40+vector)` with EXITINFO1 =
  error code, EXITINFO2 = fault address for `#PF` (L0 does **not** write L2's
  CR2, gotcha 32), EXITINTINFO = the event being delivered if any, and RIP of
  the faulting instruction (fault) or next instruction (trap); otherwise
  combine with any interrupted event (existing `combine_exceptions`,
  `inject/src/lib.rs`, reused) and inject into VMCB02.EVENTINJ, writing L2's
  CR2 for `#PF`. A combination reaching shutdown → §7.7.
- Raised in L1 by emulation (VMRUN/VMLOAD/… faults): existing
  `Pending::raise_exception`.

### 7.6 INIT, startup, SMI

- INIT for L1's vCPU while L2 runs (vlapic `running()` false /
  `Resumption::Restart|StartAt`), in Table 15-12's order with GIF = 1:
  1. VMCB12 intercepts INIT → `#VMEXIT(INIT)`; INIT stays pending and is
     applied when L1's GIF = 1 and L1 runs (L1 is the host at that point, so
     it resets, or takes `#SX` per its virtual `R_INIT`);
  2. not intercepted and L1's virtual VM_CR.R_INIT = 1 → `#SX` is raised **in
     L2** (the guest that was running when the INIT arrived; Tbl.15-12, "INIT
     no longer pending") through `raise_in_l2`, which reflects it as an
     exception intercept if VMCB12 intercepts vector 30;
  3. otherwise → L1's vCPU resets exactly as today (`Exits::startable`,
     `exits/lib.rs:214-239`) after all slots on this CPU drop their VMCB12
     identities and `level = L1`.
  An INIT arriving while L1 runs with GIF = 0 is held until L1's STGI; with
  GIF = 1 and `R_INIT` = 1 it becomes `#SX` in L1 (§3.2).
- SMI: pulzar does not deliver SMIs to L1 (no SMI intercept in VMCB01 today);
  VMCB02 does not intercept SMI either, so a physical SMI during L2 is
  handled by firmware SMM and returns to L2 transparently, exactly as for L1.
  VMCB12's SMI intercept is therefore never triggered; this is legal because
  L1 never observes SMIs on this machine at all.

### 7.7 Shutdown

VMCB02 always intercepts SHUTDOWN. L2 triple fault → reflect `#VMEXIT(7Fh)`
if VMCB12 intercepts it (save area undefined, B9) else L1's vCPU shuts down
(A-18): `Pending`'s shutdown state is set and the existing path stops the
vCPU (`exits/lib.rs:417-420`). A failure to reload L1's host state cannot
happen (L1's host state is VMCB01, which hardware already accepted).

### 7.8 TPR / CR8

VMCB02 always has V_INTR_MASKING = 1, so L2's CR8 is VMCB02's V_TPR.
VMCB12.V_INTR_MASKING = 1: that is exactly L1's intent (V_TPR written back).
VMCB12.V_INTR_MASKING = 0: L1 expects L2's CR8 to *be* L1's TPR (F5): VMCB02
intercepts CR8 reads/writes (conditional routing, reflected if VMCB12 asked
for them), and unreflected accesses are emulated against L1's controller TPR
(`vlapic` task priority): a write sets L1's TPR **and** VMCB02.V_TPR (hardware
judges V_IRQ priority against V_TPR, since VMCB02 always has
V_INTR_MASKING = 1; soil the TPR group), a read returns L1's TPR.

---

## 8. Host events while L2 runs

### 8.1 Physical interrupts for L0

Timer, device and IPI interrupts arrive as `#VMEXIT(INTR)` from VMCB02 and are
taken at the switch's `stgi` exactly as for L1. Nothing nested-specific runs
in the handler. The exit is "handle" (§6.3); the L2 entry path then decides
whether L1 must be told (§7.3). Cost: one hardware round trip, no L1
involvement — the same cost an L1 pays today.

### 8.2 IPIs and kicks from other CPUs

Delivery to L1's controller from a peer works as today: the target is
`away`, so the sender rings the doorbell / sends the kick IPI
(`vlapic` delivery path), which exits L2 with INTR; the next L2 entry sees the
L1-level request. The AVIC running bit is not published while L2 runs, so a
peer's hardware never deposits into L1's backing page without a kick.

### 8.3 NPT barriers

A partition barrier (L0 tightening, or composed-table reclamation) kicks every
CPU that is inside the guest at any level: `after_exit`/`before_entry`
(`partition/src/lib.rs:363-372`) run on L2 exits/entries as on L1 ones, and
the flush they arm is `TLB_CONTROL=01h` on whichever block enters next. The
composed tables' invalidation is part of the barrier (`nested-npt.md` §6).

### 8.4 NMIs for L0

An NMI that is L0's own (not owed to L1) is handled by the host NMI handler
and L2 resumes.

### 8.5 Machine checks

Unchanged from L1: not intercepted; delivered to the running guest's IDT
(L2's) exactly as VMCB12 dictates through its `#MC` intercept bit.

---

## 9. Multi-vCPU concerns

| # | Situation | Behavior |
|---|---|---|
| M-1 | L1 runs L2 vCPUs on several of its vCPUs | independent per-CPU slots; no shared VMCB02; no locks on entry/exit |
| M-2 | Several CPUs run L2s sharing one L1 NPT root | one shared composed root, lock-free fill (`nested-npt.md` §5) |
| M-3 | L1 edits its NPT on CPU A while CPU B runs L2 | write-tracked fault on A zaps shared entries; B's hardware TLB may keep the stale translation until L1 flushes B — architecturally the same as bare metal |
| M-4 | L1 flushes (TLB_CONTROL/INVLPGA) | local to the CPU, as on hardware (DEC-08); pending write-protection is completed by a batch barrier first |
| M-5 | L2 uses INVLPGB | hardware broadcast with the affine ASID reaches every CPU using that L1 ASID (DEC-08) |
| M-6 | L1 migrates an L2 vCPU (same VMCB12) between its vCPUs | a different CPU = a different slot, clean = 0 on first use; the old slot keeps its copy; L1 must clear its own clean bits per the architecture, and nothing L0 relies on depends on it |
| M-7 | L1 runs one VMCB12 on two CPUs at once | L1 bug; each CPU works on its own slot; VMCB12 writebacks race in L1 memory only |
| M-8 | L0 tightens its NPT | barrier reaches L1- and L2-mode CPUs alike; composed tables zapped; `01h` flush |
| M-9 | Application processors join | `Exits::joining` builds `Nested` with empty slots; the partition's composer already exists |
| M-10 | L1-level IPI to a CPU in L2 | §8.2 |
| M-11 | Composed-table reclamation | batch; barrier + `01h`; retired pages recycled only after every CPU acknowledged (`nested-npt.md` §8) |

---

## 10. Failure handling

| Condition | Response |
|---|---|
| VMCB12 violates an architectural check | `VMEXIT_INVALID` to L1 (§6.4) |
| VMCB12 enables a feature L0 does not advertise | mask when the architecture calls it ignored/undefined (A-22), else `VMEXIT_INVALID` (DEC-17) |
| VMCB12 / MSRPM / IOPM / VMLOAD-VMSAVE operand not in ordinary guest RAM | VMCB12: `VMEXIT_INVALID`; MSRPM: architecturally only the range check applies, so L0 reads what L1 would read (zero frame → zeros) through the L1-physical view; IOPM: copy mode; VMLOAD/VMSAVE operand anywhere but ordinary RAM (chunk, device, nothing): VMLOAD reads zeros, VMSAVE writes are dropped (the same "writes to the chunk are stepped over" rule as today; for devices and unbacked addresses this is a chosen behavior for a case the manual does not define) |
| Composed pool exhausted | reclamation (`nested-npt.md` §8); faults retry; never an L1-visible error |
| Hardware `VMEXIT_INVALID` on VMCB02 | L0 bug. Caught by `Vcpu::run` itself (`vcpu.rs:409`), which tests the exit code of the *selected* block before any callback runs, re-runs `invalid::check` on that block with the host's limits, and returns `VcpuError::Invalid` — so the router never sees −1 and L2 is never re-entered on a refused block; the vCPU stops with the named rule (DEC-17). This check is the enforcement point for "never resume after INVALID" |
| L2 exit code not in `exit-routing.md` | stop the vCPU with a diagnostic (as `exits/lib.rs:350-353`) |
| L1 NPT walk hits L1 memory L0 cannot read (chunk, MMIO) | the walk reads zeros/not-present → the fault is reflected to L1 as its own NPF, as hardware reading those bytes would produce |

---

## 11. Every check L0 performs on nested entry

Architectural checks (anchor `04-vmrun.md` §3, C1–C39), evaluated on VMCB12
values against **L1's view** (L1's PA width, L1's advertised features, L1's
current mode where the rule refers to "the host"). Failure → `VMEXIT_INVALID`
unless marked `#UD`/`#GP`.

| # | Check | Result |
|---|---|---|
| NE-1 | L1 virtual EFER.SVME = 1 | `#UD` |
| NE-2 | L1 in protected mode (CR0.PE = 1), not v86 | `#UD` |
| NE-3 | rAX (effective size) 4 KiB aligned, < 2^PA | `#GP(0)` |
| NE-4 | L1 virtual VM_HSAVE_PA ≠ 0 (DEC-27) | `#GP(0)` |
| NE-5 | VMCB12 page is ordinary L1 RAM | `VMEXIT_INVALID` |
| NE-6 | VMCB12 guest EFER.SVME = 1 (C1) | INVALID |
| NE-7 | CR0.CD = 0 ∧ CR0.NW = 1 illegal; CR0[63:32] = 0 (C2, C3) | INVALID |
| NE-8 | CR3 MBZ bits (by L2 mode, L1 PA width) (C4) | INVALID |
| NE-9 | CR4 MBZ bits incl. features not in L1's CPUID view (C5) | INVALID |
| NE-10 | DR6[63:32] = 0, DR7[63:32] = 0 (C6, C7) | INVALID |
| NE-11 | EFER MBZ bits incl. features not in L1's view (C8) | INVALID |
| NE-12 | EFER.LME ∧ CR0.PG ⇒ CR4.PAE, CR0.PE; ¬(CS.L ∧ CS.D) (C9–C12) | INVALID |
| NE-13 | VMRUN intercept set (C13) | INVALID |
| NE-14 | MSRPM and IOPM last byte < 2^PA (C14, C15) | INVALID |
| NE-15 | ASID ≠ 0 (C16); ASID < N (L0 rule: L1 was told N) | INVALID |
| NE-16 | EVENTINJ: TYPE not reserved; TYPE=3 only for exception vectors (not 2); event possible in L2 mode (e.g. no `#BR` in 64-bit); error-code rules (A-05: conservative as hardware) (C17–C19) | INVALID |
| NE-17 | CR4.CET ⇒ CR0.WP; CET/SSP/ISST canonical rules when CET advertised (C20+) | INVALID |
| NE-18 | NP_ENABLE ⇒ L1 CR0.PG = 1; N_CR3 MBZ (L1 PA width); G_PAT valid encodings (C22–C24) | INVALID |
| NE-19 | PAE L2 without NP: PDPEs readable in L1 memory, reserved bits clear (C21, A-06: checked, like the §15.5.1 text) | INVALID |
| NE-20 | vNMI enabled ⇒ NMI intercept set; only if vNMI advertised (else masked) | INVALID |
| NE-21 | VGIF, VMSAVE-virt, INVLPGB enable, pause threshold: only if advertised, else masked (A-22) | — |
| NE-22 | AVIC/x2AVIC, SEV/SEV-ES/SNP, GMET, SSS, ROGPT, PML, LBR/IBS/PMC virt, bus-lock threshold, VMSA, GHCB, ALLOW_LARGER_RAP: not advertised → masked; SEV/SEV-ES enable → INVALID (DEC-17) | masked / INVALID |
| NE-23 | Segment attributes / bases: canonicalized, not rejected; CPL taken from VMCB12.CPL with real/v86 forcing (A18, gotcha 19) | normalize |
| NE-24 | Paged real mode (PE=0, PG=1) accepted (gotcha 18) | accept |
| NE-25 | CR4.FRED = 1 (FRED state is not mapped, DEC-29) | INVALID |
| NE-26 | Firmware stage before `Handed` (VMRUN before ExitBootServices; DEC-31) — checked before VMCB12 is read | INVALID |

Isolation checks and normalizations that are L0's own (none is visible to a
well-formed L1):

| # | Rule |
|---|---|
| SEC-1 | Every L1-supplied physical address is dereferenced only through L0's view of L1 memory (the partition map), never as host-physical; the VMCB12 and IOPM host pointers are created only after the range is proven ordinary L1 RAM |
| SEC-2 | VMCB02 intercepts ⊇ `L0_REQUIRED_02` = {INTR, NMI, HLT, CPUID, MSR_PROT, INVLPGA, SHUTDOWN, VMRUN, VMMCALL, VMLOAD\*, VMSAVE\*, STGI\*, CLGI\*, SKINIT} (\* unless the matching virtualization is enabled for L2); VMCB12's bits enter VMCB02 only through `ACCEPTED ∖ STRIP_02` (I-2; words in `exit-routing.md`) |
| SEC-3 | VMCB02 MSRPM ⊇ `L0_MSRS` (the canonical set of registers L0 virtualizes for L1, independent of AVIC's run-time pass-through edits to VMCB01's map; DEC-10) |
| SEC-4 | VMCB02.N_CR3 ∈ {partition root, composed roots}; NP_ENABLE = 1 |
| SEC-5 | VMCB02.ASID = BASE + VMCB12.ASID − 1 ∈ [BASE, BASE + N) |
| SEC-6 | Every VMCB02 enable bit for an unadvertised feature is 0; AVIC fields 0; VMSA/GHCB 0 |
| SEC-7 | VMCB02 V_INTR_MASKING = 1 |
| SEC-8 | VMCB02 TSC_OFFSET = VMCB01 + VMCB12 (L2 sees no TSC L1 could not see) |
| SEC-9 | Composed NPT entries obey I-3 |
| SEC-10 | In debug builds, `invalid::check(VMCB02, host limits)` runs after every merge (catches L0 merge bugs as a named rule instead of a hardware `VMEXIT_INVALID`) |
