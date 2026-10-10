# 03 — VMCB State Save Area (Appendix B, Table B-2, non-SEV-ES layout)

"When SEV-ES is not enabled, the state-save area within the VMCB starts at offset 400h into the VMCB page … the table lists offsets relative to the state-save area (not the VMCB as a whole)." [APM2 App.B p.769]
**All offsets below are relative to VMCB+400h.** Absolute VMCB offset = 400h + listed offset.

Column legend:
* **VMRUN loads** – loaded into the processor by VMRUN (Y), only when a feature is enabled (cond.), or not by VMRUN (N).
* **#VMEXIT saves** – written back by #VMEXIT.
* **VMLOAD/VMSAVE** – moved by VMLOAD/VMSAVE instead.
* **Clean** – VMCB clean bit (Figure 15-4 [APM2 §15.15.3 p.548]); "uncached" = explicitly not cached [APM2 §15.15.3 p.549].

Base rules used throughout:
* VMRUN loads (guest): CS+RIP (incl. CS hidden), RFLAGS, RAX, SS+RSP (incl. hidden), CR0, CR2, CR3, CR4, EFER, INTERRUPT_SHADOW, IDTR, GDTR, ES and DS (incl. hidden), DR6, DR7, V_TPR, V_IRQ, CPL. [APM2 §15.5.1 p.523–524]
* #VMEXIT "Writes back to the VMCB the current guest state — the same subset of processor state as is loaded by the VMRUN instruction, including the V_IRQ, V_TPR, and the INTERRUPT_SHADOW bits." [APM2 §15.6 p.528]
* VMLOAD/VMSAVE handle: FS, GS, TR, LDTR (including all hidden state), KernelGsBase, STAR, LSTAR, CSTAR, SFMASK, SYSENTER_CS, SYSENTER_ESP, SYSENTER_EIP. [APM2 §15.5.2 p.527]
* Anything else (GPRs other than RAX/RSP, FPU/SSE/AVX, XCR0, DR0–DR3, CR8/APIC state, PAT when NP disabled, etc.) is **not** switched by VMRUN/#VMEXIT/VMLOAD/VMSAVE for non-SEV-ES guests ("VMRUN saves or restores a minimal amount of state information" [APM2 §15.5.1 p.522]).

---

## 1. Segment register format [APM2 §15.5.1 p.525]

Each segment entry is 16 bytes: selector (word, +0), attrib (word, +2), limit (dword, +4), base (qword, +8).
* Base and limit are "fully expanded".
* attrib is a 12-bit value = concatenation of descriptor bits 55:52 and 47:40: attrib[7:0] = descriptor[47:40] (Type[3:0], S, DPL[1:0], P); attrib[11:8] = descriptor[55:52] (AVL, L, D/B, G).
* P=0 signals a NULL segment "where permissible and/or relevant". For NULL segments the VMM should write all attribute bits as zero.
* Loading attributes from the VMCB "may result in attribute bit values that are otherwise not allowed. However, only some of the attribute bits are actually observed by hardware":
  * CS — D, L, P, R
  * SS — B, P, E, W, Code/Data (P observed in legacy/compat mode; ignored in 64-bit mode — all stack segments treated as present)
  * DS, ES, FS, GS — D, P, DPL, E, W, Code/Data
  * LDTR — P, S, Type (LDT)
  * TR — P, S, Type (32- or 16-bit TSS)
* After #VMEXIT: test P to detect NULL (CS and TR never NULL, their P is ignored); "Retrieve the CPL from the CPL field in the VMCB, not from any segment DPL."
* CPL: "The processor reads the current privilege level from the CPL field in the VMCB. The CS.DPL will match the CPL field." In virtual-8086 or real mode the CPL field is ignored and forced to 3 / 0 respectively. [APM2 §15.5.1 p.524–525]
* Canonicalization: VMRUN and #VMEXIT sign-extend to bit 63 all loaded segment base addresses, SSP, ISST_ADDR, PL0–PL3_SSP. Non-canonical bases are **not** a consistency-check failure. [APM2 §15.5.1 p.526]

---

## 2. Table B-2 field by field

