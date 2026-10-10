# Decisions

Every significant choice in the nested-SVM design, with the options that were
weighed, what each costs, the choice, and why. Decisions are referenced from
the other documents as `DEC-NN`. Hardware facts cite the hardware anchor
(`hardware-anchor/`, which in turn cites APM Vol. 2 rev 3.45 as
`[APM2 §x p.N]`); code facts cite `path:line`.

Terminology: **L0** = pulzar; **L1** = the guest pulzar runs (the
firmware-booted OS, which becomes a hypervisor); **L2** = L1's guest.
**VMCB01** = the control block pulzar already runs L1 with
(`vcpu::Vcpu`, `crates/vcpu/src/vcpu.rs:185`); **VMCB12** = the control block L1
builds in its own memory for L2; **VMCB02** = the control block L0 builds and
hardware actually runs L2 with. "Reflect" = deliver an L2 exit to L1 as an
emulated `#VMEXIT`; "handle" = L0 resolves the exit itself and resumes L2.

---

## DEC-01 — Scope of what L1 may run

**Options.**
(a) Only L1s in long mode that enable nested paging in VMCB12 (the modern
    KVM/Hyper-V configuration).
(b) Additionally L1s that run L2 *without* nested paging (VMCB12.NP_ENABLE=0,
    L1 shadows L2's page tables itself).
(c) Additionally SEV/SEV-ES/SEV-SNP L2s, AVIC for L2, and hardware-accelerated
    nested-nested (L3) support.

**Trade-offs.** (b) costs almost nothing: with VMCB12.NP_ENABLE=0, L2's CR3 is
an L1-physical address, and L0's *existing* nested page tables for L1 are
exactly the translation L2 needs (L1-physical → host-physical). VMCB02 simply
points N_CR3 at the partition's root (`Partition::nested_cr3`,
`crates/partition/src/lib.rs:413`). It is also the ideal first milestone,
because it exercises the whole entry/exit machinery without the composed
tables. (c) requires shadowing SEV keys/VMSA, AVIC tables, and RMP state; none
of the target L1s need it to run ordinary guests, and every piece is
architecturally optional (not advertising a feature is always legal —
[APM2 §15.25.13 p.576], anchor 15-(e)E11 and gotcha 40).

**Choice.** (a) + (b). SEV-*, AVIC-for-L2, PML, GMET/SSS/ROGPT-for-L2, LBR
virtualization for L2 and SKINIT are not advertised (see DEC-14). L3 works *by
recursion*: an L2 `VMRUN` is always intercepted by VMCB02 and by VMCB12 (a
VMCB12 without the VMRUN intercept is refused, [APM2 §15.5.1 p.526]), so it is
reflected to L1, which emulates it for its own guest. L0 does nothing
special for L3.

**Rationale.** The two supported configurations cover every realistic L1
(Hyper-V/VBS, KVM, VirtualBox, VMware Workstation on AMD all use NP), and the
non-NP path is nearly free and is the phase-2 bring-up vehicle.

---

## DEC-02 — Control-block topology: a persistent VMCB01 plus a per-CPU VMCB02 cache

**Options.**
(a) *One VMCB per vCPU, swapped in place*: on nested entry, save L1's state
    somewhere, overwrite the VMCB with L2's state; on nested exit, restore.
(b) *Two VMCBs*: VMCB01 keeps L1's state untouched while L2 runs; VMCB02 is a
    separate page hardware runs L2 with.
(c) (b) with a small cache of VMCB02 slots per physical CPU, keyed by the
    VMCB12 guest-physical address.

**Trade-offs.**
- (a) makes every transition copy the whole save area twice and kills
  hardware VMCB caching (clean bits are keyed by the VMCB physical address,
  [APM2 §15.15 p.547]; alternating contents under one address forces clean=0
  on every entry).
- (b) makes the *reflect* path nearly free on the L1 side: L1's host state
  after an emulated `#VMEXIT` is by definition what it was at `VMRUN` (plus a
  handful of fields — `RIP`, `RAX`, `DR7`, `CR2`, `DR6`, GIF; anchor B4/B6), and
  that is already sitting in VMCB01. Both VMCBs keep their hardware cache
  entries across round trips.
- (c) additionally keeps clean-bit reuse when L1 alternates between several
  L2 vCPUs on one of its vCPUs (the normal case when L1 overcommits). Each
  slot is one 4 KiB VMCB page plus, where needed, a composed MSR permission
  map (8 KiB) — see DEC-10.

**Choice.** (c), with **four slots per physical CPU**, LRU replacement. A slot
owns: the VMCB02 page, its composed MSRPM, an optional IOPM copy, the cached
VMCB12 host pointer, the precomputed routing tables (DEC-05), and its merge
state (DEC-09).

**Rationale.** L0 has exactly one vCPU per physical CPU and never migrates it
(`crates/vcpu/src/vcpu.rs:41-47`), so per-CPU slots are also per-vCPU slots,
need no locking, and satisfy the "clean bits must be zero on a different core"
rule by construction. Four slots × ≤24 KiB is ≤96 KiB per CPU. The slot count
is a constant; DEC-25 covers memory.

---

## DEC-03 — Where L1's "host save area" lives

**Options.** (a) Write L1's host state to the page L1 programmed in
`VM_HSAVE_PA`, as a real processor might. (b) Keep it L0-private.

**Trade-offs.** The architecture says software must not rely on the format or
contents of the host save area, may not modify it to change host state, and
that an implementation may store "part or none" of it there
([APM2 §15.5.1 p.523]; anchor A5, G1). Writing to it costs stores on every
nested entry and creates a page L1 can scribble on between entry and exit.

**Choice.** (b). L1's host state is VMCB01 itself (DEC-02) plus a
`NestedHost` record of the few values VMCB01 does not hold (VMCB12 GPA for
`RAX`, `NEXT_RIP`, the L1 `RFLAGS.IF` captured for `V_INTR_MASKING`). L0 never
writes L1's `VM_HSAVE_PA` page. `VM_HSAVE_PA` is still emulated as an MSR with
its architectural `#GP` checks ([APM2 §15.30.4 p.607]) and `VMRUN` still
`#GP`s when it is invalid (see DEC-27 for the zero value).

**Rationale.** Architecturally invisible, zero cost, and immune to L1
tampering.

---

## DEC-04 — Which control block the world switch's VMLOAD/VMSAVE target

