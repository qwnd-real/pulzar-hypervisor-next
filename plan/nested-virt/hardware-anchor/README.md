# Hardware anchor — AMD SVM architecture for the nested-SVM design

Single source of truth for **architecturally defined AMD hardware behavior** that the nested-virtualization (nested SVM) design of the Pulzar hypervisor is checked against.

* Manual: AMD64 Architecture Programmer's Manual Vol. 2, pub. 24593, **rev 3.45 (July 2026)**.
* Local sources: `.tmp/nested-virt/apm/ch15-svm.txt` (Chapter 15, read completely), `.tmp/nested-virt/apm/appB-C-vmcb-exitcodes.txt` (Appendices B and C, read completely), `.tmp/nested-virt/apm/apm-vol2.txt` (full Vol. 2, used for EFER/CR/CPUID/ch.5/ch.7/ch.8/ch.10/ch.13/App.A cross-references).

---

## 1. File index

| File | Content |
|---|---|
| `01-enabling-msrs-cpuid.md` | EFER.SVME and #UD rules, VM_CR, SVM-Lock/SVM_KEY, VM_HSAVE_PA, TSC Ratio, IGNNE, SMM_CTL, SMM-Lock, other SVM MSRs; CPUID Fn8000_0001/Fn8000_000A (every bit mentioned in Vol2, plus Vol3-tagged remainder), Fn8000_001F; feature → VMCB map |
| `02-vmcb-control-area.md` | Every Table B-1 field: offset, bits, semantics, CPUID gate, clean bit, written-on-#VMEXIT; intercept vectors with exit codes; reconstruction anchors |
| `03-vmcb-state-save-area.md` | Every Table B-2 field: offset, size, loaded by VMRUN / saved by #VMEXIT / VMLOAD-VMSAVE, clean bit, special handling; SEV-ES VMSA differences |
| `04-vmrun.md` | VMRUN preconditions, host-save set, guest-load set, all consistency checks (C1–C39), failure behavior, TLB_CONTROL, GIF, injection, TF/RF, V_INTR_MASKING, NP, paged real mode, VMRUN-in-guest, caching |
| `05-vmexit.md` | #VMEXIT operation step by step, exact writeback list, host state after exit, exit info, exits during event delivery, VMRUN-failure codes, shutdown/triple fault, "must not assume" list |
| `06-intercepts.md` | Intercept semantics: Table 15-7 priorities, IOIO/IOPM, MSR/MSRPM, every exception vector, interrupt intercepts (SMI EXITINFO), CR/DR decode assists, misc intercepts, always/never-interceptable, trap vs fault |
| `07-exit-codes.md` | Complete Table C-1 with EXITINFO1/EXITINFO2/EXITINTINFO/nRIP per code; AVIC exit-info detail; codes missing from C-1; SEV-ES AE table |
| `08-gif-vgif-stgi-clgi.md` | GIF semantics (Table 15-10, INIT/NMI/SMI tables), GIF across world switches, STGI/CLGI, Virtual GIF |
| `09-vmload-vmsave.md` | Exact VMLOAD/VMSAVE state, faults, VMSAVE/VMLOAD virtualization |
| `10-events-interrupts.md` | EVENTINJ, EXITINTINFO, V_INTR_MASKING, V_IRQ, VINTR, interrupt shadow, CR8/TPR, NMI & vNMI, SMI/INIT/#MC, AVIC summary |
| `11-tlb-asid-cleanbits.md` | ASIDs, TLB tagging and flush rules, TLB_CONTROL, INVLPGA, INVLPGB/TLBSYNC, VMCB state caching and the full clean-bit table |
| `12-nested-paging.md` | Nested paging: enabling, host-mode-defined format, walk semantics, fault ordering, NPF EXITINFO1 bits, attribute and memory-type combination, GMET/SSS/ROGPT/PML, PA width |
| `13-misc-features.md` | Decode assists, NRIPS, pause filter, bus lock, idle HLT, LBR virt, SMM, DEV, SKINIT, #SX, SPEC_CTRL/ERAPS, IBS/PMC virt, TSC, SEV bits to mask |
| `14-nested-virtualization-15-33.md` | §15.33 in full, §15.36.19 nested-SNP MSRs, table of every hardware accelerator for a nested hypervisor |
| `15-implications-for-nested.md` | **Numbered constraints** for the nested design: (a) VMRUN emulation, (b) #VMEXIT emulation, (c) unavoidable exits / accelerators, (d) TLB/ASID, (e) nested-paging composition, (f) event delivery, (g) undefined/implementation-specific, (h) 44 gotchas |

