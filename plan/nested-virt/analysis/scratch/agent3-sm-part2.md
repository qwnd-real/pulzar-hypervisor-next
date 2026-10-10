
---

## Table 2 — State-save area (non-SEV-ES; offsets relative to VMCB+400h)

The VMLOAD-set rows (FS, GS, LDTR, TR, STAR, LSTAR, CSTAR, SFMASK,
KernelGsBase, SYSENTER_CS/ESP/EIP) all follow one rule, **shared (DEC-04)**:
VMCB02's copy is never read by hardware (the switch VMLOADs VMCB01 before
`vmrun VMCB02`, `hot-path.md` §2), VMCB12's copy is not read at nested entry
(L1 loaded the values into its live registers with its own VMLOAD, A8), the
emulated `#VMEXIT` writes neither (L1's VMSAVE does that, B6, [APM2 §15.5.2
p.527]), and VMCB01 already holds L2's values after every L2 exit because the
switch VMSAVEs into it.

| # | Off (+400h) | Field | `svm` name (`save.rs`) | Clean | VMCB02 on nested entry | Validation on nested entry | VMCB12 on emulated #VMEXIT | VMCB01 on emulated #VMEXIT | During L2 run |
|---|---|---|---|---|---|---|---|---|---|
| S1 | 000h | ES.selector | `es.selector` | SEG | 12 | — | ← 02 | unch (L1's host ES, B4) | — |
| S2 | 002h | ES.attrib | `es.attributes` | SEG | 12 verbatim (unobserved attribute bits are tolerated [APM2 §15.5.1 p.525]) | NE-23: never rejected | ← 02 | unch | — |
| S3 | 004h | ES.limit | `es.limit` | SEG | 12 | — | ← 02 | unch | — |
| S4 | 008h | ES.base | `es.base` | SEG | 12 (hardware sign-extends; 31:0 implemented) | NE-23: canonicalized by hardware, not rejected | ← 02 | unch | — |
| S5 | 010h | CS.selector | `cs.selector` | SEG | 12 | — | ← 02 | unch | — |
| S6 | 012h | CS.attrib | `cs.attributes` | SEG | 12 verbatim | NE-12: EFER.LME ∧ CR0.PG ∧ CR4.PAE ∧ CS.L ∧ CS.D → INV (C12); NE-23 | ← 02 | unch | L2's CS.L/CS.D give the effective address size of L2's emulated VMLOAD/VMSAVE (DEC-15) |
| S7 | 014h | CS.limit | `cs.limit` | SEG | 12 | — (RIP beyond the limit is a `#GP` in L2, A18) | ← 02 | unch | — |
| S8 | 018h | CS.base | `cs.base` | SEG | 12 | NE-23 | ← 02 | unch | — |
| S9 | 020h | SS.selector | `ss.selector` | SEG | 12 | — | ← 02 | unch | — |
| S10 | 022h | SS.attrib | `ss.attributes` | SEG | 12 verbatim | NE-23 | ← 02 | unch | — |
| S11 | 024h | SS.limit | `ss.limit` | SEG | 12 | — | ← 02 | unch | — |
| S12 | 028h | SS.base | `ss.base` | SEG | 12 | NE-23 | ← 02 | unch | — |
| S13 | 030h | DS.selector | `ds.selector` | SEG | 12 | — | ← 02 | unch | — |
| S14 | 032h | DS.attrib | `ds.attributes` | SEG | 12 verbatim | NE-23 | ← 02 | unch | — |
| S15 | 034h | DS.limit | `ds.limit` | SEG | 12 | — | ← 02 | unch | — |
| S16 | 038h | DS.base | `ds.base` | SEG | 12 | NE-23 | ← 02 | unch | — |
| S17 | 040h | FS.selector | `fs.selector` | — | shared (DEC-04): not written | — | nw | already L2's value (switch VMSAVE, I-5) | lives in 01 for both levels; L0 code that needs L2's FS (emulating an L2 instruction with an FS override, DEC-18) must read 01, not 02 (Issue 12) |
| S18 | 042h | FS.attrib | `fs.attributes` | — | shared (DEC-04) | — | nw | L2's value | as S17 |
| S19 | 044h | FS.limit | `fs.limit` | — | shared (DEC-04) | — | nw | L2's value | as S17 |
| S20 | 048h | FS.base | `fs.base` | — | shared (DEC-04) | — | nw | L2's value | as S17 |
| S21 | 050h | GS.selector | `gs.selector` | — | shared (DEC-04) | — | nw | L2's value | as S17 |
| S22 | 052h | GS.attrib | `gs.attributes` | — | shared (DEC-04) | — | nw | L2's value | as S17 |
| S23 | 054h | GS.limit | `gs.limit` | — | shared (DEC-04) | — | nw | L2's value | as S17 |
| S24 | 058h | GS.base | `gs.base` | — | shared (DEC-04) | — | nw | L2's value | as S17 |
| S25 | 060h | GDTR.selector (reserved) | `gdtr.selector` | — | 0 (not copied) | mask | nw | unch | — |
| S26 | 062h | GDTR.attrib (reserved) | `gdtr.attributes` | — | 0 (not copied) | mask | nw | unch | — |
| S27 | 064h | GDTR.limit | `gdtr.limit` | DT | 12 (15:0 implemented) | — | ← 02 | unch | — |
| S28 | 068h | GDTR.base | `gdtr.base` | DT | 12 | — | ← 02 | unch | — |
| S29 | 070h | LDTR.selector | `ldtr.selector` | — | shared (DEC-04) | — | nw | L2's value ([APM2 §15.6 p.528]: the guest LDTR survives `#VMEXIT`) | as S17 |
| S30 | 072h | LDTR.attrib | `ldtr.attributes` | — | shared (DEC-04) | — | nw | L2's value | as S17 |
| S31 | 074h | LDTR.limit | `ldtr.limit` | — | shared (DEC-04) | — | nw | L2's value | as S17 |
| S32 | 078h | LDTR.base | `ldtr.base` | — | shared (DEC-04) | — | nw | L2's value | as S17 |
| S33 | 080h | IDTR.selector (reserved) | `idtr.selector` | — | 0 (not copied) | mask | nw | unch | — |
| S34 | 082h | IDTR.attrib (reserved) | `idtr.attributes` | — | 0 (not copied) | mask | nw | unch | — |
| S35 | 084h | IDTR.limit | `idtr.limit` | DT | 12 | — | ← 02 | unch | — |
| S36 | 088h | IDTR.base | `idtr.base` | DT | 12 | — | ← 02 | unch | — |
| S37 | 090h | TR.selector | `tr.selector` | — | shared (DEC-04) | — | nw | L2's value | as S17 |
| S38 | 092h | TR.attrib | `tr.attributes` | — | shared (DEC-04) | — | nw | L2's value | as S17 |
| S39 | 094h | TR.limit | `tr.limit` | — | shared (DEC-04) | — | nw | L2's value | as S17 |
| S40 | 098h | TR.base | `tr.base` | — | shared (DEC-04) | — | nw | L2's value | as S17 |
| S41 | 0A0h–0CAh | reserved | `reserved_0x0a0` | — | 0 | mask | nw — `hot-path.md` §3.3 copies the qword at 0C8h, whose bytes 0C8h–0CAh are these: copied from 02, i.e. 0 | unch | — |
| S42 | 0CBh | CPL | `cpl` | SEG | 12 & 3, with 12.CR0.PE = 0 → 0 and 12.RFLAGS.VM = 1 → 3 (A18, gotcha 19). Hardware forces the same; L0 applies it so that an A-19 exit, which writes back a never-run VMCB02, reports what hardware would | NE-23: normalize | ← 02 | unch (L1 executed VMRUN at CPL 0; B4 "CPL = 0" holds) | L0 reads L2's CPL from 02.CPL, never from a DPL |
| S43 | 0CCh | reserved | `reserved_0x0cc` | — | 0 | mask | nw (written as 02's 0 by the 0C8h qword copy) | unch | — |
| S44 | 0D0h | EFER | `efer` | CRx | 12 (SVME = 1 is guaranteed by NE-6) | **NE-6**: SVME = 0 → INV (C1, gotcha 2); **NE-11**: MBZ bits, incl. bits of features absent from L1's view (LMSLE, FFXSR, TCE, MCOMMIT, INTWB, UAIE, AIBRSE, EnhancedTlbi per `Advertised`) → INV (C8); **NE-12**: C9–C11 | ← 02 with SVME replaced by `slot.l2_svme` | unch (L1's EFER, B4) | L2's unreflected EFER writes are emulated (Section A1): 02.SVME stays 1, `slot.l2_svme` holds L2's value |
| S45 | 0D8h | reserved | `reserved_0x0d8` | — | 0 | mask | nw | unch | — |
| S46 | 0E0h | PERF_CTL0 | `perf_ctl0` | — | 0 (PMC virtualization off, C122: hardware neither loads nor saves S46–S57, S67–S69) | mask | nw | unch | PMC MSRs are shared live state (L0 intercepts none): L2 sees L1's counters, as on a CPU without PmcVirt |
| S47 | 0E8h | PERF_CTR0 | `perf_ctr0` | — | 0 | mask | nw | unch | as S46 |
| S48 | 0F0h | PERF_CTL1 | `perf_ctl1` | — | 0 | mask | nw | unch | as S46 |
| S49 | 0F8h | PERF_CTR1 | `perf_ctr1` | — | 0 | mask | nw | unch | as S46 |
| S50 | 100h | PERF_CTL2 | `perf_ctl2` | — | 0 | mask | nw | unch | as S46 |
| S51 | 108h | PERF_CTR2 | `perf_ctr2` | — | 0 | mask | nw | unch | as S46 |
| S52 | 110h | PERF_CTL3 | `perf_ctl3` | — | 0 | mask | nw | unch | as S46 |
| S53 | 118h | PERF_CTR3 | `perf_ctr3` | — | 0 | mask | nw | unch | as S46 |
| S54 | 120h | PERF_CTL4 | `perf_ctl4` | — | 0 | mask | nw | unch | as S46 |
| S55 | 128h | PERF_CTR4 | `perf_ctr4` | — | 0 | mask | nw | unch | as S46 |
| S56 | 130h | PERF_CTL5 | `perf_ctl5` | — | 0 | mask | nw | unch | as S46 |
| S57 | 138h | PERF_CTR5 | `perf_ctr5` | — | 0 | mask | nw | unch | as S46 |
| S58 | 140h–147h | (not listed in Table B-2; XSS in the VMSA) | `reserved_0x140` | — | 0 | mask | nw | unch | — |
| S59 | 148h | CR4 | `cr4` | CRx | 12 | **NE-9**: MBZ bits incl. features absent from L1's CPUID view → INV (C5); **NE-17**: CR4.CET ∧ ¬CR0.WP → INV (C18) | ← 02 | unch | L2 writes CR4 natively unless 12 intercepts |
| S60 | 150h | CR3 | `cr3` | CRx | 12 | **NE-8**: MBZ bits by L2's paging mode and L1's PA width → INV (C4); **NE-19**: 12.NP = 0 ∧ L2 in PAE paging → read the four PDPEs at 12.CR3 through L1's physical view; reserved bits → INV (C21, A-06) | ← 02 | unch | 12.NP = 0: CR3 is L1-physical and walked through the partition root |
| S61 | 158h | CR0 | `cr0` | CRx | 12 | **NE-7**: CD = 0 ∧ NW = 1 → INV (C2); 63:32 ≠ 0 → INV (C3); **NE-24**: PE = 0 ∧ PG = 1 accepted (gotcha 18); NE-17 (C18) | ← 02 | unch | — |
| S62 | 160h | DR7 | `dr7` | DRx | 12 | **NE-10**: 63:32 ≠ 0 → INV (C7) | ← 02 | **← 0x400** (all breakpoints disabled; B4, A-31); soil DRx | DR0–DR3 are shared live state (not in the VMCB) |
| S63 | 168h | DR6 | `dr6` | DRx | 12 | **NE-10**: 63:32 ≠ 0 → INV (C6) | ← 02 | **← 02.DR6** (L2's value persists, A-12, DEC-27); soil DRx | — |
| S64 | 170h | RFLAGS | `rflags` | unc | 12 | — (no listed check) | ← 02 | **RF ← 0** (VMRUN has completed on the host side, A19; Issue 4); other bits unch (L1's IF/TF were captured in `NestedHost.l1_if`/`l1_tf`) | L2's RF/TF act on its first instruction in hardware (A19) |
| S65 | 178h | RIP | `rip` | unc | 12 | — (out-of-limit or non-canonical → `#GP` inside L2, A18) | ← 02 (undefined after `#DF`/SHUTDOWN, written anyway) | **← `host.next_rip`** (B4) | L0 handlers advance 02.RIP with `Completion` |
| S66 | 180h–1BFh | reserved | `reserved_0x180` | — | 0 | mask | nw | unch | — |
| S67 | 1C0h | INSTR_RETIRED_CTR | `instructions_retired` | — | 0 | mask | nw | unch | as S46 |
| S68 | 1C8h | PERF_CTR_GLOBAL_STS | `performance_status` | — | 0 | mask | nw | unch | as S46 |
| S69 | 1D0h | PERF_CTR_GLOBAL_CTL | `performance_control` (u32) + `reserved_0x1d4` — the anchor gives a qword, the crate a doubleword (`save.rs:160-169`) | — | 0 | mask | nw | unch | as S46 |
| S70 | 1D8h | RSP | `rsp` | unc | 12 | — | ← 02 | unch (L1's RSP, B4) | — |
| S71 | 1E0h | S_CET | `s_cet` | CET | 12 | **NE-17**: reserved S_CET bits (per L1's CET view) → INV (C17) | ← 02 | unch | U_CET and PL0–3_SSP are not in this layout: shared live state |
| S72 | 1E8h | SSP | `ssp` | CET | 12 (hardware canonicalizes) | NE-17 | ← 02 | unch | — |
| S73 | 1F0h | ISST_ADDR | `isst_addr` | CET | 12 (hardware canonicalizes) | NE-17 | ← 02 | unch | — |
| S74 | 1F8h | RAX | `rax` | unc | 12 | — | ← 02 | **← `host.vmcb12`** (the GPA L1 passed in rAX, B4) | L0's emulations return results in 02.RAX and the register block |
| S75 | 200h | STAR | `star` | — | shared (DEC-04) | — | nw | L2's value | an MSR access L0 has to emulate for L2 (stale composed MSRPM bit, `exit-routing.md` 7Ch) is performed on 01's field, never on the physical register, which holds the host snapshot while L0 runs |
| S76 | 208h | LSTAR | `lstar` | — | shared (DEC-04) | — | nw | L2's value | as S75 |
| S77 | 210h | CSTAR | `cstar` | — | shared (DEC-04) | — | nw | L2's value | as S75 |
| S78 | 218h | SFMASK | `sfmask` | — | shared (DEC-04) | — | nw | L2's value | as S75 |
| S79 | 220h | KernelGsBase | `kernel_gs_base` | — | shared (DEC-04) | — | nw | L2's value | as S75 |
| S80 | 228h | SYSENTER_CS | `sysenter_cs` | — | shared (DEC-04) | — | nw | L2's value | as S75 |
| S81 | 230h | SYSENTER_ESP | `sysenter_esp` | — | shared (DEC-04) | — | nw | L2's value | as S75 |
| S82 | 238h | SYSENTER_EIP | `sysenter_eip` | — | shared (DEC-04) | — | nw | L2's value | as S75 |
| S83 | 240h | CR2 | `cr2` | CR2 | 12 | — | ← 02 | **← 02.CR2** (A-12, DEC-27); soil CR2 | a `raise_in_l2(#PF)` not intercepted by 12 writes 02.CR2; an intercepted one leaves it and reports the address in EXITINFO2 (gotcha 32) |
| S84 | 248h–267h | reserved | `reserved_0x248` | — | 0 | mask | nw | unch | — |
| S85 | 268h | G_PAT | `g_pat` | NP | L0: 12.NP = 1 → 12 (`nested-npt.md` §4.4); 12.NP = 0 → 01.G_PAT (L1's PAT, E8) | **NE-18**: 12.NP = 1 ∧ (unsupported type encoding ∨ reserved bits) → INV (C27); 12.NP = 0 → not checked (gotcha 39) | 12.NP = 1: ← 02 (A-11, DEC-27); 12.NP = 0: nw (no gPAT exists for L1 then; Issue 8) | 12.NP = 0: **← 02.G_PAT** (L2's PAT writes were L1's, E8), soil NP; 12.NP = 1: unch | L2's unreflected PAT MSR accesses read/write 02.G_PAT (Section A6); 01.G_PAT is part of the composed `RootKey` |
| S86 | 270h | DBGCTL | `dbgctl` | LBR | 0 (LBR virtualization off, C119) | mask | nw | unch | DebugCtl is shared live state. `emulate/src/retire.rs:177` reads the selected block's `dbgctl`, which hardware maintains for neither block (true for VMCB01 today as well) |
| S87 | 278h | BR_FROM | `br_from` | LBR | 0 | mask | nw | unch | as S86 |
| S88 | 280h | BR_TO | `br_to` | LBR | 0 | mask | nw | unch | as S86 |
| S89 | 288h | LASTEXCPFROM | `last_excp_from` | LBR | 0 | mask | nw | unch | as S86 |
| S90 | 290h | LASTEXCPTO | `last_excp_to` | LBR | 0 | mask | nw | unch | as S86 |
| S91 | 298h | DBGEXTNCTL | `dbgextnctl` | — | 0 | mask | nw | unch | as S86 |
| S92 | 2A0h–2DFh | reserved | `reserved_0x2a0` | — | 0 | mask | nw | unch | — |
| S93 | 2E0h | SPEC_CTRL | `spec_ctrl` | — | Host with SpecCtrl (advertised, DEC-14): `slot.l2_spec_ctrl` ← 12, `slot.l1_spec_ctrl` ← 01.SPEC_CTRL, 02 ← 12 ∪ `l1_spec_ctrl` (the OR of host and guest registers L1 is entitled to [APM2 §15.37.1 p.646]); the *fold* is armed iff `l1_spec_ctrl` ≠ 0 and then adds SPEC_CTRL (48h) read+write to MSRPM02. Host without SpecCtrl: field unused (SPEC_CTRL is shared live state) | bits L1's CPUID view does not define: mask | ← `slot.l2_spec_ctrl` if the fold is armed, else ← 02 | unch (L1's value; hardware restored L1's guest register at L1's exit) | fold armed: L2's SPEC_CTRL accesses exit and are emulated against `slot.l2_spec_ctrl` (Section A9); Issue 5 |
| S94 | 2E8h–66Fh | reserved | `reserved_0x2e8` | — | 0 | mask | nw | unch | — |
| S95 | 670h–76Fh | LBR_STACK_FROM/TO | `lbr_stack` | — | 0 | mask | nw | unch | as S86 |
| S96 | 770h | LBR_SELECT | `lbr_select` | — | 0 | mask | nw | unch | as S86 |
| S97 | 778h | IBS_FETCH_CTL | `ibs_fetch_ctl` | — | 0 (IBS virtualization off, C121) | mask | nw | unch | IBS MSRs are shared live state |
| S98 | 780h | IBS_FETCH_LINADDR | `ibs_fetch_linear_address` | — | 0 | mask | nw | unch | as S97 |
| S99 | 788h | IBS_OP_CTL | `ibs_op_ctl` | — | 0 | mask | nw | unch | as S97 |
| S100 | 790h | IBS_OP_RIP | `ibs_op_rip` | — | 0 | mask | nw | unch | as S97 |
| S101 | 798h | IBS_OP_DATA | `ibs_op_data` | — | 0 | mask | nw | unch | as S97 |
| S102 | 7A0h | IBS_OP_DATA2 | `ibs_op_data2` | — | 0 | mask | nw | unch | as S97 |
| S103 | 7A8h | IBS_OP_DATA3 | `ibs_op_data3` | — | 0 | mask | nw | unch | as S97 |
| S104 | 7B0h | IBS_DC_LINADDR | `ibs_dc_linear_address` | — | 0 | mask | nw | unch | as S97 |
| S105 | 7B8h | IBS_BRTGT_RIP | `ibs_branch_target_rip` | — | 0 | mask | nw | unch | as S97 |
| S106 | 7C0h | IBS_FETCH_EXTD_CTL | `ibs_fetch_extended_ctl` | — | 0 | mask | nw | unch | as S97 |
| S107 | 7C8h | IBS_FETCH_CTL2 | — (inside `reserved_0x7c8`) | — | 0 | mask | nw | unch | as S97 |
| S108 | 7D0h | IBS_OP_CTL2 | — (inside `reserved_0x7c8`) | — | 0 | mask | nw | unch | as S97 |
| S109 | 7D8h | IBS_BUFFER_BASE | — (inside `reserved_0x7c8`) | — | 0 | mask | nw | unch | as S97 |
| S110 | 7E0h | IBS_BUFFER_SIZE (dword) | — (inside `reserved_0x7c8`) | — | 0 | mask | nw | unch | as S97 |
| S111 | 7E4h | IBS_BUFFER_TAIL (dword) | — (inside `reserved_0x7c8`) | — | 0 | mask | nw | unch | as S97 |
| S112 | 7E8h–8BFh | reserved | — (inside `reserved_0x7c8`) | — | 0 | mask | nw | unch | — |
| S113 | 8C0h | FRED_RSP1 | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| S114 | 8C8h | FRED_RSP2 | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| S115 | 8D0h | FRED_RSP3 | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| S116 | 8D8h | FRED_STKLVLS | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| S117 | 8E0h | FRED_SSP1 | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| S118 | 8E8h | FRED_SSP2 | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| S119 | 8F0h | FRED_SSP3 | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| S120 | 8F8h | FRED_CONFIG | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| S121 | 900h–BFFh | reserved | — (inside `reserved_0x7c8`) | — | 0 | mask | nw | unch | — |