**Background.** The switch today executes `vmload rax; vmrun rax; …; vmsave rax`
with one operand (`crates/vcpu/src/switch.rs:166-173`), then reloads the host
snapshot. FS, GS, TR, LDTR, KernelGsBase, STAR, LSTAR, CSTAR, SFMASK and the
SYSENTER registers ("the VMLOAD set") are *not* switched by `VMRUN`/`#VMEXIT`
([APM2 §15.5.2 p.527]). So from L1's point of view they pass through its
`VMRUN` untouched and still hold L2's values after its `#VMEXIT` until L1
executes `VMSAVE`/`VMLOAD` itself (anchor B6).

**Options.**
(a) VMLOAD/VMSAVE target VMCB02 while L2 runs, and the VMLOAD set is copied
    VMCB01→VMCB02 on nested entry and back on nested exit.
(b) VMLOAD/VMSAVE **always target VMCB01**; only VMRUN targets VMCB02.

**Trade-offs.** (a) costs a 12-field (≈16-quadword) copy in each direction on
every round trip and duplicates the state. (b) needs the switch to take two
operands, which costs instructions because all three instructions take their
operand in `RAX` and `RAX` is also the register `VMRUN` swaps.

**Choice.** (b). VMCB01's VMLOAD-set fields *are* "the processor's current
FS/GS/TR/…" for the vCPU, whichever level is running. This is exactly the
architectural pass-through semantics, and L1's `VMSAVE`/`VMLOAD` (hardware
virtualized, DEC-15, or emulated) naturally read and write the live values.
The switch keeps the VMRUN operand on the stack:

```
push rax                    ; new: VMCB01, for the VMSAVE after the exit
push [rcx + VMRUN_TARGET]   ; new, before the guest registers are loaded
… load guest GPRs (unchanged) …
vmload rax                  ; rax = VMCB01 (unchanged meaning)
pop rax                     ; new: rax = VMRUN target (VMCB01 or VMCB02)
vmrun rax
pop rax                     ; new: rax = VMCB01 again
vmsave rax
pop rax                     ; block pointer (unchanged)
…
```

That is **four instructions more per exit** than today, for every guest, all
of them stack operations on the line the existing `push rcx`/`pop rax` already
own. The exact sequence and instruction counts are in `hot-path.md` §2.

A three-instruction variant exists — issue `vmload` before the guest GPR
loads while RCX still addresses the block, then `mov rax, [rcx +
VMRUN_TARGET]` — and was rejected: it widens the window in which the guest's
TR, GS base and IST stacks are loaded while host code runs from one
instruction to about fifteen. GIF = 0 blocks every interrupt source there but
a machine check, and a `#MC` delivered through the guest's TSS would be
unrecoverable; one push is not worth that.

**Rationale.** A copy of ≈16 quadwords twice per round trip (~40 memory
operations) versus four stack operations; and one switch serves both levels,
so there is no second copy of the most delicate code in the hypervisor.

---

## DEC-05 — How the reflect-or-handle decision is made

**Options.**
(a) Decode the exit into `svm::Reason` and `match` it against VMCB12's
    intercept words one field at a time.
(b) Precompute at nested entry a **routing bitmap** indexed by exit code, so
    the common case is one bit test.

**Key fact.** For every exit code below 0xC0 the code equals the bit position
of its intercept in the concatenation of VMCB12's six intercept words
(CR reads/writes 0x00–0x1F, DR 0x20–0x3F, exceptions 0x40–0x5F, vector 1
0x60–0x7F, vector 2 0x80–0x9F, vector 3 0xA0–0xBF) (anchor `07-exit-codes.md`;
the anchor README notes "an exit code equals its intercept bit position").
So VMCB12's intercepts *are* a 192-bit bitmap over exit codes.

**Choice.** (b). At nested entry, for the slot:

```
wants[0..3]  = VMCB12 intercept words, concatenated as three u64
reflect[i]   = wants[i] & !L0_OWNED[i]            // unconditional reflects
decide[i]    = CONDITIONAL[i] | conditional_bits_from(VMCB12)   // need evaluation
```

- `L0_OWNED` (constant): codes L0 always handles itself whatever L1 asked —
  INTR, NMI, SMI, INIT (physical events belong to L0; L1-level delivery is
  decided at the next entry, `architecture.md` §7), `VMEXIT_INVALID`, the AVIC
  codes.
- `CONDITIONAL` (constant, plus a few VMCB12-dependent bits): codes whose
  owner depends on the exit's details — MSR (0x7C), HLT (0x78), VMMCALL (0x81),
  VINTR (0x64), IRET (0x74), VMLOAD/VMSAVE/STGI/CLGI/INVLPGA/SKINIT
  (0x82–0x86, 0x7A), CR8 accesses when VMCB12.V_INTR_MASKING=0, and NPF (0x400)
  and the other 0x40x codes (handled by explicit compares because they sit
  above the bitmap).

The exit path then does:

```
code  = vmcb02.exit_code
if code < 0xC0:
    bit = 1 << (code & 63); w = code >> 6
    if decide[w] & bit == 0:
        return if reflect[w] & bit != 0 { Reflect } else { Handle(code) }
    → conditional evaluator for code
else → explicit compare chain (NPF first, then INVALID, then the rest)
```

About a dozen instructions from the exit-code load to the branch
(`hot-path.md` §3). The full classification of every code is in
`exit-routing.md`.

**Where it runs.** In the `Exits::run` closure (`crates/exits/src/lib.rs:195-198`),
*before* `Exits::exit` is called: when the vCPU is at L2 the closure calls
`Nested::exit`, which performs `partition.after_exit()` itself and then
routes. So an L2 exit never enters `Exits::exit` — a real call with 8
callee-saved pushes and a 5 304-byte frame probed by `__chkstk`
(`analysis/hot-path-baseline.md` (b)) — and never runs its L1 prologue (census,
TPR observation, AVIC unpublish, `IRET`/EXITINTINFO harvest, firmware
retirement, `lib.rs:270-314`), all of which is L1-specific and wrong for an L2
exit. `after_exit` stays first on both paths because it is the coherence
handshake for the whole partition, which L2 is part of (DEC-07).

**Rationale.** O(1), no table reads beyond one cache line of per-slot state,
precomputed from bits L1 already wrote. Decode (a) would cost a jump table and
field extraction on every exit before knowing anything.

---

## DEC-06 — Structure: one exit loop, not a second one for L2

**Options.** (a) A separate `nested` run loop that owns the vCPU while L2 is
active. (b) The existing loop (`Vcpu::run` → `Exits::enter/exit`) stays the
only loop; each phase callback begins with a one-branch nested test and
delegates to a new `nested` crate.