| Off (+400h) | Size | Field | Semantics / notes | VMRUN loads | #VMEXIT saves | VMLOAD/VMSAVE | Clean | Citation |
|---|---|---|---|---|---|---|---|---|
| 000h | word | ES.selector | | Y | Y | — | SEG (8) | [App.B p.769; §15.5.1 p.523] |
| 002h | word | ES.attrib | 12-bit attr format | Y | Y | — | SEG | [App.B p.769] |
| 004h | dword | ES.limit | | Y | Y | — | SEG | [App.B p.769] |
| 008h | qword | ES.base | "Only lower 32 bits are implemented" | Y | Y | — | SEG | [App.B p.769] |
| 010h | word | CS.selector | Host CS.SEL is saved to host area; guest CS loaded incl. hidden state | Y | Y | — | SEG | [App.B p.769; §15.5.1 p.523] |
| 012h | word | CS.attrib | Observed: D, L, P, R | Y | Y | — | SEG | [App.B p.769; §15.5.1 p.525] |
| 014h | dword | CS.limit | Guest RIP outside limit → #GP inside guest (not illegal state) | Y | Y | — | SEG | [App.B p.769; §15.5.1 p.524] |
| 018h | qword | CS.base | Only lower 32 bits implemented | Y | Y | — | SEG | [App.B p.769] |
| 020h | word | SS.selector | | Y | Y | — | SEG | [App.B p.769] |
| 022h | word | SS.attrib | Observed: B, P, E, W, Code/Data | Y | Y | — | SEG | [App.B p.769] |
| 024h | dword | SS.limit | | Y | Y | — | SEG | [App.B p.769] |
| 028h | qword | SS.base | Only lower 32 bits implemented | Y | Y | — | SEG | [App.B p.769] |
| 030h | word | DS.selector | | Y | Y | — | SEG | [App.B p.769] |
| 032h | word | DS.attrib | | Y | Y | — | SEG | [App.B p.769] |
| 034h | dword | DS.limit | | Y | Y | — | SEG | [App.B p.769] |
| 038h | qword | DS.base | Only lower 32 bits implemented | Y | Y | — | SEG | [App.B p.769] |
| 040h | word | FS.selector | | N | N | **VMLOAD/VMSAVE** | — | [App.B p.769; §15.5.2 p.527] |
| 042h | word | FS.attrib | | N | N | VMLOAD/VMSAVE | — | [App.B p.769] |
| 044h | dword | FS.limit | | N | N | VMLOAD/VMSAVE | — | [App.B p.769] |
| 048h | qword | FS.base | | N | N | VMLOAD/VMSAVE | — | [App.B p.769] |
| 050h | word | GS.selector | | N | N | VMLOAD/VMSAVE | — | [App.B p.769] |
| 052h | word | GS.attrib | | N | N | VMLOAD/VMSAVE | — | [App.B p.769] |
| 054h | dword | GS.limit | | N | N | VMLOAD/VMSAVE | — | [App.B p.769] |
| 058h | qword | GS.base | | N | N | VMLOAD/VMSAVE | — | [App.B p.769] |
| 060h | word | GDTR.selector | RESERVED | — | — | — | — | [App.B p.770] |
| 062h | word | GDTR.attrib | RESERVED | — | — | — | — | [App.B p.770] |
| 064h | dword | GDTR.limit | "Only lower 16 bits are implemented" | Y | Y | — | DT (7) | [App.B p.770; §15.5.1 p.523] |
| 068h | qword | GDTR.base | | Y | Y | — | DT | [App.B p.770] |
| 070h | word | LDTR.selector | VMRUN/#VMEXIT do not touch LDTR; after #VMEXIT processor still holds guest LDTR | N | N | VMLOAD/VMSAVE | — | [App.B p.770; §15.5.1 p.523; §15.6 p.528] |
| 072h | word | LDTR.attrib | Observed: P, S, Type | N | N | VMLOAD/VMSAVE | — | [App.B p.770] |
| 074h | dword | LDTR.limit | | N | N | VMLOAD/VMSAVE | — | [App.B p.770] |
| 078h | qword | LDTR.base | | N | N | VMLOAD/VMSAVE | — | [App.B p.770] |
| 080h | word | IDTR.selector | RESERVED | — | — | — | — | [App.B p.770] |
| 082h | word | IDTR.attrib | RESERVED | — | — | — | — | [App.B p.770] |
| 084h | dword | IDTR.limit | Only lower 16 bits implemented | Y | Y | — | DT | [App.B p.770] |
| 088h | qword | IDTR.base | | Y | Y | — | DT | [App.B p.770] |
| 090h | word | TR.selector | | N | N | VMLOAD/VMSAVE | — | [App.B p.770; §15.5.2 p.527] |
| 092h | word | TR.attrib | Observed: P, S, Type (16/32-bit TSS) | N | N | VMLOAD/VMSAVE | — | [App.B p.770] |
| 094h | dword | TR.limit | | N | N | VMLOAD/VMSAVE | — | [App.B p.770] |
| 098h | qword | TR.base | | N | N | VMLOAD/VMSAVE | — | [App.B p.770] |
| 0A0h–0CAh | 43 B | RESERVED | (SEV-ES VMSA uses 0CAh for VMPL) | — | — | — | — | [App.B p.770; Tbl.B-4 p.774] |
| 0CBh | byte | CPL | "If the guest is real-mode then the CPL is forced to 0; if the guest is virtual-mode then the CPL is forced to 3." Otherwise loaded as stored. | Y | Y | — | SEG | [App.B p.770; §15.5.1 p.524] |
| 0CCh | dword | RESERVED | | — | — | — | — | [App.B p.770] |
| 0D0h | qword | EFER | Guest EFER; must have SVME=1; MBZ/LME/LMA consistency checks. Replicated (host EFER in host save area). | Y | Y | — | CRx (5) | [App.B p.770; §15.5.1 p.523, 525–526; §15.25.2 p.570] |
| 0D8h–0DFh | 8 B | RESERVED | | — | — | — | — | [App.B p.770] |
| 0E0h | qword | PERF_CTL0 | Guest PerfEvtSel0 (PMC virtualization) | cond. (PMC virt) | cond. | — | — | [App.B p.770; §15.39 p.648] |
| 0E8h | qword | PERF_CTR0 | Guest PerfCtr0 | cond. | cond. | — | — | [App.B p.770; §15.39 p.648] |
| 0F0h | qword | PERF_CTL1 | | cond. | cond. | — | — | [App.B p.770] |
| 0F8h | qword | PERF_CTR1 | | cond. | cond. | — | — | [App.B p.770] |
| 100h | qword | PERF_CTL2 | | cond. | cond. | — | — | [App.B p.770] |
| 108h | qword | PERF_CTR2 | | cond. | cond. | — | — | [App.B p.770] |
| 110h | qword | PERF_CTL3 | | cond. | cond. | — | — | [App.B p.770] |
| 118h | qword | PERF_CTR3 | | cond. | cond. | — | — | [App.B p.770] |
| 120h | qword | PERF_CTL4 | | cond. | cond. | — | — | [App.B p.770] |
| 128h | qword | PERF_CTR4 | | cond. | cond. | — | — | [App.B p.770] |
| 130h | qword | PERF_CTL5 | | cond. | cond. | — | — | [App.B p.770] |
| 138h | qword | PERF_CTR5 | | cond. | cond. | — | — | [App.B p.770] |
| 140h–147h | 8 B | (not listed in Table B-2) | Gap in Table B-2; SEV-ES VMSA uses 140h for XSS. Treat as reserved. | — | — | — | — | [App.B p.770; Tbl.B-4 p.775] |
| 148h | qword | CR4 | MBZ-bit check; CR4.CET checks | Y | Y | — | CRx | [App.B p.770; §15.5.1 p.523, 526] |
| 150h | qword | CR3 | MBZ-bit check; PAE non-NP guest → PDPEs read at VMRUN | Y | Y | — | CRx | [App.B p.770; §15.5.1 p.524, 526] |
| 158h | qword | CR0 | CD=0&NW=1 illegal; [63:32]≠0 illegal; PE=0,PG=1 legal (paged real mode) | Y | Y | — | CRx | [App.B p.771; §15.5.1 p.525–526; §15.19 p.552] |
| 160h | qword | DR7 | [63:32]≠0 illegal. Guest breakpoint state. | Y | Y | — | DRx (6) | [App.B p.771; §15.5.1 p.524, 526] |
| 168h | qword | DR6 | [63:32]≠0 illegal. | Y | Y | — | DRx | [App.B p.771; §15.5.1 p.524, 526] |
| 170h | qword | RFLAGS | Guest RF=1 suppresses instruction breakpoint on first guest instruction; TF=1 traps after first guest instruction. | Y | Y | — | **uncached** | [App.B p.771; §15.5.1 p.523, 527; §15.15.3 p.549] |
| 178h | qword | RIP | Out-of-limit/non-canonical → #GP in guest | Y | Y | — | **uncached** | [App.B p.771; §15.5.1 p.523–524] |
| 180h–1BFh | 64 B | RESERVED | | — | — | — | — | [App.B p.771] |
| 1C0h | qword | INSTR_RETIRED_CTR | Guest IRPerfCount MSR (PMC virtualization) | cond. | cond. | — | — | [App.B p.771; §15.39 p.648] |
| 1C8h | qword | PERF_CTR_GLOBAL_STS | Guest PerfCntGlobalStatus | cond. | cond. | — | — | [App.B p.771; §15.39 p.648] |
| 1D0h | qword | PERF_CTR_GLOBAL_CTL | Guest PerfCntGlobalCtl | cond. | cond. | — | — | [App.B p.771; §15.39 p.648] |
| 1D8h | qword | RSP | | Y | Y | — | **uncached** | [App.B p.771; §15.5.1 p.523] |
| 1E0h | qword | S_CET | Any reserved bit set → VMEXIT_INVALID | Y | Y (implied) | — | CET (12) | [App.B p.771; §15.5.1 p.526; §15.15.3 p.548] |
| 1E8h | qword | SSP | Canonicalized by VMRUN/#VMEXIT | Y | Y (implied) | — | CET | [App.B p.771; §15.5.1 p.526] |
| 1F0h | qword | ISST_ADDR | Canonicalized by VMRUN/#VMEXIT | Y | Y (implied) | — | CET | [App.B p.771; §15.5.1 p.526] |
| 1F8h | qword | RAX | Guest RAX (host RAX = VMCB PA, saved in host area) | Y | Y | — | **uncached** | [App.B p.771; §15.5.1 p.523] |
| 200h | qword | STAR | | N | N | VMLOAD/VMSAVE | — | [App.B p.771; §15.5.2 p.527] |
| 208h | qword | LSTAR | | N | N | VMLOAD/VMSAVE | — | [App.B p.771] |
| 210h | qword | CSTAR | | N | N | VMLOAD/VMSAVE | — | [App.B p.771] |
| 218h | qword | SFMASK | | N | N | VMLOAD/VMSAVE | — | [App.B p.771] |
| 220h | qword | KernelGsBase | | N | N | VMLOAD/VMSAVE | — | [App.B p.771] |
| 228h | qword | SYSENTER_CS | | N | N | VMLOAD/VMSAVE | — | [App.B p.771] |
| 230h | qword | SYSENTER_ESP | | N | N | VMLOAD/VMSAVE | — | [App.B p.771] |
| 238h | qword | SYSENTER_EIP | | N | N | VMLOAD/VMSAVE | — | [App.B p.771] |
| 240h | qword | CR2 | "CR2 is not replicated but is loaded by VMRUN." Host CR2 is not in the host-save list (A-12). | Y | Y | — | CR2 (9) | [App.B p.771; §15.5.1 p.523; §15.25.2 p.570] |
| 248h–267h | 32 B | RESERVED | | — | — | — | — | [App.B p.771] |
| 268h | qword | G_PAT | "Guest PAT—only used if nested paging enabled." Invalid PA type or non-zero reserved field → VMEXIT_INVALID (NP only). Writeback on #VMEXIT implied by "guest paging state … etc." (A-11). | cond. (NP) | cond. (A-11) | — | NP (4) | [App.B p.771; §15.25.4 p.571; §15.25.8 p.574] |
| 270h | qword | DBGCTL | Guest DebugCtl — only used if LBR virtualization supported and enabled (0B8h b0) | cond. (LBR) | cond. | — | LBR (10) | [App.B p.771; §15.23.1 p.561] |
| 278h | qword | BR_FROM | Guest LastBranchFromIP | cond. | cond. | — | LBR | [App.B p.771; §15.23.1 p.561] |
| 280h | qword | BR_TO | Guest LastBranchToIP | cond. | cond. | — | LBR | [App.B p.771] |
| 288h | qword | LASTEXCPFROM | Guest LastIntFromIP | cond. | cond. | — | LBR | [App.B p.771] |
| 290h | qword | LASTEXCPTO | Guest LastIntToIP | cond. | cond. | — | LBR | [App.B p.772] |
| 298h | qword | DBGEXTNCTL | Guest DebugExtnCtl — LBR-stack parts, LBR virt enabled; swapped both ways (host saved/restored) | cond. | cond. | — | — (A-13) | [App.B p.772; §15.23.1 p.561] |
| 2A0h–2DFh | 64 B (table says "72 bytes", D-03) | RESERVED | | — | — | — | — | [App.B p.772] |
| 2E0h | qword | SPEC_CTRL | Guest SPEC_CTRL: VMRUN loads guest value; effective control = OR(host, guest) for most guests; guest writes update guest copy; #VMEXIT saves guest value, host value then alone in effect. | cond. (SpecCtrl) | cond. | — | — (A-13) | [App.B p.772; §15.37.1 p.646] |
| 2E8h–66Fh | 904 B | RESERVED | | — | — | — | — | [App.B p.772] |
| 670h–76Fh | 256 B | LBR_STACK_FROM / LBR_STACK_TO | Guest LastBranchStackFromIp/ToIp MSRs "in MSR address order". VMRUN only **restores guest** values; #VMEXIT only **saves guest** values (host values not preserved); for SEV-ES, #VMEXIT clears them after saving. | cond. | cond. | — | — | [App.B p.772; §15.23.1 p.561] |
| 770h | qword | LBR_SELECT | Guest LastBranchStackSelect; guest-only restore/save like above | cond. | cond. | — | — | [App.B p.772; §15.23.1 p.561] |
| 778h | qword | IBS_FETCH_CTL | IBS virtualization state (IbsFetchCtl) | cond. (IBS virt) | cond. | — | — | [App.B p.773; §15.38 p.647] |
| 780h | qword | IBS_FETCH_LINADDR | IbsFetchLinAd | cond. | cond. | — | — | [App.B p.773] |
| 788h | qword | IBS_OP_CTL | IbsOpCtl | cond. | cond. | — | — | [App.B p.773] |
| 790h | qword | IBS_OP_RIP | IbsOpRip | cond. | cond. | — | — | [App.B p.773] |
| 798h | qword | IBS_OP_DATA | IbsOpData1 | cond. | cond. | — | — | [App.B p.773] |
| 7A0h | qword | IBS_OP_DATA2 | IbsOpData2 | cond. | cond. | — | — | [App.B p.773] |
| 7A8h | qword | IBS_OP_DATA3 | IbsOpData3 | cond. | cond. | — | — | [App.B p.773] |
| 7B0h | qword | IBS_DC_LINADDR | IbsDcLinAd | cond. | cond. | — | — | [App.B p.773] |
| 7B8h | qword | IBS_BRTGT_RIP | IbsBrTarget | cond. | cond. | — | — | [App.B p.773] |
| 7C0h | qword | IBS_FETCH_EXTD_CTL | IbsFetchExtdCtl | cond. | cond. | — | — | [App.B p.773] |
| 7C8h | qword | IBS_FETCH_CTL2 | IbsFetchCtl2 | cond. | cond. | — | — | [App.B p.773] |
| 7D0h | qword | IBS_OP_CTL2 | IbsOpCtl2 | cond. | cond. | — | — | [App.B p.773] |
| 7D8h | qword | IBS_BUFFER_BASE | IbsBufferBase | cond. | cond. | — | — | [App.B p.773] |
| 7E0h | dword | IBS_BUFFER_SIZE | IbsBufferSize | cond. | cond. | — | — | [App.B p.773] |
| 7E4h | dword | IBS_BUFFER_TAIL | IbsBufferTail | cond. | cond. | — | — | [App.B p.773] |
| 7E8h–8BFh | 216 B | RESERVED | (VMSA uses 8A8h/8B0h for guest EXITINTDATA/EVENTINJDATA and 8B8h for FRED_RSP0) | — | — | — | — | [App.B p.773] |
| 8C0h | qword | FRED_RSP1 | Listed only; load/save semantics not described in ch.15 (A-15) | ? | ? | ? | — | [App.B p.773] |
| 8C8h | qword | FRED_RSP2 | as above | ? | ? | ? | — | [App.B p.773] |
| 8D0h | qword | FRED_RSP3 | as above | ? | ? | ? | — | [App.B p.773] |
| 8D8h | qword | FRED_STKLVLS | as above | ? | ? | ? | — | [App.B p.773] |
| 8E0h | qword | FRED_SSP1 | as above | ? | ? | ? | — | [App.B p.773] |
| 8E8h | qword | FRED_SSP2 | as above | ? | ? | ? | — | [App.B p.773] |
| 8F0h | qword | FRED_SSP3 | as above | ? | ? | ? | — | [App.B p.773] |
| 8F8h | qword | FRED_CONFIG | as above | ? | ? | ? | — | [App.B p.773] |
| 900h–BFFh | 768 B | RESERVED | | — | — | — | — | [App.B p.773] |

