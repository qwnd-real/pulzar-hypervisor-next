# 13 — Miscellaneous SVM features

---

## 1. Decode assists [APM2 §15.8 pp.532–534]

Support: CPUID Fn8000_000A_EDX[DecodeAssists]=1.

| Exit | EXITINFO1 | Other |
|---|---|---|
| MOV CRx read/write (00h–1Fh) | [3:0] GPR; [62:4]=0; [63]=1 if MOV CRx. MOV-to-CR always sets bit 63 and GPR "except for CR0": LMSW or CLTS → no info, [63]=0; SMSW → no info, [63]=0; MOV from CR0 → GPR, [63]=1. | Tables 15-2 [p.532], MOV-to/from-CR0 special cases [pp.532–533] |
| MOV DRx (20h–3Fh) | [3:0] GPR; [63:4]=0 | Table 15-3 [p.532] |
| INTn (75h) | [7:0] software interrupt number; [63:8]=0 | Table 15-4 [p.533] |
| INVLPG (79h) | Linear address (after segment base + address-size masking) | Table 15-5 [p.533] |
| INVLPGA (7Ah) | none — address is in guest rAX | [§15.8.3 p.533] |
| #PF intercept / NPF | Guest Instruction Bytes at VMCB 0D0h: byte count + up to 15 bytes from guest CS:RIP; fewer only if fetching faults (not-present, CS limit); zero = none fetched; "filled in only during data page faults"; other intercepts clear bits 7:0; other bytes may be left untouched | Table 15-6 [§15.8.4 pp.533–534] |

Count field width: Table B-1 says 0D0h bits 7:0; Table 15-6 says bits 3:0 with 7:4 = 0 (D-02).

## 2. NRIP save [APM2 §15.7.1 p.530]

* Support: Fn8000_000A_EDX[NRIPS].
* nRIP (0C8h) saved on #VMEXITs due to instruction intercepts (§15.9), MSR and IOIO intercepts, and exceptions caused by INT3, INTO, BOUND; reset to zero for all other intercepts.
* Definition: the RIP a trap-style #DB would push if the instruction caused no control-flow change; for control-transfer instructions, the next sequential instruction (not the target).
* Needed for correct injection of software interrupts via EVENTINJ. [§15.20 p.552]

## 3. PAUSE filter / threshold [APM2 §15.14.4 p.546; Tbl.15-7 p.536]

* PauseFilter (EDX[10]): 16-bit PAUSE Filter Count (03Eh) loaded into an internal counter at VMRUN; each PAUSE decrements "until it reaches zero at which time a #VMEXIT is generated if PAUSE intercept is enabled"; count 0 + PAUSE intercept → every PAUSE exits. Table 15-7 words it as "only occurs if the counter goes below zero" and "If This feature is not supported or VMCB.PauseFilterCount = 0, then the first PAUSE instruction can be intercepted" (A-09).
* PauseFilterThreshold (EDX[12]): 16-bit threshold (03Ch) in cycles. On each PAUSE: elapsed cycles since the most recent PAUSE > threshold → reload count from VMCB; < threshold → decrement; count < 0 and PAUSE intercept → #VMEXIT. Threshold 0 → count-only mode.
* "The VMCB.PauseFilterCount field is not written by the processor. Certain events, including SMI, can cause the internal count to be reloaded from the VMCB." Covered by clean bit I.

## 4. Bus Lock Threshold [APM2 §15.14.5 pp.546–547]

* BusLockThreshold (EDX[29]). VMCB: intercept bit 014h b5, counter 120h[15:0].
* VMRUN loads counter; before each guest bus lock: >0 → execute and decrement; 0 → bus lock not executed, #VMEXIT(A5h VMEXIT_BUSLOCK) with EXITINFO1=EXITINFO2=0. #VMEXIT writes the current counter to the VMCB.
* A/D-update bus locks on non-WB page tables still report VMEXIT_BUSLOCK (not NPF). Bus-lock conditions are in §7.3.3. Native #DB bus-lock trap at CPL>0 also exists (§8.2.2 p.249).