**Trade-offs.** (a) duplicates the loop's invariants — the GIF handling at
`vcpu.rs:380-386`, the startup-message handling at `exits/lib.rs:186-239`,
the park-on-HLT logic — and every future fix would have to land twice. (b)
costs one predictable branch per phase on the non-nested path.

**Choice.** (b). `Vcpu` gains the notion of *which* control block the next
entry runs (`Vcpu::select(BlockId)`), and `Exits` owns a `nested::Nested` per
CPU. In the `Vcpu::run` closure, `RunPhase::Exit` at L2 calls `Nested::exit`
instead of `Exits::exit` (DEC-05 "Where it runs"); `RunPhase::Enter` at L2
runs `Nested::enter`, which either enters L2 or — after synthesizing an exit
to L1 — hands over to the ordinary L1 entry path in the same callback. After a
reflect the next entry is an L1 entry and takes today's path unchanged.

**Rationale.** AGENTS.md §1.3 ("never add a second function that duplicates an
existing one") and the loop's invariants, which are subtle and already
correct.

---

## DEC-07 — Nested page tables: composed, on-demand, shared, write-tracked

This is the largest decision; `nested-npt.md` is its full specification.

**Options for structure.**
(a) *Direct*: let hardware walk L1's NPT by pointing VMCB02.N_CR3 at it.
    Unsafe — L1's NPT names L1-physical addresses, which hardware would
    treat as host-physical: the hypervisor's own chunk (shown to L1 as a
    zero frame, `crates/npt/src/lib.rs:74-85`) and every interposed device
    would become reachable. Rejected outright (isolation).
(b) *Composed ("shadow") tables*: L0 builds tables mapping L2-physical →
    host-physical = L1-NPT ∘ L0-NPT, populated on NPF.
(c) *Eager composition* at VMRUN. Rejected: L1's NPT can cover terabytes.

**Options for coherence with L1's NPT** (L1 edits its tables with plain
stores; nothing exits):
(i)  *TLB semantics*: treat the composed tables as a TLB and discard them
     whenever L1 requests any TLB flush (TLB_CONTROL, ASID change,
     INVLPGA). Architecturally sufficient, because L1 must flush after
     demoting or changing an NPT entry ([APM2 §15.16.1 p.550]; anchor D5).
     But L1 cannot say *why* it flushes: a flush for an L2-virtual reason
     (L2 changed its own page tables — the common case, especially with
     Hyper-V's enlightened remote-flush hypercalls under a Windows root
     partition) would throw away and rebuild the whole composed table —
     every rebuilt entry is an NPF exit.
(ii) *Write-tracking*: L0 write-protects, in its own NPT for L1, every L1
     page that is a table page of an NPT L0 has composed from; an L1 write
     traps, L0 emulates it and invalidates exactly the composed entries
     derived from the written slot. L1's flush requests then only flush the
     hardware ASID. Costs one exit per L1 NPT write and requires tracking
     metadata.

**Options for sharing.** Per-CPU composed tables (no synchronization, but
memory × CPUs and warm-up × CPUs), or one composed table per L1-NPT root
shared by all CPUs (lock-free fill as the existing `npt::tree` already does,
`crates/npt/src/lib.rs:27-38`).

**Choice.** (b) + (ii) + shared, with these refinements:
- **Fill on demand.** Composed entries are created by the L2 NPF handler:
  walk L1's NPT (software), intersect with L0's map for L1 (identity except
  the chunk and interposed/sunk regions), install a leaf of size
  min(L1 leaf, L0 run, tracking constraints).
- **Zap without barrier on L1 writes.** An emulated L1 write to a tracked
  table page clears the derived composed entries; freeing of any composed
  *table* is deferred. No IPI is needed: another CPU still holding a hardware
  TLB entry derived from the old L1 entry is exactly the staleness L1 is
  architecturally obliged to flush itself.
- **Batched write protection.** Protecting a newly shadowed L1 table page is a
  tightening of L0's NPT and would normally need the existing barrier
  (`crates/npt/src/coherence.rs:28-57`). Instead the page enters a *pending*
  set; composed entries derived from it are installed immediately; the barrier
  is run once per batch — before L0 completes the next L1 TLB-flush request,
  or when the pending set passes a threshold — and after it every pending page
  is *resynchronised* (its derived composed entries compared against the
  current L1 contents) and becomes tracked. A write that slipped through a
  stale writable translation before the barrier is caught by the resync, and
  resync happens before any flush L1 could be relying on completes.
- **L0's own tightening zaps everything.** Any `Change::Tightened` of the
  partition's NPT (`crates/npt/src/lib.rs:163-172`) also invalidates every
  composed table, inside the same barrier. These are rare (portal retirement,
  device interposition).
- **Bounded pool, batch reclamation.** Composed tables come from a fixed pool
  (DEC-25); freeing happens only in batches under a barrier with a full flush,
  so no CPU can walk a recycled table.

**Rationale.** (ii) makes the frequent operation — L1 flushing L2's TLB —
cost one hardware ASID flush instead of a rebuild. The tracking cost is paid
per L1 NPT *write*, and L1 writes its NPT mostly while populating memory for
L2, which already costs a reflected NPF for each page. Sharing matters because
the chunk is bounded (64 MiB today, `crates/paging/src/chunk.rs:48`; 128 MiB
with `nested`, DEC-25): per-CPU copies would
multiply the largest consumer by the core count. This is the same
architecture as KVM's shadow MMU applied to nested TDP (write-protected
guest-table pages, zap on write).

---

## DEC-08 — ASIDs: a static affine map

**Options.**
(a) Per-CPU LRU allocation of hardware ASIDs to (VMCB12, L1-ASID) contexts,
    with a generation scheme.
(b) A global table from L1's ASID values to hardware ASIDs.
(c) **A static affine map**: hardware ASID = L1 ASID + `BASE`, with L0
    advertising to L1 an ASID count that fits.

**Facts.** ASIDs are per logical processor; L1 is only told a count
(CPUID Fn8000_000A_EBX) and may use 1..count−1 ([APM2 §15.5.1 p.525;
§15.25.1 p.570]; anchor D1). Pulzar gives L1 one ASID, identical on every CPU,
so that guest `INVLPGB` broadcasts reach every processor running L1
(`crates/vcpu/src/vcpu.rs:154-163`). The same argument applies to an L2 whose
L1 lets it use `INVLPGB`: the hardware ASID must be the same on every CPU
where L1 used the same ASID number.

