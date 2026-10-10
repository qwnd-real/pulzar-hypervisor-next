# Nested page tables for L2

How L2's guest-physical addresses reach host-physical memory when L1 runs L2
with nested paging (VMCB12.NP_ENABLE = 1). Decision summary in DEC-07; this
file is the complete specification. Hardware facts cite the anchor
(`hardware-anchor/12-nested-paging.md`, `11-tlb-asid-cleanbits.md`,
`15-implications-for-nested.md` group (e)).

Contents:
1. The problem and the invariant
2. Inputs: L1's NPT and L0's map for L1
3. Composed roots: identity, lifetime, sharing
4. The composition rule for one leaf
5. Filling on demand (the L2 NPF path)
6. Coherence with L1's tables (tracking tiers, protocol, races)
7. Classifying nested page faults
8. Memory: pools, budgets, reclamation
9. TLB and ASIDs
10. VMCB12.NP_ENABLE = 0
11. What the existing `npt` crate gives and what is added
12. Cost model

---

## 1. The problem and the invariant

Hardware walks exactly two levels: L2's own page tables (gCR3) and one nested
table (N_CR3) ([APM2 §15.25.1 pp.568–570]; anchor E1). L1's NPT maps
L2-physical → L1-physical; pulzar's NPT for L1 (the partition's, `crates/npt`)
maps L1-physical → host-physical. L0 therefore builds **composed tables**
mapping L2-physical → host-physical, and VMCB02.N_CR3 points at one of them.

**Invariant I-3** (`architecture.md` §1). For every present composed leaf
covering L2-physical range `[g, g + s)`:
1. L1's NPT, walked now or at some instant since L1's last TLB flush point on
   a CPU using it, maps `[g, g + s)` to an L1-physical range `[p, p + s)` with
   permissions ⊇ the composed leaf's;
2. L0's NPT maps `[p, p + s)` to `[h, h + s)` uniformly with permissions ⊇
   the composed leaf's, **now** (L0-side staleness is never tolerated);
3. the composed leaf maps `[g, g + s)` to `[h, h + s)`;
4. `s` ≤ both levels' page at that address.

Clause 1's "or at some instant since the last flush point" is exactly the
latitude real hardware has: a TLB may keep a translation derived from an NPT
entry that has since been demoted or remapped until the VMM flushes
([APM2 §5.5.3 p.161; §15.16.1 p.550]; anchor D5). Clause 2 has no such
latitude: it is what keeps L2 inside L1's memory.

---

## 2. Inputs

### 2.1 L1's NPT

Format fixed by L1's paging mode at the `VMRUN` that installs the root
(anchor E2, [APM2 §15.25.3–15.25.4 p.571]): legacy 2-level (4 KiB, 4 MiB with
PSE), PAE 3-level (4 KiB, 2 MiB), long 4-level (4 KiB, 2 MiB, 1 GiB), long
5-level (LA57). Access semantics at the nested level (anchor E4,
[APM2 §15.25.5–15.25.6 pp.572–573]):
- every access is a **user** access; the U/S bit must be 1 at every level;
- walks of L2's own page tables are **writes** at the nested level (A and D
  set on the L1 leaf) unless ROGPT (not advertised);
- final accesses have their own type (read / write / execute);
- NX is honored only if L1's EFER.NXE = 1; L1's CR0.WP is ignored;
- reserved bits by L1's physical-address width → RSV fault;
- hardware sets A on every entry used and D on the leaf for writes.

The walker reuses `crates/memory/src/walk/` (`long.rs`, `pae.rs`,
`legacy.rs`) with a *nested access policy* (user, write-for-walks, NX per
NXE) and reads table pages **through L0's view of L1 memory**
(`memory::Physical`), so a table page L1 placed in memory it cannot really
read (the chunk's zero frame, a device) reads the way L1 would see it (zeros →
not present) and can never make L0 read hypervisor memory.

### 2.2 L0's map for L1

