# 02 — VMCB Control Area (Appendix B, Table B-1)

Primary source: [APM2 App.B Tbl.B-1 pp.763–769]. The control area starts at VMCB offset 0, is padded to 1024 bytes (000h–3FFh); "All unused bytes must be zero, as they are reserved for future expansion. It is recommended that software zero out any newly allocated VMCB." [APM2 App.B p.763]

**Extraction note.** The local `pdftotext -layout` rendering of Table B-1 misaligns the Offset/Bit/Function columns. Every offset/bit below was reconstructed by (a) row order in the table, (b) cross-checking against chapter-15 text that states offsets/bits explicitly, and (c) the Appendix C rule "Intercept exit codes are equal to the bit position of the corresponding flag in the VMCB's intercept vector" [APM2 App.C p.784]. Cross-check anchors are listed in §9 at the end of this file.

Column legend:
* **Gate** – CPUID feature that must be present for the field to be meaningful (see 01-enabling-msrs-cpuid.md). "base" = present on every SVM processor.
* **Clean** – VMCB clean bit that covers the field (Figure 15-4, [APM2 §15.15.3 p.548]); "uncached" = explicitly listed as not cached [APM2 §15.15.3 p.549]; "—" = not mentioned in the clean-bit table.
* **Written on #VMEXIT** – whether the processor writes the field on #VMEXIT (Y), only reads it at VMRUN (N), or other.

---

## 1. Intercept vectors (000h–017h)

"Intercept exit codes are equal to the bit position of the corresponding flag in the VMCB's intercept vector" — vector *n* at offset 4·n contributes exit codes 32·n + bit. [APM2 App.C p.784]

