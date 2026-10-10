# 06 — Intercept semantics (§15.7–§15.14)

---

## 1. General rules [APM2 §15.7 p.529]

* Two primary classes: **instruction** intercepts and **exception** intercepts (plus interrupt and miscellaneous intercepts).
* **Exception intercepts** "are checked when normal instruction processing must raise an exception before resolving possible double-fault conditions and before attempting delivery of the exception (which includes pushing an exception frame, accessing the IDT, etc.)." Some exceptions still write exception-specific registers before the intercept (see §4).
* "When an external or virtual interrupt is intercepted, the interrupt is left pending."
* **Instruction intercepts** "occur at well-defined points in instruction execution—before the results of the instruction are committed, but ordered in an intercept-specific priority relative to the instruction's exception checks. Generally, instruction intercepts are checked after simple exceptions (such as #GP—when CPL is incorrect—or #UD) have been checked, but before exceptions related to memory accesses (such as page faults) and exceptions based on specific operand values. There are several exceptions to this guideline, e.g., the RSM instruction."
* "Instruction breakpoints for the current instruction and pending data breakpoint traps from the previous instruction are designed to be checked before instruction intercepts."
* Restartability: "SVM is designed to safely restart, with the exception of task switches, any intercepted instruction (either atomic or idempotent) after the intercept." [§15.2.5 p.520]
* Guest state saved = state "as of the moment the intercept triggers"; trap intercepts occur after the instruction completes. [§15.7.1 p.529]
* SEV-ES: #VMEXITs (AE and NAE) are only taken if the corresponding intercept bit is set; NAE events become #VC in the guest. [§15.35.4 p.618]

---

## 2. Instruction intercepts — Table 15-7 reconstructed [APM2 §15.9 Tbl.15-7 pp.534–537]

All rows are instruction intercepts ⇒ **nRIP is saved** (NRIPS) [§15.7.1 p.530]; saved RIP = the intercepted instruction (fault-like, before commit).