**Choice.** (c). Hardware ASIDs are partitioned once at bring-up:
`0` = host, the partition's own ASID for L1, and a contiguous block
`[BASE, BASE + N)` for L2. L0 advertises `N` as L1's ASID count
(`EBX = N`), so every L1 ASID `a ∈ [1, N)` maps to `BASE + a − 1` with no table
and no allocation. Consequences, all exact:
- VMCB12.TLB_CONTROL = 03h/07h → the same encoding on VMCB02 (flushes exactly
  `BASE + a − 1` on this CPU).
- VMCB12.TLB_CONTROL = 01h → 01h on VMCB02 (all ASIDs on this CPU; this also
  covers L1's own ASID, as the architecture requires, anchor gotcha 6).
- L1 `INVLPGA va, ecx=a` → `INVLPGA va, BASE + a − 1` executed by L0 on this
  CPU; `ecx=0` (L1's own host translations) → L0's partition ASID.
- L2 `INVLPGB` (if L1 enabled it and the processor has it) broadcasts with a
  hardware ASID that is the same on every CPU using that L1 ASID — the same
  semantics L1 would get on bare metal.
- Different L2 VMs that L1 gives the same ASID number share a hardware ASID
  exactly as they would on bare metal; L1's own ASID discipline (flush on
  reuse) applies unchanged.

**Rationale.** Zero-cost translation, exact per-processor flush semantics, and
correct broadcast semantics. A partition-level barrier that must reach L2
translations uses `TLB_CONTROL=01h` on each CPU's next entry (rare), because
"every L2 ASID" is a range.

---

## DEC-09 — Clean bits: honor L1's as merge hints, maintain VMCB02's precisely

**Options.** (a) Ignore VMCB12's clean field (always legal,
[APM2 §15.15.1 p.547]) and re-merge every field on every nested entry.
(b) **Honor it as a hint**: skip re-reading/re-validating VMCB12 groups whose
clean bit L1 set, when the slot's cached copy belongs to the same VMCB12 on
this CPU.

**Safety argument for (b).** A dishonest L1 that edits a field and leaves the
clean bit set gets L2 run with the *previous* value of that field, which L0
already validated and merged for the same L1/L2 context. That is precisely
the behavior of real hardware with VMCB caching (undefined for L1, anchor G2,
G17), and it cannot hand L2 anything L0 had not already approved. Groups
whose fields L0 transforms (NP: N_CR3 selects a composed root; IOPM: base
selects the composed map) are re-derived only when the group is dirty or when
L0's own inputs changed (epoch, DEC-07).

**Choice.** (b). Additionally, every field no clean bit covers is always
read and copied: the ones the architecture excludes from caching (RIP, RSP,
RAX, RFLAGS, EVENTINJ, TLB_CONTROL, interrupt shadow; [APM2 §15.15.3 p.549])
and the ones Figure 15-4 simply does not list (the 090h/0B8h enable words,
pause threshold, VGIF/vNMI enables, ERAP byte, SPEC_CTRL, …; A-13) — for
those a set clean bit says nothing, so skipping them would be unsafe. The
exact list is the "uncached / not covered" rows of `state-mapping.md`. VMCB02's own clean field is
maintained exactly like VMCB01's today (`Vcpu::soil`, `vcpu.rs:465`): every
group L0 writes is soiled, and a slot switching to a different VMCB12 starts
from zero.

**Rationale.** A steady-state nested entry for an unchanged VMCB12 copies four
quadwords plus the event fields instead of ~40 fields plus 39 consistency
checks (`hot-path.md` §4).

---

## DEC-10 — MSR and I/O permission maps

**MSRPM.** L0 must intercept, while L2 runs, every MSR it intercepts for L1:
the eight in `INTERCEPTED_MSRS` (`vcpu.rs:87-96`), the APIC registers
(`vlapic::intercepted()`, `crates/hv-core/src/main.rs:645`) and the MTRRs
(`main.rs:651`) — otherwise an L2 that L1 does not intercept would reach the
register L0 virtualizes *for L1* (e.g. L1's own APIC). So VMCB02's map must be
`(VMCB12.MSR_PROT ? MSRPM12 : 0) | L0_MSRS` — with MSR_PROT clear L1
intercepts no MSR at all and its map is not consulted ([APM2 §15.11 p.539]).

`L0_MSRS` is **not** VMCB01's live map. That page changes at run time: when
L1's controller runs under hardware x2AVIC, pulzar hands L1 the x2APIC TPR,
EOI, ICR and SELF_IPI registers by clearing their bits in VMCB01's map
(`crates/vlapic/src/avic/activation.rs:1179,1388` →
`crates/vlapic/src/face/msr.rs:179-185`). VMCB02 never has AVIC, so an L2
running on a map copied from that page would write the *physical* APIC. So
`L0_MSRS` is a canonical 8 KiB map built once at bring-up from the static
sets — `INTERCEPTED_MSRS` (`vcpu.rs:87-96`, incl. VM_HSAVE_PA after phase 0),
`vlapic::intercepted()` and `exits::mtrr::intercepted()` — and never edited
afterwards; it is shared read-only by every slot's composition.
An MSR exit that the composed map produces but L1 does not want is emulated
as L2 would see it (`state-mapping.md` §A); VMLOAD-set MSRs are emulated
against VMCB01's fields, never the physical register, which holds the host
snapshot while an exit is handled.

**Options.** (a) OR the two 8 KiB maps on every nested entry (≈1 024
quadword ORs). (b) Cache the composed map per slot, recomposing only when
VMCB12's MSRPM base changes (IOMSRPM clean bit or address comparison) or when
L1 writes one of the two map pages (write-tracked with the same mechanism as
NPT pages, DEC-07).

**Choice.** (b). The composed map lives in the slot. Composition is done in
place: `slot_map[i] = l1_map[i] | l0_map[i]`.

**IOPM.** L0 intercepts no port today (`io_permissions` is never set, and the
IOIO intercept is never enabled — `main.rs:634-642`, `inject/src/lib.rs:674`).

**Options.** (a) Copy L1's 12 KiB map into the slot. (b) **Point VMCB02 at
L1's map directly** — the partition's NPT is the identity for ordinary RAM
(`npt/src/lib.rs:10-14`), so L1's map *is* at that host-physical address.

**Choice.** (b) when the whole 12 KiB range lies in ordinary guest RAM (not
the chunk, not an interposed or sunk region — checked once per base change
through `Partition::region`), else (a). Pointing directly is also *more*
faithful than a copy: L1 editing its IOPM while L2 runs has the effect it
would have on hardware (A-23). If L0 ever needs its own port intercepts, the
rule becomes the MSRPM rule.

**Rationale.** Removes an 8–12 KiB copy from every nested entry; the MSR union
is mandatory for isolation.

---

## DEC-11 — Event delivery across levels

**Choice** (full rules in `architecture.md` §7):
- **L1's injection into L2** (VMCB12.EVENTINJ, V_IRQ and its priority/vector
  fields) is validated and copied to VMCB02 at nested entry; nRIP is
  propagated for software-interrupt injection (anchor A13, gotcha 21).