---

## 2. Citation conventions

* `[APM2 §15.5.1 p.523]` — section and **printed** page number (running header/footer page, e.g. "523 Secure Virtual Machine"). Within the per-topic files the `APM2` prefix is sometimes omitted: `[§15.5.1 p.523]`, `[Tbl.15-7 p.536]`, `[App.B p.766]`, `[App.C p.785]` all refer to Vol. 2 rev 3.45.
* Table/figure references: `Tbl.15-7`, `Fig.15-1`, `Tbl.B-1`.
* Quotations in "double quotes" are verbatim and used only where wording is load-bearing.
* `[Vol3/not verified locally]` — stated from the author's knowledge of APM Vol. 3 (instruction pages / Appendix E CPUID) and **not** checked against local text. Never treat these as cited facts.
* *(inference)* / *(derived)* — a logical consequence of cited statements, not a sentence in the manual.
* `A-nn` — entry in the Ambiguities / silent points list (§6). `D-nn` — documented discrepancy / extraction issue in the manual text (§7).
* Offsets: control area relative to VMCB base; state-save area relative to VMCB+400h (as Table B-2 does).

---

## 3. Row counts (cross-checked against the appendix text)

| Item | Count | Where |
|---|---|---|
| Table B-1 control-area rows reproduced | **159** rows = 128 functional fields/bit-groups + 31 reserved/unlisted ranges (incl. the unlisted bit 10 of 060h) | 02 file §1–§8 |
| Defined intercept bits (vectors 0–5) | **154** (32 + 32 + 32 + 32 + 19 + 7; exception bits 2 and 9 have undefined effect) | 02 file §1 |
| Table B-2 state-save rows reproduced | **121** rows = 107 fields + 14 reserved/unlisted ranges (incl. unlisted 140h–147h) | 03 file §2 |
| Table C-1 exit-code rows (as printed) | **73** rows covering **164** distinct code values | 07 file §5 |
| Exit-code rows in 07 file (exceptions expanded per vector) | 99 | 07 file §1 |
| Consistency checks | **20** bullets in the §15.5.1 list (C1–C20) + **1** further §15.5.1 check (C21, PAE PDPEs) + **18** feature-conditional checks elsewhere in ch.15 (C22–C39) = **39** | 04 file §3 |
| VMCB clean bits | **13** defined (bits 0–12), bit 31 host-reserved, 30:13 reserved | 11 file §7.2 |
| Explicitly uncached VMCB items | 5 groups (TLB_Control, interrupt shadow, status fields, event injection, RFLAGS/RIP/RSP/RAX) | 11 file §7.2 |
| CPUID Fn8000_000A_EDX bits described | 32 rows (bits 0–31): 15 bit positions stated in Vol2 (13 named + bits 24 and 27 unnamed), 10 features named in Vol2 without a bit number, 7 bits Vol3-only (9, 11, 14, 22, 28, 30, 31); plus ECX bits 4, 5, 6 from Vol2 | 01 file §3.2–3.3 |
| Gotchas in implications file | 44 | 15 file (h) |