pulzar's NPT answers, for an L1-physical address, the largest run with one
answer (`crates/npt/src/lib.rs:16-24`, `map`):

| Answer | Composed consequence |
|---|---|
| RAM (identity, RWX, WB) | leaf may map `h = p`, full L1 permissions |
| Shadow — the chunk (hypervisor memory, shown as the shared zero frame, R+X, never W; `lib.rs:74-85`, `tree/entry.rs:139-166`) | 4 KiB leaves to the zero frame, R+X only; writes fault to L0 (§7) |
| Exposed — portal pages (up to 4, RX or RO while the portal lives) | 4 KiB leaves with the exposure's permissions minus W |
| Interposed / protected (`lib.rs:103-125`) | no leaf; every access faults to L0 and is performed against the device model (DEC-18) |
| Sunk page, given (`lib.rs:127-150`) | 4 KiB leaf to the sink frame, per its current description; withheld → no leaf |
| Nothing (no memory, above the physical-address width) | no leaf; handled like the same access by L1 (§7.3) |
| **Write-tracked** (new, §6) | readable 4 KiB leaf, write denied |

L0's answer is consulted **at fill time** and every composed leaf remembers
nothing about it: any L0 change that removes permission or remaps is a
`Change::Tightened` (`lib.rs:163-172`), and every one of those zaps every
composed root inside the same barrier (§6.6).

---

## 3. Composed roots

A **root** is one composed 4-level table (the format hardware walks in L0's
host mode). Its identity ("role") is the tuple of everything the composition
depends on:

```
RootKey {
    l1_ncr3:   PhysAddr,     // VMCB12.N_CR3 (L1-physical)
    format:    NptFormat,    // Legacy2 | Pae3 | Long4 | Long5, from L1 CR0/CR4/EFER at VMRUN
    nxe:       bool,         // L1 EFER.NXE at VMRUN
    l1_pat:    u64,          // L1's PAT (VMCB01.G_PAT) — decides leaf memory types (§4.4)
}
```

- Roots are **shared by all CPUs** of the partition and reference-counted by
  the slots that point at them (`Slot::npt`, `architecture.md` §2).
- A table of live roots (`Composer::roots`, fixed capacity, default 32) is
  searched at nested entry by key; the slot caches the `RootRef`, so the
  search runs only when the NP clean bit is clear or the slot is new.
- Unreferenced roots stay warm on an LRU list (default 16) so an L1 that
  switches between L2 VMs keeps their composed tables.
- A root's page comes from the nested pool (§8).

---

## 4. The composition rule for one leaf