- **Events interrupted during L2 delivery** (VMCB02.EXITINTINFO): reflected
  exits copy it verbatim to VMCB12 (B7); L0-handled exits re-inject it into
  VMCB02.EVENTINJ from a small per-slot `L2Pending` record — never through
  L1's `inject::Pending`, which describes L1's own events.
- **L1-level interrupts while L2 runs** (from L0's emulated APIC for L1) are
  evaluated at every L2 entry against a predicate precomputed at nested entry
  from VMCB12.V_INTR_MASKING, L1's `RFLAGS.IF` at `VMRUN`, L1's (virtual)
  GIF, VMCB12's INTR intercept and L1's task priority
  ([APM2 §15.21.1 p.554]; anchor C8). If deliverable and intercepted → emulated
  `#VMEXIT(INTR)`; if deliverable and not intercepted → injected into L2's IDT.
  With V_INTR_MASKING=1 (every L1 of interest) the predicate is static for the
  whole L2 run, so the L2 entry path is one test plus the controller query it
  already performs for L1.
- **V_IRQ multiplexing.** VMCB02's single V_IRQ slot belongs to L1's request
  when VMCB12.V_IRQ=1. L0 only needs its own window when
  VMCB12.V_INTR_MASKING=0 and L2's IF is closed; then L0 takes the slot,
  remembers L1's request in the slot record, and restores it at the VINTR
  exit. VMCB02's V_IRQ is written back to VMCB12 only when it holds L1's
  request (anchor F3).

**Rationale.** Keeps L1's and L2's pending-event bookkeeping in separate
records so neither can corrupt the other; puts the only per-entry cost on a
branch that is statically predictable for the whole run.

---

## DEC-12 — L1's global interrupt flag

**Options.** (a) Intercept L1's STGI/CLGI and keep GIF in software. (b) Use the
hardware Virtual GIF in VMCB01 ([APM2 §15.33.2 p.610]) so L1's STGI/CLGI run
without exits.

**Facts.** Pulzar already enables VGIF and vNMI in VMCB01 when both are
present (`inject/src/lib.rs:678-684`), and today L1's GIF is always 1 because
L1 cannot execute CLGI (it is `#UD`, `crates/exits/src/hidden_svm.rs:14`).
With nested SVM L1 spends time with GIF=0 between an emulated `#VMEXIT` and
its `STGI`. VGIF masks only *virtual* interrupts (V_IRQ, V_NMI) in hardware;
`EVENTINJ` bypasses it ([APM2 §15.20 p.552]; anchor F2, F8).

**Choice.** (b) when the processor has VGIF, (a) otherwise. In both cases:
- `inject::window_open` and the NMI injection path gain the GIF term (they
  currently test only the shadow and `RFLAGS.IF`,
  `inject/src/lib.rs:579-590`).
- The existing V_IRQ+VINTR doorbell becomes the GIF-set notification for free:
  the VINTR intercept fires only when the virtual interrupt would be taken,
  which requires VGIF=1 ([APM2 §15.21.4 p.555; §15.13.5 p.545]).
- With vNMI, a pending L1 NMI is posted as V_NMI and hardware delivers it when
  VGIF becomes 1. Without vNMI, L0 sets the STGI intercept while an NMI is
  owed and L1's GIF is 0.
- The emulated `#VMEXIT` clears VMCB01's V_GIF (anchor B5).

**Rationale.** Zero exits for the most frequent L1 instructions around every
nested round trip (CLGI/STGI pairs), with the architectural gating preserved.

---

## DEC-13 — NMIs across levels

**Choice.** Physical NMIs always exit to L0 (VMCB02 keeps the NMI intercept,
as VMCB01 does, `inject/src/lib.rs:674`; with vNMI the intercept is
mandatory anyway, [APM2 §15.21.10 p.557]). An NMI *for L1* (emulated APIC
delivery) while L2 runs: if VMCB12 intercepts NMI → emulated `#VMEXIT(NMI)`
(L1's NMI is then delivered to L1 when L1's GIF opens and L1 is not
NMI-blocked); otherwise injected into L2 (type NMI) subject to L2's NMI
blocking. VMCB12's vNMI fields are passed through only if vNMI is advertised
(DEC-14).

---

## DEC-14 — What is advertised to L1

**Choice** (the CPUID view L1 sees, gated by the configuration flag, DEC-23):

| Item | Advertised | Why |
|---|---|---|
| Fn8000_0001_ECX[SVM] | yes | the feature itself |
| Fn8000_0001_ECX[SKINIT] | no | not emulated |
| Fn8000_000A_EAX SvmRev | host's value | no reason to differ |
| Fn8000_000A_EBX NASID | `N` from DEC-08 | affine ASID map |
| NP | yes | required by every modern L1; DEC-07 |
| NRIPS | yes | nRIP is available on every L2 exit (hardware provides it in VMCB02) |
| VmcbClean | yes | DEC-09 |
| FlushByAsid | yes, if the host has it | exact under DEC-08; without it L1 sees no FlushByAsid, and a VMCB12 that still uses 03h/07h is executed as 01h (never under-flush) |
| DecodeAssists | yes | hardware fills them in VMCB02; copied on reflect |
| PauseFilter, PauseFilterThreshold | yes, if host has them | copied through |
| VGIF | yes, if host has it | VMCB12's VGIF fields mapped to VMCB02 |
| VMSAVEvirt | yes, if host has it | VMCB02 enables it when VMCB12 does (DEC-15) |
| vNMI | yes, if host has it | fields mapped; intercept rule enforced |
| LbrVirt | no (decided 2026-10-07, task 5.7: kept masked) | swap of LBR MSRs across three levels not designed; DebugCtl/LBR stay shared live state; revisit only if a phase-7 L1 requires it (OQ-7) |
| TscRateMsr | no | TSC composition is offset-only (DEC-19) |
| AVIC, x2AVIC | no | would require shadowing L1's AVIC tables (anchor gotcha 41) |
| SVML (SVM-Lock) | no | VM_CR.LOCK emulated as never set |
| GMET, SSSCheck, ROGPT, PML | no | composed-NPT emulation not designed; optional |
| SpecCtrl | no | SPEC_CTRL passes through VMRUN as live state (DEC-28) |
| IdleHltIntercept | no | VMCB12's IDLE_HLT intercept is masked; L0's HLT intercept would pre-empt it anyway |
| TlbiCtl (INVLPGB control) | yes, if host has it | exact under DEC-08 |
| SEV/SEV-ES/SNP (Fn8000_001F) | no | out of scope; with nested enabled leaf Fn8000_001F reports the SEV family as absent (EAX bits 1–4 and every later SEV-related bit cleared; SME, bit 0, stays as today because it describes L1's own memory encryption) |
| NestedVirtVmcbAddrChk | no | L0 emulates the rAX checks itself |

**When each is advertised.** A feature is advertised from the phase that implements it: NRIPS, VmcbClean, DecodeAssists and FlushByAsid (host permitting) from phase 1 (they describe VMCB fields that phase 1 already validates and phase 2 honors); VMSAVEvirt and TlbiCtl from phase 2; NP from phase 3 (task 3.10); VGIF and vNMI from phase 4 (task 4.4); PauseFilter and PauseFilterThreshold from phase 5 (task 5.3).

**Rationale.** Advertise exactly what is emulated with full fidelity; every
omitted feature is one L1 must be able to live without. Features whose
support depends on the host are forwarded only when present.

---

## DEC-15 — VMLOAD/VMSAVE and STGI/CLGI in each level

**Choice.**
- **L1** (VMCB01): enable hardware VMSAVE/VMLOAD virtualization when present
  (its prerequisites — NP enabled for the guest, the hypervisor in 64-bit
  mode, SEV off — all hold for pulzar, [APM2 §15.33.1 p.610]). L1's
  `VMSAVE`/`VMLOAD` then run without an exit and act on L1-physical
  addresses translated through L0's NPT, so they can only touch memory L1
  owns. Without the feature, they are intercepted and emulated against
  VMCB01's VMLOAD-set fields (DEC-04). STGI/CLGI: DEC-12.
- **L2** (VMCB02): the six SVM instructions are always intercepted by VMCB02
  *unless* the corresponding virtualization is enabled in VMCB02 on L1's
  request — VGIF, or VMSAVE-virt provided its §15.33.1 conditions hold from
  **L1's** point of view (VMCB12.NP_ENABLE = 1 and L1 in 64-bit mode at
  VMRUN); if they do not, the instruction exits and is reflected as
  `#VMEXIT(VMLOAD/VMSAVE)`, as hardware would do to L1 on bare metal. An
  intercepted one is reflected if VMCB12 intercepts it. If VMCB12 does not —
  a configuration the manual leaves undefined (A-14) and that would, on
  hardware, let L2 touch host-physical memory — L0 emulates it the safe way:
  `VMLOAD`/`VMSAVE` as if VMSAVE-virt were enabled (rAX is an L2-physical
  address, translated through the composed tables), `STGI`/`CLGI` against a
  per-slot virtual GIF for L2 (which holds L1's V_IRQ/V_NMI for L2 — through
  hardware VGIF used internally where the host has it, by parking the request
  otherwise; `architecture.md` §4.2), `INVLPGA` as a flush of L2's hardware
  ASID, `SKINIT` → `#UD` (not advertised).
- **Operands outside ordinary RAM** (L1's or L2's VMLOAD/VMSAVE rAX in the
  chunk, a device region, or unbacked space): VMLOAD reads zeros, VMSAVE
  writes are dropped; only misalignment or rAX ≥ 2^PA raise `#GP(0)`.

---

## DEC-16 — Assembly versus Rust

**Choice.** The only assembly is the world switch that exists today
(`switch.rs:145-244`), extended by four instructions (DEC-04). Everything
else — routing, merge, writeback, NPT composition, emulation — is Rust.

**Justification** (`hot-path.md` §5 has the instruction counts):
- *Registers live at the exit.* After `#VMEXIT` only RAX (host value = VMRUN
  operand) and RSP are the host's; the other 14 GPRs hold the guest's. The
  switch already stores exactly those 14 into the register block before any
  Rust runs, and it is written into the loop with everything the guest
  touches declared clobbered, so the compiler spills only live values
  (`switch.rs:47-66`). A second, "nested" assembly stub could not do better
  than that: the routing decision needs the exit code from VMCB02 memory
  anyway, not a register.
- *What calling into Rust forces.* Nothing extra: the exit callback is a
  closure inlined into `Vcpu::run`'s loop (`vcpu.rs:359-421`,
  `exits/lib.rs:195-198`); the routing function is `#[inline]` into it.