| Offset | Bits | Name / function | Exit code | Gate | Clean | Written on #VMEXIT | Citation |
|---|---|---|---|---|---|---|---|
| 000h (vector 0) | 15:0 | Intercept reads of CR0–CR15 (bit *n* = CR*n*) | 00h–0Fh | base | I (bit 0) | N | [App.B p.763] |
| 000h | 31:16 | Intercept writes of CR0–CR15 (bit 16+*n* = CR*n*) | 10h–1Fh | base | I | N | [App.B p.763] |
| 004h (vector 1) | 15:0 | Intercept reads of DR0–DR15 | 20h–2Fh | base | I | N | [App.B p.763] |
| 004h | 31:16 | Intercept writes of DR0–DR15 | 30h–3Fh | base | I | N | [App.B p.763] |
| 008h (vector 2) | 31:0 | Intercept exception vectors 0–31 (bit *n* = vector *n*). Bits 2 and 9: "not implemented… effect of setting this bit is undefined". | 40h–5Fh | base | I | N | [App.B p.763; §15.12.3 p.541; §15.12.10 p.541] |
| 00Ch (vector 3) | 0 | INTR (physical maskable interrupt) | 60h | base | I | N | [App.B p.763] |
| 00Ch | 1 | NMI | 61h | base | I | N | [App.B p.763] |
| 00Ch | 2 | SMI | 62h | base | I | N | [App.B p.763] |
| 00Ch | 3 | INIT | 63h | base | I | N | [App.B p.763] |
| 00Ch | 4 | VINTR (virtual maskable interrupt) | 64h | base | I | N | [App.B p.763] |
| 00Ch | 5 | CR0 writes that change bits other than CR0.TS or CR0.MP (selective CR0 write) | 65h | base | I | N | [App.B p.763] |
| 00Ch | 6 | Reads of IDTR (SIDT) | 66h | base | I | N | [App.B p.763] |
| 00Ch | 7 | Reads of GDTR (SGDT) | 67h | base | I | N | [App.B p.763] |
| 00Ch | 8 | Reads of LDTR (SLDT) | 68h | base | I | N | [App.B p.763] |
| 00Ch | 9 | Reads of TR (STR) | 69h | base | I | N | [App.B p.763] |
| 00Ch | 10 | Writes of IDTR (LIDT) | 6Ah | base | I | N | [App.B p.763] |
| 00Ch | 11 | Writes of GDTR (LGDT) | 6Bh | base | I | N | [App.B p.763] |
| 00Ch | 12 | Writes of LDTR (LLDT) | 6Ch | base | I | N | [App.B p.763] |
| 00Ch | 13 | Writes of TR (LTR) | 6Dh | base | I | N | [App.B p.763] |
| 00Ch | 14 | RDTSC | 6Eh | base | I | N | [App.B p.763] |
| 00Ch | 15 | RDPMC | 6Fh | base | I | N | [App.B p.763] |
| 00Ch | 16 | PUSHF | 70h | base | I | N | [App.B p.764] |
| 00Ch | 17 | POPF | 71h | base | I | N | [App.B p.764] |
| 00Ch | 18 | CPUID | 72h | base | I | N | [App.B p.764] |
| 00Ch | 19 | RSM | 73h | base | I | N | [App.B p.764] |
| 00Ch | 20 | IRET | 74h | base | I | N | [App.B p.764] |
| 00Ch | 21 | INTn (software interrupt) | 75h | base | I | N | [App.B p.764] |
| 00Ch | 22 | INVD | 76h | base | I | N | [App.B p.764] |
| 00Ch | 23 | PAUSE | 77h | base (filtering: PauseFilter) | I | N | [App.B p.764] |
| 00Ch | 24 | HLT | 78h | base | I | N | [App.B p.764] |
| 00Ch | 25 | INVLPG | 79h | base | I | N | [App.B p.764] |
| 00Ch | 26 | INVLPGA | 7Ah | base | I | N | [App.B p.764] |
| 00Ch | 27 | IOIO_PROT — intercept IN/OUT to ports selected by IOPM | 7Bh | base | I | N | [App.B p.764] |
| 00Ch | 28 | MSR_PROT — intercept RDMSR/WRMSR to MSRs selected by MSRPM | 7Ch | base | I | N | [App.B p.764] |
| 00Ch | 29 | Task switches | 7Dh | base | I | N | [App.B p.764] |
| 00Ch | 30 | FERR_FREEZE (processor "freezing" during legacy FERR handling) | 7Eh | base | I | N | [App.B p.764] |
| 00Ch | 31 | Shutdown events | 7Fh | base | I | N | [App.B p.764] |
| 010h (vector 4) | 0 | VMRUN (**must be set**; clear → VMEXIT_INVALID) | 80h | base | I | N | [App.B p.765; §15.5.1 p.526; Tbl.15-7 p.536] |
| 010h | 1 | VMMCALL | 81h | base | I | N | [App.B p.765] |
| 010h | 2 | VMLOAD | 82h | base | I | N | [App.B p.765] |
| 010h | 3 | VMSAVE | 83h | base | I | N | [App.B p.765] |
| 010h | 4 | STGI | 84h | base | I | N | [App.B p.765] |
| 010h | 5 | CLGI | 85h | base | I | N | [App.B p.765] |
| 010h | 6 | SKINIT | 86h | base | I | N | [App.B p.765] |
| 010h | 7 | RDTSCP | 87h | base | I | N | [App.B p.765] |
| 010h | 8 | ICEBP (INT1, opcode F1h) | 88h | base | I | N | [App.B p.765] |
| 010h | 9 | WBINVD and WBNOINVD | 89h | base | I | N | [App.B p.765] |
| 010h | 10 | MONITOR / MONITORX | 8Ah | base | I | N | [App.B p.765] |
| 010h | 11 | MWAIT / MWAITX unconditionally | 8Bh | base | I | N | [App.B p.765] |
| 010h | 12 | MWAIT / MWAITX if monitor hardware is armed (conditional) | 8Ch | base | I | N | [App.B p.765] |
| 010h | 13 | XSETBV | 8Dh | base | I | N | [App.B p.765] |
| 010h | 14 | RDPRU | 8Eh | base | I | N | [App.B p.765] |
| 010h | 15 | EFER writes (trap) | 8Fh | SEV-ES only | I | N | [App.B p.765; §15.35.10 p.623] |
| 010h | 16 | CR0 writes (trap) | 90h | SEV-ES only | I | N | [App.B p.765; §15.35.10 p.623] |
| 010h | 18:17 | RESERVED | — | — | — | — | [App.B p.765] |
| 010h | 19 | CR3 writes (trap) | 93h | SEV-ES only | I | N | [App.B p.765; §15.35.10 p.623] |
| 010h | 20 | CR4 writes (trap) | 94h | SEV-ES only | I | N | [App.B p.765; §15.35.10 p.623] |
| 010h | 31:21 | RESERVED | — | — | — | — | [App.B p.765] |
| 014h (vector 5) | 0 | All INVLPGB instructions | A0h | INVLPGB support | I | N | [App.B p.765] |
| 014h | 1 | Only illegally specified INVLPGB instructions | A1h | INVLPGB support | I | N | [App.B p.765] |
| 014h | 2 | INVPCID | A2h | base (INVPCID) | I | N | [App.B p.765] |
| 014h | 3 | MCOMMIT | A3h | MCOMMIT | I | N | [App.B p.765] |
| 014h | 4 | TLBSYNC ("Presence of this bit is indicated by CPUID Fn8000_000A, EDX[24] = 1") | A4h | TlbiCtl (EDX[24]) | I | N | [App.B p.765] |
| 014h | 5 | Bus lock operations when Bus Lock Threshold Counter is 0 ("occurs before guest instruction executes") | A5h | BusLockThreshold (EDX[29]) | I | N | [App.B p.765; §15.14.5 p.546] |
| 014h | 6 | HLT if a virtual interrupt is not pending (IDLE_HLT) | A6h | IdleHltIntercept `[Vol3/not verified locally]` | I | N | [App.B p.765; Tbl.15-7 p.536] |
| 014h | 31:7 | RESERVED, SBZ | — | — | — | — | [App.B p.765] |
| 018h–03Bh | — | RESERVED, SBZ | — | — | — | — | [App.B p.765] |

Defined intercept bits: vector 0 = 32, vector 1 = 32, vector 2 = 32 (30 meaningful; bits 2, 9 undefined effect), vector 3 = 32, vector 4 = 19, vector 5 = 7 → **154 defined intercept bits**.

