### 2.2 Suite "surface" (phase 1)

Everything L1 can do before an L2 exists: the CPUID and MSR personality, the
SVM instructions executed by L1, and every `VMRUN` fault and consistency check.
In phase 1 every `VMRUN` that passes its faults ends in the emulated
`VMEXIT_INVALID` (`phases/phase-01-svm-surface.md` task 1.9), so the negative
tests identify *which* rule fired through H1's `invalid_by_rule` counter; from
phase 2 on the same tests also run their positive control, which must enter
L2 and report.

**Advertisement table used by SURF-CPUID-02** (Fn8000_000A_EDX bits; each
∩ the host's bit from the feature record; bit positions per anchor V-03/V-04):

| From phase | Bits advertised |
|---|---|
| 1 | NRIPS (3), VmcbClean (5), FlushByAsid (6), DecodeAssists (7) |
| 2 | + VMSAVEvirt (15), TlbiCtl (24) |
| 3 | + NP (0) (task 3.10) |
| 4 | + VGIF (16), vNMI (25) (task 4.4) |
| 5 | + PauseFilter (10), PauseFilterThreshold (12) (task 5.3) |
| never | LbrVirt (1), SVML (2), TscRateMsr (4), AVIC (13), GMET (17), x2AVIC (18), SSSCheck (19), SpecCtrl (20, DEC-28), ROGPT (21), bit 23, IbsVirt (26), bit 27, NestedVirtVmcbAddrChk (28), BusLockThreshold (29), IdleHltIntercept (30, DEC-14), bits 8, 9, 11, 14, 22, 31 |

(The design names the advertisement phase only for NP, VGIF/vNMI and the pause
filter; the rows for phases 1 and 2 are this plan's reading — see the last
section.) With the `fallbacks` build VGIF, vNMI, VMSAVEvirt and FlushByAsid are
never advertised.

#### 2.2.1 CPUID (`architecture.md` §3.1, DEC-14, `exit-routing.md` §D 72h)

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| SURF-CPUID-01 | 1 | P | nested build | L1 `CPUID` Fn8000_0001 on every CPU | ECX[2] (SVM) = 1; ECX[12] (SKINIT) = 0; every other bit equal to the host record | §3.1, OQ-6, 72h (§D) |
| SURF-CPUID-02 | 1 | P | nested build; `host.*` from the feature record | `CPUID` Fn8000_000A on every CPU | EAX = host EAX (SvmRev); EBX = N = min(host NASID − 2, 32 767) (`modules.md` §12) and equal to H1's `l2_asid_count`; ECX = 0; EDX = host EDX ∩ the table above for the configured phase; identical on every CPU | DEC-14, DEC-08, §3.1 |
| SURF-CPUID-03 | 1 | P | nested build | `CPUID` Fn8000_001F | EAX bits 1–4 (SEV, SEV-ES, SNP, VMPL) = 0 | DEC-14 "SEV (Fn8000_001F) no" |
| SURF-CPUID-04 | 1 | P | nested build | `CPUID` Fn8000_0008 | PA width equals the host record (it bounds every L1 address check, §3.1) | §3.1 |

#### 2.2.2 L1-virtual SVM MSRs (`architecture.md` §3.2, `state-mapping.md` BK2–BK5)

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| SURF-EFER-01 | 1 | A | fresh CPU after start-up | `RDMSR EFER`; `WRMSR EFER` with SVME = 1; `RDMSR EFER` | first read SVME = 0 (the probe has not set it yet); after the write SVME = 1; LME/LMA/NXE/SCE unchanged; L1 keeps running (hardware SVME stays 1, C1) | BK2, §3.2 EFER |
| SURF-EFER-02 | 1 | A | SVME = 0; `WRMSR VM_CR` with SVMDIS = 1 | `WRMSR EFER` setting SVME | `#GP(0)`, EFER unchanged (`current-state.md` S3) | §3.2, gotcha 42, task 1.4 |
| SURF-EFER-03 | 1 | A | long mode | `WRMSR EFER` (a) clearing LMA only, (b) each bit outside the probe's `efer_valid_mask()` (computed from Fn8000_0001/Fn8000_0008/leaf 7 per APM2 §3.1.7), (c) EnhancedTlbi (bit 24) when not in L1's view | `#GP(0)` in each case, EFER unchanged | S3 fixes, task 1.4 |
| SURF-EFER-04 | 1 | A | SVME = 1, then `WRMSR EFER` clearing SVME | execute VMRUN, VMLOAD, VMSAVE, STGI, CLGI, INVLPGA, SKINIT (valid operands) | `#UD` for each (gotcha 1); **[H]** from phase 2: every slot's VMCB12 identity dropped (H2 slot records show no `vmcb12`) | BK2, BK16, §3.3, §D 7Ch EFER |
| SURF-VMCR-01 | 1 | A | fresh CPU | `RDMSR VM_CR` | DPD = R_INIT = DIS_A20M = LOCK = SVMDIS = 0 | MS2 (L1), §3.2 |
| SURF-VMCR-02 | 1 | A | SVME = 0 | `WRMSR VM_CR` with DPD, R_INIT, DIS_A20M = 1; read back; write with a reserved bit; write LOCK = 1 | the three bits read back 1; reserved bit → `#GP(0)`; LOCK write: no fault, LOCK reads 0 (§3.2 "LOCK never set") | BK3, §3.2 |
| SURF-VMCR-03 | 1 | A | SVME = 1 | `WRMSR VM_CR` with SVMDIS = 1 | `#GP(0)`; VM_CR unchanged (gotcha 42) | BK3 |
| SURF-HSAVE-01 | 0 | A | fresh CPU (also in suite `off`, §5) | `RDMSR VM_HSAVE_PA`; write a valid page P; read; write P+8; write `1 << PA` | initial 0; reads P; `#GP(0)` for bits 11:0 ≠ 0 and for ≥ 2^PA, value stays P; **[H]** H1's physical VM_HSAVE_PA of this CPU is pulzar's own host-save page, never P (DEC-03, S1) | BK4, phase-0 task 0.1 |
| SURF-KEY-01 | 1 | A | — | `RDMSR SVM_KEY`; `WRMSR SVM_KEY` 0x1234 | read 0; write no fault; read 0 | §3.2, MS4 (L1) |
| SURF-RATIO-01 | 1 | A | — | `RDMSR`/`WRMSR TSC_RATIO` (C000_0104h) | `#GP(0)` both (TscRateMsr not advertised) | §3.2 |
| SURF-MSRRESET-01 | 1 | A | AP sets SVME = 1, VM_CR.R_INIT = 1, VM_HSAVE_PA = P | coordinator sends INIT-SIPI-SIPI to the AP; the AP re-reads the three MSRs | SVME = 0, VM_CR = 0, VM_HSAVE_PA = 0 (§3.2 "reset on INIT/startup") | BK2–BK5 reset, §D "INIT/startup" |

#### 2.2.3 SVM instructions executed by L1 (`architecture.md` §4.1, `exit-routing.md` §D)

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| SURF-UD-01 | 1 | A | SVME = 0 | VMRUN, VMLOAD, VMSAVE, STGI, CLGI, INVLPGA, SKINIT (each with valid operands); VMMCALL with RAX/RDX not pulzar's | `#UD` at the instruction, RIP unchanged, no state change (gotcha 1, A2) | NE-1, §D 7Ah/80h–86h |
| SURF-UD-02 | 1 | A | SVME = 1; L1 switched to real mode (PE = 0), then to virtual-8086 mode | VMRUN with a valid VMCB12 | real mode: `#UD` (NE-2); virtual-8086 mode: the fault the oracle run (§2.7.6) records on the real CPU — v86 code runs at CPL 3, so hardware raises its own fault before any intercept and L0 never sees the instruction | NE-2 |
| SURF-GP-01 | 1 | A | SVME = 1; L1 code at CPL 3 | VMRUN, VMLOAD, VMSAVE, STGI, CLGI, INVLPGA | `#GP(0)` delivered by hardware before any intercept (A1, V-12); **[H]** H1 shows no 80h–85h/7Ah L1 exit for them | §4.1 (CPL>0) |
| SURF-VMRUN-01 | 1 | A | SVME = 1, valid VMCB12 at GPA V | (a) RAX = V + 0x10; (b) RAX = `1 << PA`; (c) compatibility mode, RAX = 0xDEAD_0000_0000_0000 \| V (V < 4 GiB); (d) 64-bit mode with a 67h prefix (`67 0F 01 D8`), same RAX | (a), (b): `#GP(0)`, no VMCB12 byte changed; (c), (d): the upper half is ignored — the `VMRUN` proceeds on V (phase 1: INVALID-OK with L1 RAX = V; phase ≥ 2: L2 runs and the reflect leaves L1 RAX = V, the truncated GPA) | NE-3, gotcha 17, BK6 |
| SURF-VMRUN-02 | 1 | P | valid VMCB12; `WRMSR VM_HSAVE_PA` 0 | VMRUN | per `expect.p1` (default DEC-27): `#GP(0)`, VMCB12 unchanged | NE-4, DEC-27 A-01, P-1 |
| SURF-VMRUN-03 | 1 | A | SVME = 0, RAX misaligned | VMRUN | `#UD` (step 1 precedes step 3, `architecture.md` §5) | §5 step 1 order, A-28 |
| SURF-VMRUN-04 | 1 | P | `T-VMCB` (`P64`, NP = 0) | `RUN(V)` | phase 1: INVALID-OK, **[H]** `invalid_by_rule[phase1]` + 1; phase ≥ 2: L2 reports (81h), REFLECT-OK | task 1.9, §6.4 |
| SURF-VMRUN-05 | 1 | A | valid VMCB12 made invalid by EFER.SVME = 0 (so the result is INVALID in every phase); L1 has a self-IPI of vector 0x41 pending, IF = 1 at VMRUN through `sti; vmrun` | `cli; clgi; send self-IPI 0x41; sti; vmrun; stgi; nop; nop` | INVALID-OK; the 0x41 handler runs once, with its frame RIP = the first `nop` — proving GIF = 0 until `stgi` (the interrupt did not arrive before `stgi`) and that the `sti` shadow did not survive the emulated exit (a surviving shadow would put the frame RIP on the second `nop`) | G-3, CA96 (01 ← 0), CA80 (V_GIF ← 0), BK5, SA64 |
| SURF-VMRUN-06 | 1 | A | as SURF-VMRUN-05; L1 RFLAGS.TF = 1 at `VMRUN` (set with `popf` two instructions earlier, TF handler counts) | VMRUN | INVALID-OK; exactly one `#DB` trap with DR6.BS = 1 and frame RIP = the instruction after `VMRUN` (A19) | G-3 (A19 `#DB`), BK9 |
| SURF-VMRUN-07 | 1 | A | two different invalid VMCB12s at V1, V2 | `RUN(V1)` from address X1, then `RUN(V2)` from X2 | first exit: L1 at X1+3, RAX = V1; second: X2+3, RAX = V2 | BK6, BK7 (`NestedHost` captured per VMRUN) |

#### 2.2.4 VMLOAD/VMSAVE, STGI/CLGI, INVLPGA, SKINIT, VMMCALL from L1

Each test in this group runs twice on hosts with the hardware accelerator:
once with the normal build (VMSAVE-virt / VGIF in VMCB01, no exit, **[H]** H1
shows zero 82h–85h L1 exits) and once with the `fallbacks` build (emulated,
H1 shows the exits).

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| SURF-VMLS-01 | 1 | A | SVME = 1; page A zeroed; L1 has FS/GS base, KernelGsBase, STAR, LSTAR, CSTAR, SFMASK, SYSENTER_CS/ESP/EIP, TR and LDTR (with a probe descriptor) set to known values | `VMSAVE A` | A's 12 VMLOAD-set items (selector, attributes, limit, base for FS/GS/TR/LDTR; the eight MSR fields) equal the live values; nothing else in A written | §4.1 VMSAVE, DEC-04, 83h (§D) |
| SURF-VMLS-02 | 1 | A | page B with different values for all 12 items | `VMLOAD B`; read the live state (`RDMSR` of the MSRs, `STR`, `SLDT`, an FS-relative load of a known pattern) | the live state equals B's items; CR/segment state outside the set unchanged | §4.1 VMLOAD, 82h (§D) |
| SURF-VMLS-03 | 1 | A | — | `VMLOAD`/`VMSAVE` with RAX misaligned; with RAX = `1 << PA`; in compatibility mode with RAX upper half garbage | `#GP(0)`, `#GP(0)`, the operand is EAX (V-08, V-13) | §4.1 |
| SURF-VMLS-04 | 1 | P | operand = a `CHUNK` page; a `HOLE` page; the `E1000E_BAR0` page (an interposed device) | `VMSAVE`, then read the page; `VMLOAD` from it; read the live state | no fault; the chunk and hole pages still read zeros (writes dropped); after VMLOAD every VMLOAD-set item is 0 (zeros read); for the device page the same zeros/dropped rule of §10, no L0 stop, and the device's receive-address registers unchanged (§10, DEC-15, `exit-routing.md` Issue 8; see the last section for the VMSAVE-virt case) | §10, SEC-1 |
| SURF-GIF-01 | 1 | A | IF = 1 | `clgi; send self-IPI 0x42; nop ×4; stgi; nop` | no 0x42 delivery before `stgi`; exactly one delivery with frame RIP = the `nop` after `stgi` | §7.2, task 1.6/1.7, 84h/85h (§D) |
| SURF-GIF-02 | 1 | A | IF = 1 | `clgi; send self-NMI; nop ×4; stgi; nop` | NMI handler runs once with frame RIP = the instruction after `stgi`; with vNMI hosts **[H]** no 84h exit; with `fallbacks` (no vNMI) **[H]** exactly one STGI exit (the STGI intercept set while the NMI was owed, DEC-12) | §7.2, DEC-12, task 1.7 |
| SURF-GIF-03 | 1 | P (destructive) | an AP: `clgi; sti`; a self-IPI pending | `hlt` | the AP stays halted: **[H]** H1(AP) exit count does not rise over 100 ms (no wake storm: `Exits::wakeable` has the GIF term, §7.2); the AP is then lost for the run (on hardware too, nothing but reset leaves this state) | §7.2 `wakeable`, 78h (§D) |
| SURF-INVLPGA-01 | 1 | A | SVME = 1; L1 maps VA X → page P1, touches X, then rewrites its own PTE to P2 without `invlpg` | `invlpga` with RAX = X, ECX = 0 | the next read of X returns P2's marker (ECX = 0 flushes L1's own translations, D3) | §4.1 INVLPGA, 7Ah (§D), DEC-08 |
| SURF-INVLPGA-02 | 1 | A | — | `invlpga` with ECX = 1, N − 1, N, 0xFFFF_FFFF; in compatibility mode with RAX upper half garbage | no fault in any case (a ≥ N is a no-op, §4.1); **[H]** H1 shows the exits; phase ≥ 3: each counts as an L1 flush point (`flush_points.invlpga` + 1) | §4.1, `nested-npt.md` §6.5 |
| SURF-SKINIT-01 | 1 | A | SVME = 1 | `skinit` (EAX = a page) | `#UD` (not advertised) | §4.1, 86h (§D), OQ-6 |
| SURF-VMMCALL-01 | 1 | P | nested build | on the coordinator and on an AP: `vmmcall` with RAX = 0x1234, RDX = 0x5678 | `#UD` in L1, RIP unchanged; the CPU keeps running (today such a call stops the vCPU, `crates/exits/src/lib.rs:396-404`) | §4.1 VMMCALL, 81h (§D), DEC-21 |
| SURF-VMMCALL-02 | 1 | P | nested build | `PULZ` `APIC_DUMP` from L1 | answered with status Ok and a filled buffer, as today | 81h (§D) |
| SURF-VMMCALL-03 | 1 | P | portal retired (phase B) | `vmmcall` with RDX = each portal `Notification` marker, on the coordinator and on an AP | `#UD` in L1, CPU keeps running (the portal no longer exists; see the last section for the ambiguity in `architecture.md` §4.1) | §4.1 |

