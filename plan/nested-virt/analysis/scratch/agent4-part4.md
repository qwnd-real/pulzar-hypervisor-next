### 2.4 Suite "npt" (phase 3)

VMCB12.NP_ENABLE = 1 unless noted. L1's NPT is built by `NptBuilder` (§2.1.6);
by default it is the `Long4` identity of the L2 arena with 4 KiB leaves, so an
L2-physical address g equals the L1-physical address p, and L2 runs `P64`
with its own identity page tables. Every L1 page carries its own address as a
marker in its first quadword, so any read proves which host page answered.

**Synthesized-NPF expectation** ("NPF-OK(bits)"), `nested-npt.md` §7.1: 12.EXITCODE =
400h; 12.E1 = P (bit 0, the failing L1 entry was present) | RW (bit 1, write or
walk-write) | US (bit 2, always 1) | RSV (bit 3) | ID (bit 4, fetch) | bit 32
(final translation) or bit 33 (L2 page-table walk) as hardware reported in
VMCB02; bit 37 and every other bit 0; 12.E2 = g; 12.nRIP = 0; DA count and
bytes = hardware's for data faults, count 0 for fetches (gotcha 43); 12.EII as
in delivery; REFLECT-OK.

#### 2.4.1 Faults that belong to L1

| Id | Ph | Kind | L1 NPT setup (per sub-case) | L2 stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| NPT-L1F-01 | 3 | A | entry for g not present at level k, for every level of every format (`Long4` 4 levels, `Long5` 5, `Pae3` 3, `Legacy2` 2) | read g | NPF-OK(US \| bit 32), P = 0 | 400h L1 class, E5 |
| NPT-L1F-02 | 3 | A | reserved bit (a bit ≥ L1's PA width; PS in a PML4E; NX with L1 EFER.NXE = 0) at each level | read g | NPF-OK(P \| US \| RSV \| bit 32) | E9, `nested-npt.md` §2.1 |
| NPT-L1F-03 | 3 | A | U/S = 0 at level k | read g | NPF-OK(P \| US \| bit 32) — every nested access is a user access (E4) | E4 |
| NPT-L1F-04 | 3 | A | leaf W = 0 | write g | NPF-OK(P \| RW \| US \| bit 32); DA bytes = the store | E4 |
| NPT-L1F-05 | 3 | A | L1 maps the page holding L2's own PTE for VA v read-only | L2 reads v (the walk sets A in L2's PTE: a nested write) | NPF-OK(P \| RW \| US \| bit 33), E2 = the L2-physical address of the L2 page-table entry being updated | walk-write, E4, E5 bit 33 |
| NPT-L1F-06 | 3 | A | leaf NX = 1 with L1 EFER.NXE = 1; the same with NXE = 0 | fetch from g | NXE = 1: NPF-OK(P \| US \| ID \| bit 32), DA count 0; NXE = 0: RSV fault (bit 63 reserved) | `RootKey.nxe`, E2, gotcha 43 |
| NPT-L1F-07 | 3 | A | L2's page table maps v → g, g not present in L1's NPT; separately L2's own PTE for v not present | L2 reads v | first case: NPF (bit 32) reflected, never an L2 `#PF`; second: L2 `#PF` (reflected 4Eh if intercepted) with no NPF — the architectural step order (E6, `nested-npt.md` §7.4) | E6 |
| NPT-L1F-08 | 3 | A | L1 NPT table page for g placed in `CHUNK`; separately in `HOLE` | read g | NPF-OK(US \| bit 32), P = 0 (the walk reads zeros = not present, `nested-npt.md` §2.1, `architecture.md` §10) | SEC-1 for NPT reads |

#### 2.4.2 Faults that belong to L0

