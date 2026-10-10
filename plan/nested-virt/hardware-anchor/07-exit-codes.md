# 07 — SVM exit codes (Appendix C, Table C-1) with exit information

Source table: [APM2 App.C Tbl.C-1 pp.784–786]. "Intercept exit codes are equal to the bit position of the corresponding flag in the VMCB's intercept vector." [APM2 App.C p.784]

**Extraction note.** In the local text the Code/Name and Cause columns of Table C-1 are vertically offset; codes and names are aligned with each other and were re-paired with their causes by order and by the intercept-bit rule. Table C-1 lists 8Eh (RDPRU) before 8Dh (XSETBV) — pairing confirmed by vector-4 bits 13 (XSETBV) and 14 (RDPRU).

**Universal columns:**
* **EXITINTINFO**: for *every* intercept, EXITINTINFO.V=1 if the intercept occurred while the guest was delivering an event through the IDT, with the event encoded; otherwise V=0. [APM2 §15.7.2 p.530] Not meaningful for VMRUN-failure codes (−1…−4), which occur before guest execution.
* **nRIP**: saved (next sequential RIP) for instruction intercepts of Table 15-7, MSR and IOIO intercepts, and #BP/#OF/#BR (INT3/INTO/BOUND) exceptions; **zero for all other exits**. [APM2 §15.7.1 p.530] Requires NRIPS.
* EXITINFO1/EXITINFO2 are "undefined for intercepts where their use is not indicated" [APM2 §15.6 p.528] — shown as "undef".
* "DA" = requires DecodeAssists (otherwise undefined).

---

## 1. Table

