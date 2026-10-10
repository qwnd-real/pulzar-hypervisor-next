---

## Section A — L1-virtual MSRs: what L2 sees when L1 does not intercept them

**Principle.** On hardware where L1 is the host, an L2 `RDMSR`/`WRMSR` that
L1's MSRPM does not intercept reaches the processor's register. Two kinds
exist: registers VMRUN/`#VMEXIT` switch per guest (EFER; PAT under nested
paging; SPEC_CTRL with SpecCtrl; the TSC through TSC_OFFSET) — L2 sees its own
copy; and every other register, which is one physical register shared by L1
and its guests — L2 sees and changes *L1's* value. L0 virtualizes the
registers below for L1 (MSRPM01), VMCB02's composed map keeps them intercepted
(DEC-10, SEC-3), and the 7Ch evaluator (`exit-routing.md`) sends an access here
when L1 would not have seen it (VMCB12.MSR_PROT = 0, or L1's MSRPM bit clear).
L0 must then produce exactly what L2 would see on that hardware.

**Mechanics (every row).** MSR number = L2's ECX (vCPU register block); data =
EDX:EAX (register block RDX, 02.RAX); results go to 02.RAX and the block's RDX
(I-5). A fault is `raise_in_l2(#GP(0))` (reflected as 4Dh when 12 intercepts
`#GP`, `architecture.md` §7.5). Success steps L2 with 02.nRIP through
`Completion` (`exits/src/instruction.rs:12-31`), whose owed `#DB` goes through
`raise_in_l2`. "L1's …" state lives in `Nested.svm` (`VirtualSvm`),
`Exits.virtualization`/`Exits.mtrrs` (`exits/src/lib.rs:103-111`), L1's
`vlapic` controller and VMCB01 — never in a slot unless a slot field is named.

| # | MSR | Why L0 intercepts it for L1 | Kind | L2 RDMSR, L1 not intercepting | L2 WRMSR, L1 not intercepting | Phase |
|---|---|---|---|---|---|---|
| A1 | EFER C000_0080 | `INTERCEPTED_MSRS` (`vcpu.rs:87-96`); SVME virtual (`msr.rs:188`, `:429-446`; §3.2) | per guest | 02.EFER with SVME ← `slot.l2_svme` | the checks `write_efer` applies to L1 (reserved bits by L1's view incl. EnhancedTlbi per `Advertised` → `#GP`; LME change while 02.CR0.PG = 1 → `#GP`; LMA kept; the phase-1 S3 fixes) applied to 02.EFER; 02.SVME stays 1 (C1), the written SVME goes to `slot.l2_svme` (clearing it in guest mode is undefined [APM2 §3.1.7 p.58]; recorded so L2's own SVM instructions `#UD`, DEC-15); soil CRx on VMCB02 | 2 |
| A2 | VM_CR C001_0114 | `INTERCEPTED_MSRS`; virtual (§3.2) | shared | L1's `svm.vm_cr` (LOCK = 0, SVMDIS = 0) | L1's write rules on L1's `svm.vm_cr`: reserved bits → `#GP`; SVMDIS = 1 → `#GP` (L1's `efer_svme` is 1 while L2 exists, gotcha 42); DPD/R_INIT/DIS_A20M stored — R_INIT then governs INIT for L1 (`exit-routing.md` 63h) | 1 |
| A3 | VM_HSAVE_PA C001_0117 | phase-0 task 0.1 (security finding S1) | shared | L1's `svm.vm_hsave_pa` | bits 11:0 ≠ 0 or ≥ 2^PA(L1) → `#GP`; else L1's `svm.vm_hsave_pa` ← value (L1's register, consulted by L1's next VMRUN, NE-4); never written to hardware (DEC-03) | 1 |
| A4 | SVM_KEY C001_0118 | `INTERCEPTED_MSRS` | shared | 0 (write-only register) | ignored (SVM-Lock not advertised) | 1 |
| A5 | TSC_RATIO C000_0104 | `INTERCEPTED_MSRS` | not advertised | `#GP` | `#GP` (as for L1, `msr.rs:292`) | 2 |
| A6 | IA32_PAT 0277 | `INTERCEPTED_MSRS`; guest PAT is `g_pat` (`msr.rs:193`, `:467-478`) | 12.NP = 1: per guest (gPAT); 12.NP = 0: shared with L1 (E8) | 02.G_PAT in both cases (NP = 1: L2's gPAT; NP = 0: L1's PAT as loaded from 01, plus L2's earlier writes) | invalid encoding (`invalid::pat`, `vcpu/src/invalid.rs:580`) → `#GP`; else 02.G_PAT ← value, soil NP on VMCB02. NP = 1: written back to VMCB12 at the reflect, L1's PAT (01.G_PAT, a `RootKey` input) untouched; NP = 0: copied to 01.G_PAT at the reflect (S85) | 2 |
| A7 | IA32_TSC 0010 | `INTERCEPTED_MSRS` (timestamp domain) | per guest via TSC_OFFSET | host TSC + 02.TSC_OFFSET (= L1's TSC + 12.TSC_OFFSET): `Vcpu::guest_timestamp` on the selected block (`vcpu.rs:490`) | the write sets the processor's TSC, which in L1's world is L1's: apply L1's `write_timestamp(Counter)` (`exits/src/msr.rs`) to L1's domain with value − 12.TSC_OFFSET (moves 01.TSC_OFFSET and L1's TSC_ADJUST and rebases L1's deadline), then 02.TSC_OFFSET ← 01 + 12 (DEC-19) | 5 |
| A8 | IA32_TSC_ADJUST 003B | `INTERCEPTED_MSRS` | shared | L1's TSC_ADJUST (`Vcpu::tsc_adjust`, `vcpu.rs:554`); `#GP` without the feature | L1's `write_timestamp(Adjust)` (moves 01.TSC_OFFSET), then 02.TSC_OFFSET ← 01 + 12 | 5 |
| A9 | SPEC_CTRL 0048 | not intercepted for L1; L0 adds it to MSRPM02 only while the fold is armed (S93) | per guest (SpecCtrl) | fold armed: `slot.l2_spec_ctrl`; not armed: no exit (hardware's guest register) | fold armed: bits undefined in L1's view → `#GP`; else `slot.l2_spec_ctrl` ← value, 02.SPEC_CTRL ← value ∪ `slot.l1_spec_ctrl` (uncovered field: clean = 0 for the entry, G-2) | 5 |
| A10 | x2APIC 0800–0BFF | `vlapic::intercepted()` (`vlapic/src/face/msr.rs:130-132`; `hv-core/src/main.rs:645`) | shared: L1's local APIC | `vlapic::read_msr` on L1's controller exactly as for L1 (`exits/src/msr.rs` `controller`), converting time with **01.TSC_OFFSET** — not `Vcpu::tsc_offset`, which reads the selected block (`vcpu.rs:496`) | `vlapic::write_msr` on L1's controller with 01.TSC_OFFSET: a TPR (808h) write changes L1's task priority (only CR8 is virtualized by V_INTR_MASKING [APM2 §15.21.2 p.554]); ICR sends L1-level IPIs from this vCPU; EOI retires L1's in-service vector (which an L1-level interrupt injected into L2, §7.3, relies on) | 2 |
| A11 | IA32_APIC_BASE 001B | `vlapic::intercepted()` | shared (L1's APIC) | L1's APIC base | L1's controller rules (a mode change applies to L1's APIC) | 2 |
| A12 | IA32_TSC_DEADLINE 06E0 | `vlapic::intercepted()` | shared (L1's APIC timer) | L1's armed deadline, in L1's TSC domain | armed against L1's TSC (01.TSC_OFFSET): the deadline compares with the processor's TSC, which in L1's world is L1's, not L2's offset view | 2 |
| A13 | MTRRcap 00FE | `exits::mtrr::intercepted()` (`exits/src/mtrr.rs:138-144`; `main.rs:651`) | shared (L1's virtual MTRRs) | L1's value (`ranges`) | `#GP` (read-only), as for L1 | 2 |
| A14 | MTRRdefType 02FF | as A13 | shared | L1's `Mtrrs` | L1's `Mtrrs` with L1's rules | 2 |
| A15 | MTRRphysBase/Mask 0200–020F | as A13 | shared | as A14 | as A14 | 2 |
| A16 | MTRR fixed 0250, 0258, 0259, 0268–026F | as A13 | shared | as A14 | as A14 | 2 |
| A17 | SYSCFG C001_0010 | as A13 (MTRR fields shadowed) | shared | as for L1 | as for L1 | 2 |
| A18 | AVIC doorbell C001_011B | `INTERCEPTED_MSRS` (refused) | — | `#GP` (as L1, `msr.rs` `refuse`) | `#GP` | 2 |
| A19 | MSRs outside the three MSRPM ranges | always intercepted under MSR_PROT [APM2 §15.11 p.539] | — | reaches here only with 12.MSR_PROT = 0 (else reflected, gotcha 23): the answer L1 gets today, `passthrough` (physical register; its `#GP` becomes `raise_in_l2(#GP)`) | same | 2 |
| A20 | Any other MSR arriving here (a stale L1 bit in a cached composed MSRPM after L1 edited its map while L2 ran, A-23; or a future L0 extra) | — | per register | VMLOAD-set MSRs (FS/GS base C000_0100/0101, KernelGsBase C000_0102, STAR/LSTAR/CSTAR/SFMASK C000_0081–0084, SYSENTER_CS/ESP/EIP 0174–0176): 01's save-area field (the physical register holds the host snapshot while L0 runs, `hot-path.md` §2); anything else: `passthrough` | same targets | 2 |
| A21 | Registers L0 does not intercept for L1 (IGNNE C001_0115, SMM_CTL C001_0116, DebugCtl, PMC/IBS MSRs, …) | — | shared | no exit unless 12 intercepts it (then reflected): hardware answers, as on bare metal | same | — |

---

## Section B — L0 bookkeeping and its lifetime

Per-CPU fields are those of `Nested`/`NestedHost` (`architecture.md` §2);
per-slot fields those of `Slot`. Rows B30–B36 are not in §2 and are required by
the tables above (Issue 10).

| # | Field | Scope | Set | Cleared / reset | Consumed by |
|---|---|---|---|---|---|
| B1 | `level` (L1 / L2{slot}) | CPU | L2 at §5 step 8 | L1 at the reflect (§6.1 step 4) and at `Nested::reset` (L1 INIT/startup, `exits/src/lib.rs:214-239`); stays L1 through VMEXIT_INVALID | the `Exits::run` closure on every exit and entry (`hot-path.md` §3.1) |
| B2 | `svm.efer_svme` | CPU | L1 EFER writes (§3.2) | 0 on INIT/startup; 1 → 0 drops every slot's VMCB12 identity and re-arms VMCB01's VMLOAD/VMSAVE/STGI/CLGI intercepts (§3.3) | NE-1; L1 SVM-instruction `#UD` |
| B3 | `svm.vm_cr` | CPU | L1 writes; L2 unreflected writes (A2) | INIT/startup (LOCK stays 0, SVMDIS cleared) | R_INIT (§7.6), EFER.SVME rule |
| B4 | `svm.vm_hsave_pa` | CPU | L1 writes; L2 unreflected writes (A3) | 0 on INIT/startup (§3.2) | NE-4 |
| B5 | `svm.gif` (hosts without VGIF) | CPU | 1 at L1's emulated STGI | 0 at every emulated `#VMEXIT` and VMEXIT_INVALID; 1 on reset | `inject` GIF term (§7.2) |
| B6 | `host.vmcb12` | CPU | §5 step 2, every VMRUN (before validation) | never cleared; meaningful while level = L2 and during the VMEXIT_INVALID completion | 01.RAX at the emulated exit (S74) |
| B7 | `host.next_rip` | CPU | §5 step 2 | as B6 | 01.RIP (S65) |
| B8 | `host.l1_if` | CPU | §5 step 2 | as B6 | `route.l1_intr` (§7.3) |
| B9 | `host.l1_tf` | CPU | §5 step 2 | as B6 | A19 `#DB` after the emulated exit (§6.1 step 3) |
| B10 | `lru` | CPU | slot hit or victim choice (§5 step 4) | — | slot selection |
| B11 | `view`, `tables`, `census` | CPU | bring-up (`Nested::new`) | — | `Advertised` limits (validation), composer, counters |
| B12 | `route.reflect[3]`, `route.decide[3]` | slot | nested entry when the I group is dirty or V_INTR_MASKING / VGIF / VMSAVE-virt inputs changed (`exit-routing.md` §A) | with the slot | the router on every L2 exit |
| B13 | `route.l1_intr` | slot | every nested entry (12.INTR, 12.V_INTR_MASKING, `host.l1_if`) | — | L2 entry path §5.1 step 4 |
| B14 | `route.high` | slot | — (carries no information; `exit-routing.md` Issue 1) | — | — |
| B15 | `block` (VMCB02) | slot | `Nested::new` → `create_auxiliary` | freed with the vCPU (`release`) | hardware |
| B16 | `vmcb12` {gpa, host, l0_epoch} | slot | slot miss; re-resolved when the composer/L0 epoch moved (§5 step 3) | LRU eviction, B2 clearing, `Nested::reset` | writeback pointer; SEC-1 |
| B17 | `merged` (MergedGroups) | slot | per group after its merge | "nothing cached" on miss/eviction; all dirty after VMEXIT_INVALID (§6.4); NP and IOPM groups dirty on epoch change | G-1 |
| B18 | `msrpm` {phys, source_gpa, source_generation} | slot | recomposed on base / generation / MSR_PROT / fold change (C71) | frames live as long as the slot | C71 |
| B19 | `iopm` (Direct / Copied) | slot | IOPM base change or epoch change (C70) | unused while 12.IOIO_PROT = 0 | C70 |
| B20 | `npt` (RootRef) | slot | NP group dirty, slot new, or composer epoch moved (C118) | released on eviction, 12.NP = 0, `Nested::reset` | C118 |
| B21 | `l2_pending` | slot | an L0-handled L2 exit with a valid 02.EXITINTINFO (§6.2 step 3, §6.3), with the next RIP for software events | consumed into 02.EVENTINJ at the next L2 entry (§5.1 step 5); cleared at the reflect (reported in EXITINTINFO, C102), at every nested entry (a new VMRUN starts from 12.EVENTINJ), at reset | C102, C117, C126 |
| B22 | `v_irq`: L1 / L0Window{l1_request} / Parked{l1_request, v_nmi} | slot | L1 at nested entry; L0Window when the Dynamic gate needs a window (§7.3); Parked while `l2_gif` = 0 without `vgif_l2` | back to L1 at the VINTR exit or at L2's emulated STGI; at the reflect the parked request is written to VMCB12 (F3) and the owner reset | C79, C82, `exit-routing.md` 64h |
| B23 | `l2_gif` | slot | 1 at every nested entry when `vgif_l2` is off (§5 step 7); L2's emulated STGI/CLGI (DEC-15) | — | C79, C82; L1-level injection gating (§4.2) |
| B24 | `flags.np` | slot | nested entry (C103) | — | C118, S85, `exit-routing.md` 400h |
| B25 | `flags.v_intr_masking` | slot | nested entry (C88) | — | C1/C2, `route.l1_intr` |
| B26 | `flags.vgif_l2` | slot | nested entry (C89) | — | C42/C43, C80 |
| B27 | `flags.vnmi_l2` | slot | nested entry (C90) | — | C82/C83, `exit-routing.md` 61h/74h |
| B28 | `flags.decode_assists` | slot | nested entry (`Advertised`) | — | emulation of unreflected CR8/VMLOAD etc. (decoder fallback when absent) |
| B29 | `flags.l2_nmi_window` | slot | L0 injects an L1-level NMI into L2 without `vnmi_l2` (§7.4) | when an IRET is proven retired (B31), at eviction, at reset | C26, `exit-routing.md` 74h |
| B30 | `flags.vmsave_virt_l2` (+ `vmsave_virt_requested` = 12's bit after masking) | slot | nested entry (C120) | — | C40/C41, `exit-routing.md` 82h/83h |
| B31 | `l2_iret_awaiting` (RIP) | slot | the 74h exit while `l2_nmi_window` | the next L2 exit whose 02.RIP differs (checked first thing in `Nested::exit`, mirroring `Pending::complete_iret`, `inject/src/lib.rs:216-221`) | B29 |
| B32 | `l2_svme` | slot | nested entry ← 12.EFER.SVME (= 1) | L2's unreflected EFER writes (A1) | S44 writeback; L2 SVM instructions (`exit-routing.md` 7Ah, 82h–85h) |
| B33 | `last_asid` | slot | after the flush-point test of each nested entry | slot miss (then any ASID is a flush point) | C73 (`nested-npt.md` §6.5) |
| B34 | `pending_tlb` | slot | unreflected L2 INVLPGA (03h, or 01h without FlushByAsid) | when published at the next L2 entry | C74 |
| B35 | `l1_spec_ctrl`, `l2_spec_ctrl`, `fold_armed` | slot | nested entry (S93); `l2_spec_ctrl` also by A9 | — | S93 writeback, C71, A9 |
| B36 | `eventinj_undelivered` | slot | when 12.EVENTINJ.V = 1 is merged | the first hardware entry of VMCB02 | A-19 EXITINTINFO (C102), EVENTINJ.V rule (C117) |
| B37 | `Vcpu` selected block (`BlockId`) | vCPU | `select(slot.block)` at §5 step 8 | `select(Primary)` at the reflect | `control()`/`save()` semantics (`modules.md` §2.1) |
| B38 | VMCB02 `Entry` (clean, TLB command) | slot block | soiled per G-2; TLB per C74 | reset after each publication | C74, C124 |

---

## Section C — Checklist: every nested-entry rule and the rows it touches

`architecture.md` §11. "01." rows refer to VMCB01's fields of the same offset.

| Rule | Check | Rows |
|---|---|---|
| NE-1 | L1 virtual EFER.SVME = 1 (`#UD`) | B2 (no VMCB12 row) |
| NE-2 | L1 CR0.PE = 1, not v86 (`#UD`) | 01.S61 (CR0), 01.S64 (RFLAGS.VM) |
| NE-3 | rAX aligned, < 2^PA (`#GP(0)`) | 01.S74 (RAX), 01.S6 (CS.L/D for the address size), B6 |
| NE-4 | virtual VM_HSAVE_PA ≠ 0 (`#GP(0)`) | B4 |
| NE-5 | VMCB12 page is ordinary L1 RAM (INV) | B16 |
| NE-6 | 12.EFER.SVME = 1 | S44 |
| NE-7 | CR0 CD/NW, CR0[63:32] | S61 |
| NE-8 | CR3 MBZ | S60 |
| NE-9 | CR4 MBZ incl. unadvertised features | S59 |
| NE-10 | DR6/DR7 [63:32] | S62, S63 |
| NE-11 | EFER MBZ incl. unadvertised features | S44 |
| NE-12 | LME ∧ PG ⇒ PAE ∧ PE; ¬(CS.L ∧ CS.D) | S44, S59, S61, S6 |
| NE-13 | VMRUN intercept set | C38 |
| NE-14 | MSRPM/IOPM last byte < 2^PA | C70, C71 |
| NE-15 | ASID ≠ 0, ASID < N | C73 |
| NE-16 | EVENTINJ legality | C117 (+ S44, S6, S61 for "possible in L2's mode"; C126 for the nRIP it consumes) |
| NE-17 | CET ⇒ WP; S_CET/SSP/ISST rules | S59, S61, S71, S72, S73 |
| NE-18 | NP ⇒ L1 CR0.PG; N_CR3 MBZ; G_PAT encodings | C103, C118, S85 (+ 01.S61) |
| NE-19 | PAE L2 without NP: PDPEs | S60 (+ C103, S59, S61, S44) |
| NE-20 | vNMI ⇒ NMI intercept | C90, C7 |
| NE-21 | VGIF, VMSAVE-virt, INVLPGB enable, pause filter: masked unless advertised | C80, C89, C120, C110, C63, C68, C69 |
| NE-22 | AVIC/x2AVIC, SEV/SEV-ES (INV)/SNP, GMET, SSS, ROGPT, PML, LBR/IBS/PMC, bus lock, VMSA, GHCB, ALLOW_LARGER_RAP: masked | C53, C54, C56, C57, C64, C75, C92, C93, C104–C109, C112, C114, C116, C119, C121, C122, C129, C133, C135, C136, C140, C142, C143, C145, C148, C149, C151, C152, C154–C156, C158, C159 |
| NE-23 | segments normalized, CPL forcing | S1–S16, S42 |
| NE-24 | paged real mode accepted | S61 |
| SEC-1 | L1 addresses only through L0's view | B16, C70, C71, C118; VMLOAD/VMSAVE operands (`exit-routing.md` 82h/83h, §D) |
| SEC-2 | VMCB02 intercepts ⊇ `L0_REQUIRED_02` | C6, C7, C24, C30, C32, C34, C37, C38, C39, C40–C44 (`exit-routing.md` §B) |
| SEC-3 | MSRPM02 ⊇ MSRPM01 | C71 |
| SEC-4 | N_CR3 ∈ {partition root, composed roots}; NP_ENABLE = 1 | C103, C118 |
| SEC-5 | ASID ∈ [BASE, BASE + N) | C73 |
| SEC-6 | unadvertised enables, AVIC, VMSA, GHCB = 0 | every "mask" row with VMCB02 = 0: C53–C58, C64–C67, C75, C81, C84, C87, C91–C93, C95, C97, C98, C104–C109, C111–C116, C119, C121–C123, C125, C129–C160 |
| SEC-7 | V_INTR_MASKING = 1 | C88 |
| SEC-8 | TSC_OFFSET = 01 + 12 | C72 |
| SEC-9 | composed entries obey I-3 | C118 (`nested-npt.md` §4) |
| SEC-10 | debug `invalid::check(VMCB02)` after every merge | G-8 (all rows) |

Masks this table applies that no NE-/SEC- id names: exception-intercept bits 2
and 9 (C5), IDLE_HLT (C65), 060h bit 10 and every other reserved/SBZ range
(A-02), SPEC_CTRL bits outside L1's view (S93); and the L0-computed CLEAR_RAP
(C76).

---

## Issues found in the design documents

| # | Document / section | Issue | How the tables above resolve it |
|---|---|---|---|
| 1 | `architecture.md` §1 I-2; §5 step 7 ("minus nothing") vs §7.6 | I-2 states VMCB02's intercepts ⊇ VMCB12's ∪ `L0_REQUIRED_02`, but §7.6 requires VMCB02 *not* to intercept SMI, and several VMCB12 bits must never reach hardware: exception bits 2 and 9 (undefined effect), the SEV-ES write traps, reserved bits, unadvertised vector-5 bits (IDLE_HLT, BUSLOCK, TLBSYNC without TlbiCtl). INIT has the same status as SMI: VMCB01 intercepts no physical INIT and L1-level INIT is decided at the L2 entry (§7.6). | VMCB02 = (12 ∩ `ACCEPTED`) ∖ `STRIP_02` ∪ `L0_REQUIRED_02` ∪ dynamic bits (C5, C8, C9, C53–C66; `exit-routing.md` §A). I-2 should be stated over `wants` = 12 ∩ `ACCEPTED` minus {SMI, INIT}. |
| 2 | `architecture.md` §1 I-4 vs DEC-04, DEC-15, DEC-19 | I-4 says VMCB01 is not modified while level = L2 except by the nested exit path. The design itself modifies it: the switch VMSAVEs the VMLOAD set into VMCB01 on every L2 exit (DEC-04), L2's emulated VMLOAD writes VMCB01's VMLOAD set (DEC-15), and L2's unreflected TSC/TSC_ADJUST writes change VMCB01.TSC_OFFSET (DEC-19 semantics, A7/A8). | G-9 lists the exceptions; I-4 should name them. |
| 3 | `architecture.md` §5 step 7 ("VMSAVE-virt = VMCB12's if advertised"), §4.2, DEC-15 | VMSAVE/VMLOAD virtualization performs its checks at execution time (NP enabled, hypervisor in 64-bit mode, SEV off) and reports a failure as `#VMEXIT(VMLOAD/VMSAVE)` [APM2 §15.33.1 p.610]. From L1's point of view these refer to VMCB12.NP and L1's mode. VMCB02 always has NP = 1 and L0 is always 64-bit, so copying the enable would let hardware perform a virtualized VMLOAD/VMSAVE through the partition root for an L1 that must get the check-failure exit (12.NP = 0 or L1 not in 64-bit mode). | C120 enables it only when the L1-view checks pass; otherwise the intercepts stay and 82h/83h are synthesized (`exit-routing.md` 82h). |
| 4 | `architecture.md` §6.1 step 2, §6.4; `hot-path.md` §7 | The VMCB01 fix-up leaves RFLAGS and the interrupt shadow untouched. The emulated VMRUN retires at the emulated `#VMEXIT`: RF must be cleared ("completion of VMRUN clears host RF", A19) and an interrupt shadow VMCB01 captured at the VMRUN exit (e.g. `sti; vmrun`) must not survive into L1's post-VMRUN instruction. | S64 (RF ← 0), C96 (shadow ← 0), G-3. |
| 5 | DEC-14 (SpecCtrl "field carried; see state-mapping.md"), §5 step 7 ("SPEC_CTRL … as mapped") | No mapping is given, and a plain copy is wrong: with SpecCtrl the processor applies the OR of the host and guest registers [APM2 §15.37.1 p.646], but under nesting the "host" register hardware ORs is L0's, so L1's own SPEC_CTRL (e.g. STIBP/SSBD) would silently stop applying while L2 runs; putting the OR into VMCB02 without interception would let L2 read L1's bits back as its own. | The fold (S93, A9, B35, C71): OR in VMCB02, L2's accesses intercepted only while L1's value is non-zero. Cheaper alternative for the architect: do not advertise SpecCtrl (L1 then switches SPEC_CTRL itself; VMCB02 takes VMCB01's live value and returns it at the exit). |
| 6 | `architecture.md` §5 step 7 / DEC-14 (silent); anchor A-15 | FRED save fields (8C0h–8FFh) and EXITINTDATA/EVENTINJDATA (170h/178h) are not addressed. Not carrying them is correct only if FRED is absent from L1's CPUID view — the same unstated precondition VMCB01 has today. | Mask/not carried (S113–S120, C155, C156); needs a decision: hide FRED from L1, or map these fields. |
| 7 | NE-22 (masks ALLOW_LARGER_RAP only); design silent on CLEAR_RAP | With ERAPS, host-mode and guest-mode return-address predictions are kept apart [APM2 §3.2.9 p.71]. Under nesting L1 and L2 both run in guest mode, so without a RAP clear at each level change L2 can consume L1's predictions and vice versa — isolation L1 has on bare metal. | C76: CLEAR_RAP on the first entry of each level after a level change (when the host has ERAPS), plus VMCB12's own request. Cost: one predictor clear per transition; the architect may accept the weaker isolation instead. |
| 8 | `hot-path.md` §7 (G_PAT row), §3.3 (qword copies at 068h and 4C8h) | G_PAT is written back to VMCB12 regardless of NP, but with VMCB12.NP = 0 L1 has no gPAT and its VMCB12.G_PAT is not a register the processor would write. The qword copies at 068h and 4C8h also carry bits that are not architectural outputs (068h bit 1, reserved bytes). | S85 (write back only when 12.NP = 1); C96–C98, S41–S43 (only bit 0 / the CPL byte are meaningful; the rest written as 0). |
| 9 | `architecture.md` §4.2 (`slot.l2_gif` "gates L1's V_IRQ/V_NMI requests for L2"), §5 step 7 | No mechanism is given. With VMCB02.VGIF_EN = 0 the hardware delivers VMCB02.V_IRQ/V_NMI whatever `l2_gif` says. | `VIrqOwner::Parked` withholds L1's V_IRQ/V_NMI while `l2_gif` = 0 (C79, C82, B22); L1-level injections are deferred by the gate (`exit-routing.md` 84h/85h). |
| 10 | `architecture.md` §2 (`Slot`, `SlotFlags`) | Fields the mapping needs are missing: `l2_svme`, `last_asid` (used by `nested-npt.md` §6.5), `pending_tlb`, `l1_spec_ctrl`/`l2_spec_ctrl`, `l2_iret_awaiting`, `eventinj_undelivered`, the Parked owner, `flags.vmsave_virt_l2`. | Section B, B29–B36. |
| 11 | `architecture.md` §5 step 5 (always-read set), DEC-09 | Fields covered by no clean bit (03Ch, 058h bits 40/41, 090h, 0B8h, 2E0h; the 060h bits outside Fig. 15-4's list) have no VMCB12 bit that could vouch that they are unchanged, so skipping them under another group's bit would run a stale value. | G-1: read on every nested entry (a few quadwords). |
| 12 | `modules.md` §2.1 (`control()`/`save()` return the selected block) and phase-0 task 0.6 (two audit categories) | A third category exists: state that belongs to L1's world or is shared by both levels whatever block is selected — the VMLOAD set (L2 instruction emulation must take FS/GS base from VMCB01), L1's TSC domain (vlapic time conversions for L2's x2APIC/TSC_DEADLINE accesses need VMCB01.TSC_OFFSET, but `Vcpu::tsc_offset` reads the selected block, `vcpu.rs:496`), and VMCB01.G_PAT for the `RootKey`. | S17–S24, S75–S82, A10, A12, C118; the audit needs the extra category. |
| 13 | DEC-10 ("VMCB02's map must be MSRPM12 ∪ MSRPM01") | When VMCB12.MSR_PROT = 0 the processor does not consult L1's map at all; OR-ing it in anyway creates exits for whatever bits L1's page happens to hold (functionally absorbed by the 7Ch evaluator, but a cost L1 did not ask for). | C71: MSRPM12 contributes only while 12.MSR_PROT = 1; a change of MSR_PROT recomposes. |
| 14 | DEC-27 (A-04 row), A-19 row | EVENTINJ.V is specified only for "the event was delivered"; the A-19 case, where the event is reported in EXITINTINFO without having been delivered, is not covered. Leaving V = 1 would inject it twice if L1 re-injects from EXITINTINFO without rewriting EVENTINJ. | C117: V ← 0 whenever the event left VMCB12's control (delivered or reported), subject to probe P-3. |
| 15 | `architecture.md` §7.8 | "Unreflected accesses are emulated against L1's controller TPR" covers only half of the V_INTR_MASKING = 0 semantics: a CR8 write then updates both the APIC TPR *and* V_TPR [APM2 §15.21.2 p.554], and V_TPR is what the emulated exit writes back to VMCB12. | C2, C78: 02.V_TPR is updated with L1's TPR. |
| 16 | DEC-14 table, NE-21/NE-22 | IdleHltIntercept (vector-5 bit 6) appears in neither the advertised list nor a masking rule; exception-intercept bits 2 and 9 and the SEV-ES write-trap bits have no NE rule either. | C65, C5, C53–C57 mask them; `exit-routing.md` Issue 6 explains why IDLE_HLT could never be produced by VMCB02 anyway. |