| Id | Ph | Kind | Setup | L2 stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| NPT-L0-01 | 3 | A | fresh root | touch 4 096 pages once | no reflect; every read returns the page's marker; **[H]** fills = 4 096 minus the pages covered by larger composed leaves, spurious ≈ 0 | `nested-npt.md` §5, §7.2 |
| NPT-L0-02 | 3 | A | L1 leaves with D = 0 | read page x, then write x | both succeed without reflect; after the write L1 sees D = 1 in its leaf (and A = 1 on every entry of the chain); after only the read, D = 0 | §4 step 4 (W needs D), §4.3 |
| NPT-L0-03 | 3 | A | L1 clears A on its chain entries and D on a leaf, flushes (TLB_CONTROL = 03h) | L2 reads, then writes the page | A is set again on every entry, D again on the leaf — the observable behavior of hardware (E4) | §4.3, E4 |
| NPT-L0-04 | 3 | P | L1 NPT maps g → a `CHUNK` page (L1-physical) | read g; write 0x77 to g; read g | reads 0; the write is stepped over (RIP advanced, no fault, no reflect); read still 0 | §7.3 chunk write, `exits/src/nested.rs:215` `step_over` |
| NPT-L0-05 | 3 | P | L1 NPT maps g → `HOLE` | the same accesses from L2 and, separately, directly from L1 | L2 observes exactly what L1 observes for that L1-physical address (value, stepped-over write or fault) | §7.3 "nothing", `nested-npt.md` §2.2 |
| NPT-L0-06 | 5 | P | L1 NPT maps g → `E1000E_BAR0` (identity of the page) | L2 reads the receive-address registers RAL0/RAH0 (offsets 5400h/5404h); L1 reads the same registers | L2's values equal L1's — the spoofed MAC (the interposition answers L2 as it answers L1); no reflect; **[H]** the device model saw the L2 accesses | DEC-18, task 5.1, S3 (spoofing) |
| NPT-L0-07 | 3 | P | L1 NPT maps g → one of L1's own NPT table pages (tracked by L0), writable | L2 reads g; L2 writes g | read: the table page's contents, no reflect; write: performed (L1 sees it afterwards); **[H]** untrack + 1 and the root enters flush-on-flush mode (`nested-npt.md` §7.3, phase-3 rule); further L2 writes to g do not exit | §7.3 tracked page written by L2, 400h (see the last section) |
| NPT-L0-08 | 5 | P | `Long5` L1 NPT (LA57 host); L2 physical address ≥ 2⁴⁸ mapped by L1 | L2 touches it | destructive: handled as L0-unmappable with a diagnostic (R-9, DEC-26, task 5.10) — pulzar logs it and the vCPU stops as `unaddressable` does for L1 today (`crates/exits/src/nested.rs:116-122`); run last on an AP | R-9, DEC-26 |
| NPT-NP0-01 | 2 | P | NP = 0; L2's page tables map v → `CHUNK` (L1-physical) | read v; write v | reads 0; the write is stepped over — L0's `exits::npf` path in L2 context (`nested-npt.md` §10) | 400h with NP = 0 |

#### 2.4.3 Page sizes, formats, memory types

| Id | Ph | Kind | Setup | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| NPT-SIZE-01 | 3 | A | L1 leaf size ∈ {4 KiB, 2 MiB, 1 GiB} × the L0 run around the target ∈ {1 GiB identity RAM, a 2 MiB region split by a tracked page, a 4 KiB region next to `CHUNK`} (nine combinations; the 1 GiB L1 leaf needs the high arena or a 1 GiB-aligned low range) | L2 reads the marker of every 4 KiB page of the leaf at offsets 0, 8, 0xFF8 | every read returns the right marker; **[H]** H3 reports composed leaves of size min(L1 leaf, L0 run, tracking constraint) (`nested-npt.md` §4 step 3; E3 makes the choice invisible) | §4 step 3, E3 |
| NPT-FMT-01 | 3 | A | L1 switches itself to legacy paging (PSE on), PAE paging, 4-level, 5-level (if LA57) and executes `VMRUN` from that mode with a `Legacy2`/`Pae3`/`Long4`/`Long5` NPT (4 MiB, 2 MiB, 1 GiB leaves where the format has them) | NPT-L0-01's touches and NPT-L1F-01's faults | correct translation; faults reflected with the right bits in every format; **[H]** a distinct root per format (`RootKey.format`) | E2, DEC-26, §3 |
| NPT-MT-01 | 3 | A, H | L1 PAT entry 1 = UC; L1 leaf for g selects index 1 (PWT); 12.G_PAT default (WB) | L2 reads g 10⁴ times; the same for a WB page | **[H]** H3 memory type of g's composed leaf = UC encoded with the host `PAT_POLICY` index; the UC loop is ≥ 10× slower than the WB loop | §4.4, E7 |
| NPT-MT-02 | 3 | P, H | as -01 | L1 changes its PAT entry 1 to WT and resumes L2 | **[H]** a new root (roots created + 1, `RootKey.l1_pat`); the leaf now WT | §3 RootKey, §4.4 |