#### 2.2.5 Consistency checks as negative tests (`architecture.md` §11)

Every row starts from `T-VMCB` with `P64` (NP = 0) unless noted and introduces
exactly one violation. **Expected:** INVALID-OK and **[H]**
`invalid_by_rule[NE-n]` + 1 (phase 1 and later). **Positive control** (Ph ≥ 2,
and for NP-dependent rows Ph ≥ 3): the same VMCB12 without the violation, or
with the boundary value given, enters L2 and reports. The oracle run (§2.7.6)
executes the architectural rows (kind A) on the real CPU with the same
VMCB12s.

| Id | Kind | Rule | Violations (one sub-case each) | Boundary / control that must be accepted | Covers |
|---|---|---|---|---|---|
| SURF-NE-05 | P | NE-5 | VMCB12 GPA = a `CHUNK` page; = a `HOLE` page; = the last page below `ABOVE_PA` when it is not RAM; = the `LAPIC` page (MMIO) | — | NE-5, BK16, SEC-1; for `CHUNK` the EXITCODE write is dropped (the page still reads 0; §5 step 3); for `LAPIC` only "L1 resumes after `VMRUN` with RAX = GPA, no L0 stop" is checked (the EXITCODE write goes to the emulated controller, as it would reach the device on hardware) |
| SURF-NE-06 | A | NE-6 | 12.EFER.SVME = 0 | — | NE-6, C1, gotcha 2, SA44 |
| SURF-NE-07 | A | NE-7 | CR0.CD = 0 ∧ NW = 1; CR0 bit 32; CR0 bit 63 | CR0.CD = 1 ∧ NW = 1 accepted | NE-7, C2, C3, SA61 |
| SURF-NE-08 | A | NE-8 | long-mode CR3 with bit b set, for every b in [PA, 63]; PAE CR3 (`PPAE`) with bit 32 set; legacy CR3 with bit 32 set | CR3 = the highest page below 2^PA | NE-8, C4, SA60 |
| SURF-NE-09 | A | NE-9 | CR4 with bit b set, for every b outside the probe's `cr4_valid_mask()` (from leaves 1, 7, Fn8000_0001; e.g. LA57 without LA57, CET without CET, PKE without PKU) | every valid CR4 bit individually (with the modes it needs) | NE-9, C5, SA59 |
| SURF-NE-10 | A | NE-10 | DR6 bit 32; DR7 bit 32 | DR6 = 0xFFFF_0FF0, DR7 = 0x400 | NE-10, C6, C7, SA62, SA63 |
| SURF-NE-11 | A | NE-11 | EFER with bit b set, for every b outside `efer_valid_mask()`; LMSLE/FFXSR/TCE/MCOMMIT/INTWB/UAIE/AIBRSE/EnhancedTlbi each when absent from L1's view | every valid EFER bit | NE-11, C8, SA44 |
| SURF-NE-12 | A | NE-12 | LME ∧ PG ∧ ¬PAE (C10); LME ∧ PG ∧ ¬PE (C11); LME ∧ PG ∧ PAE ∧ CS.L ∧ CS.D (C12) | LME ∧ PG ∧ PAE ∧ CS.L ∧ ¬CS.D | NE-12, C10–C12, SA6, SA44, SA59, SA61 (C9 untestable on a long-mode CPU) |
| SURF-NE-13 | A | NE-13 | VMRUN intercept bit clear | — | NE-13, C13, gotcha 3, CA38 |
| SURF-NE-14 | A | NE-14 | MSRPM base with base + 8 KiB − 1 ≥ 2^PA; IOPM base with base + 12 KiB − 1 ≥ 2^PA (with IOIO_PROT = 0 and = 1) | the highest bases that fit; bits 11:0 of both bases set (ignored) | NE-14, C14, CA70, CA71 |
| SURF-NE-15 | A/P | NE-15 | ASID = 0 (A); ASID = N, 0xFFFF_FFFF (P) | ASID = 1 and N − 1 | NE-15, C16, gotcha 4, CA73 |
| SURF-NE-16 | A | NE-16 | EVENTINJ.V = 1 with TYPE 1, 5, 6, 7; TYPE 3 vector 2; TYPE 3 vectors 32 and 255; TYPE 3 vector 5 (`#BR`) with `P64` (impossible in 64-bit mode); the A-05 cases per `expect.a05.*` from the oracle (EV = 1 for `#UD`, EV = 1 with TYPE 0/2/4, reserved vectors 9/15/20/22–27/31 as TYPE 3, TYPE 3 vectors 28–30) | TYPE 0 vector 0x40; TYPE 2 (vector field 0x55 ignored, gotcha 22); TYPE 3 vector 13 EV = 1; TYPE 4 vector 0x80 | NE-16, C15, C22–C24, A-05, CA117 |
| SURF-NE-17 | A | NE-17 | (needs CET in L1's view) CR4.CET = 1 ∧ CR0.WP = 0; S_CET reserved bit | CR4.CET = 1 ∧ WP = 1; SSP and ISST_ADDR non-canonical (canonicalized, accepted) | NE-17, C17, C18, SA71–SA73 |
| SURF-NE-18 | A | NE-18 | (NP = 1; counted as NE-18 from phase 1, before the phase-2 limitation applies) L1 executes `VMRUN` from 32-bit protected mode with paging off (C25); N_CR3 bit b for b ≥ PA; G_PAT with type 2, 3 or ≥ 8 in any entry; G_PAT reserved bits | NP = 0 with an invalid G_PAT is **accepted** (Ph 2, gotcha 39); NP = 1 valid (Ph 3) | NE-18, C25–C27, CA103, CA118, SA85 |
| SURF-NE-18L | P | temporary limitation | phases 1–2: NP = 1 with a valid N_CR3 | — | INVALID-OK (phase 2), accepted from phase 3 |
| SURF-NE-19 | A | NE-19 | `PPAE` with NP = 0 and a reserved bit in PDPE0, then in PDPE3 | PDPEs valid; PDPE page in `CHUNK` (reads zeros = not present, accepted) | NE-19, C21, A-06, SA60 |
| SURF-NE-20 | A | NE-20 | (Ph ≥ 4, vNMI advertised) V_NMI_ENABLE = 1 without the NMI intercept | with the intercept; phases < 4 or vNMI not advertised: the bit is **masked** (accepted, **[H]** 02.V_NMI_ENABLE = 0) | NE-20, C28, CA7, CA90 |
| SURF-NE-21 | P | NE-21 | — | VGIF_EN, VMSAVE-virt enable, INVLPGB enable, pause-filter threshold/count each set while not advertised: accepted; **[H]** the corresponding 02 field is 0 | NE-21, CA63, CA68, CA69, CA80, CA89, CA110, CA120 |
| SURF-NE-22 | P | NE-22 | SEV enable (090h b1); SEV-ES enable (090h b2) | each other NE-22 enable set alone (AVIC, x2AVIC with AVIC, GMET, SSSCheckEn, VTE, ROGPT, PML, LBR, IBS, PMC virtualization, bus-lock intercept, ALLOW_LARGER_RAP, VMSA pointer, GHCB address, EFER/CR write traps): accepted; **[H]** 02 field 0 | NE-22, C29–C39 not evaluated, CA53–CA57, CA64, CA75, CA92, CA93, CA104–CA109, CA112, CA114, CA116, CA119, CA121, CA122, CA129–CA160 |
| SURF-NE-23 | A | NE-23 | — | segment attributes with unobserved bits set; non-canonical ES/DS/CS/SS bases (canonicalized); 12.CPL = 3 with `PR16` (CPL forced 0: L2 executes `mov eax, cr0` without fault); 12.CPL = 0 with `PV86` (CPL forced 3: `cli` faults per IOPL) | NE-23, A18, gotcha 19, SA1–SA16, SA42 |
| SURF-NE-24 | A | NE-24 | — | `PPR` (PE = 0, PG = 1) with the `#PF` intercept: accepted; L2 reads through its page tables | NE-24, gotcha 18, SA61 |
| SURF-NE-25 | P | NE-25 | CR4.FRED (bit 32) = 1 | — (on a host without FRED the bit is also NE-9; **[H]** the counter names NE-25 only on FRED hosts) | NE-25, DEC-29 |