Behavior notes on intercept vectors:
* Read by VMRUN; "On exit from the guest, the internal intercept registers are cleared so no host operations will be intercepted." [APM2 §15.5.1 p.524; §15.6 p.528]
* EFER/CR write-trap intercepts are "only supported for SEV-ES guests". [APM2 §15.35.10 p.623]

---

## 2. Pause filter, permission maps, TSC offset (03Ch–057h)

| Offset | Bits | Name | Semantics | Gate | Clean | Written on #VMEXIT | Citation |
|---|---|---|---|---|---|---|---|
| 03Ch | 15:0 | PAUSE_FILTER_THRESHOLD | Cycle count used to reset the pause counter (advanced pause filtering). 0 → count-only mode. | PauseFilterThreshold | — (not listed) | N | [App.B p.765; §15.14.4 p.546] |
| 03Eh | 15:0 | PAUSE_FILTER_COUNT | Loaded into an internal counter at VMRUN; each PAUSE decrements; PAUSE intercept occurs when count exhausted (see 13-misc-features.md for the "zero" vs "below zero" wording conflict). "The VMCB.PauseFilterCount field is not written by the processor. Certain events, including SMI, can cause the internal count to be reloaded from the VMCB." | PauseFilter (EDX[10]) | I ("Pause Filter Count") | **N** (explicit) | [App.B p.765; Tbl.15-7 p.536; §15.14.4 p.546; §15.15.3 p.548] |
| 040h | 63:0 | IOPM_BASE_PA | Physical base of the 12 KB I/O permission map; bits 11:0 ignored. Last byte ≥ max supported PA → VMEXIT_INVALID. | base | IOPM (bit 1) | N | [App.B p.765; §15.10.1 p.537] |
| 048h | 63:0 | MSRPM_BASE_PA | Physical base of the 8 KB MSR permission map; bits 11:0 ignored. Last byte ≥ max supported PA → VMEXIT_INVALID. | base | IOPM (bit 1) | N | [App.B p.766; §15.11 p.539] |
| 050h | 63:0 | TSC_OFFSET | Added to TSC in RDTSC/RDTSCP (and RDMSR TSC per TSC-ratio formula). "This offset is cleared when the guest exits back to the host." Not used for Secure TSC guests. | base | I | N (internal copy cleared) | [App.B p.766; §15.5.1 p.524; §15.6 p.528; §15.30.5 p.607; §15.36.18 p.639] |

---

## 3. ASID / TLB / RAP qword (058h)

| Offset | Bits | Name | Semantics | Gate | Clean | Written on #VMEXIT | Citation |
|---|---|---|---|---|---|---|---|
| 058h | 31:0 | Guest ASID | ASID used while running the guest. **0 → VMEXIT_INVALID** (ASID 0 reserved for host). Max is implementation-specific (CPUID Fn8000_000A_EBX). | base | ASID (bit 2) | N | [App.B p.766; §15.5.1 p.524–526; §15.25.1 p.570] |
| 058h | 39:32 | TLB_CONTROL | 00h do nothing; 01h flush entire TLB (all entries, all ASIDs) on VMRUN — "Should only be used by legacy hypervisors"; 03h flush this guest's TLB entries; 07h flush this guest's non-global TLB entries; "All other encodings are reserved." VMRUN "reads, but does not change" this field. | 00h/01h base; 03h/07h FlushByAsid | **uncached** | **N** (explicit) | [App.B p.766; §15.16.1 Tbl.15-9 p.550; §15.15.3 p.549] |
| 058h | 40 | ALLOW_LARGER_RAP | 0: guest return-address-predictor size is 32; 1: RAP size = CPUID Fn8000_0021_EBX[RapSize] (≥32). | ERAPS (Fn8000_0021_EAX[24]) | — | N | [App.B p.766; §15.37.2 p.647] |
| 058h | 41 | CLEAR_RAP | 1: clear the RAP on VMRUN before entering guest mode. | ERAPS | — | N | [App.B p.766; §15.37.2 p.647] |
| 058h | 63:42 | RESERVED, SBZ | — | — | — | — | [App.B p.766] |

---

## 4. Virtual interrupt control qword (060h)

Offsets 060h–067h ("V_TPR, V_IRQ, V_INTR_PRIO, V_IGN_TPR, V_INTR_MASKING, V_INTR_VECTOR (Offset 60h–67h)") are covered by clean bit 3 (TPR). Whether the parenthetical covers *all* bits of the qword (VGIF_EN, V_NMI_ENABLE, AVIC enables) is not stated — README A-13. [APM2 §15.15.3 p.548]