Given an L2-physical address `g` and an access type `a` (read / write /
execute / walk-write, from the NPF's EXITINFO1 and bit 33):

1. **Walk L1's NPT** for `g` with the nested policy. Result: either an L1
   fault (→ reflect, §7) or `L1Leaf { base_p, size_1, perms_1, pat_bits_1,
   chain }` where `chain` lists the L1 table pages visited (for tracking, §6)
   and A/D have been set as the hardware would (§4.3).
2. **Consult L0's map** at `p = base_p + (g − base_g)`: run `[r0, r1)`, answer
   `k` (§2.2).
3. **Pick the size** `s` = the largest of {1 GiB (if the host has 1 GiB
   pages), 2 MiB, 4 KiB} such that the `s`-aligned block containing `g`
   lies inside L1's leaf, inside L0's run, and contains no write-tracked page
   unless the leaf will be read-only anyway. (E3: the TLB entry size is the
   smaller of the two levels, so this is architecturally invisible,
   [APM2 §15.25.9 p.576].)
4. **Permissions** (composed U/S = 1, P = 1):
   - R = 1;
   - W = perms_1.W ∧ k.W ∧ ¬tracked(p) ∧ (D₁ = 1 ∨ `a` is a write) — a
     leaf installed for a read of a clean L1 page is read-only, so the first
     write faults and sets L1's D (§4.3);
   - X = perms_1.X (NX honored per `nxe`) ∧ k.X.
5. **Address** `h = map_0(p)` (identity for RAM, the zero/sink frame
   otherwise).
6. **Memory type** (§4.4).
7. Install (§5).

### 4.3 Accessed and dirty bits in L1's NPT

L1 may read them (working-set estimation, dirty logging for its own
migration). L0 sets them as hardware would (anchor E4):
- A on every L1 entry of the chain when a leaf is composed from it;
- D on the L1 leaf when a composed writable leaf is installed, and for
  walk-writes.
Updates are `lock cmpxchg` on the L1 entry through the direct map; if the
entry changed since it was read, the walk restarts. These are L0's own
writes, so they do not trap even on write-tracked pages, and they cannot
invalidate the entry being composed. When L1 later clears A or D (a trapped
write on a tracked page, or seen at resync on an unsynced one), the derived
composed entries are zapped, and the next access sets the bit again —
exactly the observable behavior of hardware.

### 4.4 Memory types

The architecturally expected type for an L2 access is L2's gPAT type
(VMCB12.G_PAT) combined with L1's nested type (the L1 leaf's PAT/PCD/PWT
indexed through **L1's** PAT), then combined with L0's level (anchor E7,
[APM2 §15.25.8 pp.574–575]). L0's level is WB everywhere for RAM
(`npt/src/lib.rs:150-160`, the identity element). So the composed leaf is
given L1's nested type, encoded with the host PAT (`paging::cpu::PAT_POLICY`)
index for that type, and VMCB02.G_PAT = VMCB12.G_PAT. The result equals the
two-level combination L1 expects. Since `l1_pat` is part of the root key, an
L1 PAT change produces a different root rather than stale types.

The partition tree encodes no memory-type bits today (every entry is
write-back, `crates/npt/src/tree/entry.rs:74-85`), so `Entry::Leaf` gains a
memory-type field encoded as PAT/PCD/PWT (bit 12 for large leaves, bit 7 for
4 KiB leaves). The partition's own leaves keep index 0 (WB) and encode
identically to today.

---

## 5. Filling on demand

Entry: L2 exit `NPF` (0x400), routed to `nested::npf` (`exit-routing.md`).

1. Decode EXITINFO1 (existing `svm::exit::NestedPageFault`) and EXITINFO2
   (`g`). Access type from RW/ID bits; bit 33 set → walk-write.
2. **Spurious check**: read the composed entry for `g` in the slot's root; if
   it now permits the access (another CPU filled it), resume.
3. Compose (§4). L1 fault → §7.1. L0-owned outcome (device, chunk write,
   nothing) → §7.3.
4. **Install** with the table primitives of `npt::tree` (atomic entries,
   tables installed by compare-exchange, the loser follows the winner's
   table — `npt/src/lib.rs:27-38`): allocate intermediate composed tables
   from this CPU's reserve (§8), each tagged in the shadow metadata with the
   L1 table page it shadows (or "split of L1 leaf") and registered with the
   tracker (§6.1) — *before* it becomes reachable.
5. **Generation check** (§6.4) and resume.

No lock is taken on this path unless a new composed table is created (the
tracker registration takes the tracker lock, §6.1).

---

## 6. Coherence with L1's tables

L1 edits its NPT with ordinary stores; nothing exits unless L0 arranges it.

### 6.1 Shadow metadata and the tracker

- **Shadow metadata**: one record per composed table page, in an array
  indexed by pool frame (§8): `{ root, level, source: Table(l1_page) |
  Split(l1_leaf_entry_addr) }`.
- **Tracker**: fixed-capacity open-addressing hash table (pool frames) keyed
  by L1-physical page, one entry per L1 page any composed table shadows:
  `{ page, tier, generation: AtomicU32, writes: u16, shadows: [ShadowRef; 4]
  + overflow }`. MSRPM pages of cached slots are tracked the same way with no
  shadows (their consumers compare `generation`, DEC-10).
- Guarded by one `spin::Mutex` per partition; taken only when a composed
  table is created or freed, on a trapped L1 write, and during resync/reclaim
  — never for leaf fills under existing tables.

### 6.2 Tiers

Every tracked L1 page is in one tier:

| Tier | L0 NPT for L1 | Coherence | Used for |
|---|---|---|---|
| **Tracked** | write-protected 4 KiB (split around it) | exact: writes trap, are performed by L0, derived composed entries zapped | all upper-level L1 table pages; leaf-level pages while the tracking budget lasts; MSRPM pages |
| **Pending** | write-protect requested; not yet globally effective (no barrier yet) | as Unsynced until the next batch barrier, then resynced and promoted to Tracked | newly shadowed pages |
| **Unsynced** (phase 6) | untouched | composed entries derived from it are revalidated against L1 memory at every L1 flush point of a slot using the root | leaf-level pages over the tracking budget, and write-flooded pages |

Before phase 6 there is no Unsynced tier: a page that cannot be Tracked puts
its **root into flush-on-flush mode**, where every L1 flush point for a slot
using the root zaps the whole root (pure TLB semantics — architecturally
sufficient, DEC-07 option (i)).

The tracking budget exists because protecting one 4 KiB page inside pulzar's
1 GiB identity mapping splits it (`Npt::protect` splits,
`npt/src/lib.rs:117-125`), costing up to one L0 table page per distinct 2 MiB
region holding a tracked page. Default budget: 2 048 L0 table frames (8 MiB, DEC-25),
accounted separately from the nested pool (§8).

### 6.3 Batched write protection (Pending → Tracked)

Removing write permission from L0's NPT is a tightening: another CPU running
L1 may still hold a writable translation of the page until it flushes. The
existing barrier (`npt/src/coherence.rs:28-57`) is what makes it effective,
and it costs an IPI round to every CPU inside the guest. So protection is
batched:
1. When a composed table starts shadowing an L1 page, the page is protected
   in L0's NPT immediately (effective at once for this CPU's next L1 entry, at
   once for any CPU entering L1 afterwards) and enters **Pending**; composed
   entries are installed from it without waiting.