#### 2.4.4 Coherence: write tracking and flush points

| Id | Ph | Kind | Setup | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| NPT-TRK-01 | 3 | A | g → p1, touched by L2 | L1 remaps g → p2 in its NPT, `RUN` with TLB_CONTROL = 03h | L2 reads p2's marker | §6.4, §6.5 |
| NPT-TRK-02 | 3 | A | as -01 | L1 remaps without a flush (TLB_CONTROL = 0, same ASID), `RUN`; then `RUN` with 03h | first run: p1 or p2 (both allowed, I-3 clause 1); second: p2 only | I-3, D5 |
| NPT-TRK-03 | 3 | A | g not present, then made present; separately read-only then made writable | L1 upgrades without a flush, `RUN` | the access succeeds without any flush (D5: upgrades re-walk) | §6.7 upgrades |
| NPT-TRK-04 | 3 | A | the L1 edit is a `lock cmpxchg` (and, sub-cases, `xchg`, `lock or`, `cmpxchg16b` on an entry pair, a plain `mov`) on a tracked page | L1 edits, flushes | each instruction's architectural result on the L1 entry is exact (compare the whole 16 bytes around it), flags/RAX of `cmpxchg` correct, L2 sees the new mapping after the flush; **[H]** trapped writes = number of edits | R-3, §6.4, `nested::track`, `exit-routing.md` §D 400h Tracked |
| NPT-TRK-05 | 3 | P, H | a leaf table page takes 40 writes with no fill in between | L1 writes the same entry 40 times, then flushes | the mapping after the flush is the last one written; **[H]** a write-flood event: phase 3–5 the root goes to flush-on-flush; phase ≥ 6 the page goes Unsynced (§6.2) | §6.4 step 3, BN-FLOOD |
| NPT-FLUSH-01 | 3 | P, H | shadowed pages pending protection (fresh root, 100 new table pages) | `RUN` with TLB_CONTROL = 03h; with ASID changed; L1 `invlpga` | **[H]** each is a flush point; the first after the pages were shadowed runs one batch barrier and resyncs (pending → 0, barriers + 1, resyncs = pending count); later flush points with nothing pending run no barrier | §6.3, §6.5, CA73, CA74, BK33 |
| NPT-FLUSH-02 | 3 | P, H | more than 64 pages become pending without any flush | L2 touches 80 new 2 MiB regions (80 new table pages) | **[H]** a batch barrier runs when `pending` passes 64 (§6.3 step 3) | §6.3 |
| NPT-FLUSH-03 | 3 | P, H | tracking budget exhausted (`tiny-pool` build) | L2 touches enough leaf tables to exceed 32 split frames | **[H]** root in flush-on-flush mode; a later L1 remap is visible after its flush (the root is zapped at the flush point); correctness unchanged | §6.2 fallback, task 3.9 |
| NPT-ROOT-01 | 3 | P, H | all CPUs run L2s with the same L1 NPT root | each touches a disjoint quarter | **[H]** one root live; fills from every CPU into it | M-2, `nested-npt.md` §3 |
| NPT-ROOT-02 | 3 | P, H | L1 alternates two L2 VMs (two N_CR3) on one CPU, 100 times | touches | **[H]** after warm-up no new fills (both roots stay warm: referenced or on the LRU of 16) | §3 warm roots |
| NPT-TIGHT-01 | 3 | P, H | L2 running on every CPU | H5 `ForceTighten` | **[H]** every root zapped, epoch + 1, 02.TLB_CONTROL = 01h on each CPU's next L2 entry; L2 keeps computing correctly (refills) | §6.6, M-8, I-3 clause 2 |
| NPT-EII-01 | 3 | P, H | L2 IDT gate 0x44's handler page and stack page are present in L1's NPT but not yet composed | L2 `int 0x44` | the handler runs exactly once with frame RIP = the instruction after `int`; no reflect; **[H]** an NPF fill with `l2_pending` set and a recorded next RIP | `architecture.md` §6.2 step 3, task 3.4b, BK21, CA126 |
| NPT-POOL-01 | 3 | P, H | `tiny-pool` build | L2 touches 1 GiB (4 KiB L1 leaves) three times while computing a checksum | checksums correct; **[H]** reclamations > 0, no allocation failure, fills resumed after each | §8.3, M-11, task 3.9 |
| NPT-POOL-02 | 3 | P, H | normal build; baseline H1 pool in-use | 100 cycles: build a new L1 NPT and VMCB12, run L2 over 64 MiB, abandon both; then L1 clears EFER.SVME and H5 `ForceReclaim` | **[H]** in-use returns to the baseline (the warm-root LRU and slot references drained — see the last section for the criterion) | phase-3 verification (no pool leak) |
| NPT-POOL-03 | 3 | P, H | `tiny-pool`, H5 `StarvePool(8)` | L2 touches 8 new regions | every fill completes from the per-CPU reserve (no failure, `nested-npt.md` §8.2) | §8.2 |