| Offset | Bits | Name | Semantics | Gate | Clean | Written on #VMEXIT | Citation |
|---|---|---|---|---|---|---|---|
| 060h | 7:0 | V_TPR | Virtual TPR for the guest; bits 3:0 hold the 4-bit value, bits 7:4 SBZ. Loaded by VMRUN, written back by #VMEXIT. CR8 accesses use it per V_INTR_MASKING/AVIC rules. AVIC copies TPR[7:4] writes to V_TPR. | base | TPR (bit 3) | **Y** | [App.B p.766; §15.21.2 p.554; §15.6 p.528; §15.29.3.1 p.590] |
| 060h | 8 | V_IRQ | Nonzero → virtual INTR pending. Loaded by VMRUN; cleared by hardware when the virtual interrupt is dispatched (after intercept check, before IDT access); written back on #VMEXIT; internal copy cleared on #VMEXIT. Ignored when AVIC enabled. | base | TPR | **Y** | [App.B p.766; §15.21.4 p.555; §15.29.8.3 p.601] |
| 060h | 9 | VGIF (V_GIF) | Virtual GIF value. Loaded on VMRUN, saved on #VMEXIT (when VGIF_EN). 0 masks virtual interrupts (and virtual NMIs). Guest STGI/CLGI (not intercepted) set/clear it. | VGIF (EDX[16]) | TPR? (A-13) | **Y** (if VGIF_EN) | [App.B p.766; §15.33.2 p.610; §15.21.10 p.558] |
| 060h | 10 | (not listed in Table B-1) | Bit 10 is absent from Table B-1's bit list (implicitly reserved). In the SEV-ES VMSA VINTR_CTRL encoding bit 10 is INT_SHADOW. | — | — | — | [App.B p.766; App.B Tbl.B-4 p.778] |
| 060h | 11 | V_NMI | Nonzero → virtual NMI pending. Cleared by hardware when the virtual NMI is taken. Loaded only when V_NMI_ENABLE=1; written back on #VMEXIT. | VNMI | TPR? (A-13) | **Y** | [App.B p.766; §15.21.10 p.558] |
| 060h | 12 | V_NMI_MASK | Nonzero → virtual NMIs masked. Set by hardware when a virtual NMI is taken; cleared on successful guest IRET or on #VMEXIT during virtual-NMI delivery (saved as 0 in that case). VMRUN sets it when EVENTINJ injects an NMI with vNMI enabled. | VNMI | TPR? (A-13) | **Y** | [App.B p.766; §15.21.10 p.558] |
| 060h | 15:13 | RESERVED, SBZ | — | — | — | — | [App.B p.766] |
| 060h | 19:16 | V_INTR_PRIO | 4-bit priority of the pending virtual interrupt; taken only if > V_TPR (unless V_IGN_TPR). Ignored when AVIC enabled. | base | TPR | N | [App.B p.766; §15.21.4 p.555] |
| 060h | 20 | V_IGN_TPR | Nonzero → current virtual interrupt ignores (virtual) TPR (e.g. ExtINT). Ignored when AVIC enabled. | base | TPR | N | [App.B p.766; §15.21.4 p.555] |
| 060h | 23:21 | RESERVED, SBZ | — | — | — | — | [App.B p.766] |
| 060h | 24 | V_INTR_MASKING | Virtualize masking of INTR (EFLAGS.IF) and TPR (CR8). 1: host IF at VMRUN controls physical interrupts, guest IF controls virtual only; CR8 → V_TPR only. Internal copy cleared on #VMEXIT. | base | TPR | N | [App.B p.766; §15.21.1–15.21.2 p.554; §15.6 p.528] |
| 060h | 25 | VGIF_EN | Virtual GIF enable. | VGIF | TPR? (A-13) | N | [App.B p.766; §15.33.2 p.610] |
| 060h | 26 | V_NMI_ENABLE | NMI virtualization enable. **Requires NMI intercept (00Ch bit 1) set, else VMEXIT_INVALID.** With it set, NMI intercept applies only to physical NMIs. | VNMI | TPR? (A-13) | N | [App.B p.766; §15.21.10 p.557] |
| 060h | 29:27 | RESERVED, SBZ | — | — | — | — | [App.B p.766] |
| 060h | 30 | x2AVIC Enable | x2APIC MSR-interface virtualization; requires AVIC Enable=1 else VMEXIT_INVALID. | x2AVIC (EDX[18]) | TPR? (A-13) | N | [App.B p.766; §15.29.4.1 p.592] |
| 060h | 31 | AVIC Enable | Enables AVIC for this vCPU; requires nested paging; implicitly disables V_IRQ, V_INTR_PRIO, V_IGN_TPR, V_INTR_VECTOR; CR8 then always uses V_TPR/backing page regardless of V_INTR_MASKING. | AVIC (EDX[13]) | TPR? (A-13) | N | [App.B p.766; §15.29.4.1 p.592] |
| 060h | 39:32 | V_INTR_VECTOR | Vector delivered for the virtual interrupt (no INTACK). Ignored when AVIC enabled. | base | TPR | N | [App.B p.766; §15.21.4 p.555] |
| 060h | 63:40 | RESERVED, SBZ | — | — | — | — | [App.B p.766] |

---

## 5. Interrupt shadow and exit information (068h–08Fh)