2. A global `pending` counter is incremented.
3. **Batch barrier**: before any L1 flush point completes on any CPU (§6.5),
   and whenever `pending` exceeds 64, the CPU runs one partition barrier
   (which flushes every CPU's translations on its next entry), then
   **resyncs** each Pending page — compares every present composed entry
   derived from it against the current L1 entry and zaps mismatches — and
   promotes it to Tracked.
4. After the barrier no stale writable translation of a promoted page exists
   anywhere, so every later write traps; a write that slipped through before
   the barrier is caught by the resync, which happens before any flush point
   L1 could rely on completes.

### 6.4 Trapped writes and the generation protocol

A write by L1 to a Tracked page is an NPF on VMCB01 whose L0 answer is
"write-tracked" (new `npt::Outcome::Tracked`). `exits::npf` (today's
`crates/exits/src/nested.rs`) hands it to `nested::track::write`:
1. Emulate the instruction against L1 memory (the `emulate` crate's
   decode-and-perform path used for interposed regions today,
   `exits/src/nested.rs:52-66`, with the tracked page as a "device" whose
   accesses are performed on the real page), including `LOCK`-prefixed RMW,
   `XCHG`, `CMPXCHG`/`CMPXCHG16B` atomically on the real page (L1 updates
   NPT entries with atomic operations), and step L1 past it.
2. Under the tracker lock: `generation += 1` (release), then zap each
   shadow's entries at every index the write overlapped (`entry := 0`).
   Child composed tables orphaned by a zap go to the retire list (§8.3).
3. `writes += 1`; if a page takes more than 32 writes without a composed
   fill from it in between, it is write-flooded: it moves to Unsynced
   (phase 6) or its root to flush-on-flush mode, its protection is lifted
   (a loosening: no barrier), and its derived entries are zapped.

**Race with concurrent fills.** A fill on CPU A reads an L1 entry, composes,
and installs; a trapped write on CPU B changes the L1 entry and zaps. To
exclude A installing an entry derived from the old value after B's zap:
```
fill (A):  g0 = gen(page).load(Acquire)
           read L1 entry; compose
           cmpxchg(composed_entry, 0 → new)
           fence(SeqCst)
           if gen(page).load(Acquire) != g0 { cmpxchg(composed_entry, new → 0); retry }
write (B): perform the L1 write
           gen(page).fetch_add(1, Release); fence(SeqCst)
           zap composed_entry
```
If A's re-check precedes B's increment, then A's install precedes B's zap,
which removes it; otherwise A sees the new generation and undoes. The same
protocol covers every page in `chain` (A records the generations of all of
them).

### 6.5 L1 flush points

An L1 flush point is where L1 is architecturally entitled to see the effects
of its NPT edits:
- an emulated `VMRUN` with VMCB12.TLB_CONTROL ≠ 00h;
- an emulated `VMRUN` whose VMCB12.ASID differs from the last ASID this slot
  entered with (L1s such as KVM "flush" by moving to a new ASID);
- an L1 `INVLPGA` (it cannot name a GPA, but L1 may use it as its only
  flush for a shadow-paged L2 — relevant only for NP=0, where there is no
  composed root; with NP=1 it is ASID-local and treated as a flush point for
  simplicity).

At a flush point, for the slot's root: (1) if `pending > 0` → batch barrier
+ resync (§6.3); (2) phase 6: resync the root's Unsynced pages; (3) if the
root is in flush-on-flush mode → zap it; (4) apply the hardware TLB_CONTROL
(DEC-08). Steps (1)–(3) are nothing at all in the steady state of a
well-behaved L1 whose tables are all Tracked: **an L1 TLB flush then costs one
hardware ASID flush**, which is the point of the design.

### 6.6 L0-side changes

Any `Change::Tightened` of the partition's NPT (portal retirement, device
interposition, sink withdrawal, and — new — write-protecting pages is
*not* one of them because it is batched above) is discharged by
`Npt::barrier` as today; the composer registers a hook that, inside the
barrier, zaps every root and bumps the composer epoch. Every slot compares
its epoch at the next L2 entry; the VMCB12 host pointer and IOPM direct
pointer (which depend on L0's map) are re-resolved at the next nested entry.
The barrier's per-CPU flush is `TLB_CONTROL=01h` on the next entry (L2 ASIDs
are a range, DEC-08).