### 2.5 Suite "events" (phase 4)

Terms: *IPI to L1* = another CPU's L1 sends a fixed IPI to this CPU's L1 APIC id
(delivered by pulzar's controller model; the CPU at L2 is kicked, §8.2);
*gate* per `architecture.md` §7.3; a *ready loop* is an L2 loop that stores a
progress counter to the result page every iteration.

#### 2.5.1 The L1-level interrupt gate (`architecture.md` §7.3 table, row by row)

| Id | Ph | Kind | 12.INTR / 12.V_INTR_MASKING / L1 IF at `VMRUN` | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| EVT-GATE-01 | 2 | P | any / 1 / 0 (`Closed`) | IPI to L1 during a 20 ms ready loop with L2 IF = 1 | no exit, no injection; the vector is taken by L1 after it re-enables interrupts (A-16) | row 1, BK13 |
| EVT-GATE-02 | 2 | P | 1 / 1 / 1 (`Static`) | IPI to L1 | synthesized 60h at the next L2 entry (E1 = E2 = nRIP = DA = 0); vector still pending in L1 | row 2 (= CORE-INTR-01) |
| EVT-GATE-03 | 4 | P | 0 / 1 / 1 (`Static`) | IPI 0x63 to L1 while L2 runs with IF = 0 | L2's handler 0x63 runs (physical-level interrupts are not masked by L2's IF with V_INTR_MASKING = 1, [APM2 §15.21.1 p.554]); the handler's `wrmsr 80Bh` (EOI) retires it in L1's controller (L1 afterwards reads ISR 0x63 clear; L1's own handler 0x63 never runs) | row 3, task 4.2, MS10 EOI |
| EVT-GATE-04 | 4 | P | 1 / 0 / — (`Dynamic`) | L2: `cli`; ready loop; IPI to L1 sent; `sti; nop; nop` | no exit while IF = 0; synthesized 60h with 12.RIP = the second `nop` (after the STI shadow) | row 4, task 4.1, V_IRQ window |
| EVT-GATE-05 | 4 | P | 0 / 0 / — (`Dynamic`) | as -04 | L2's handler runs with frame RIP = the second `nop` | row 5 |

#### 2.5.2 Interrupt shadow across transitions

| Id | Ph | Kind | Setup | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| EVT-SHADOW-01 | 4 | P | gate `Static` without INTR intercept; an IPI to L1 already pending at `VMRUN`; 12.INTERRUPT_SHADOW = 1, L2 IF = 1 | `RUN` | the injection waits for the shadow: L2's handler frame RIP = the second L2 instruction | F6, CA96, `architecture.md` §7.3 "L2's interrupt shadow" |
| EVT-SHADOW-02 | 4 | P | gate `Static` with INTR intercept; the same pending IPI; 12.INTERRUPT_SHADOW = 1 | `RUN` | per `architecture.md` §7.3 the exit to L1 ignores the shadow: synthesized 60h before any L2 instruction, 12.INTERRUPT_SHADOW = 1 written back, 12.RIP = the initial RIP (the oracle run reports what hardware does; see the last section) | §7.3, CA96 writeback |
| EVT-SHADOW-03 | 2 | A | CPUID intercept | L2 `sti; cpuid` (IF was 0) | 72h with 12.INTERRUPT_SHADOW = 1 and 12.RFLAGS.IF = 1 | CA96 (← 02), F6 |
| EVT-SHADOW-04 | 2 | A | `cli; clgi; self-IPI; sti; vmrun` with a valid VMCB12 whose L2 reports at once | after the reflect: `stgi; nop; nop` | the self-IPI's frame RIP = the first `nop` (VMCB01's shadow cleared at the emulated exit, as SURF-VMRUN-05 for the INVALID case) | CA96 (01 ← 0), Issue 4 of `state-mapping.md` |