## 5. Idle HLT intercept [APM2 Tbl.15-7 p.536; App.B p.765; App.C p.785]

* VMCB 014h bit 6; exit A6h. Occurs on HLT only if no virtual interrupt (V_INTR or V_NMI) is pending. HLT intercept has priority when both are set. SEV-ES AE with RIP advanced. CPUID bit IdleHltIntercept (EDX[30]) `[Vol3/not verified locally]`.

## 6. LBR virtualization [APM2 §15.23 pp.560–561]

* Without hardware support, the VMM must save/restore DebugCtl and LastBranchFromIP/ToIP, LastIntFromIP/ToIP around world switches.
* LbrVirt (EDX[1]); enable 0B8h bit 0. Save-area fields DBGCTL (270h), BR_FROM (278h), BR_TO (280h), LASTEXCPFROM (288h), LASTEXCPTO (290h).
* With enable: VMRUN saves the 5 host MSRs to the host save area and loads the guest's from the VMCB; #VMEXIT saves the guest's and restores the host's.
* LBR-stack parts: also DBGEXTNCTL (298h; host and guest swapped), LBR_STACK_FROM/TO (670h–76Fh) and LBR_SELECT (770h) — VMRUN only restores guest values, #VMEXIT only saves guest values; for SEV-ES #VMEXIT clears the stack MSRs after saving.
* Clean bit 10 covers DebugCtl, br_from/to, lastint_from/to. SEV-ES requires LBR virtualization enabled. [§15.35.2 p.617]

## 7. SMM support [APM2 §15.22 pp.558–560; §15.32 p.609; §10.2.3 p.330]

* SMI sources: internal synchronous (I/O trapping), external synchronous (southbridge I/O trapping), external asynchronous.
* Table 15-14 behaviour (GIF / intercept) — see 08 file.
* Options: (1) don't intercept SMI — SMM runs in guest context, its save area reflects guest state, RSM returns to guest; (2) intercept SMI + all IOIO so any #VMEXIT(SMI) is external async; STGI then takes it immediately (undefined if an I/O-instruction SMI is pending); (3) containerize platform SMM in a guest (paged real mode), requiring SMM_BASE/SMM_CTL control — impossible if HWCR.SmmLock=1. Guest attempts to relocate SMRAM must be intercepted.
* SMM save area has SVM fields (FED8h guest flag, FEE0h guest VMCB PA, FEE8h guest virtual interrupt, FF20h guest PAT, FF28h–FF40h host EFER/CR4/CR3/CR0).
* VMRUN in SMM: undefined. [§15.5 p.522] RSM intercept (73h) has priority over exceptions. [Tbl.15-7 p.535]

## 8. External access protection (DEV) — brief [APM2 §15.24 pp.562–568]

Host-bridge Device Exclusion Vector: per-domain bitmaps (one bit per 4 KB page) block device accesses; configured through DEV_OP/DEV_DATA PCI capability registers (DEV_BASE_LO/HI, DEV_MAP, DEV_CAP, DEV_CR, DEV_ERR_*). Never consulted for CPU accesses. SL_DEV protects the SKINIT secure loader block. Irrelevant to CPU-side nested SVM except that a nested hypervisor exposes no DEV.

## 9. SKINIT — brief [APM2 §15.27 pp.579–585]