| Code | Name | Cause | EXITINFO1 | EXITINFO2 | nRIP | Citation |
|---|---|---|---|---|---|---|
| 00h–0Fh | VMEXIT_CR0_READ … VMEXIT_CR15_READ | Read of CR0–CR15 (MOV from CRn; CR0 also SMSW) | DA: [3:0] GPR, [63]=1 if MOV CRx (SMSW: no info, [63]=0) | undef | Y | [App.C p.784; §15.8.1 pp.532–533] |
| 10h–1Fh | VMEXIT_CR0_WRITE … VMEXIT_CR15_WRITE | Write of CR0–CR15 (MOV to CRn; CR0 also LMSW, CLTS) | DA: [3:0] GPR, [63]=1 (LMSW/CLTS: no info, [63]=0) | undef | Y | [App.C p.784; §15.8.1 pp.532–533] |
| 20h–2Fh | VMEXIT_DR0_READ … VMEXIT_DR15_READ | Read of DR0–DR15 | DA: [3:0] GPR, [63:4]=0 | undef | Y | [App.C p.784; §15.8.1 p.532] |
| 30h–3Fh | VMEXIT_DR0_WRITE … VMEXIT_DR15_WRITE | Write of DR0–DR15 | DA: [3:0] GPR, [63:4]=0 | undef | Y | [App.C p.784; §15.8.1 p.532] |
| 40h | VMEXIT_EXCP0 (#DE) | Exception vector 0 | undef | undef | 0 | [§15.12.1 p.540] |
| 41h | VMEXIT_EXCP1 (#DB) | Vector 1 (not ICEBP) | undef | undef | 0 | [§15.12.2 pp.540–541] |
| 42h | VMEXIT_EXCP2 | Vector 2 — intercept not implemented (undefined) | — | — | — | [§15.12.3 p.541] |
| 43h | VMEXIT_EXCP3 (#BP) | INT3 trap; rIP = INT3 | undef | undef | Y (next) | [§15.12.4 p.541; §15.7.1 p.530] |
| 44h | VMEXIT_EXCP4 (#OF) | INTO trap; rIP = INTO | undef | undef | Y (next) | [§15.12.5 p.541; §15.12 p.540] |
| 45h | VMEXIT_EXCP5 (#BR) | BOUND fault | undef | undef | Y (next) | [§15.12.6 p.541] |
| 46h | VMEXIT_EXCP6 (#UD) | | undef | undef | 0 | [§15.12.7 p.541] |
| 47h | VMEXIT_EXCP7 (#NM) | | undef | undef | 0 | [§15.12.8 p.541] |
| 48h | VMEXIT_EXCP8 (#DF) | rIP undefined | undef | undef | 0 | [§15.12.9 p.541] |
| 49h | VMEXIT_EXCP9 | Vector 9 — not implemented (undefined) | — | — | — | [§15.12.10 p.541] |
| 4Ah | VMEXIT_EXCP10 (#TS) | rIP = instruction or first instruction of new task | "undefined" (A-10) | undef | 0 | [§15.12.11 p.542] |
| 4Bh | VMEXIT_EXCP11 (#NP) | | error code | undef | 0 | [§15.12.12 p.542] |
| 4Ch | VMEXIT_EXCP12 (#SS) | | error code | undef | 0 | [§15.12.13 p.542] |
| 4Dh | VMEXIT_EXCP13 (#GP) | | error code | (not stated) | 0 | [§15.12.14 p.542] |
| 4Eh | VMEXIT_EXCP14 (#PF) | CR2 not written | #PF error code (protected-mode format) | faulting linear address | 0 | [§15.12.15 p.542] |
| 4Fh | VMEXIT_EXCP15 | reserved vector | — | — | 0 | [Tbl.8-1 p.247] |
| 50h | VMEXIT_EXCP16 (#MF) | FSW written first | undef | undef | 0 | [§15.12.16 p.542] |
| 51h | VMEXIT_EXCP17 (#AC) | | error code | undef | 0 | [§15.12.17 p.542] |
| 52h | VMEXIT_EXCP18 (#MC) | MC registers written first; SEV-ES AE | undef | undef | 0 | [§15.12.18 p.542; Tbl.15-33 p.618] |
| 53h | VMEXIT_EXCP19 (#XF) | MXCSR written first | undef | undef | 0 | [§15.12.19 p.543] |
| 54h | VMEXIT_EXCP20 | reserved vector | — | — | 0 | [Tbl.8-1 p.247] |
| 55h | VMEXIT_EXCP21 (#CP) | | error code | undef | 0 | [§15.12.21 p.543] |
| 56h–5Bh | VMEXIT_EXCP22–27 | reserved vectors | — | — | 0 | [Tbl.8-1 p.247] |
| 5Ch | VMEXIT_EXCP28 (#HV) | SNP Restricted Injection only | — | — | 0 | [§8.2.21 p.262] |
| 5Dh | VMEXIT_EXCP29 (#VC) | SEV-ES (intercept inadvisable) | — | — | 0 | [§15.35.5 p.619] |
| 5Eh | VMEXIT_EXCP30 (#SX) | Redirected INIT | error code (=1) | undef | 0 | [§15.12.20 p.543; §15.28 p.585] |
| 5Fh | VMEXIT_EXCP31 | reserved vector | — | — | 0 | [Tbl.8-1 p.247] |
| 60h | VMEXIT_INTR | Physical INTR (maskable interrupt); stays pending | undef | undef | 0 | [App.C p.784; §15.13.1 p.543] |
| 61h | VMEXIT_NMI | Physical NMI; stays pending | undef | undef | 0 | [App.C p.784; §15.13.2 p.543] |
| 62h | VMEXIT_SMI | Physical SMI ("EXITINFO1 field provides more information") | Fig.15-3: [0] SMISRC, [1] MCREDIR, [12:10] SEG, [32] TYPE, [33] VAL, [34] STR, [35] REP, [36–38] SZ8/16/32, [39–41] A16/32/64, [43] TF, [47:44] BRP, [63:48] PORT | rIP of I/O instruction if VAL | 0 | [App.C p.784; §15.13.3 pp.543–544] |
| 63h | VMEXIT_INIT | Physical INIT; stays pending until GIF=1 | undef | undef | 0 | [App.C p.784; §15.13.4 p.544] |
| 64h | VMEXIT_VINTR | Virtual INTR about to be taken; V_IRQ stays set | undef | undef | 0 | [App.C p.784; §15.13.5 p.545] |
| 65h | VMEXIT_CR0_SEL_WRITE | Write of CR0 changed bits other than TS/MP | presumably as 10h (inference) | undef | Y | [App.C p.784; Tbl.15-7 p.535] |
| 66h | VMEXIT_IDTR_READ | SIDT | undef | undef | Y | [App.C p.784] |
| 67h | VMEXIT_GDTR_READ | SGDT | undef | undef | Y | [App.C p.784] |
| 68h | VMEXIT_LDTR_READ | SLDT | undef | undef | Y | [App.C p.784] |
| 69h | VMEXIT_TR_READ | STR | undef | undef | Y | [App.C p.784] |
| 6Ah | VMEXIT_IDTR_WRITE | LIDT | undef | undef | Y | [App.C p.784] |
| 6Bh | VMEXIT_GDTR_WRITE | LGDT | undef | undef | Y | [App.C p.784] |
| 6Ch | VMEXIT_LDTR_WRITE | LLDT | undef | undef | Y | [App.C p.784] |
| 6Dh | VMEXIT_TR_WRITE | LTR | undef | undef | Y | [App.C p.784] |
| 6Eh | VMEXIT_RDTSC | RDTSC | undef | undef | Y | [App.C p.784] |
| 6Fh | VMEXIT_RDPMC | RDPMC | undef | undef | Y | [App.C p.784] |
| 70h | VMEXIT_PUSHF | PUSHF | undef | undef | Y | [App.C p.784] |
| 71h | VMEXIT_POPF | POPF | undef | undef | Y | [App.C p.784] |
| 72h | VMEXIT_CPUID | CPUID | undef | undef | Y | [App.C p.784] |
| 73h | VMEXIT_RSM | RSM | undef | undef | Y | [App.C p.784] |
| 74h | VMEXIT_IRET | IRET (exit before IRET executes) | undef | undef | Y | [App.C p.784; Tbl.15-7 p.535] |
| 75h | VMEXIT_SWINT | Software interrupt (INTn) | DA: [7:0] vector | undef | Y | [App.C p.784; §15.8.2 p.533] |
| 76h | VMEXIT_INVD | INVD | undef | undef | Y | [App.C p.784] |
| 77h | VMEXIT_PAUSE | PAUSE (after filter); SEV-ES AE, HW advances RIP | undef | undef | Y | [App.C p.784; §15.14.4 p.546; Tbl.15-33 p.618] |
| 78h | VMEXIT_HLT | HLT; SEV-ES AE | undef | undef | Y | [App.C p.784] |
| 79h | VMEXIT_INVLPG | INVLPG | DA: linear address | undef | Y | [App.C p.785; §15.8.3 p.533] |
| 7Ah | VMEXIT_INVLPGA | INVLPGA (address in rAX, ASID in ECX) | not provided | undef | Y | [App.C p.785; §15.8.3 p.533; §15.16.2 p.551] |
| 7Bh | VMEXIT_IOIO | IN/OUT/INS/OUTS to protected port ("EXITINFO1 provides more information") | Fig.15-2: [0] TYPE, [2] STR, [3] REP, [4–6] SZ8/16/32, [7–9] A16/32/64, [12:10] SEG, [31:16] PORT | rIP of next instruction | Y | [App.C p.785; §15.10.2 p.538] |
| 7Ch | VMEXIT_MSR | RDMSR/WRMSR to protected MSR | 0 = RDMSR, 1 = WRMSR | undef | Y | [App.C p.785; §15.11 p.540] |
| 7Dh | VMEXIT_TASK_SWITCH | Task switch | [15:0] incoming TSS selector | [31:0] error code (if any); [36] IRET; [38] far JMP; [44] has error code; [48] RF to be saved | 0 | [App.C p.785; §15.14.1 p.545] |
| 7Eh | VMEXIT_FERR_FREEZE | "FP legacy handling enabled, and processor is frozen in an x87/mmx instruction waiting for an interrupt" | undef | undef | 0 | [App.C p.785; §15.14.2 p.545] |
| 7Fh | VMEXIT_SHUTDOWN | Shutdown; save area undefined; control area valid except 60h, 61h, 68h | undef | undef | 0 | [App.C p.785; §15.14.3 p.546] |
| 80h | VMEXIT_VMRUN | VMRUN | undef | undef | Y | [App.C p.785] |
| 81h | VMEXIT_VMMCALL | VMMCALL (also VMGEXIT in non-SEV-ES guests) | undef | undef | Y | [App.C p.785; §15.35.6 p.621] |
| 82h | VMEXIT_VMLOAD | VMLOAD (or failed virtualized-VMLOAD checks) | undef | undef | Y | [App.C p.785; §15.33.1 p.610] |
| 83h | VMEXIT_VMSAVE | VMSAVE (or failed virtualized-VMSAVE checks; always for SEV-ES/SNP guests on SNP parts) | undef | undef | Y | [App.C p.785; §15.33.1 p.610; §15.36.12 p.635] |
| 84h | VMEXIT_STGI | STGI | undef | undef | Y | [App.C p.785] |
| 85h | VMEXIT_CLGI | CLGI | undef | undef | Y | [App.C p.785] |
| 86h | VMEXIT_SKINIT | SKINIT | undef | undef | Y | [App.C p.785] |
| 87h | VMEXIT_RDTSCP | RDTSCP | undef | undef | Y | [App.C p.785] |
| 88h | VMEXIT_ICEBP | ICEBP | undef | undef | Y | [App.C p.785] |
| 89h | VMEXIT_WBINVD | WBINVD or WBNOINVD | undef | undef | Y | [App.C p.785] |
| 8Ah | VMEXIT_MONITOR | MONITOR or MONITORX | undef | undef | Y | [App.C p.785] |
| 8Bh | VMEXIT_MWAIT | MWAIT or MWAITX (unconditional) | undef | undef | Y | [App.C p.785] |
| 8Ch | VMEXIT_MWAIT_CONDITIONAL | MWAIT/MWAITX if monitor hardware armed | undef | undef | Y | [App.C p.785] |
| 8Dh | VMEXIT_XSETBV | XSETBV | undef | undef | Y | [App.C p.785] |
| 8Eh | VMEXIT_RDPRU | RDPRU | undef | undef | Y | [App.C p.785] |
| 8Fh | VMEXIT_EFER_WRITE_TRAP | EFER MSR write trap (SEV-ES; AE; HW advances RIP) | new EFER value | undef | not stated | [App.C p.785; §15.35.10 p.623] |
| 90h | VMEXIT_CR0_WRITE_TRAP | CR0 write trap (SEV-ES) | new CR0 value | undef | not stated | [App.C p.785; §15.35.10 p.623] |
| 93h | VMEXIT_CR3_WRITE_TRAP | CR3 write trap (SEV-ES) | new CR3 value | undef | not stated | [App.C p.785; §15.35.10 p.623] |
| 94h | VMEXIT_CR4_WRITE_TRAP | CR4 write trap (SEV-ES) | new CR4 value | undef | not stated | [App.C p.785; §15.35.10 p.623] |
| A0h | VMEXIT_INVLPGB | INVLPGB | undef | undef | Y | [App.C p.785] |
| A1h | VMEXIT_INVLPGB_ILLEGAL | Illegal INVLPGB | undef | undef | Y | [App.C p.785] |
| A2h | VMEXIT_INVPCID | INVPCID | undef | undef | Y | [App.C p.785] |
| A3h | VMEXIT_MCOMMIT | MCOMMIT | undef | undef | not stated (not in Tbl.15-7) | [App.C p.785] |
| A4h | VMEXIT_TLBSYNC | TLBSYNC | undef | undef | Y | [App.C p.785] |
| A5h | VMEXIT_BUSLOCK | Bus lock while Bus Lock Threshold Counter = 0 (before instruction executes; RIP not advanced) | 0 | 0 | 0 | [App.C p.785; §15.14.5 p.546] |
| A6h | VMEXIT_IDLE_HLT | HLT if a virtual interrupt is not pending | undef | undef | Y | [App.C p.785; Tbl.15-7 p.536] |
| 400h | VMEXIT_NPF | Nested paging: host-level page fault ("EXITINFO1 contains fault error code; EXITINFO2 contains the guest physical address causing the fault") | bits: 0 P, 1 RW, 2 US, 3 RSV, 4 ID, 6 SS, 32 final-gPA translation, 33 guest-page-table walk, 37 supervisor-shadow-stack leaf (SSSCheck) / VMPL SSS value; SNP: 31 RMP, 34 ENC, 35 SIZEM, 36 VMPL; Secure AVIC: 63 Not Restartable | faulting guest physical address | 0 | [App.C p.786; §15.25.6 pp.572–573; §15.36.10 p.632; §15.36.21.4 p.642] |
| 401h | AVIC_INCOMPLETE_IPI | Virtual IPI delivery not completed | [63:32] ICRH, [31:0] ICRL | [63:32] ID (failure cause), [11:0] Index (for ID 1–3) | 0 | [App.C p.786; §15.29.9.1 pp.602–603] |
| 402h | AVIC_NOACCEL | Guest access to vAPIC register not handled by AVIC (fault or trap per Tbl.15-22; also EOI of level-triggered ISR) | [32] R/W (1 = write), [11:4] APIC offset[11:4] | [7:0] highest in-service vector if EOI write, else undefined | 0 | [App.C p.786; §15.29.9.2 pp.603–604] |
| 403h | VMEXIT_VMGEXIT | VMGEXIT (SEV-ES, AE, trap; HW advances RIP) | (GHCB protocol; VMGEXIT_RAX/CPL fields with VmgexitParameter) | — | not stated | [App.C p.786; §15.35.6 p.621] |
| 407h | VMEXIT_PML_FULL | Page Modification Logging buffer overflow; RIP not advanced; AE for SEV-ES/SNP | undef | undef | 0 | [App.C p.786; §15.25.15 p.578] |
| F000_0000h | (Unused) | "Reserved for Host" | — | — | — | [App.C p.786] |
| −1 | VMEXIT_INVALID | Invalid guest state in VMCB | undef | undef | — | [App.C p.786] |
| −2 | VMEXIT_BUSY | BUSY bit set in the VMSA ("Interrupt Injection Restrictions") | — | — | — | [App.C p.786; §15.36.16 p.637] |
| −3 | VMEXIT_IDLE_REQUIRED | Sibling thread not idle ("Side-Channel Protection") | — | — | — | [App.C p.786; §15.36.17 p.639] |
| −4 | VMEXIT_INVALID_PMC | Invalid PMC state ("Performance Monitoring Counter Virtualization") | — | — | — | [App.C p.786; §15.39 p.648] |

---

## 2. AVIC exit-info detail

**AVIC_INCOMPLETE_IPI — EXITINFO2.ID (Table 15-27)** [APM2 §15.29.9.1 p.603]:

| ID | Cause | Index meaning |
|---|---|---|
| 0 | Invalid interrupt type — trigger mode level, or unsupported destination type | reserved |
| 1 | IPI target not running — IsRunning clear in physical APIC ID table for a single/broad/multicast target | index of the physical or logical APIC ID table entry of the non-running target |
| 2 | Invalid IPI target — target not covered by the physical or logical ID table | index of the physical or logical table entry for the invalid target |
| 3 | Invalid backing page pointer in the physical APIC ID table | shorthand/broadcast: index in physical APIC ID table; directed: index in logical or physical table depending on destination mode |
| 4 | Invalid IPI vector (vector < 16) | reserved |
| 5 | Un-accelerated IPI — destination shorthand not Self (Secure AVIC) | reserved |
| >5 | Reserved | reserved |

EXITINFO2 layout: [63:32] ID, [31:12] reserved, [11:0] Index. [Fig.15-24 p.602]

**AVIC_NOACCEL — EXITINFO1** (Fig.15-25/Tbl.15-28): [63:33] reserved, [32] R/W, [31:12] reserved, [11:4] APIC_Offset[11:4] (offset[3:0]=0), [3:0] reserved. **EXITINFO2**: [7:0] vector of highest in-service interrupt for an attempted EOI (offset B0h), otherwise undefined; [63:8] reserved. [APM2 §15.29.9.2 p.604]

---

## 3. Codes referenced in the text but absent from Table C-1

| Name / value | Where | Note |
|---|---|---|
| VMEXIT_VC | §15.36.9 p.630 (ReflectVC: "the guest VM terminates with an exit code of VMEXIT_VC") | Numeric value not given in Vol2. |
| 404h PAGE_NOT_VALIDATED | §15.36.10 p.633 | Defined as a #VC error code (which "is equal to the #VMEXIT code" for NAE events) but not listed in Table C-1. |
| 406h NOT_RESTARTABLE | §15.36.21.4 p.642 | #VC error code; not in Table C-1. |
| 90h–9Fh | Earlier APM revision added "Codes 8Fh, 90h-9Fh, and 403h in Table C-1" [APM2 rev. history p.xliv] | Rev 3.45 Table C-1 lists only 90h, 93h, 94h; vector-4 bits 17, 18, 21–31 are reserved. [App.B p.765; App.C p.785] |

---

## 4. SEV-ES Automatic-Exit classification (Table 15-33) [APM2 §15.35.4 pp.618–619]

| Code | Name | HW advances RIP |
|---|---|---|
| 52h | VMEXIT_MC | No |
| 60h | VMEXIT_INTR | No |
| 61h | VMEXIT_NMI | No |
| 62h | VMEXIT_SMI | No |
| 63h | VMEXIT_INIT | No |
| 64h | VMEXIT_VINTR | No |
| 77h | VMEXIT_PAUSE | Yes |
| 78h | VMEXIT_HLT | Yes |
| 7Fh | VMEXIT_SHUTDOWN | No |
| 8Fh | VMEXIT_EFER_WRITE_TRAP | Yes |
| 90h | VMEXIT_CR0_WRITE_TRAP | Yes |
| 93h | VMEXIT_CR3_WRITE_TRAP | Yes |
| 94h | VMEXIT_CR4_WRITE_TRAP | Yes |
| A5h | VMEXIT_BUSLOCK | No |
| A6h | VMEXIT_IDLE_HLT | Yes |
| 400h | VMEXIT_NPF (only if PFCODE[3]=0, i.e. no reserved-bit fault) | No |
| 403h | VMEXIT_VMGEXIT | Yes |
| 407h | VMEXIT_PML_FULL | No |
| −1, −2, −3, −4 | INVALID, BUSY, IDLE_REQUIRED, INVALID_PMC | — |

All other exits are NAE (become #VC with error code = exit code). SEV-ES NPF never stores instruction bytes. [§15.35.4 p.619; §15.35.5 p.619]

---

## 5. Counts

* Table C-1 rows (as printed): **73** (5 range rows 0h–Fh, 10h–1Fh, 20h–2Fh, 30h–3Fh, 40h–5Fh; 25 rows 60h–78h; 20 rows 79h–8Ch; 6 rows 8Eh, 8Dh, 8Fh, 90h, 93h, 94h; 7 rows A0h–A6h; 10 rows 400h, 401h, 402h, 403h, 407h, F000_0000h, −1, −2, −3, −4).
* Distinct code values covered: 64 (CR/DR) + 32 (exceptions) + 48 (60h–8Fh) + 3 (90h, 93h, 94h) + 7 (A0h–A6h) + 5 (400h–403h, 407h) + 1 (F000_0000h) + 4 (negative) = **164**.