#### 2.5.3 V_IRQ from L1 to L2, the L0 window, GIF for L2

| Id | Ph | Kind | Setup (VMCB12) | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| EVT-VIRQ-01 | 2 | A | V_IRQ = 1, vector 0x50, V_INTR_PRIO = 5, V_TPR = 4, V_IGN_TPR = 0; L2 IF = 1 | `RUN` | handler 0x50 runs; after the report 12.V_IRQ = 0 (taken) and 12.V_TPR = 4 | CA78, CA79, CA85, CA86, CA94 |
| EVT-VIRQ-02 | 2 | A | prio 4, V_TPR = 4 | L2 spins, then `mov cr8, 3` | no delivery until CR8 = 3, then handler 0x50; 12.V_TPR = 3 | CA78 (CR8 = V_TPR), CA85 |
| EVT-VIRQ-03 | 2 | A | prio 0, V_TPR = 15, V_IGN_TPR = 1 | `RUN` | delivered | CA86 |
| EVT-VIRQ-04 | 2 | A | VINTR intercept; V_IRQ = 1; L2 IF = 0 | L2 `sti; nop` | 64h reflected with 12.V_IRQ = 1 (F4) | 64h (2), CA10 |
| EVT-VIRQ-05 | 2 | A | V_IRQ = 1 vector 0x51 whose IDT gate is not present; `#NP` intercept | `RUN` | 4Bh with EII = {V, TYPE 0, vector 0x51} and 12.V_IRQ = 0 (F4) | F4, CA79 |
| EVT-VMUX-01 | 4 | P | V_INTR_MASKING = 0, INTR intercept, V_IRQ = 1 (vector 0x52, prio 2, V_IGN_TPR = 0); L2 `cli` | IPI 0x64 to L1; L2 later `sti; nop; nop` | synthesized 60h after the shadow; 12 written back with V_IRQ = 1, vector 0x52, prio 2, V_IGN_TPR = 0 — L0's window never visible (F3); **[H]** during the window (every-entry snapshot) 02.V_IRQ = 1, V_IGN_TPR = 1, VINTR intercept set, slot `v_irq` = L0Window | DEC-11, 64h (1), CA79, CA10, BK22 |
| EVT-VMUX-02 | 4 | P | as -01 without INTR intercept | as -01 | L2 handler 0x64 runs after the shadow, then (after its `iretq`) handler 0x52 (L1's request restored) | 64h (1), BK22 |
| EVT-L2GIF-01 | 4 | P | no `vgif_l2`; 12 intercepts neither STGI nor CLGI; V_IRQ = 1 vector 0x53, L2 IF = 0 at entry | L2: `clgi; sti`; a 1 ms loop; `stgi; nop` | handler 0x53 runs only after `stgi` (frame RIP = the `nop`); **[H]** slot `v_irq` = Parked while `l2_gif` = 0; with host VGIF, 02.VGIF_EN = 1 internally and V_GIF = 0 during the wait, never written to 12 | DEC-15, `architecture.md` §4.2, CA79, CA82, BK22, BK23 |
| EVT-L2GIF-02 | 4 | P | as -01 plus a gate-`Static` L1-level IPI without INTR intercept | IPI while L2's GIF = 0 | the L1-level injection also waits for `stgi` | §4.2 last sentence |
| EVT-VGIF-01 | 4 | A | VGIF advertised; 12.VGIF_EN = 1, V_GIF = 0, V_IRQ = 1; no STGI intercept | L2 `stgi; nop` | handler after `stgi`; 12.V_GIF = 1 written back; with the STGI intercept set instead: 84h reflected (intercept precedence, gotcha 29) | CA80, CA89, CA42, 84h (1) |

#### 2.5.4 NMIs

| Id | Ph | Kind | Setup | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| EVT-NMI-01 | 2 | P | NMI intercept | NMI IPI to L1 | = CORE-NMI-01 | 61h synthesized |
| EVT-NMI-02 | 4 | P | no NMI intercept, no vNMI for L2 | NMI to L1; while L2's NMI handler spins, a second NMI to L1 | first: L2 NMI handler (vector 2); the second is held until that handler's `iretq` retires, then the handler runs again; **[H]** `l2_nmi_window` armed; 02 IRET intercept set by L0 until the IRET retires | 61h (clear branch), 74h (1), CA26, BK29, BK31, task 4.3 |
| EVT-NMI-03 | 4 | P | as -02 plus the IRET intercept in 12 | the same | L2's `iretq` first reflects 74h to L1 (RIP = the `iretq`); after L1 resumes, the IRET executes and the second NMI is injected | 74h (1) with 12's bit, DYN_IRET |
| EVT-NMI-04 | 4 | A | L1 executes `VMRUN` inside its own NMI handler (NMI-blocked); NMI intercept | NMI to L1 during a 10 ms L2 loop | no 61h during the loop; the NMI reaches L1 only after L1's `iretq` from its handler (A-17 as decided in §7.4) | §7.4, A-17 |
| EVT-NMI-05 | 4 | A | vNMI advertised; 12.V_NMI_ENABLE = 1 with the NMI intercept, V_NMI = 1 | L2 NMI handler reports from inside; later `iretq` and reports again | handler runs (hardware vNMI); first report: 12.V_NMI = 0, V_NMI_MASK = 1; second: V_NMI_MASK = 0; an EVENTINJ NMI with vNMI sets V_NMI_MASK (CA83) | CA82, CA83, CA90, NE-20 |

#### 2.5.5 INIT, startup, `#SX`

The coordinator sends INIT (and SIPI when the test expects a reset) to an AP
that runs L2.

| Id | Ph | Kind | Setup | Expected | Covers |
|---|---|---|---|---|---|
| EVT-INIT-01 | 4 | P | 12 intercepts INIT | synthesized 63h (E1 = E2 = nRIP = 0); L1 on the AP continues its handler; when it executes `stgi` the AP resets (INIT stays pending until GIF = 1, Tbl.15-12) and waits for SIPI; after SIPI its virtual SVM MSRs are reset (as SURF-MSRRESET-01) and **[H]** every slot identity is dropped, `level` = L1 | 63h (1), F9, BK1, BK2–BK5, BK16 |
| EVT-INIT-02 | 4 | P | 12 does not intercept INIT; L1 VM_CR.R_INIT = 1; (a) 12 intercepts `#SX`; (b) not | (a) synthesized 5Eh: E1 = 1, E2 = 0, nRIP = 0, DA count 0; (b) L2's vector-30 handler with error code 1; in both the AP does not reset (INIT consumed) | 63h (2), 5Eh, `exit-routing.md` Issue 3 |
| EVT-INIT-03 | 4 | P | no INIT intercept, R_INIT = 0 | the AP resets and waits for SIPI; **[H]** `Nested::reset` ran (slots dropped, level L1) | 63h (3), §D "INIT/startup", task 2.10 |
| EVT-INIT-04 | 4 | A | the AP runs L1 with GIF = 0 (after `clgi`), R_INIT = 0 | INIT held until the AP executes `stgi`, then the reset | §7.2 (INIT held while GIF = 0), F8 |
| EVT-INIT-05 | 4 | A | the AP runs L1 with GIF = 1 and R_INIT = 1 | `#SX` (vector 30, error 1) in L1; no reset | §3.2 R_INIT, F9 |

#### 2.5.6 HLT in L2 not intercepted (DEC-20)

Each: 12 does not intercept HLT; L2 executes `hlt` with IF = 1; the waker
arrives 5 ms later; **[H]** the CPU was parked (≤ 3 exits during the wait).

| Id | Ph | Kind | Waker | Expected | Covers |
|---|---|---|---|---|---|
| EVT-HLT-01 | 4 | P | L1-level IPI from another CPU, gate `Static` with the INTR intercept | synthesized 60h, 12.RIP = the instruction after `hlt` | DEC-20 "something that must exit to L1" |
| EVT-HLT-02 | 4 | P | L1-level IPI, gate `Static`, no INTR intercept | L2's handler runs, frame RIP after `hlt` | DEC-20 "deliverable to L2" |
| EVT-HLT-03 | 4 | P | 12.V_IRQ = 1 with prio > V_TPR, L2 IF = 1 at `hlt` | handler for V_IRQ's vector runs at once (no park, **[H]** 0 parks) | union predicate "L1's V_IRQ request" |
| EVT-HLT-04 | 4 | P | L1-level NMI without NMI intercept | L2's NMI handler, frame RIP after `hlt` | "an L2 NMI" |
| EVT-HLT-05 | 4 | P | INIT, no INIT intercept, R_INIT = 0 | the AP resets | "INIT/startup for L1's vCPU" |

#### 2.5.7 Debug traps around `VMRUN`, CR8

| Id | Ph | Kind | Setup | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| EVT-DBG-01 | 4 | A | L1 RFLAGS.TF = 1 at `VMRUN` | `RUN` of an L2 that reports | after the reflect, one `#DB` trap in L1 with DR6.BS = 1 and frame RIP = the instruction after `VMRUN` (A19) | BK9, `architecture.md` §6.1 step 3, task 4.7 |
| EVT-DBG-02 | 4 | A | 12.RFLAGS.RF = 1, DR0 execute breakpoint on L2's first instruction (DR0–DR3 are shared live state), 12.DR7 enabling it; `#DB` intercept | `RUN` | no `#DB` at the first instruction (RF suppresses it); with RF = 0: 41h with 12.RIP = the first instruction | A19 (L2 RF), SA64 |
| EVT-DBG-03 | 4 | A | 12.RFLAGS.TF = 1; `#DB` intercept | `RUN` | 41h after exactly one L2 instruction, 12.DR6.BS = 1 | A19 (L2 TF) |
| EVT-DBG-04 | 4 | P | `fallbacks` build (software GIF); L1 `clgi`, DR0 execute breakpoint on the next instruction, DR7 enabling it | execute the instruction; `stgi`; execute it again | no `#DB` while GIF = 0 (discarded, Tbl.15-10), one `#DB` after `stgi`; on VGIF hosts the normal build delivers the first `#DB` (hardware cannot discard it; accepted deviation, last section) | §7.2, F8, task 4.7 |
| EVT-CR8-01 | 2 | A | V_INTR_MASKING = 1; L1 TPR 0x20 | L2 `mov cr8, 5`; `mov rax, cr8` | no exit; reads 5; 12.V_TPR = 5 after the reflect; L1's TPR still 0x20 | CA78, F5 |
| EVT-CR8-02 | 4 | P | V_INTR_MASKING = 0; L1 TPR 0x20 | L2 `mov rax, cr8`; `mov cr8, 5`; `mov cr8` with bit 4 set | read 2 (L1's TPR[7:4]); after the write L1 reads TPR 0x50 and 12.V_TPR = 5; the third write → `#GP(0)` (`raise_in_l2`) | 08h (2), 18h (2), CA1, CA2, CA78, `state-mapping.md` Issue 15 |
| EVT-CR8-03 | 4 | P | V_INTR_MASKING = 0 with 12's CR8 write intercept | `mov cr8, 5` | 18h reflected, E1 bit 63 with the GPR (the conditional bit is reflected when L1 asked) | 18h (1), `CR8_ACCESS` |

#### 2.5.8 Storms

| Id | Ph | Kind | Setup | Stimulus | Expected | Covers |
|---|---|---|---|---|---|---|
| EVT-STORM-01 | 4 | P | CPU 0 runs L2 with gate `Static` and INTR intercept; L1 on CPU 0 handles each 60h (`stgi; sti`, takes the vector, EOI, `VMRUN`) | CPUs 1…n−1 send 10⁶ fixed IPIs in total (distinct vectors in rotation) | L1 on CPU 0 counts exactly the number sent per vector (no loss, no duplication); HEALTH | M-10, §8.2 |
| EVT-STORM-02 | 4 | P | as -01 without INTR intercept | the same | L2's handlers count exactly the number sent; L1's ISR empty at the end | §7.3 row 3 under load |
| EVT-STORM-03 | 4 | P | as -01 and -02 | run on RM-1 with the normal build (AVIC on) and with `software-apic` | the same exact counts in both | R-8 |