- *Where assembly could win.* Only in copying VMCB fields, and it cannot: the
  image is built without SSE (`switch.rs:28-35`), so there are no wide
  registers to use; `rep movsq` has a start-up cost of tens of cycles that
  exceeds the 8–16 quadword runs involved, and the field set is not
  contiguous (the VMLOAD-set fields sit between the ones that must be
  copied). Straight-line Rust `u64` moves compile to the same `mov`s.

---

## DEC-17 — What happens to configurations L0 cannot run

**Choice.**
- At nested entry, anything L0 does not support in a VMCB12 that is otherwise
  architecturally valid is handled by *masking* the unsupported enable bit
  when the architecture calls such bits "ignored" or leaves them undefined
  (anchor gotcha 40, A-22), and by an emulated `VMEXIT_INVALID` when
  masking would change L2's behavior in a way L1 would observe (e.g.
  VMCB12.SEV enable on a VMCB12 that also expects encrypted state).
  `VMEXIT_INVALID` is always architecturally legal to receive for a VMRUN,
  and every real L1 reports it as a failed VM start rather than crashing.
- Mid-run, an L2 exit L0 cannot classify is handled like an unhandled exit
  today (`exits/lib.rs:350-353`): the vCPU stops with a diagnostic. It is
  never silently resumed.
- A hardware `VMEXIT_INVALID` on VMCB02 is L0's bug, never L1's (anchor
  B10): it is logged with the `invalid::check` verdict on VMCB02 and the vCPU
  stops.

---

## DEC-18 — Interposed device regions reached from L2