Cross-check method: every Table B-1/B-2/C-1 entry in the extracted text was matched in order to a row here; misaligned columns were re-paired using chapter-15 statements that name offsets/bits explicitly (list in 02 file §10) and the "exit code = intercept bit position" rule [App.C p.784].

---

## 4. Items tagged `[Vol3/not verified locally]`

| # | Item | File(s) |
|---|---|---|
| V-01 | CPUID Fn8000_0001_ECX[SVM] = bit 2, [SKINIT] = bit 12 | 01 |
| V-02 | CPUID Fn8000_000A_EAX[7:0] = SVM revision (SvmRev) | 01 |
| V-03 | Bit numbers of Fn8000_000A_EDX features named but not numbered in Vol2: NP 0, LbrVirt 1, SVML 2, NRIPS 3, TscRateMsr 4, VmcbClean 5, FlushByAsid 6, DecodeAssists 7, PauseFilterThreshold 12, VNMI 25 | 01, 11 |
| V-04 | Names "TlbiCtl" (EDX[24]) and "ExtLvtAvicAccessChg" (EDX[27]) (bits are in Vol2, names are not) | 01 |
| V-05 | EDX[28] NestedVirtVmcbAddrChk and its semantics (intercept prioritized over #GP for host-illegal rAX on guest VMRUN/VMLOAD/VMSAVE) | 01, 04, 09, 14 |
| V-06 | EDX[30] IdleHltIntercept CPUID bit (intercept itself is in Vol2) | 01, 02, 13, 14 |
| V-07 | Reserved status of Fn8000_000A_EDX bits 9, 11, 14, 22, 31 and ECX bits other than 4–6 | 01 |
| V-08 | #GP(0) for VMRUN/VMLOAD/VMSAVE when rAX is not 4 KB aligned or ≥ max physical address | 04, 09, 15 |
| V-09 | VMRUN pseudocode ordering (#UD → #GP → #GP(rAX) → intercept → host save → control load → guest load → checks → TLB_CONTROL → GIF=1 → inject), incl. "host CR2 is not saved" comment | 04, 05 |
| V-10 | VMLOAD/VMSAVE pseudocode lists the same 12-item state set as §15.5.2 | 09 |
| V-11 | VMRUN consumes nRIP also for TYPE=3 vector 3/4 injection (Vol2 only states it for software interrupts) | 10 |
| V-12 | Exact fault for STGI/CLGI at CPL>0 (#GP) | 08 |
| V-13 | INVLPGA: rAX width by address size; ECX=0 targets host entries | 11 |
| V-14 | ASID/PCID scoping of INVLPGB/TLBSYNC executed in a guest | 11, 15 |
| V-15 | Segment-register encoding for IOIO/SMI EXITINFO1.SEG (Vol3 Table A-32, referenced but not reproduced by Vol2) | 06 |

---

## 5. Key discrepancies between Appendix B and chapter text

None of the offsets/bits in Table B-1 conflict with chapter-15 statements once the extraction misalignment is corrected. Genuine differences are D-02 (instruction-byte count width), D-03 (reserved-area size), D-04 (unlisted gaps), D-14 (AVIC pointer bits 11:0) — see §7.

---

## 6. Ambiguities / silent points (a nested hypervisor must decide)

| ID | Question | Options / notes | Citation |
|---|---|---|---|
| A-01 | Does VMRUN #GP(0) when VM_HSAVE_PA = 0 on non-SNP systems? | Stated only in the SEV-SNP section. Options: (a) always #GP (safe, matches SNP parts), (b) only with SNP enabled. | [§15.36.12 p.634] |
| A-02 | Does VMRUN reject non-zero reserved/SBZ VMCB fields? | App.B says they "must be zero" but no consistency check lists them. Options: ignore/mask, or VMEXIT_INVALID. Recommend: mask (hardware-like "ignore"). | [App.B p.763; §15.5.1 pp.525–526] |
| A-03 | VMCB contents after VMEXIT_INVALID (is guest state written back? EXITINFO?) | Not specified. Options: write only EXITCODE; or write back loaded/canonicalized guest state. | [§15.5.1 p.524; §15.6 p.528] |
| A-04 | Does the processor clear EVENTINJ.V after injecting? | Not stated. Some hypervisors (e.g. Xen's interrupt-assist logic) behave as if hardware clears it `[not verified]`. Options: clear V on emulated VMRUN completion, or leave VMCB12 untouched and require L1 to clear. | [§15.20 pp.552–553] |
| A-05 | EVENTINJ validity details | Not stated: EV=1 for vectors that push no error code / for TYPE 0, 2, 4 / in real mode; whether reserved vectors (9, 15, 20, 22–27, 31) count as "exceptions" for TYPE=3; 28/29/30 outside SNP/SEV-ES. Only rules: reserved TYPE, TYPE=3 with non-exception vector (incl. 2), mode-impossible events (#BR in 64-bit) → INVALID. | [§15.20 pp.552–553] |
| A-06 | PAE guest without NP: are PDPEs loaded/validated at VMRUN? | §15.5.1 says yes (reserved bits → #VMEXIT); §5.5.3 says guest-mode PDPTEs are loaded on demand and reserved bits give #PF. | [§15.5.1 p.524; §5.5.3 p.162] |
| A-07 | SSS enable conditions wording | "If the host is not legacy non-PAE mode or EFER.NXE=0, attempts to enable the SSS feature are silently ignored" contradicts "can be enabled only if … PAE and No Execute … are enabled in the host". Likely intended: ignored if host is legacy non-PAE or NXE=0. | [§15.25.14 p.577] |
| A-08 | Which CPUID bit lets STGI/SKINIT run with EFER.SVME=0 | §15.4: Fn8000_0001_ECX[SKINIT]; §15.31: SVM-Lock support (SVML). | [§15.4 p.521; §15.31 p.608] |
| A-09 | PAUSE filter trigger point | §15.14.4: counter "reaches zero"; Tbl.15-7: "goes below zero" / first PAUSE interceptable when count=0. | [§15.14.4 p.546; Tbl.15-7 p.536] |
| A-10 | #TS intercept EXITINFO1 | §15.12.11: undefined; §15.12 intro: error-code exceptions deliver the error code in EXITINFO1; also points to §15.14.1 (task switch). | [§15.12 p.540; §15.12.11 p.542] |
| A-11 | Is G_PAT written back on #VMEXIT? | Only implied ("guest paging state (gCR3, gCR0, etc.)"). | [§15.25.4 p.571] |
| A-12 | Host CR2 and DR6 after #VMEXIT | Not in the "at least" host-save list → guest values persist on minimal implementations; the list is a lower bound so an implementation may restore more. `[Vol3]` says host CR2 not saved. | [§15.5.1 p.523; §15.25.2 p.570] |
| A-13 | Clean-bit coverage of fields not in Figure 15-4 | NP_ENABLE and 090h bits, 0B8h enables, pause threshold, SPEC_CTRL, DBGEXTNCTL/LBR stack, PMC/IBS, VGIF_EN/V_NMI*/AVIC enables (if "Offset 60h–67h" doesn't mean the whole qword), RAP bits, PML, SEV fields. Rule: modifying any non-uncached field requires clearing all clean bits "undefined (within the scope of the hypervisor)". | [§15.15.3 pp.548–549] |
| A-14 | Guest-mode VMLOAD/VMSAVE/STGI/CLGI/INVLPGA/SKINIT with intercept clear (and no VMSAVE-virt/VGIF) | Not described (presumably operate on host-physical addresses / physical GIF / hardware ASIDs). Must be intercepted by L0 in VMCB01 and VMCB02. | [§15.33 p.610 by contrast] |
| A-15 | Semantics of EXITINTDATA (170h), EVENTINJDATA (178h), FRED_* save fields (8C0h–8FFh) | Listed in App.B only; no chapter text. Treat as reserved/unsupported unless FRED is advertised. | [App.B pp.768, 773] |
| A-16 | Does a physical INTR masked by the saved host IF (V_INTR_MASKING=1, host IF=0) trigger the INTR intercept? | Not stated; masked interrupts are normally not recognized → likely no exit. | [§15.21.1 p.554; §15.13.1 p.543] |
| A-17 | Physical NMI-blocking state across VMRUN/#VMEXIT (no vNMI); does a guest IRET unblock host-blocked NMIs? | Silent. Only vNMI state is specified. | [§15.21.9–10 p.557] |
| A-18 | Guest shutdown when SHUTDOWN is not intercepted | Silent (presumably physical processor shutdown). Nested: treat as L1 shutdown. | [§15.14.3 p.546] |
| A-19 | Priority between an EVENTINJ event and pending (intercepted) interrupts at VMRUN | Not specified. Injection is "before executing the first guest instruction"; an INTR exit could be taken before or after. | [§15.20 p.552] |
| A-20 | When is "the hypervisor must be in 64-bit mode" evaluated for virtual VMLOAD/VMSAVE? | Presumably host mode at VMRUN. | [§15.33.1 p.610] |
| A-21 | Nested tables in legacy-PAE host mode: are nCR3's four PDPEs preloaded/validated? | Silent. | [§15.25.3–4 p.571] |
| A-22 | Enable bits for unsupported features | Only GMET ("ignored") and SEV (ignored when MemEncryptionModEn=0) are specified. Others (VGIF_EN, V_NMI_ENABLE, LBR, VMSAVE-virt, AVIC, SSS, ROGPT, PML…) silent. | [§15.25.13 p.576; §15.34.3 p.612] |
| A-23 | Modifying a VMCB / IOPM / MSRPM / AVIC table while its guest runs (e.g. from another CPU) | Silent (only AVIC backing page fields are said to be updated while not running). | [§15.29.3 p.588] |
| A-24 | Decode-assist bytes for NPFs on instruction fetch or on guest-PT walks triggered by fetch | "filled in only during data page faults"; walk case unspecified. | [§15.8.4 p.533] |
| A-25 | U_CET in check "CR4.CET=1 and U_CET.SS=1 when EFLAGS.VM=1" for non-SEV-ES guests | U_CET is not a VMCB field outside the VMSA → presumably the live MSR. | [§15.5.1 p.526] |
| A-26 | Reserved TLB_CONTROL encodings | "reserved"; behavior (ignore / flush / invalid) unspecified. | [Tbl.15-9 p.550] |
| A-27 | nRIP for exits outside Table 15-7 (MCOMMIT, EFER/CR write traps, VMGEXIT) | Rule says "reset to zero" for non-instruction intercepts; MCOMMIT is an instruction intercept not listed in Tbl.15-7. | [§15.7.1 p.530] |
| A-28 | Order of #UD (SVME/PE) vs #GP (CPL) for VMRUN/VMLOAD/VMSAVE | Not stated in Vol2. | [§15.5.1 p.522; §15.5.2 p.527] |
| A-29 | NPF EXITINFO1 bits not defined (5, 7–30, 38–62) | Undefined; SNP/Secure-AVIC define 31, 34–37, 63. | [§15.25.6 p.573; §15.36.10 p.632] |
| A-30 | Exit code for illegal AVIC pointers | "cause a #VMEXIT" — code not stated (presumably VMEXIT_INVALID). | [§15.29.4.3 p.593] |
| A-31 | Exact host DR7 value after #VMEXIT | "Disables all breakpoints" only. | [§15.6 p.528] |
| A-32 | Guest INVLPGB/TLBSYNC scope (ASID, PCID, broadcast domain) | Vol3 only. | [App.B p.767] |
| A-33 | VMRUN fix-ups of guest CR0/CR4 bits not covered by checks (e.g. CR0.ET, reserved "do not change" CR0 bits) | Silent. | [§15.5.1 pp.525–526; §3.1.1 p.43] |
| A-34 | GUEST_INTERRUPT_MASK (068h bit 1) write behavior | Described only as "Value of the RFLAGS.IF bit for SEV-ES guest". | [App.B p.767] |

---

## 7. Discrepancies / extraction issues in the manual text

| ID | Issue | Citation |
|---|---|---|
| D-01 | Local `pdftotext -layout` misaligns columns of Tables B-1, B-2, B-4, C-1, 15-7, 15-19, 15-20, Figure 15-4, Table 15-27, Table A-7; all were reconstructed (method in 02 §10 and 12 §8). Table A-7 reset values and the full B-4 column pairing were **not** reconstructed. | App.B pp.763–779; App.C pp.784–786; §15.9; §15.15.3; §15.25.8; App.A p.758 |
| D-02 | Guest-instruction-byte count: Table B-1 bits 7:0 vs Table 15-6 bits 3:0 (7:4 = 0). | [App.B p.768; §15.8.4 pp.533–534] |
| D-03 | Table B-2 reserved 2A0h–2DFh labelled "72 bytes" (range is 64 bytes; 72 was correct before DBGEXTNCTL was added at 298h). | [App.B p.772] |
| D-04 | Gaps not listed at all: Table B-1 offset 060h bit 10; Table B-2 offsets 140h–147h (XSS in the SEV-ES VMSA). | [App.B pp.766, 770] |
| D-05 | §15.25.6 says decode-assist info is in "Section 15.10" — should be §15.8.4. | [§15.25.6 p.573] |
| D-06 | EFER figure: "63:22 Reserved MBZ" but bit 24 is EnhancedTlbi. | [§3.1.7 p.57] |
| D-07 | VM_CR SVMDIS called "VM_CR.SVME_DISABLE" / "SMVE_DISABLE" in §3.1.7. | [§3.1.7 p.58] |
| D-08 | §15.21.4 says V_INTR_MASKING is "described in Section 15.21.4" (self-reference; should be 15.21.1). | [§15.21.4 p.555] |
| D-09 | TSC Ratio: "FRAC … Bits 39:32" — should be 31:0. | [§15.30.5 p.608] |
| D-10 | §15.36.18 gives TSC_RATIO as C001_0104h; §15.30.5 / App.A give C000_0104h. | [§15.36.18 p.639; §15.30.5 p.607] |
| D-11 | PML CPUID written "Fn8000_0000A_ECX[PML]". | [§15.25.15 p.578] |
| D-12 | Table C-1 prints 8Eh (RDPRU) before 8Dh (XSETBV); older revisions defined 90h–9Fh write traps, rev 3.45 lists only 90h, 93h, 94h. | [App.C p.785; rev. history p.xliv] |
| D-13 | #TS EXITINFO1 "undefined" vs general error-code rule (= A-10). | [§15.12 p.540; §15.12.11 p.542] |
| D-14 | §15.29.4.3: all AVIC addresses 4 KB aligned with bits 11:0 reserved (except 0F8h), while Table B-1 shows APIC_BAR and APIC_BACKING_PAGE as 51:0 fields. | [§15.29.4.3 p.593; App.B pp.767–768] |
| D-15 | §15.39 cross-references AVIC "page 562" and NMI Virtualization "page 535" (actual 585 / 557); §15.36.20 and §15.39 say "on page N". | [§15.39 pp.648–649] |
| D-16 | STGI/SKINIT with SVME=0 gated by different CPUID features in §15.4 vs §15.31 (= A-08). | [§15.4 p.521; §15.31 p.608] |
| D-17 | §15.5.1 PDPE check vs §5.5.3 on-demand PDPTE loading in guest mode (= A-06). | [§15.5.1 p.524; §5.5.3 p.162] |