* EAX = 64 KB-aligned SLB physical address below 4 GB. SKINIT reinitializes the processor like INIT, enters flat 32-bit PM with paging off, clears EFER, sets VM_CR.DPD/R_INIT/DIS_A20M, enables SL_DEV protection, MP handshake, transmits the SL image to the TPM, **clears GIF**, sets ESP = SLB+64 KB, jumps to SLB + entry offset. Does not honor breakpoints/TF traps. Pending interrupts held until GIF=1.
* Usable with SVME=1 or CPUID SKINIT flag (§15.4). Intercept 010h b6 → 86h (#GP checked first).
* A nested hypervisor should intercept SKINIT in guests (its semantics — platform reinitialization + TPM transactions — cannot be delegated to hardware for a guest).

## 10. #SX [APM2 §15.28 p.585]

Vector 30, fault-class, contributory, pushes error code; only defined error code = 1 (INIT redirected). Produced only when VM_CR.R_INIT=1 converts an INIT (when GIF=1 and INIT not intercepted). Intercept via exception bit 30 (exit 5Eh; EXITINFO1 = error code). [§15.12.20 p.543]

## 11. Speculation control virtualization [APM2 §15.37 pp.646–647]

* SPEC_CTRL virtualization (EDX[20]): separate host and guest SPEC_CTRL registers. Host mode: host value in effect. VMRUN loads guest SPEC_CTRL from VMCB (save 2E0h) or VMSA; for most guests the effective control is the **OR** of host and guest registers; guest writes update the guest register; #VMEXIT saves the guest value and only the host value remains in effect. SNP BTB-isolation guests: host IBRS (SPEC_CTRL[IBRS] or EFER.AIBRSE) doesn't affect guest IBRS.
* ERAPS (Fn8000_0021_EAX[24]): ALLOW_LARGER_RAP (058h b40): 0 → guest RAP size 32; 1 → RapSize. CLEAR_RAP (058h b41): clear RAP on VMRUN. Host-mode return addresses are not used in guest mode and vice versa. [§3.2.9 p.71]
* AIBRSE without ERAPS: RAP cleared on VMEXIT. [§3.1.7 p.59]
* VIRT_SPEC_CTRL MSR C001_011Fh bit 2 (SSBD) on legacy processors. [§3.2.9 p.70]

## 12. IBS virtualization [APM2 §15.38 pp.647–648]

* Non-SEV-ES guests: IbsVirt (EDX[26]), enable 0B8h bit 2. SEV-ES/SNP: Fn8000_001F_EAX[19], SEV_FEATURES bit 12.
* Save-area fields 778h–7E7h: IbsFetchCtl, IbsFetchLinAd, IbsOpCtl, IbsOpRip, IbsOpData1–3, IbsDcLinAd, IbsBrTarget, IbsFetchExtdCtl, IbsFetchCtl2, IbsOpCtl2, IbsBufferBase, IbsBufferSize, IbsBufferTail.
* Host IbsFetchEn/IbsOpEn should be 0 (must be 0 for SEV-ES/SNP, else VMEXIT_INVALID) to prevent host IBS interrupts leaking across world switches.
* Guest reads of IbsFetchPhysAd / IbsDcPhysAd return 0 (valid bits read 0); writes ignored.
* Requires AVIC or vNMI for delivering IBS interrupts to the guest; otherwise an IBS interrupt in the guest is delivered to neither guest nor hypervisor. With AVIC, program the IBS LVT (Extended Interrupt 0) message type to INTR or NMI.

## 13. PMC virtualization [APM2 §15.39 pp.648–649]

* Non-SEV-ES guests: PmcVirt (EDX[8]), enable 0B8h bit 3. SEV-ES/SNP: Fn8000_001F_EAX[20], SEV_FEATURES bit 11 (with Allowed SEV Features).
* Save-area fields: PERF_CTL0–5 / PERF_CTR0–5 (0E0h–13Fh), INSTR_RETIRED_CTR (1C0h), PERF_CTR_GLOBAL_STS (1C8h), PERF_CTR_GLOBAL_CTL (1D0h).
* SEV-ES/SNP: if the hypervisor does not enable PMC virtualization but the VMSA does, all PERF_CTRn bit 22 and PERF_CNT_GLOBAL_CTL[5:0] must be 0, else VMRUN → VMEXIT_INVALID_PMC (−4).
* Requires AVIC or vNMI for PMC interrupt delivery to the guest.
* Related (non-VMCB): PerfEvtSeln HG_ONLY bits 41:40 count host-only / guest-only / both events "if EFER[SVME] = 1" (00 = all events). [§13.2.1 Tbl.13-4 p.416]

## 14. TSC offset / ratio [APM2 §15.5.1 p.524; §15.6 p.528; §15.30.5 pp.607–608; §15.36.18 p.639]

* TSC_OFFSET (050h) added to guest RDTSC/RDTSCP; guest TSC writes can be emulated by adjusting the offset; internal offset cleared on #VMEXIT.
* TSC Ratio MSR (C000_0104h, 8.32 fixed point, reset 1.0, EDX[TscRateMsr]) scales guest reads of TSC, MPERF, MPerfReadOnly.
* Guest TSC = P0freq·TSCRatio·t + VMCB.TSC_OFFSET + (last value written to TSC)·TSCRatio.
* Secure TSC (SNP): GUEST_TSC_SCALE/OFFSET from VMSA replace P0 frequency, TSC ratio and TSC_OFFSET.

## 15. SEV / SEV-ES / SEV-SNP — what a nested implementation must refuse or mask

If L0 does not offer SEV features to L1 (CPUID Fn8000_001F hidden), fields/bits L1 might set in a VMCB12 and their hardware meaning:

| VMCB element | Hardware meaning if passed to a real VMCB | Citation |
|---|---|---|
| 090h bit 1 (SEV) | SEV guest (ASID = key index; NP, SmmLock, ASID range required; ignored if MemEncryptionModEn=0) | [§15.34.3 pp.611–612] |
| 090h bit 2 (SEV-ES) | Encrypted state: save area moves to VMSA (108h), AE/NAE exit model, #VC | [§15.35 pp.617–623] |
| 090h bit 5 (VTE) | Force C-bit (only with SEV=1, SEV-ES=0) | [§15.34.11 p.616] |
| 0A0h GHCB gPA | SEV-ES GHCB | [§15.35.7 p.621] |
| 108h VMSA pointer | SEV-ES save-area HPA | [§15.35.8 p.621] |
| 110h/118h VMGEXIT_RAX/CPL | VMGEXIT Parameter outputs | [§15.35.6 p.621] |
| 134h UPDATE_IRR, 150h REQUESTED_IRR | Secure AVIC | [§15.36.21.2 p.641] |
| 138h ALLOWED_SEV_FEATURES, 140h GUEST_SEV_FEATURES | SNP feature policy | [§15.36.20 p.640] |
| 010h bits 15/16/19/20 (EFER/CR write traps) | "only supported for SEV-ES guests" | [§15.35.10 p.623] |
| EXITCODEs 403h, −2, −3, −4, write-trap codes | SEV-ES/SNP only | [App.C pp.785–786] |

Other facts relevant to masking:
* VMGEXIT executed in a non-SEV-ES guest "will be treated as a VMMCALL opcode and will behave exactly like a VMMCALL". [§15.35.6 p.621]
* GHCB MSR accesses in host mode #GP; SEV_STATUS cannot be intercepted; VIRTUAL_TOM / GUEST_TSC_FREQ / SECURE_AVIC_CTRL #GP outside their modes. [§15.35.7 p.621; §15.34.10 p.616; §15.36.8 p.629; §15.36.18 p.639; §15.36.21.3 p.642]
* VIRT_RMPUPDATE (C001_F001h) / VIRT_PSMASH (C001_F002h) and Fn8000_001F_EAX[NestedVirtSnpMsr] are architecturally defined for nested virtualization but "not implemented in the processor and are expected to be emulated by the top-level hypervisor". [§15.36.19 p.639]
* Appendix B: all reserved/unused VMCB bytes "must be zero"; Vol2 does not say VMRUN checks them (A-02). GMET is explicitly "ignored" on processors without GMET. [App.B p.763; §15.25.13 p.576]
* SEV-SNP enabled systems impose RMP checks on VMRUN-used pages and VM_HSAVE_PA (Table 15-40). [§15.36.12 p.634]