| Offset | Bits | Name | Semantics | Gate | Clean | Written on #VMEXIT | Citation |
|---|---|---|---|---|---|---|---|
| 068h | 0 | INTERRUPT_SHADOW | Guest is in an interrupt shadow (e.g. instruction after STI/MOV SS). Loaded on VMRUN, saved on #VMEXIT. Ignored (replaced by VMSA VIntrCtrl bit 10) under SNP Alternate Injection. | base | **uncached** | **Y** | [App.B p.767; §15.21.5 p.556; §15.6 p.528; §15.36.16 p.637] |
| 068h | 1 | GUEST_INTERRUPT_MASK | "Value of the RFLAGS.IF bit for SEV-ES guest." (Write behavior not stated; presumably written on #VMEXIT of SEV-ES guests because RFLAGS is encrypted.) | SEV-ES | — | Y? (not stated) | [App.B p.767] |
| 068h | 63:2 | RESERVED, SBZ | — | — | — | — | [App.B p.767] |
| 070h | 63:0 | EXITCODE | Reason for #VMEXIT (Appendix C); −1…−4 for VMRUN failures. | base | uncached | **Y** | [App.B p.767; §15.6 p.528; App.C p.784] |
| 078h | 63:0 | EXITINFO1 | Exit-specific info; "undefined for intercepts where their use is not indicated". | base | uncached | **Y** | [App.B p.767; §15.6 p.528] |
| 080h | 63:0 | EXITINFO2 | Exit-specific info; undefined where not indicated. | base | uncached | **Y** | [App.B p.767; §15.6 p.528] |
| 088h | 63:0 | EXITINTINFO | Event being delivered through the IDT when the intercept occurred (format: 7:0 VECTOR, 10:8 TYPE, 11 EV, 30:12 reserved, 31 V, 63:32 ERRORCODE). | base | uncached | **Y** | [App.B p.767; §15.7.2 Fig.15-1 p.530] |

---

## 6. Nested paging / security enable qword and pointers (090h–0B7h)

| Offset | Bits | Name | Semantics | Gate | Clean | Written on #VMEXIT | Citation |
|---|---|---|---|---|---|---|---|
| 090h | 0 | NP_ENABLE | Enable nested paging. Host must have CR0.PG=1 else VMEXIT_INVALID. Automatically disabled by #VMEXIT. | NP | — (A-13) | N | [App.B p.767; §15.25.3 p.571] |
| 090h | 1 | SEV enable | Secure Encrypted Virtualization. Requires NP, HWCR.SmmLock=1, ASID ≤ NumEncryptedGuests (else VMEXIT_INVALID). Ignored when SYSCFG.MemEncryptionModEn=0. | Fn8000_001F_EAX[1] | — | N | [App.B p.767; §15.34.3 p.611–612] |
| 090h | 2 | SEV-ES enable | Encrypted state; requires SEV and LBR virtualization. | Fn8000_001F_EAX[3] | — | N | [App.B p.767; §15.35.2 p.617] |
| 090h | 3 | GMET | Guest Mode Execute Trap; "For processors that don't support GMET this bit is ignored." | GMET (EDX[17]) | — | N | [App.B p.767; §15.25.13 p.576] |
| 090h | 4 | SSSCheckEn | Supervisor shadow-stack restrictions in nested page tables. NP must be enabled (else VMEXIT_INVALID); silently ignored unless host PAE+NXE (wording issue, README A-07). Mutually exclusive with VMSA SEV_FEATURES[VmplSSS] (both → VMEXIT_INVALID). | SSSCheck (EDX[19]) | — | N | [App.B p.767; §15.25.14 p.577; §15.36.7 p.629] |
| 090h | 5 | VTE (Virtual Transparent Encryption) | Forces effective C-bit=1 for all guest accesses; observed only when SEV=1 and SEV-ES=0. | Fn8000_001F_EAX[16] | — | N | [App.B p.767; §15.34.11 p.616] |
| 090h | 6 | ROGPT enable | Read-Only Guest Page Tables. | ROGPT (EDX[21]) | — | N | [App.B p.767; §15.25.5 p.572] |
| 090h | 7 | INVLPGB/TLBSYNC enable | 0: INVLPGB and TLBSYNC → #UD in guest; 1: may execute in guest. Presence: EDX[24]. "When in SEV-ES guest or this bit is not present, INVLPGB/TLBSYNC is always enabled in guest if supported by processor." | TlbiCtl (EDX[24]) | — | N | [App.B p.767] |
| 090h | 10:8 | RESERVED, SBZ | — | — | — | — | [App.B p.767] |
| 090h | 11 | PML enable | Page Modification Logging (only if NP enabled). | PML (ECX[4]) | — | N | [App.B p.767; §15.25.15 p.578] |
| 090h | 63:12 | RESERVED, SBZ | — | — | — | — | [App.B p.767] |
| 098h | 51:0 | AVIC APIC_BAR (V_APIC_BAR) | Guest-physical base of the guest's local APIC page (firmware default FEE0_0000h). Not used in x2AVIC mode. | AVIC | AVIC (bit 11) | N | [App.B p.767; §15.29.4.2 p.592; §15.29.10 p.605] |
| 098h | 63:52 | RESERVED, SBZ | — | — | — | — | [App.B p.767] |
| 0A0h | 63:0 | GHCB guest physical address | SEV-ES: GHCB MSR value, "saved/restored from the VMCB offset 0A0h". | SEV-ES | — | Y (SEV-ES) | [App.B p.767; §15.35.7 p.621] |
| 0A8h | 63:0 | EVENTINJ | Event injection (format §10); injected before first guest instruction. Ignored under SNP Alternate Injection. Whether the processor modifies it is not stated (README A-04). | base | **uncached** ("Event injection") | not stated | [App.B p.767; §15.20 p.552–553; §15.36.16 p.636] |
| 0B0h | 63:0 | N_CR3 | Nested page table CR3 (hCR3). MBZ bits set → VMEXIT_INVALID. "nCR3 is not saved back into the VMCB." | NP | NP (bit 4) | **N** (explicit) | [App.B p.767; §15.25.4 p.571] |

---

## 7. Virtualization-enable qword, clean bits, nRIP, decode assist bytes (0B8h–0DFh)

| Offset | Bits | Name | Semantics | Gate | Clean | Written on #VMEXIT | Citation |
|---|---|---|---|---|---|---|---|
| 0B8h | 0 | LBR_VIRTUALIZATION_ENABLE | VMRUN saves 5 host LBR MSRs to host save area and loads guest ones from VMCB; #VMEXIT reverses. Also controls DebugExtnCtl/LBR-stack fields. Required for SEV-ES. | LbrVirt | — (A-13) | N | [App.B p.768; §15.23.1 p.561; §15.35.2 p.617] |
| 0B8h | 1 | VMSAVE/VMLOAD Virtualization Enable | Guest VMSAVE/VMLOAD (not intercepted) use rAX as a guest-physical address translated through nested paging. | VMSAVEvirt (EDX[15]) | — | N | [App.B p.768; §15.33.1 p.610] |
| 0B8h | 2 | IBS Virtualization Enable | For non-SEV-ES guests. | IbsVirt (EDX[26]) | — | N | [App.B p.768; §15.38 p.647] |
| 0B8h | 3 | PMC Virtualization Enable | For non-SEV-ES guests. | PmcVirt (EDX[8]) | — | N | [App.B p.768; §15.39 p.648] |
| 0B8h | 63:4 | RESERVED, SBZ | — | — | — | — | [App.B p.768] |
| 0C0h | 31:0 | VMCB Clean Bits | See 11-tlb-asid-cleanbits.md. Bit 31 reserved for host; CPU never uses it. SEV-ES VMRUN ignores bits 10:5. | VmcbClean | n/a | N (not stated) | [App.B p.768; §15.15.1 p.547; §15.15.3 p.549; §15.35.8 p.622] |
| 0C0h | 63:32 | RESERVED, SBZ | — | — | — | — | [App.B p.768] |
| 0C8h | 63:0 | nRIP (next sequential RIP) | Saved on instruction intercepts (Tbl.15-7), MSR and IOIO intercepts, and INT3/INTO/BOUND exceptions; **reset to zero for all other intercepts**. Also consumed by VMRUN for software-interrupt injection ("Software interrupts cannot be properly injected if the processor does not support the NextRIP field"). | NRIPS | uncached ("VMCB status fields") | **Y** | [App.B p.768; §15.7.1 p.530; §15.20 p.552] |
| 0D0h | 7:0 | Number of bytes fetched | Table B-1 gives bits 7:0; Table 15-6 gives count in bits 3:0 with 7:4 = 0 (README D-02). Filled on data #PF intercept and NPF; "All other intercepts clear bits 7:0 in this field to zero". Never saved for SEV-ES NPF. | DecodeAssists | uncached ("Decode Assist") | **Y** | [App.B p.768; §15.8.4 Tbl.15-6 p.533–534; §15.35.4 p.619] |
| 0D1h–0DFh | 127:8 | Guest instruction bytes | Up to 15 bytes read from guest CS:RIP (fewer only if a fault occurs while fetching); on other intercepts "implementations may leave the other bytes untouched". | DecodeAssists | uncached | **Y** (on #PF/NPF) | [App.B p.768; §15.8.4 p.533] |

---

## 8. AVIC pointers, SEV-ES/SNP fields, bus lock, PML, reserved (0E0h–3FFh)

| Offset | Bits | Name | Semantics | Gate | Clean | Written on #VMEXIT | Citation |
|---|---|---|---|---|---|---|---|
| 0E0h | 51:0 | AVIC APIC_BACKING_PAGE Pointer | 52-bit HPA of this vCPU's vAPIC backing page (4 KB aligned; bits 11:0 reserved, should be 0). Must be a legal PA (checked at VMRUN), WB. | AVIC | AVIC | N | [App.B p.768; §15.29.4.2 p.592; §15.29.4.3 p.593] |
| 0E0h | 63:52 | RESERVED, SBZ | — | — | — | — | [App.B p.768] |
| 0E8h–0EFh | — | RESERVED, SBZ | — | — | — | — | [App.B p.768] |
| 0F0h | 63:52 | RESERVED, SBZ | — | — | — | — | [App.B p.768] |
| 0F0h | 51:12 | AVIC LOGICAL_TABLE Pointer | HPA of the per-VM Logical APIC ID table (not used in x2AVIC mode). | AVIC | AVIC | N | [App.B p.768; §15.29.4.2 p.592; §15.29.10 p.605] |
| 0F0h | 11:0 | Reserved, SBZ | — | — | — | — | [App.B p.768] |
| 0F8h | 63:52 | RESERVED, SBZ | — | — | — | — | [App.B p.768] |
| 0F8h | 51:12 | AVIC PHYSICAL_TABLE Pointer[51:12] | HPA of the per-VM Physical APIC ID table. | AVIC | AVIC | N | [App.B p.768; §15.29.4.2 p.592] |
| 0F8h | 11:0 | AVIC_PHYSICAL_MAX_INDEX | Index of last guest physical APIC ID. >255 (xAVIC) or >511 (x2AVIC, x2AVIC_EXT=0) → VMEXIT_INVALID. | AVIC | AVIC | N | [App.B p.768; §15.29.4.2 p.592; §15.29.4.3 p.593] |
| 100h–107h | — | RESERVED, SBZ | — | — | — | — | [App.B p.768] |
| 108h | 63:52 | RESERVED, SBZ | — | — | — | — | [App.B p.768] |
| 108h | 51:12 | VMSA Pointer[51:12] | SEV-ES: HPA of the VM Save Area page (state save area no longer at VMCB+400h). | SEV-ES | — | N | [App.B p.768; §15.35.8 p.621] |
| 108h | 11:0 | RESERVED, SBZ | — | — | — | — | [App.B p.768] |
| 110h | 63:0 | VMGEXIT_RAX | SEV-ES VMGEXIT Parameter feature: guest RAX written here on VMGEXIT. | Fn8000_001F_EAX[17] | — | Y (VMGEXIT) | [App.B p.768; §15.35.6 p.621] |
| 118h | 7:0 | VMGEXIT_CPL | Guest CPL written on VMGEXIT (VMGEXIT Parameter). | Fn8000_001F_EAX[17] | — | Y (VMGEXIT) | [App.B p.768; §15.35.6 p.621] |
| 120h | 15:0 | Bus Lock Threshold Counter | Loaded into internal counter at VMRUN; decremented per guest bus lock; 0 → #VMEXIT(BUSLOCK) (if intercept 014h b5 set). "On a #VMEXIT, the processor writes the current value of the Bus Lock Threshold Counter to the VMCB." | BusLockThreshold | — | **Y** | [App.B p.768; §15.14.5 p.546] |
| 128h–133h | — | RESERVED, SBZ | — | — | — | — | [App.B p.768] |
| 134h | 0 | UPDATE_IRR | Secure AVIC: if set, RequestedIRR∧AllowedIRR is ORed into guest backing-page IRR at VMRUN; VMRUN then clears UPDATE_IRR and REQUESTED_IRR. | SecureAvic | — | cleared by VMRUN | [App.B p.768; §15.36.21.2 p.641] |
| 138h | 63 | ALLOWED_SEV_FEATURES_EN | Enables the allowed-SEV-features mask check at VMRUN. | AllowedSevFeatures | — | N | [App.B p.768; §15.36.20 p.640] |
| 138h | 62 | RESERVED, SBZ | — | — | — | — | [App.B p.768] |
| 138h | 61:0 | ALLOWED_SEV_FEATURES_MASK | Every SEV_FEATURES bit set in the VMSA must be set here, else VMEXIT_INVALID. | AllowedSevFeatures | — | N | [App.B p.768; §15.36.20 p.640] |
| 140h | 61:0 | GUEST_SEV_FEATURES | SEV_FEATURES saved here on #VMEXIT. (63:62 not described.) | AllowedSevFeatures | — | **Y** | [App.B p.768; §15.36.20 p.640] |
| 148h | — | RESERVED, SBZ | — | — | — | — | [App.B p.768] |
| 150h–16Fh | 255:0 | REQUESTED_IRR | Secure AVIC host-requested IRR vector. | SecureAvic | — | cleared by VMRUN (when SecureAvicEn) | [App.B p.768; §15.36.21.2 p.641] |
| 170h | 63:0 | EXITINTDATA | Listed in Table B-1 only; semantics not described in chapter 15 (SEV-ES analogue GUEST_EXITINTDATA in VMSA). README A-15. | ? | — | ? | [App.B p.768] |
| 178h | 63:0 | EVENTINJDATA | Listed in Table B-1 only; semantics not described in chapter 15. README A-15. | ? | — | ? | [App.B p.768] |
| 180h–1C7h | — | RESERVED, SBZ | — | — | — | — | [App.B p.769] |
| 1C8h | 63:0 | PML_BASE | 4 KB PML buffer address. | PML | — | N | [App.B p.769; §15.25.15 p.578] |
| 1D0h | 15:0 | PML_INDEX | Next PML entry index (valid 0–1FFh, decremented per log); "On #VMEXIT the current PML index is written to PML_INDEX". Software writes 1FFh to empty. | PML | — | **Y** | [App.B p.769; §15.25.15 p.578] |
| 1D4h–3DFh | — | RESERVED, SBZ | — | — | — | — | [App.B p.769] |
| 3E0h–3FFh | — | Reserved for Host usage | Hardware does not use; software may keep private data. (Exit code F000_0000h is likewise "Reserved for Host".) | — | — | N | [App.B p.769; App.C p.786] |

Row count of Table B-1 as reconstructed here (every distinct bit-field or reserved range, including the unlisted 060h bit 10): see README §4.

---

## 9. Fields the processor writes on #VMEXIT — consolidated

| Field | Condition | Citation |
|---|---|---|
| V_TPR, V_IRQ | always | [§15.6 p.528; §15.21.2 p.554; §15.21.4 p.555] |
| VGIF | VGIF enabled | [§15.33.2 p.610] |
| V_NMI, V_NMI_MASK | vNMI enabled | [§15.21.10 p.558] |
| INTERRUPT_SHADOW | always | [§15.6 p.528; §15.21.5 p.556] |
| EXITCODE, EXITINFO1, EXITINFO2, EXITINTINFO | always (EXITINFO1/2 undefined when unused) | [§15.6 p.528; §15.7.2 p.530] |
| nRIP | NRIPS; zero for exits that don't define it | [§15.7.1 p.530] |
| Instruction-bytes byte 0 (count) and bytes | DecodeAssists; filled on #PF/NPF, count cleared otherwise | [§15.8.4 p.533] |
| Bus Lock Threshold Counter | BusLockThreshold | [§15.14.5 p.546] |
| GHCB gPA | SEV-ES | [§15.35.7 p.621] |
| VMGEXIT_RAX / VMGEXIT_CPL | VMGEXIT with VmgexitParameter | [§15.35.6 p.621] |
| GUEST_SEV_FEATURES | SEV-SNP | [§15.36.20 p.640] |
| PML_INDEX | PML | [§15.25.15 p.578] |

There is **no "GUEST_MODE" field** in Table B-1 (rev 3.45). The only architectural "currently in guest mode" indicators are the SMM state-save-area fields "SVM Guest" (FED8h) and "SVM Guest VMCB Physical Address" (FEE0h), written when an SMI is taken in guest mode. [APM2 §10.2.3 Tbl.10-1 p.330]

Explicitly **not** written: TLB_CONTROL [§15.16.1 p.550]; PauseFilterCount [Tbl.15-7 p.536]; N_CR3 [§15.25.4 p.571]; control bits in general "since they cannot change during guest execution" [§15.5.1 p.524]. After an intercepted **shutdown**, the control area is valid "with the exception of offsets 60h, 61h, and 68h" and the state-save area is undefined. [§15.14.3 p.546]

---

## 10. Reconstruction cross-check anchors (chapter text that pins offsets/bits)

| Fact | Anchor |
|---|---|
| nRIP at C8h | §15.7.1 p.530 |
| Instruction bytes at D0h | §15.8.4 p.533 |
| Clean field at 0C0h bits 31:0 | §15.15.1 p.547 |
| V_NMI_ENABLE = offset 60h bit 26 | §15.21.10 p.557 |
| VGIF = 60h bit 9, VGIF_EN = 60h bit 25 | §15.33.2 p.610 |
| AVIC Enable = 60h bit 31, x2AVIC = bit 30, V_INTR_MASKING = bit 24 | §15.29.4.1 p.592 |
| APIC_BAR 098h, backing page 0E0h, logical 0F0h, physical 0F8h (+max index 11:0) | §15.29.4.2 p.592 |
| NP_ENABLE via 090h; SEV = 090h bit 1; SEV-ES bit 2; GMET bit 3; SSS bit 4; VTE bit 5; ROGPT bit 6; PML bit 11 | §15.34.3 p.611; §15.35.2 p.617; §15.25.13 p.576; §15.25.14 p.577; §15.34.11 p.616; §15.25.5 p.572; §15.25.15 p.578 |
| GHCB 0A0h; EVENTINJ A8h | §15.35.7 p.621; §15.36.16 p.636; App.B Tbl.B-4 note p.778 |
| VMSAVE/VMLOAD virt = 0B8h bit 1; LBR = B8h bit 0; IBS = B8h bit 2; PMC = B8h bit 3 | §15.33.1 p.610; §15.35.2 p.617; §15.38 p.647; §15.39 p.648 |
| VMSA pointer 108h; VMGEXIT_RAX 110h, VMGEXIT_CPL 118h | §15.35.8 p.621; §15.35.6 p.621 |
| ALLOWED_SEV_FEATURES 138h bit 63; GUEST_SEV_FEATURES 140h; REQUESTED_IRR 150h | §15.36.20 p.640; §15.36.21.2 p.641 |
| PML_BASE 1C8h, PML_INDEX 1D0h | §15.25.15 p.578 |
| ALLOW_LARGER_RAP 58h bit 40, CLEAR_RAP 58h bit 41; TSC_OFFSET 50h | §15.37.2 p.647; §15.36.18 p.639 |
| CR0/CR3/CR4/EFER write traps = offset 10h bits 16/19/20/15 | §15.35.10 p.623 |
| Exit code = intercept bit position (vector 4 = 80h+bit, vector 5 = A0h+bit) | App.C p.784 |