pulzar interposes on devices by trapping their regions in the partition's NPT
(`npt/src/lib.rs:103-125`, NVMe/Ethernet drivers). If L1 maps such a region
into L2 (Hyper-V's root partition does exactly this with passed-through
devices), the composition leaves the composed entry absent (DEC-07), the L2
access faults to L0, and L0 performs the access against the device model,
exactly as it does for L1 today (`crates/exits/src/nested.rs:21-40` →
`Partition::dispatch`), but decoding L2's instruction through L2's own paging
and the composed memory view (`modules.md`: `memory::Composed`).

**Rationale.** The spoofing drivers must keep answering when the OS becomes
L2 under Hyper-V; otherwise enabling VBS would silently turn them off.

---

## DEC-19 — Timestamp counter

**Choice.** VMCB02.TSC_OFFSET = VMCB01.TSC_OFFSET + VMCB12.TSC_OFFSET
(wrapping). No TSC ratio is advertised (DEC-14), so there is no multiplicative
term (anchor gotcha 26). L2's intercepted reads of `IA32_TSC`/`TSC_ADJUST`
(intercepted by L0 for L1, `vcpu.rs:87-96`) that L1 does not intercept are
answered with the composed offset. VMCB02's TSC_OFFSET is recomputed whenever
L0 changes VMCB01's (`Vcpu::set_tsc_offset`, `vcpu.rs:544`).

---

## DEC-20 — HLT in L2 when L1 does not intercept it

L0 always intercepts HLT (`inject/src/lib.rs:674`). If VMCB12 intercepts HLT,
the exit is reflected. Otherwise L2 must appear halted from L1's point of view
while L1's vCPU is "running L2". L0 parks the physical CPU exactly as for an
L1 HLT (`Exits::halted`, `exits/lib.rs:568-581`) with a wake predicate that is
the union of "something deliverable to L2" (L1's V_IRQ request, an L2-pending
event, an L2 NMI) and "something that must exit to L1" (the L1-level interrupt
predicate of DEC-11, INIT/startup).

---

## DEC-21 — VMMCALL and pulzar's own hypercalls from L2

pulzar's hypercall interface is VMMCALL with a selector
(`crates/exits/src/hypercall.rs`), and the portal notifications are VMMCALLs
too. From L2:
- VMCB12 intercepts VMMCALL → always reflected, pulzar selector or not
  (Hyper-V's hypercall ABI is VMMCALL on AMD, so this is the common case, and
  L1's intercept is enforced without exception);
- VMCB12 does not intercept it → pulzar's own selectors and portal
  notifications are served by L0 (L1 relinquished the instruction, and pulzar's
  interface takes precedence over `#UD` exactly as it does for L1 today); any
  other VMMCALL → `#UD` in L2 (anchor gotcha 27).
This is the final rule (OQ-4 decided 2026-09-30): no doorbell page is built,
because every supported hypervisor launches after the portal has handed over,
so portal notifications always come from L1; DEC-31 enforces that.

---

## DEC-22 — Snapshot semantics for VMCB12

The architecture reads VMCB12's control fields at `VMRUN` and does not observe
later writes (anchor A7; A-23). L0 reads each field once at nested entry into
the slot and never re-reads VMCB12 while L2 runs, except the IOPM when it is
pointed at directly (DEC-10), which mirrors hardware.

---

## DEC-23 — Configuration

A compile-time `NESTED` constant in `crates/config` — the crate already holds
compiled-in configuration (`serial_seed()`, `config/src/lib.rs`) — default
**off** until phase 7 closes its validation matrix, then **on** (the `nested`
feature becomes a default feature; OQ-2 decided 2026-09-30). When off, L1 sees exactly
today's machine: the "SVM disabled by firmware" personality (CPUID reports
SVM, VM_CR reports SVMDIS+LOCK, `EFER.SVME` reads 0, the SVM instructions
`#UD`, `hidden_svm.rs`), and the world switch passes VMCB01 as both operands —
the non-nested path is bit-for-bit today's behavior plus four instructions.
A runtime switch is not proposed: nothing in pulzar reads configuration at
runtime, and the per-CPU nested allocations (DEC-25) are decided at
bring-up. The constant is `cfg!(feature = "nested")`, so test builds select
it with a cargo feature instead of a source edit; the other test-only switches
(`measure-exits`, `nested-test`, `tiny-pool`, `fallbacks`, `software-apic`)
are features of the same kind (`modules.md` §13).

---

## DEC-24 — Relationship to pulzar's "no visible hypervisor" policy

pulzar presents SVM as disabled by firmware so L1 "does not discover the
hypervisor underneath it" (`exits/src/lib.rs:9-10`; `msr.rs` doc `:45-60`).
With nested enabled L1 instead sees SVM enabled with a feature set that is a
subset of the host's (DEC-14) — what an ordinary AMD machine with SVM enabled
in firmware shows — so the switch does not reveal a hypervisor by itself. Two
observable differences remain and are accepted: leaf Fn8000_000A reports
fewer features and fewer ASIDs than the CPU model's datasheet value, and the
timing of nested round trips. Stealth against either is a non-goal.

---

## DEC-25 — Memory

The chunk is a compile-time constant (`paging/src/chunk.rs:48`, shared by
`hv-loader` and `hv-core`, which one workspace build produces together). It is
**128 MiB whenever the `nested` feature is compiled in** and stays 64 MiB
otherwise (OQ-1, decided 2026-09-30; implemented in phase 3 task 3.0). The heap
keeps its 8 MiB, fixed at bring-up (`crates/hv-core/src/heap.rs:57`). Nested
state is allocated from frames, never the heap:
- per CPU: 4 slots × (VMCB 4 KiB + composed MSRPM 8 KiB + optional IOPM
  copy 12 KiB);
- one shared **nested pool** for composed tables and tracking metadata,
  **32 MiB (8 192 frames)**, with per-CPU reserve lists (≥ 4 frames each, the
  most a single fill can consume) so a fault always makes progress; pool
  exhaustion triggers reclamation (DEC-07) rather than failure;
- a **tracking budget** of 2 048 L0 table frames (8 MiB) for the splits that
  write-protecting L1 table pages causes (`nested-npt.md` §6.2);
- `L0_MSRS`, one 8 KiB canonical map (DEC-10).
Worst case at 64 CPUs: 6 MiB of slots + 32 + 8 MiB ≈ 46 MiB of the extra
64 MiB, leaving the partition NPT, VMCB01s and today's users their current
room.

---

## DEC-26 — Unsupported L1 paging modes for the composed walk