Note on "implied" saves for S_CET/SSP/ISST_ADDR: Vol2 states VMRUN **and #VMEXIT** canonicalize SSP and ISST_ADDR and the CET clean bit covers them, which only makes sense if they are loaded and saved; there is no sentence that lists them explicitly among saved state. [APM2 §15.5.1 p.526; §15.15.3 p.548]

---

## 3. Special handling per register (consolidated)

| Register | Special handling | Citation |
|---|---|---|
| CPL | Forced 0 (real) / 3 (v86); otherwise VMCB CPL; CS.DPL "will match" CPL; read CPL, never DPL, after exit. | [§15.5.1 p.524–525] |
| EFER | Must have SVME=1; MBZ; LME/LMA vs long-mode support; LME&PG requires PAE, PE; LME&PG&PAE&CS.L&CS.D illegal. | [§15.5.1 p.525–526] |
| CR0 | CD=0&NW=1 illegal; [63:32] must be 0; PE=0 with PG=1 allowed (paged real mode). CR0.WP=0 with CR4.CET=1 illegal. | [§15.5.1 p.525–526; §15.19 p.552] |
| CR3 | MBZ bits illegal; with PAE and NP disabled, the 4 PDPEs are read at VMRUN and reserved bits → #VMEXIT. With NP, PDPEs are accessed on demand. | [§15.5.1 p.524, 526; §15.25.10 p.576] |
| CR4 | MBZ bits illegal; CET=1 requires CR0.WP=1; CET=1 & U_CET.SS=1 illegal when EFLAGS.VM=1. | [§15.5.1 p.526] |
| DR6 / DR7 | Bits 63:32 must be zero. Host DR7 has all breakpoints disabled after #VMEXIT. On intercepted #DB, saved DR6/DR7 are what a #DB handler would see. | [§15.5.1 p.526; §15.6 p.528; §15.12.2 p.540] |
| RFLAGS | Host and guest RFLAGS are independent. Guest RF/TF semantics at entry (above). With V_INTR_MASKING=1, guest IF controls only virtual interrupts. | [§15.5.1 p.527; §15.21.1 p.554] |
| RIP | Out-of-limit or non-canonical RIP → #GP delivered in guest (host after #VMEXIT for host RIP). | [§15.5.1 p.524; §15.6 p.528] |
| RSP, RAX | Loaded/saved; explicitly uncached (not covered by clean bits). | [§15.5.1 p.523; §15.15.3 p.549] |
| STAR/LSTAR/CSTAR/SFMASK/KernelGsBase/SYSENTER_* | VMLOAD/VMSAVE only. | [§15.5.2 p.527] |
| CR2 | Loaded by VMRUN, saved on #VMEXIT; not replicated. Intercepted #PF does not write CR2 (fault address goes to EXITINFO2). | [§15.25.2 p.570; §15.12.15 p.542] |
| G_PAT | Only with NP. Without NP "the processor behaves as though there is no gPAT register" and guest PAT writes that aren't intercepted modify the host PAT MSR. | [§15.25.8 p.574] |
| DBGCTL + LBR MSRs | Only with LBR virtualization; then VMRUN saves 5 host MSRs to host save area and loads guest; #VMEXIT reverses. | [§15.23.1 p.561] |
| SPEC_CTRL | Separate host and guest registers; guest copy in VMCB. | [§15.37.1 p.646] |
| S_CET / SSP / ISST_ADDR | Reserved S_CET bits → VMEXIT_INVALID; SSP/ISST canonicalized. U_CET and PL0–3_SSP are **not** in the non-SEV-ES save area (they are in the SEV-ES VMSA only). | [§15.5.1 p.526; App.B Tbl.B-4 p.774] |
| PKRU, TSC_AUX, XSS, XCR0, DR0–DR3 | Not in the non-SEV-ES save area → not switched by hardware for non-SEV-ES guests; present in SEV-ES VMSA. | [App.B Tbl.B-2 pp.769–773; Tbl.B-4 pp.774–779] |