### 6.7 Correctness argument (sketch)

- Clause 2 of I-3: composed leaves are derived from L0's current answer; L0
  only ever tightens under a barrier, and every barrier zaps all roots and
  flushes all ASIDs on every CPU before any CPU re-enters.
- Clause 1 for Tracked pages: every change to the L1 entry either traps (and
  zaps before L1 continues past the write) or races a fill and is excluded by
  §6.4. So at any time the composed entry reflects the current L1 entry.
- Clause 1 for Pending/Unsynced pages and flush-on-flush roots: composed
  entries may reflect an older L1 entry, but every flush point resyncs or zaps
  before completing, so staleness never survives a flush point — the same
  latitude hardware TLBs have.
- Upgrades without flush (L1 fills a not-present entry or adds permission):
  the composed entry is absent or weaker, the L2 access faults, and §5 re-walks
  L1's current table (anchor D5).

---

## 7. Classifying nested page faults

### 7.1 Faults that belong to L1 (reflect)

The walk in §4 step 1 fails: L1 entry not present, reserved bit set, U/S = 0,
W = 0 for a write or walk-write, NX for a fetch. L0 synthesizes
`#VMEXIT(NPF)` to L1 (anchor E5, [APM2 §15.25.6 pp.572–573]):
- EXITINFO2 = `g` (L2-physical);
- EXITINFO1 bit 0 P = the failing L1 entry was present (permission/RSV
  fault); bit 1 RW = write or walk-write; bit 2 US = 1; bit 3 RSV = reserved
  bit; bit 4 ID = instruction fetch; bits 32/33 = hardware's bits from
  VMCB02 (the phase — final translation vs L2 page-table walk — is a property
  of L2's access and is identical at L1's level); bit 37 (SSS) = 0; all other
  bits 0;