L1's NPT format follows L1's paging mode at `VMRUN` (anchor E2). The composed
walker handles 4-level long mode, PAE and legacy 2-level formats by reusing
`crates/memory/src/walk/` (`long.rs`, `pae.rs`, `legacy.rs`) with a
nested-access policy (all accesses are user accesses, A/D set per E4).
5-level NPT (L1 CR4.LA57=1) is walked as well, but the composed tables are
walked by hardware in L0's own 4-level mode, so an L2-physical address at or
above 2⁴⁸ cannot be composed; such a fault is handled as an L0-unmappable
address (the same limitation pulzar's own NPT has for L1 today). Logged as
R-9.

---

## DEC-27 — Resolving the manual's silent points that affect L1

| Ambiguity (anchor README) | Decision | Verified by |
|---|---|---|
| A-01 VM_HSAVE_PA = 0 | `VMRUN` `#GP(0)` when L1's virtual `VM_HSAVE_PA` is 0 | hardware probe P-1 (`testing-and-benchmarks.md`) |
| A-02 non-zero SBZ VMCB12 fields | ignore (mask) | — |
| A-03 VMCB12 after VMEXIT_INVALID | write EXITCODE only | probe P-2 |
| A-04 EVENTINJ.V after injection | mirror what the host processor does, measured by probe P-3 at bring-up; default: clear V on the emulated exit if the event was delivered | probe P-3 |
| A-11 G_PAT writeback | write back VMCB02.G_PAT | probe P-4 |
| A-12 host CR2/DR6 after #VMEXIT | L1 sees L2's values | — (list is a lower bound) |
| A-14 L2 SVM instructions not intercepted by L1 | DEC-15 | — |
| A-16 masked INTR and intercept | no exit while masked | — |
| A-18 non-intercepted L2 shutdown | L1 vCPU shutdown (existing `inject` shutdown path) | — |
| A-19 EVENTINJ vs pending interrupt at VMRUN | L1-level interrupt exits first; the event is reported in VMCB12.EXITINTINFO and counts as having entered delivery, so VMCB12.EVENTINJ.V follows the A-04 rule | probe P-3 case p3c (the host CPU's order decides; the emulation follows it) |
| INTR intercept during a guest interrupt shadow (not stated by the anchor) | exit to L1 regardless of L2's shadow; injection into L2 waits (`architecture.md` §7.3) | probe P-3 case p3e |
| A-26 reserved TLB_CONTROL | treat as 01h (flush all) — never under-flush | — |
| A-32 guest INVLPGB scope | hardware behavior with DEC-08; probe P-5 | probe P-5 |

---

## DEC-28 — SPEC_CTRL across levels

**Facts.** With the host's SpecCtrl feature, hardware keeps a guest SPEC_CTRL
in the save area (2E0h) and the effective value while a guest runs is the OR
of the host's and the guest's registers ([APM2 §15.37.1 p.646]). Under nesting
the "host" hardware ORs in is L0's, not L1's.

**Options.**
(a) Advertise SpecCtrl to L1 and map VMCB12.SPEC_CTRL to VMCB02 — wrong on its
    own: L1's own SPEC_CTRL bits (e.g. SSBD/STIBP it set for its protection)
    would stop applying while L2 runs.
(b) Advertise it and *fold*: VMCB02 = L1's ∪ L2's value, with L2's SPEC_CTRL
    accesses intercepted while L1's value is non-zero so L2 cannot read L1's
    bits back (`state-mapping.md` SA93/MS9 describe this fully). Correct; adds
    exits for L2's SPEC_CTRL accesses whenever L1 runs with a non-zero value.
(c) **Do not advertise it.** L1 then switches SPEC_CTRL itself around VMRUN
    (the pre-feature technique): the register is live state that passes
    through VMRUN unchanged, like the VMLOAD set. VMCB02.SPEC_CTRL ←
    VMCB01.SPEC_CTRL at nested entry; VMCB01.SPEC_CTRL ← VMCB02.SPEC_CTRL on
    the emulated exit. Costs L1 two native WRMSRs per round trip, no exits.

**Choice.** (c). It is exact, needs no interception and no slot state, and
its cost is inside L1. Phase 6 measures (b) against (c) on the reference
machine and switches only if (b) wins measurably for the target L1s.

---

## DEC-29 — FRED

VMCB12 FRED save fields (8C0h–8FFh) and EXITINTDATA/EVENTINJDATA (170h/178h)
have no chapter text in Vol. 2 (A-15) and FRED state is not mapped by this
plan. A VMCB12 whose CR4.FRED = 1 is refused with `VMEXIT_INVALID` (DEC-17:
masking would change L2's behavior observably); the FRED fields and the two
DATA fields are otherwise masked. Only relevant on hosts with FRED;
revisited when pulzar supports FRED for L1 itself.

---

## DEC-30 — Return-address predictor isolation between L1 and L2

With ERAPS, hardware keeps host-mode and guest-mode return-address
predictions apart ([APM2 §3.2.9 p.71]). Under nesting L1 and L2 both run in
guest mode, so without help L2 could consume L1's predictions and vice versa
— isolation L1 has on bare metal. **Choice**: when the host has ERAPS, the
first entry of each level after a level change sets CLEAR_RAP in that block's
ERAP control (plus whenever VMCB12 asks for it); ALLOW_LARGER_RAP stays masked.
Cost: one predictor clear per level change. On hosts without ERAPS nothing is
added: L1 hypervisors already fill the return stack buffer after their own
`#VMEXIT`, and they do so in L1 code that runs unchanged here.

---

## DEC-31 — Nested `VMRUN` only after the portal has handed over

**Fact (user decision, 2026-09-30).** Every supported L1 hypervisor —
Hyper-V included — launches after the operating system has called
ExitBootServices, i.e. after pulzar's portal has reported `Handed`
(`exits/src/firmware.rs`, stages Portal → LoaderHandled → Handed → Gone).

**Choice.** The emulated `VMRUN` checks, after its `#UD`/`#GP` faults and
before reading VMCB12, that the boot processor's firmware stage has reached
`Handed` (processors without a portal — every AP — pass trivially, since they
only exist after `Handed`). Before that, `VMRUN` completes with
`VMEXIT_INVALID` (NE-26). Cost: one flag test on the cold VMRUN path.

**Rationale.** It turns the assumption R-2 rests on into an enforced
invariant: a hypervisor launched before ExitBootServices would run the OS as L2,
where the portal's notification `VMMCALL` could be intercepted by L1 and
pulzar would never learn that boot services ended. Refusing the early
`VMRUN` makes that failure a clean "the hypervisor could not start" in L1
instead. No doorbell page is needed (OQ-4).