---

## 4. SEV-ES save area (VMSA) — differences, brief

* Location: separate page given by VMSA Pointer (VMCB 108h), starting at offset 0; always accessed with guest-key encryption. [App.B p.773; §15.35.8 p.621]
* Swap types (Table B-3) [App.B p.774]:
  * **A** — VMRUN: host state saved to host save area (and guest loaded from VMSA); AE #VMEXIT: guest saved to VMSA, host loaded from host save area.
  * **B** — VMRUN: guest loaded from VMSA, host not saved; AE: guest saved to VMSA, host loaded from host save area.
  * **C** — VMRUN: guest loaded from VMSA, host not saved; AE: guest saved to VMSA, host initialized to reset values.
* The host save area for SEV-ES uses the same layout starting at offset 400h of the host save page (host TR at 490h). [App.B p.774]
* Additional content vs Table B-2: GPRs (RCX…R15), x87/SSE/AVX/AVX-512 state, XCR0, XSS, PKRU, TSC_AUX, DR0–DR3 and DRx_ADDR_MASK (type B only with DebugVirtualization), PL0–PL3_SSP, U_CET, VMPL (0CAh), GUEST_TSC_SCALE/OFFSET, REG_PROT_NONCE, Secure AVIC control (320h), guest exit information (GUEST_EXITCODE, GUEST_EXITINFO1/2, GUEST_EXITINTINFO, GUEST_NRIP), SEV_FEATURES (3B0h), VINTR_CTRL (3B8h: 7:0 V_TPR, 8 V_IRQ, 9 VGIF, 10 INT_SHADOW, 11 V_NMI, 12 V_NMI_MASK, 19:16 V_INTR_PRIO, 20 V_IGN_TPR, 26 V_NMI_ENABLE, 39:32 V_INTR_VECTOR, 63 BUSY), VIRTUAL_TOM, TLB_ID (3D0h), PCPU_ID (3D8h), EVENTINJ (3E0h, same format as VMCB 0A8h), FRED_RSP0, guest intercept vectors 900h–91Ch and MSR intercept vectors 920h–938h. [App.B Tbl.B-4 pp.774–780; §15.36.2 p.624; §15.36.15 p.635; §15.36.16 p.636; §15.36.21.2 p.641; §15.36.23 p.646]
* SEV_FEATURES bits: 0 SNPActive, 1 vTOM, 2 ReflectVC, 3 RestrictedInjection, 4 AlternateInjection, 5 DebugVirtualization, 6 PreventHostIBS, 7 BTBIsolation, 8 VmplSSS, 9 SecureTSC, 10 VmgexitParameter, 11 PmcVirtualization*, 12 IbsVirtualization, 13 GuestInterceptCtl*, 14 VmsaRegProt, 15 SmtProtection, 16 SecureAvic*, 20:17 reserved, 21 IbpbOnEntry, 63:22 reserved (* needs Allowed SEV Features). [App.B Tbl.B-4 p.777]
* VMRUN for SEV-ES additionally: integrity checksum, implicit VMLOAD, GPR and FPU load; any fault or checksum mismatch → VMEXIT_INVALID; ignores clean bits 10:5. AE #VMEXIT additionally performs VMSAVE, saves GPR/FPU, stores checksum, VMLOAD of host state, loads host GPRs, resets FPU. [§15.35.8 p.621–622; §15.35.9 p.622]
* The detailed B-4 column pairing is garbled in the local text extraction and is not reproduced beyond the offsets above that chapter text confirms.