- decode assist bytes and count copied from VMCB02 (hardware provides them
  only for data faults, gotcha 43); nRIP = 0;
- EXITINTINFO per §6.1 of `architecture.md`.

### 7.2 Faults that belong to L0 and are fixed (resume)

L1 permits the access and: the composed entry is absent (first touch, or
zapped), or read-only because L1's D was clear (§4 step 4), or the root was
zapped. Fill (§5) and resume. This is the common L2 warm-up fault.

### 7.3 Faults that belong to L0 and are served

L1 permits the access but L0's answer for `p` is not plain RAM:
- **Interposed device**: perform the access against the device on L2's
  behalf — decode L2's instruction through L2's paging and the composed
  memory view (`memory::Composed`, `modules.md`), call
  `Partition::dispatch` exactly as the L1 path does
  (`exits/src/nested.rs:52-66`), step L2 (DEC-18);
- **Chunk write** (zero frame): step L2 over the instruction, discarding the
  write, as for L1 (`exits/src/nested.rs` `step_over`). A *walk* write there
  (hardware setting A/D in an L2 page table that lives in hypervisor memory)
  cannot occur: the zero frame's entries are not present, so L2's walk faults
  with its own `#PF` before any write. The arm (`raise_in_l2`, as
  `walk_refused` does for L1) is kept as a defensive path and covered by a
  unit test only;
- **Nothing**: the same answer L1 gets for that address today
  (`unaddressable`, `exits/src/nested.rs:30-33`).
- **Write-tracked L1 page written by L2** (L1 mapped one of its own NPT or
  MSRPM pages into L2 writable — legal, unusual): the composed leaf is
  read-only because of the tracking, so the write faults to L0. Phase 3:
  **untrack** the page (a loosening: no barrier), zap its shadows, put every
  root that shadows it into flush-on-flush mode (§6.2), install a writable
  composed leaf and resume — L2's write then proceeds natively, and coherence
  for that page falls back to flush-point semantics. Phase 5 may instead
  emulate the L2 instruction through the tracked-write path (§6.4) using the
  composed view (DEC-18), keeping the page tracked; chosen only if phase-7 runs
  show L1s doing this.

### 7.4 Ordering

Hardware raises the NPF on the composed table at the architecturally ordered
step of L2's access (walk-entry NPF, then guest `#PF`, then final NPF; anchor
E6). Classification only decides *who* owns that step; it never reorders
steps, because a composed entry can only be weaker than L1's (I-3), so the
first composed failure is at or before the first L1 failure, and when L1
permits the step L0 fixes it and the access retries from that step.

---

## 8. Memory

### 8.1 Pools

| Pool | Holds | Default size | Source |
|---|---|---|---|
| Nested pool | composed tables, shadow metadata array, tracker table, root table | 32 MiB (8 192 frames); the chunk is 128 MiB whenever `nested` is compiled in (DEC-25, OQ-1 decided) | one contiguous run from the chunk at bring-up |
| Tracking budget | L0 NPT split tables created to write-protect L1 pages | 2 048 frames (8 MiB) | the partition NPT's own frame source |
| Slot pages | VMCB02 + composed MSRPM (+ IOPM copy) | 4 slots × ≤ 24 KiB per CPU | frames at `Exits::new`/`joining` |

### 8.2 Per-CPU reserve

Each CPU keeps a reserve of ≥ 4 pool frames (a fill creates at most three
intermediate tables in a 4-level composed root); a fill that finds its reserve
short refills it from the pool before walking, so no allocation happens with
table entries half-installed.

### 8.3 Retirement and reclamation

- Zapping never frees: orphaned composed tables go to a **retire list**.
- **Reclamation** runs when the pool's free count falls below a low-water mark
  (default 12.5 %) or the retire list exceeds 256 frames: one partition
  barrier (`TLB_CONTROL=01h` everywhere), then every retired frame returns to
  the pool. No CPU can hold a walk or TLB entry through a retired page after
  the barrier (I-9).