| Intercept | Exit | Checked by | Priority vs. exceptions (Vol2 wording condensed) |
|---|---|---|---|
| Read/Write of CR0 | 00h / 10h | MOV to/from CR0, LMSW, SMSW, CLTS | Non-memory exceptions (CPL, illegal bit combinations, etc.) checked before the intercept. For LMSW and SMSW, SVM intercepts are checked before memory exceptions. |
| Read/Write of CR3 (excluding task switch) | 03h / 13h | MOV to/from CR3 (not checked by task-switch operations) | Non-memory exceptions first, then the intercept. A write intercept happens **before the TLB is flushed**. With PAE, the #GP from loading the four PDPEs is checked **after** the intercept — the VMM "cannot rely on the PDPEs being legal". CR3 reads/writes performed by VMRUN, #VMEXIT or task switches are not subject to this intercept. |
| Read/Write of other CRs | 00h–0Fh / 10h–1Fh | MOV to/from CRn | All normal exception checks take precedence. |
| Read/Write of DRn | 20h–2Fh / 30h–3Fh | MOV to/from DRn (not implicit DR6/DR7 writes) | All normal exception checks take precedence. |
| Selective CR0 write | 65h | MOV to CR0, LMSW | Same priority as generic CR0 write. Triggers only if a bit other than CR0.TS or CR0.MP changes; **CLTS does not check it**. If both selective and non-selective CR0-write intercepts are set, **the non-selective one wins**. **LMSW treats the selective intercept as non-selective** (intercepts regardless of value). |
| IDTR/GDTR/LDTR/TR read/write | 66h–6Dh | LIDT, SIDT, LGDT, SGDT, LLDT, SLDT, LTR, STR | Checked after #UD and #GP, before any memory access. |
| RDTSC | 6Eh | RDTSC | All exceptions before the intercept. |
| RDPMC | 6Fh | RDPMC | All exceptions before the intercept. |
| PUSHF | 70h | PUSHF | Intercept takes priority over any exceptions. |
| POPF | 71h | POPF | Intercept takes priority over any exceptions. |
| CPUID | 72h | CPUID | Intercept takes priority over any exceptions. |
| RSM | 73h | RSM | Intercept takes priority over any exceptions. |
| IRET | 74h | IRET | Intercept takes priority over any exceptions (i.e. exits **before** IRET executes). |
| Software interrupt | 75h | INTn | Intercept occurs **before any exceptions are checked**; reported CS:rIP = the INTn instruction. INTn through vectors 0–31 cannot be intercepted via exception intercepts. |
| INVD | 76h | INVD | Exceptions (#GP) checked before the intercept. |
| PAUSE | 77h | PAUSE | No exceptions to check. Pause-filter counting (§7 below). |
| HLT | 78h | HLT | All exceptions checked before the intercept. |
| IDLE_HLT | A6h | HLT | Occurs only if no virtual interrupt is pending (V_INTR or V_NMI). If HLT and IDLE_HLT intercepts are both set, **HLT wins**. |
| INVLPG | 79h | INVLPG | All exceptions (#GP) before the intercept. |
| INVLPGA | 7Ah | INVLPGA | All exceptions (#GP) before the intercept. |
| VMRUN | 80h | VMRUN | Exceptions (#GP) before the intercept. "The current implementation requires that the VMRUN intercept always be set in the VMCB." |
| VMLOAD | 82h | VMLOAD | Exceptions (#GP) before the intercept. |
| VMSAVE | 83h | VMSAVE | Exceptions (#GP) before the intercept. |
| VMMCALL | 81h | VMMCALL | Intercept takes priority over exceptions. **VMMCALL causes #UD in the guest if not intercepted.** |
| STGI | 84h | STGI | Exceptions (#GP) before the intercept. |
| CLGI | 85h | CLGI | Exceptions (#GP) before the intercept. |
| SKINIT | 86h | SKINIT | Exceptions (#GP) before the intercept. |
| RDTSCP | 87h | RDTSCP | All exceptions before the intercept. |
| ICEBP | 88h | ICEBP (opcode F1h) | Dispatches through IDT vector 1 but is **not** interceptable via the #DB exception intercept. |
| WBINVD | 89h | WBINVD, WBNOINVD | Exceptions (#GP) before the intercept. |
| MONITOR | 8Ah | MONITOR, MONITORX | All exceptions before the intercept. |
| MWAIT (unconditional) / MWAIT_CONDITIONAL | 8Bh / 8Ch | MWAIT, MWAITX | All exceptions before the intercept. Conditional intercept is checked **before** the unconditional one; with both set, an MWAIT that would enter the low-power state reports 8Ch, one that would not reports 8Bh. Same for MWAITX. |
| XSETBV | 8Dh | XSETBV | **Intercept before exceptions (#GP).** |
| RDPRU | 8Eh | RDPRU | All exceptions before the intercept. |
| INVLPGB | A0h | INVLPGB | Intercept takes priority over all exceptions except #GP for CPL≠0. |
| INVLPGB_ILLEGAL | A1h | "INVLPGB exception cases" | Intercept takes priority over all exceptions except #GP for CPL≠0. |
| INVPCID | A2h | INVPCID | Intercept takes priority over all exceptions except #GP for CPL≠0. |
| TLBSYNC | A4h | TLBSYNC | Exceptions (#GP) before the intercept. |

Not in Table 15-7 but defined as intercepts: MCOMMIT (A3h, 014h b3) — priority not specified; bus lock (A5h) — "occurs before guest instruction executes" [App.B p.765]; EFER/CR write traps (8Fh, 90h, 93h, 94h) — trap after the write [§15.35.10 p.623].

Page mapping of Table 15-7: rows CR0…DRn p.534; selective CR0…INVD p.535; PAUSE…MONITOR p.536; MWAIT…TLBSYNC p.537.

---

## 3. IOIO intercepts [APM2 §15.10 pp.537–539]

**IOPM format.** 12 KB of contiguous physical memory, 4 KB aligned; "a linear array of 64K+3 bits (two 4-Kbyte pages, and the first three bits of a third 4-Kbyte page)". Bit *n* ↔ I/O port *n*; 1 = intercept. Base = IOPM_BASE_PA (VMCB 040h), low 12 bits ignored. If the address of the last byte is ≥ max supported physical address → VMEXIT_INVALID. Should be WB memory. [§15.10.1 p.537]

**Behavior.** Only if IOIO_PROT (00Ch b27) is set. "For IN/OUT instructions that access more than a single byte, the permission bits for all bytes are checked; if any bit is set to 1, the I/O operation is intercepted." "Exceptions related to virtual x86 mode, IOPL, or the TSS-bitmap are checked before the SVM intercept check. All other exceptions are checked after the SVM intercept check." [§15.10.2 p.538] (The +3 bits cover multi-byte accesses starting at ports up to FFFFh.)

**EXITINFO1 for IOIO (Figure 15-2)** [§15.10.2 p.538]:

| Bits | Name | Meaning |
|---|---|---|
| 31:16 | PORT | Intercepted I/O port |
| 15:13 | — | Reserved |
| 12:10 | SEG | Effective segment number (string instructions; default DS; INS always ES = 0). Encodings per Vol3 Table A-32. [§15.10.3 p.538] |
| 9 | A64 | 64-bit address |
| 8 | A32 | 32-bit address |
| 7 | A16 | 16-bit address |
| 6 | SZ32 | 32-bit operand size |
| 5 | SZ16 | 16-bit operand size |
| 4 | SZ8 | 8-bit operand size |
| 3 | REP | Repeated port access |
| 2 | STR | String-based port access (INS, OUTS) |
| 1 | — | Reserved |
| 0 | TYPE | 0 = OUT, 1 = IN |

**EXITINFO2** = rIP of the instruction following the IN/OUT. [§15.10.2 p.538] nRIP also saved (IOIO listed). [§15.7.1 p.530]

SEV-SNP: all port I/O and CPUID in an SNP-active guest are treated as intercepted regardless of intercept bits and IOPM. [§15.36.12 p.635]

---

## 4. MSR intercepts [APM2 §15.11 pp.539–540]

**MSRPM format.** Four separate 16-Kbit (2 KB) vectors, packed into two contiguous physical pages (8 KB), 4 KB aligned; low 12 bits of MSRPM_BASE_PA ignored; last byte ≥ max PA → VMEXIT_INVALID; should be WB. Each MSR has 2 bits: **lsb = read intercept, msb = write intercept**; 1 = intercept.

| MSRPM byte offset | MSR range |
|---|---|
| 000h–7FFh | 0000_0000h – 0000_1FFFh |
| 800h–FFFh | C000_0000h – C000_1FFFh |
| 1000h–17FFh | C001_0000h – C001_1FFFh |
| 1800h–1FFFh | Reserved |

(Table 15-8 [§15.11 p.539].) Bit index for MSR *m* in a range starting at base *B* with byte offset *O*: bit position (m−B)·2 (read) and (m−B)·2+1 (write) from byte *O* — derived from the 2-bit-per-MSR rule.

* "If the MSR_PROT intercept is active, any attempt to read or write an MSR not covered by the MSRPM will automatically cause an intercept." If MSR_PROT is clear, RDMSR/WRMSR are not intercepted at all. [§15.11 p.539]
* Order of checks: (1) exceptions common to all MSRs (e.g. #GP if CPL≠0); (2) MSRPM intercept if MSR_PROT; (3) MSR-specific exceptions (password protection, unimplemented MSRs, reserved bits…). [§15.11 p.539]
* EXITINFO1 = 0 for RDMSR, 1 for WRMSR. [§15.11 p.540] nRIP saved. [§15.7.1 p.530] MSR number / data are in guest ECX / EDX:EAX (RAX in VMCB) — inference, not stated.
* x2AVIC: x2APIC MSR intercept checks and access checks have higher priority than AVIC access-permission checks. [§15.29.10 p.605] SNP Alternate Injection forces interception of 0x800–0x8FF. [§15.36.16 p.637]
* SEV_STATUS (C001_0131h) accesses cannot be intercepted. [§15.34.10 p.615–616]

---

## 5. Exception intercepts [APM2 §15.12 pp.540–543]

General:
* Error-code exceptions deliver the error code in EXITINFO1; the vector is EXITCODE−40h. [§15.12 p.540]
* Saved CS.SEL/rIP match what would be pushed on the exception frame, **except** for INT3, INTO, BOUND where the rIP of the instruction itself is saved (nRIP = next). [§15.12 p.540; §15.7.1 p.530]
* "Unless otherwise noted below, no special registers are written before an exception is intercepted." [§15.12 p.540]
* External interrupts and INTn do not check exception intercepts, even for vectors 0–31. [§15.12 p.540; §15.13 p.543]
* "Exceptions that occur during the handling of a prior exception are checked for intercepts before being combined with the prior exception (e.g., into a double-fault). If the result of combining exceptions is a double-fault or shutdown, the processor checks whether those are intercepted before attempting delivery." Example: #GP and #DF intercepted, guest #NP → #GP during delivery ⇒ exit reports **#GP** with EXITINTINFO=#NP; if only #DF were intercepted ⇒ exit reports #DF. [§15.12 p.540]
* Injected events are not subject to intercept checks. [§15.20 p.552]

| Vec | Exc | Exit | EXITINFO1 | EXITINFO2 | Special | Citation |
|---|---|---|---|---|---|---|
| 0 | #DE | 40h | undefined | undefined | | [§15.12.1 p.540] |
| 1 | #DB | 41h | undefined | undefined | Fault-type (instruction breakpoint, general detect) → rIP = faulting instruction; trap-type → rIP = next instruction. DR6 and DR7 are written before the intercept (VMCB values = what a #DB handler would see). ICEBP does **not** trigger #DB intercept. | [§15.12.2 pp.540–541; §8.2.2 p.249] |
| 2 | (NMI) | 42h | — | — | "This intercept bit is not implemented; use the NMI intercept instead. The effect of setting this bit is undefined." | [§15.12.3 p.541] |
| 3 | #BP | 43h | undefined | undefined | Applies to INT3 (CCh); CS:rIP = the INT3 instruction; nRIP = next. | [§15.12.4 p.541] |
| 4 | #OF | 44h | undefined | undefined | Applies to INTO (CEh); rIP = INTO; nRIP = next. | [§15.12.5 p.541; §15.12 p.540] |
| 5 | #BR | 45h | undefined | undefined | Fault from BOUND; nRIP = next. | [§15.12.6 p.541] |
| 6 | #UD | 46h | undefined | undefined | | [§15.12.7 p.541] |
| 7 | #NM | 47h | undefined | undefined | | [§15.12.8 p.541] |
| 8 | #DF | 48h | undefined | undefined | **rIP undefined**. Prior exceptions have written their status registers. | [§15.12.9 p.541] |
| 9 | (CSO) | 49h | — | — | "This intercept is not implemented. The effect of setting this bit is undefined." | [§15.12.10 p.541] |
| 10 | #TS | 4Ah | "undefined" per §15.12.11 (conflicts with the general error-code rule — A-10) | undefined | rIP may point to the instruction causing the task switch or to the first instruction of the incoming task. | [§15.12.11 p.542] |
| 11 | #NP | 4Bh | error code | undefined | | [§15.12.12 p.542] |
| 12 | #SS | 4Ch | error code | undefined | | [§15.12.13 p.542] |
| 13 | #GP | 4Dh | error code | (not stated) | | [§15.12.14 p.542] |
| 14 | #PF | 4Eh | #PF error code (protected-mode format, even in paged real mode) | faulting address | **Tested before CR2 is written** (CR2 not updated). Decode-assist instruction bytes may be provided (data faults). | [§15.12.15 p.542; §15.8.4 p.533] |
| 15 | — | 4Fh | — | — | Reserved vector | [§8.2 Tbl.8-1 p.247] |
| 16 | #MF | 50h | undefined | undefined | Tested after the x87 status word has been written. | [§15.12.16 p.542] |
| 17 | #AC | 51h | error code | undefined | | [§15.12.17 p.542] |
| 18 | #MC | 52h | undefined | undefined | Checked after all #MC-specific registers are written, before other guest state is modified; exits "whenever possible", shutdown only when not reasonable. Guest CR4.MCE=0 may cause shutdown on some processors unless HOST_MCE_OVERRIDE (EDX[23]) and host CR4.MCE=1. | [§15.12.18 pp.542–543] |
| 19 | #XF | 53h | undefined | undefined | Tested after MXCSR is written. | [§15.12.19 p.543] |
| 20 | — | 54h | — | — | Reserved vector | [Tbl.8-1 p.247] |
| 21 | #CP | 55h | error code | undefined | | [§15.12.21 p.543] |
| 22–27 | — | 56h–5Bh | — | — | Reserved vectors | [Tbl.8-1 p.247] |
| 28 | #HV | 5Ch | — | — | SNP Restricted Injection only; never generated by hardware. | [§8.2.21 p.262; §15.36.16 p.636] |
| 29 | #VC | 5Dh | — | — | SEV-ES; "inadvisable" to intercept. | [§15.35.5 p.619] |
| 30 | #SX | 5Eh | error code | undefined | Generated only by redirected INIT (error code 1). | [§15.12.20 p.543; §15.28 p.585] |
| 31 | — | 5Fh | — | — | Reserved vector | [Tbl.8-1 p.247] |

---

## 6. Interrupt intercepts [APM2 §15.13 pp.543–545]

"External interrupts, when intercepted, cause a #VMEXIT; the interrupt is held pending so that the interrupt can eventually be taken in the VMM."

| Intercept | Exit | Semantics | EXITINFO | Citation |
|---|---|---|---|---|
| INTR (00Ch b0) | 60h | Affects physical (not virtual) maskable interrupts. Interrupt stays pending. Physical interrupts have priority over virtual ones. | — | [§15.13.1 p.543; §15.21.4 p.555] |
| NMI (b1) | 61h | NMI stays pending (Tbl.15-13). "NMI interrupts (and SMIs) may be blocked for one instruction following an STI." With vNMI enabled, applies only to physical NMIs. | — | [§15.13.2 p.543; §15.21.9–10 p.557] |
| SMI (b2) | 62h | See Tbl.15-14. **Ignored when HWCR[SMMLOCK]=1.** SEV-ES guests always exit on SMI regardless of intercept bit. | EXITINFO1 per Fig.15-3; EXITINFO2 = rIP of the I/O instruction if SMI during I/O | [§15.13.3 pp.543–544; §15.35.11 p.623] |
| INIT (b3) | 63h | "An intercepted INIT remains pending until the VMM sets GIF", then taken or redirected (#SX). | — | [§15.13.4 pp.544–545; Tbl.15-12 p.557] |
| VINTR (b4) | 64h | "Taken just before a guest takes a virtual interrupt. When the intercept triggers, the virtual interrupt has not been taken, and remains pending in the guest's VMCB V_IRQ field." Useful for ExtINT emulation, auto-EOI PICs, and learning when interrupts become enabled. | — | [§15.13.5 p.545; §15.21.6 p.556] |

**EXITINFO1 for SMI intercept (Figure 15-3)** [§15.13.3 p.544]:

| Bits | Name | Meaning |
|---|---|---|
| 63:48 | PORT | Intercepted I/O port |
| 47:44 | BRP | I/O breakpoint matches |
| 43 | TF | EFLAGS.TF value |
| 42 | — | Reserved, RAZ |
| 41 | A64 | 64-bit address |
| 40 | A32 | 32-bit address |
| 39 | A16 | 16-bit address |
| 38 | SZ32 | 32-bit operand |
| 37 | SZ16 | 16-bit operand |
| 36 | SZ8 | 8-bit operand |
| 35 | REP | Repeated port access |
| 34 | STR | String access |
| 33 | VAL | Valid: SMI detected during an I/O instruction |
| 32 | TYPE | 0 = OUT, 1 = IN |
| 31:13 | — | Reserved, RAZ |
| 12:10 | SEG | Effective segment number |
| 9:2 | — | Reserved, RAZ |
| 1 | MCREDIR | SMI due to redirected machine-check error (SEV-ES §15.35.11) |
| 0 | SMISRC | 0 = internal (I/O trapping), 1 = external |

If the SMI was not asserted during an I/O instruction, the extra EXITINFO1/EXITINFO2 bits are undefined. [§15.13.3 p.544]

---

## 7. CR / DR intercepts and decode assists [APM2 §15.8 pp.532–534]

Requires DecodeAssists (Fn8000_000A_EDX[DecodeAssists]).

* **MOV CRx (Table 15-2)**: EXITINFO1[3:0] = GPR number; [62:4] = 0; [63] = 1 if the instruction was MOV CRx. "MOV-to-CR instructions always set bit 63 and provide the GPR number, except for CR0 as specified below."
* **CR0 writes**: MOV to CR0 → GPR provided (bit 63 set); **LMSW or CLTS → no additional information, bit 63 clear**.
* **CR0 reads**: MOV from CR0 → GPR provided, bit 63 set; **SMSW → no information, bit 63 clear**.
* **MOV DRx (Table 15-3)**: EXITINFO1[3:0] = GPR number; [63:4] = 0.
* **INTn (Table 15-4)**: EXITINFO1[7:0] = software interrupt number, [63:8] = 0.
* **INVLPG (Table 15-5)**: EXITINFO1 = linear address after segment-base addition and address-size masking. **INVLPGA**: the address is in guest rAX, not provided.
* **#PF / NPF instruction bytes (Table 15-6)**: see 02 file (0D0h).
* Without DecodeAssists these EXITINFO values are undefined. [§15.6 p.528]
* The selective CR0 write exit (65h) is not explicitly listed under §15.8.1; applying the same EXITINFO1 format is an inference.
* CR8 has ordinary read/write intercept bits (vector 0 bits 8 and 24). With V_INTR_MASKING=1 or AVIC, CR8 accesses go to V_TPR. [§15.21.2 p.554; §15.29.4.1 p.592]
* Alternate encoding: MOV to/from CR8 is available in 32-bit mode as LOCK MOV CR0 (works even with SVME=0). [§15.21.3 p.554]

---

## 8. Miscellaneous intercepts [APM2 §15.14 pp.545–547; §15.35.10 p.623]

| Intercept | Exit | Semantics | EXITINFO | Citation |
|---|---|---|---|---|
| Task switch (00Ch b29) | 7Dh | Checked by any instruction/event causing a task switch (JMP, CALL, exceptions, interrupts, INTn…). Checked after incoming TSS and task gate are validated, before the switch. Single intercept replaces separate CR3/EFLAGS/LDT checks. Not restartable in general. | EXITINFO1[15:0] = incoming TSS selector. EXITINFO2[31:0] = error code to push (if any, else undefined); EXITINFO2[36] = task switch caused by IRET; [38] = caused by far JMP; [44] = has error code; [48] = EFLAGS.RF value that would be saved in the outgoing TSS. | [§15.14.1 p.545; §15.2.5 p.520] |
| FERR_FREEZE (b30) | 7Eh | Checked when processor freezes due to FERR (IGNNE deasserted, legacy FERR via CR0.NE), waiting for an external interrupt to unfreeze. | — | [§15.14.2 p.545] |
| Shutdown (b31) | 7Fh | Any shutdown condition → #VMEXIT; control area valid except 60h, 61h, 68h; state-save area undefined. | — | [§15.14.3 p.546] |
| PAUSE with filter | 77h | Count (03Eh) loaded at VMRUN; each PAUSE decrements; exit when count reaches zero (§15.14.4) / goes below zero (Tbl.15-7) with PAUSE intercept set; count 0 → every PAUSE exits. Advanced mode: if cycles since the last PAUSE > threshold, reload count from VMCB; if < threshold, decrement. Threshold 0 → count-only. Field not written by hardware; SMI etc. may reload internal count. | — | [§15.14.4 p.546; Tbl.15-7 p.536] |
| Bus lock threshold | A5h | Counter (120h) loaded at VMRUN; before a guest bus lock: if >0 execute and decrement; if 0, bus lock not executed and #VMEXIT (before the instruction executes). Counter written back on #VMEXIT. A/D-bit update bus lock on non-WB page tables is still reported as BUSLOCK, not NPF. | EXITINFO1 = EXITINFO2 = 0 | [§15.14.5 pp.546–547] |
| IDLE_HLT | A6h | HLT when no virtual interrupt (V_INTR / V_NMI) pending; HLT intercept has priority. | — | [Tbl.15-7 p.536] |
| EFER write trap (010h b15) | 8Fh | SEV-ES only. AE **after** the register is modified. | EXITINFO1 = new value | [§15.35.10 p.623] |
| CR0 / CR3 / CR4 write trap (b16/b19/b20) | 90h / 93h / 94h | SEV-ES only; trap after write. | EXITINFO1 = new value | [§15.35.10 p.623] |
| VMGEXIT | 403h | No intercept bit — unconditional AE in SEV-ES guests; trap semantics (resumes after VMGEXIT). In non-SEV-ES guests it behaves exactly like VMMCALL. | (VMGEXIT_RAX/CPL with VmgexitParameter) | [§15.35.6 p.621] |
| AVIC | 401h / 402h | See 10-events-interrupts.md. AVIC register accesses are fault- or trap-style per Table 15-22. | see 07 | [§15.29.9 pp.601–604] |
| PML full | 407h | Not an intercept bit; exit when PML index out of 0–1FFh; RIP not advanced. | — | [§15.25.15 p.578] |

---

## 9. Always intercepted / cannot be intercepted

**Mandatory or forced intercepts**

| Item | Rule | Citation |
|---|---|---|
| VMRUN | Intercept bit must be set, else VMEXIT_INVALID. | [§15.5.1 p.526; Tbl.15-7 p.536] |
| VMMCALL | If not intercepted → #UD in guest (so effectively must be intercepted to be useful). | [§15.18 p.552; Tbl.15-7 p.536] |
| NMI when V_NMI_ENABLE=1 | NMI intercept must be set, else VMEXIT_INVALID. | [§15.21.10 p.557] |
| MSRs outside MSRPM ranges | Always intercepted when MSR_PROT=1. | [§15.11 p.539] |
| SEV-ES: SMI | Always #VMEXIT(SMI) regardless of intercept bit. | [§15.35.11 p.623] |
| SEV-ES: VMGEXIT | Unconditional AE. | [§15.35.6 p.621] |
| SEV-ES/SNP: CPUID, all port I/O | Unconditionally intercepted (SNP-active: NAE regardless of bits/IOPM). | [§15.36.12 p.635; §15.36.23 p.646] |
| SNP Restricted/Alternate Injection, Secure AVIC | Physical INTR, NMI, INIT, #MC treated as intercepted. | [§15.36.16 p.637; §15.36.21.2 p.641] |
| SNP-era VMSAVE inside SEV-ES/SNP guest | Always #VMEXIT(VMSAVE). | [§15.36.12 p.635] |

**Cannot be intercepted (by that mechanism)**

| Item | Rule | Citation |
|---|---|---|
| INTn using vectors 0–31 | Not via exception intercepts (use INTn intercept). | [Tbl.15-7 p.535; §15.12 p.540] |
| External interrupts with vectors 0–31 | Not via exception intercepts. | [§15.13 p.543] |
| ICEBP | Not via #DB intercept (use ICEBP intercept). | [§15.12.2 p.541; Tbl.15-7 p.536] |
| Exception vectors 2 and 9 | Intercept bits not implemented; setting them has undefined effect. | [§15.12.3, §15.12.10 p.541] |
| Injected events (EVENTINJ) | Not subject to intercept checks (secondary exceptions are). | [§15.20 p.552] |
| CR3 loads by VMRUN/#VMEXIT/task switch | Not subject to CR3 intercept. | [Tbl.15-7 p.534] |
| Implicit DR6/DR7 writes | Not subject to DR intercepts. | [Tbl.15-7 p.534] |
| CLTS | Does not check the selective CR0 intercept (does check non-selective CR0 write). | [Tbl.15-7 p.535] |
| SMI when HWCR.SmmLock=1 | SMI intercept ignored. | [§15.13.3 p.544] |
| SEV_STATUS MSR | Accesses cannot be intercepted. | [§15.34.10 p.616] |
| Any instruction without an intercept bit | No mechanism (e.g. STI/CLI, SWAPGS, SYSCALL/SYSRET, MOV Sreg, XSAVE family, RDRAND…) — follows from the finite intercept list in Table B-1. | [App.B Tbl.B-1 pp.763–765] |

---

## 10. Trap-style vs fault-style exits

| Style | Exits | Saved RIP | Citation |
|---|---|---|---|
| **Fault-style** (before instruction commits) | All Table 15-7 instruction intercepts (CR/DR/IDTR…/RDTSC/RDPMC/PUSHF/POPF/CPUID/RSM/IRET/INTn/INVD/PAUSE/HLT/IDLE_HLT/INVLPG/INVLPGA/VMRUN/VMLOAD/VMSAVE/VMMCALL/STGI/CLGI/SKINIT/RDTSCP/ICEBP/WBINVD/MONITOR/MWAIT/XSETBV/RDPRU/INVLPGB/INVPCID/TLBSYNC), IOIO, MSR, MCOMMIT (presumed), bus lock ("before guest instruction executes"), NPF, fault-type exceptions, AVIC fault-type accesses | Intercepted instruction; nRIP = next sequential (instruction intercepts, MSR, IOIO) | [§15.7 p.529; §15.7.1 p.530; App.B p.765; §15.29.3.1 p.588] |
| **Trap-style** (after instruction completes) | Trap-type #DB (data/I-O breakpoints, single step), CR/EFER write traps, VMGEXIT, AVIC trap-type accesses | Next instruction; state includes effects | [§15.7.1 p.529; §15.35.10 p.623; §15.35.6 p.621; §15.29.3.1 p.588] |
| **Trap exceptions reported at instruction** | #BP (INT3), #OF (INTO) intercepts (and #BR fault) | rIP of INT3/INTO/BOUND; nRIP = next | [§15.12 p.540; §15.7.1 p.530] |
| **Boundary events** | INTR, NMI, SMI, INIT, VINTR, FERR_FREEZE | Instruction boundary; event remains pending | [§15.13 p.543; §15.14.2 p.545] |
| **Abort-like** | #DF (rIP undefined), SHUTDOWN (save area undefined), #MC | — | [§15.12.9 p.541; §15.14.3 p.546] |
| **Task switch** | 7Dh | Before switch; rIP may be the originating instruction (not generally restartable) | [§15.14.1 p.545; §15.12.11 p.542] |

SEV-ES AE table marks which exits the hardware advances RIP for: PAUSE, HLT, EFER/CR write traps, IDLE_HLT, VMGEXIT → "Yes"; MC, INTR, NMI, SMI, INIT, VINTR, SHUTDOWN, BUSLOCK, NPF, PML_FULL → "No". [§15.35.4 Tbl.15-33 pp.618–619]