- If after reclamation the pool is still below the low-water mark, the
  least-recently-used unreferenced root is zapped (its tables retired), then
  referenced roots in LRU order; a zapped root that a slot still references
  simply refills on the next faults.
- A fill never fails for lack of memory: in the worst case every root has
  been zapped and the reserve guarantees progress.

---

## 9. TLB and ASIDs

- VMCB02's ASID is `BASE + VMCB12.ASID − 1` (DEC-08). Hardware TLB entries for
  L2 are tagged with it and hold combined L2-virtual → host-physical
  translations through the composed root ([APM2 §15.25.1 p.569]).
- L1's TLB_CONTROL is executed on VMCB02 with the same encoding; L1's
  INVLPGA on the mapped ASID (DEC-08).
- Zaps from trapped L1 writes do not flush any TLB: L1 must flush, and does,
  at a flush point (§6.5).
- L0 tightening, reclamation and pending-protection barriers flush with
  `01h` on every CPU.
- Global pages: global only within an ASID ([APM2 §15.16 p.549]); nothing
  L0-specific.

---

## 10. VMCB12.NP_ENABLE = 0

L1 shadows L2's paging itself; VMCB12.CR3 is L1-physical. VMCB02 runs with
NP_ENABLE = 1, N_CR3 = the partition's root, G_PAT = L1's PAT, and CR3 =
VMCB12.CR3. There is no composed root, no tracking, no L2 NPF other than the
ones L0 already handles for L1-physical addresses (which are L0's, handled by
`exits::npf` exactly as for L1 but with `raise_in_l2`/L2 decoding for the
step-over and interposed cases). L2's `#PF`s go wherever VMCB12's exception
intercepts send them (L1 shadowing always intercepts `#PF`). L1's TLB_CONTROL
and INVLPGA apply as in §9.

---

## 11. Existing `npt` crate: reuse and additions

| Existing | Reused for |
|---|---|
| `tree` entry format, atomic install, lock-free descent (`npt/src/tree/`) | composed tables (a second tree instance whose fill policy is §4 and whose frames come from the nested pool) |
| `map` region answers (`npt/src/map/`) | §2.2 lookups |
| `protect` splitting (`lib.rs:117-125`) | write-tracking protection, new protection kind `WriteTracked` |
| `coherence` barrier (`coherence.rs`) | pending batches, reclamation, L0 tightening (with a composer hook) |
| `Outcome` | new variant `Tracked` for writes to tracked pages |

New module `npt::nested`: `Composer`, `RootKey`, `RootRef`, `Tracker`,
shadow metadata, pool — the *mechanism* (tables, tracking, zap, resync
iteration, reclamation, barrier hook); API in `modules.md` §5.2. The
composition *policy* of §4 (walking L1's NPT with `memory::walk_nested`,
choosing size/permissions/type, judging entries at resync) lives in
`nested::npf`, because `memory` depends on `npt` and the reverse edge would be
a cycle.

---

## 12. Cost model

| Operation | Cost (estimate; measured in phase 6) |
|---|---|
| L2 access with a present composed entry | zero (hardware) |
| Composed fill, existing tables | one L2 exit + L1 walk (≤ 4–5 dependent loads, cached) + L0 map lookup (read lock + search, as today's fill) + one cmpxchg + generation checks ≈ 300–600 cycles of L0 work |
| Composed fill creating tables | + tracker lock, metadata, registration ≈ +300 cycles per table |
| L1 NPT write to a Tracked page | one L1 exit + emulation ≈ 1.5–3 µs |
| L1 flush point, steady state | one hardware ASID flush, nothing else |
| L1 flush point with pending pages | one barrier (IPI round to CPUs inside the guest) + 512 compares per pending page |
| L0 tightening | today's barrier + zap of all roots (roots refill on demand) |
