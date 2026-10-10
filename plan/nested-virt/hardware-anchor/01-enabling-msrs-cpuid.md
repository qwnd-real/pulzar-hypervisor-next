# 01 — Enabling SVM, SVM MSRs, CPUID feature bits

Source: AMD64 APM Vol. 2 (pub. 24593 rev 3.45, July 2026). Citation form `[APM2 §x.y p.N]`.
Anything tagged `[Vol3/not verified locally]` comes from the author's knowledge of APM Vol. 3 (or Vol. 3 Appendix E CPUID tables) and was NOT verified against the local text.

---

## 1. EFER.SVME and the SVM instruction #UD rules

| Item | Fact | Citation |
|---|---|---|
| EFER MSR | C000_0080h. Bit 12 = SVME ("Secure Virtual Machine Enable"). Reset value of SVME is 0. | [APM2 §3.1.7 Fig.3-9 p.57; p.58] |
| SVME=0 | "When this bit is zero, the SVM instructions cause #UD exceptions." | [APM2 §3.1.7 p.58] |
| Which instructions need SVME | VMRUN, VMLOAD, VMSAVE, CLGI, VMMCALL, INVLPGA → usable only with EFER.SVME=1, otherwise #UD. | [APM2 §15.4 p.521] |
| STGI / SKINIT | Usable if EFER.SVME=1 **or** CPUID Fn8000_0001_ECX[SKINIT]=1; otherwise #UD. | [APM2 §15.4 p.521] |
| STGI / SKINIT (second statement) | "On processors that support the SVM-Lock feature, SKINIT and STGI can be executed even if EFER.SVME=0." (Gating CPUID bit differs from §15.4 — see README ambiguity A-08.) | [APM2 §15.31 p.608] |
| VMRUN additional | Must be in protected mode and EFER.SVME=1, else #UD; CPL>0 → #GP(0). | [APM2 §15.5.1 p.522] |
| VMLOAD/VMSAVE additional | CPL≠0 → #GP(0); not protected mode or SVME=0 → #UD. | [APM2 §15.5.2 p.527] |
| Turning SVME off while a guest runs | "The effect of turning off EFER.SVME while a guest is running is undefined; therefore, the VMM should always prevent guests from writing EFER." | [APM2 §3.1.7 p.58] |
| SEV-ES guest writing SVME=0 | Ignored. | [APM2 §3.1.7 p.58] |
| Guest EFER.SVME | A guest EFER with SVME=0 is an illegal VMRUN state → #VMEXIT(VMEXIT_INVALID). Therefore **every guest runs in hardware with EFER.SVME=1**, and SVM instructions in guest mode never #UD for the SVME reason at the hardware level. | [APM2 §15.5.1 p.525] |
| VM_CR.SVMDIS effect on EFER writes | When VM_CR.SVMDIS=1, writes to EFER treat SVME as MBZ. | [APM2 §15.30.1 p.606] |
| Setting an unsupported EFER enable bit | #GP(0). | [APM2 §3.1.7 p.57] |
| EFER field list (context for MBZ checks) | 0 SCE, 7:1 RAZ, 8 LME, 9 MBZ, 10 LMA, 11 NXE, 12 SVME, 13 LMSLE, 14 FFXSR, 15 TCE, 16 MBZ, 17 MCOMMIT, 18 INTWB, 19 MBZ, 20 UAIE, 21 AIBRSE, 23:22 MBZ, 24 EnhancedTlbi, upper bits reserved MBZ. (The figure's first row says "63:22 Reserved MBZ" which conflicts with bit 24 — see README D-06.) | [APM2 §3.1.7 Fig.3-9 p.57] |
| LMSLE | If CPUID Fn8000_0008_EBX[EferLmlseUnsupported] (bit 20)=1, setting LMSLE → #GP. | [APM2 §3.1.7 p.58] |
| EnhancedTlbi (bit 24) | Enables extra INVLPGB/TLBSYNC arguments (IOMMU invalidation); gated by CPUID Fn8000_000A_ECX[EnhancedTlbi] (bit 5). | [APM2 §3.1.7 p.59] |
| AIBRSE (bit 21) | Automatic IBRS; if ERAPS unsupported (Fn8000_0021_EAX[24]=0) the return address predictor is cleared on VMEXIT. | [APM2 §3.1.7 p.59] |

Enable-detection algorithm (verbatim structure paraphrased): if Fn8000_0001_ECX[SVM]=0 → not available; else if VM_CR.SVMDIS=0 → allowed; else if Fn8000_000A_EDX[SVML]=0 → disabled by firmware, not unlockable; else → disabled with key (SVM-Lock). [APM2 §15.4 p.522]

---

## 2. SVM-related MSRs

"These MSRs are available regardless of whether SVM is enabled in EFER.SVME." [APM2 §15.30 p.605]

### 2.1 VM_CR — MSR C001_0114h [APM2 §15.30.1 p.605–606]

| Bit | Name | Semantics |
|---|---|---|
| 0 | DPD | If set, disables the external hardware debug port and certain internal debug features. |
| 1 | R_INIT | If set, non-intercepted INIT signals are converted into #SX (vector 30, error code 1). [§15.28 p.585] |
| 2 | DIS_A20M | If set, disables A20 masking. |
| 3 | LOCK | When set, writes to LOCK and SVMDIS are silently ignored. When clear, bits 3 and 4 can be written. Once set, LOCK can only be cleared via SVM_KEY (§15.31). Not affected by INIT or SKINIT. |
| 4 | SVMDIS | When set, writes to EFER treat SVME as MBZ. Does not stop CPUID reporting SVM. **Setting SVMDIS while EFER.SVME=1 → #GP, regardless of LOCK.** Not affected by SKINIT; cleared by INIT when LOCK=0, otherwise unaffected. |
| 63:5 | — | Reserved, MBZ. |

Notes:
* SKINIT unconditionally sets DPD, R_INIT, DIS_A20M to 1. [APM2 §15.27.6 p.582]
* When SVM-Lock is not available, SVMDIS is read-only and can be used to detect SVM. [APM2 §15.31 p.608]
* Vol2 §3.1.7 names this bit "VM_CR.SVME_DISABLE" / "SMVE_DISABLE" (naming inconsistency, README D-07). [APM2 §3.1.7 p.58]
* Table A-7 reset values are not reliably extractable from the local text; not reproduced. [APM2 App.A Tbl.A-7 p.758]

### 2.2 SVM-Lock / SVM_KEY — MSR C001_0118h [APM2 §15.31–15.31.1 p.608–609]

* Support: CPUID Fn8000_000A_EDX[SVML]=1.
* Write-only. When VM_CR.LOCK=0, a write sets the 64-bit SVM Key. When LOCK=1, a write compares; if equal **and non-zero**, LOCK is cleared; otherwise ignored. Software should re-read VM_CR.LOCK to confirm.
* If the key is zero while LOCK=1, LOCK can only be cleared by reset.
* Reads always return zero.

### 2.3 IGNNE — MSR C001_0115h [APM2 §15.30.2 p.606]

Read/write. Bit 0 = current value of the processor-internal IGNNE signal; other bits MBZ. Only useful if IGNNE emulation is enabled in HWCR.

### 2.4 SMM_CTL — MSR C001_0116h [APM2 §15.30.3 p.606–607]

Write-only. Not supported when CPUID Fn8000_0021[NoSmmCtlMSR]=1. #GP if HWCR[SMMLOCK]=1.

| Bit | Name | Action on write of 1 |
|---|---|---|
| 0 | DISMISS | Clear processor-internal "SMI pending". |
| 1 | ENTER | Enter SMM: map SMRAM, record NMI-blocked state, block further NMI and SMI. |
| 2 | SMI_CYCLE | Send SMI special cycle. |
| 3 | EXIT | Exit SMM: unmap SMRAM, restore NMI mask status, unconditionally re-enable SMI. |
| 4 | RSM_CYCLE | Send RSM special cycle. |
| 63:5 | — | MBZ. |

Processing order ENTER, SMI_CYCLE, DISMISS, RSM_CYCLE, EXIT; only ENTER+SMI_CYCLE, DISMISS+ENTER, DISMISS+ENTER+SMI_CYCLE, EXIT+RSM_CYCLE combinations are defined; other multi-bit writes undefined. Nested/unmatched ENTER/EXIT, ENTER in SMM, EXIT outside SMM are undefined. [APM2 §15.30.3 p.606–607]

### 2.5 VM_HSAVE_PA — MSR C001_0117h [APM2 §15.30.4 p.607; §15.5.1 p.523]

* 64-bit read/write; holds the **physical** address of a 4 KB block where VMRUN saves host state and from which #VMEXIT reloads it. Must be set before the first VMRUN.
* WRMSR → #GP if (a) any of bits 11:0 are non-zero, or (b) the address is ≥ the maximum supported physical address.
* What is stored: VMRUN "saves at least" CS.SEL, NEXT_RIP, RFLAGS, RAX, SS.SEL, RSP, CR0, CR3, CR4, EFER, IDTR, GDTR, ES.SEL, DS.SEL; it does not save/restore host LDTR. [APM2 §15.5.1 p.523] Plus host LBR MSRs when LBR virtualization is enabled [APM2 §15.23.1 p.561] and host DebugExtnCtl on LBR-stack parts [p.561].
* **Format is not architectural**: "Processor implementations may store only part or none of host state in the memory area pointed to by VM_HSAVE_PA MSR and may store some or all host state in hidden on-chip memory. Different implementations may choose to save the hidden parts of the host's segment registers as well as the selectors. For these reasons, software must not rely on the format or contents of the host state save area, nor attempt to change host state by modifying the contents of the host save area." [APM2 §15.5.1 p.523]
* Revision 3.40 removed an older sentence forbidding direct read/write of the host save area (history entry) [APM2 rev. history p.xxxviii]; the §15.5.1 prohibition on relying on/changing contents remains.
* SEV-SNP systems: the written address must point to a Hypervisor-Owned page, else WRMSR → #GP(0). "Note that a value of 0 is not considered valid for the VM_HSAVE_PA MSR and a VMRUN that is attempted while the HSAVE_PA is 0 will fail with a #GP(0) exception." (stated inside the SNP section; general applicability ambiguous → README A-01). [APM2 §15.36.12 p.634]
* SEV-ES: the host save area uses the Table B-4 layout starting at offset 400h of the host save page (e.g. host TR at 490h); for SEV-ES guests only the minimal legacy host state is saved by hardware; the hypervisor itself should store extra host state (GPRs, FS, STAR, …) there to be restored on #VMEXIT. [APM2 App.B p.774; §15.35.8 p.622]

### 2.6 TSC Ratio — MSR C000_0104h [APM2 §15.30.5 p.607–608]

* Support: CPUID Fn8000_000A_EDX[TscRateMsr]=1.
* Format: 63:40 reserved MBZ; 39:32 INT; 31:0 FRAC (text wrongly says FRAC is "Bits 39:32", README D-09). TSCRatio = INT + FRAC·2^-32 (8.32 fixed point). Reset value 1.0.
* Scales the TSC value read by a **guest** via RDTSC/RDTSCP or RDMSR of TSC, MPERF, MPerfReadOnly. No effect in host mode or when virtualization disabled; SMM sees unscaled values unless SMM runs in a guest container. Does not affect counter rates or values written.
* Guest TSC = (P0 frequency · TSCRatio · t) + VMCB.TSC_OFFSET + (last value written to TSC) · TSCRatio.
* §15.36.18 cites "TSC_RATIO (C001_0104h)" — an address typo vs C000_0104h (README D-10). [APM2 §15.36.18 p.639]
* TSC Ratio is an MSR, not a VMCB field: it is shared state that a hypervisor must switch itself.

### 2.7 SMM-Lock: HWCR[0] SmmLock and SMM_KEY — MSR C001_0119h [APM2 §15.32 p.609; §3.2.10 p.72]

* HWCR (C001_0015h) bit 0 SmmLock: once set cannot be cleared by software except via SMM_KEY or reset; not affected by INIT/SKINIT; when set, SMM configuration registers become read-only and "SMI interrupts are not intercepted in SVM". [APM2 §3.2.10 p.72; §15.32.1 p.609]
* SMI intercept is ignored when HWCR[SMMLOCK]=1. [APM2 §15.13.3 p.544]
* SMM_KEY: same key/lock semantics as SVM_KEY, applied to SmmLock; reads return 0. [APM2 §15.32.2 p.609]
* SEV requires SmmLock=1 at VMRUN. [APM2 §15.34.3 p.612]

### 2.8 Other SVM-functional MSRs (for completeness)

| MSR | Name | Purpose | Citation |
|---|---|---|---|
| C001_011Bh | Doorbell Register | Write physical APIC ID (bits 7:0; 63:8 MBZ) to send an AVIC doorbell; relaxed WRMSR serialization; any read → #GP. | [APM2 §15.29.8.2 p.601] |
| C001_011Eh | VMPAGE_FLUSH | Write-only; 63:12 host VA, 11:0 guest ASID; flushes a 4 KB guest-private page; unmapped VA or ASID=0 → #GP(0). Support Fn8000_001F_EAX[2]. | [APM2 §15.34.9 p.615] |
| C001_011Fh | VIRT_SPEC_CTRL | SSBD bit 2 (speculation control). | [APM2 §3.2.9 p.70; App.A p.748] |
| C001_0130h | GHCB | Guest-physical address of GHCB; guest-mode only (#GP in host); saved/restored to VMCB 0A0h. | [APM2 §15.35.7 p.621] |
| C001_0131h | SEV_STATUS | Read-only, not interceptable; reports SEV features active at last VMRUN. | [APM2 §15.34.10 p.615–616] |
| C001_0132h/0133h | RMP_BASE / RMP_END | SNP RMP location. | [APM2 §15.36.4 p.626] |
| C001_0134h | GUEST_TSC_FREQ | Secure TSC guest frequency (read-only). | [APM2 §15.36.18 p.639] |
| C001_0135h | VIRTUAL_TOM | SNP vTOM. | [APM2 §15.36.8 p.629] |
| C001_0136h | SEGMENTED_RMP_CFG | Segmented RMP. | [APM2 §15.36.22.2 p.644] |
| C001_0137h | IDLE_WAKEUP_ICR | SMT protection. | [APM2 §15.36.17 p.639] |
| C001_0138h | SECURE_AVIC_CTRL | Secure AVIC; #GP(0) outside Secure AVIC mode. | [APM2 §15.36.21.3 p.642] |
| C001_F001h / C001_F002h | VIRT_RMPUPDATE / VIRT_PSMASH | **Not implemented in the processor**; defined for nested virtualization, "expected to be emulated by the top-level hypervisor". Support reported by Fn8000_001F_EAX[NestedVirtSnpMsr] (bit 29). | [APM2 §15.36.19 p.639–640] |
| C001_0010h | SYSCFG | MemEncryptionModEn, SecureNestedPagingEn, VMPLEn. | [APM2 §15.34.3 p.611; §15.36.2 p.624] |
| 0000_001Bh | APIC_BAR | Guest relocation should be intercepted to update VMCB V_APIC_BAR under AVIC. | [APM2 §15.29.3 p.588] |
| 0000_0277h | PAT | Host PAT; guest PAT is VMCB G_PAT only when NP is enabled. | [APM2 §15.25.8 p.574] |

MSRPM coverage (important for nested): the MSR permission map covers only 0000_0000h–0000_1FFFh, C000_0000h–C000_1FFFh, C001_0000h–C001_1FFFh; with MSR_PROT set, any MSR outside these ranges (e.g. C001_F001h) is always intercepted. [APM2 §15.11 Tbl.15-8 p.539]

---

## 3. CPUID

### 3.1 Presence / generic

| Leaf / bit | Meaning | Citation |
|---|---|---|
| Fn8000_0001_ECX[SVM] | SVM present. Bit position = 2 `[Vol3/not verified locally]`. | [APM2 §15.4 p.522] |
| Fn8000_0001_ECX[SKINIT] | SKINIT/STGI usable with SVME=0. Bit position = 12 `[Vol3/not verified locally]`. | [APM2 §15.4 p.521] |
| Fn0000_0001_ECX[31] | Reserved for hypervisors to indicate "hypervisor present"; physical CPUs return 0. | [APM2 §15.2.2 p.520] |
| Fn4000_0000h–4000_00FFh | Reserved for software (hypervisor→guest interface). | [APM2 §15.2.2 p.520] |
| Fn8000_0008_EAX[PhysAddrSize] | Physical address width. Vol2 names the field only incidentally [APM2 §7.6.6 p.214]; it never explicitly equates it with the "maximum supported physical address" used by the VM_HSAVE_PA / IOPM / MSRPM / AVIC-pointer checks — that equation is an inference. Architectural maximum is 52 bits; implementations may support fewer and software must clear unimplemented bits. SEV may reduce the usable width (reported in Fn8000_001F_EBX). | [APM2 §5.4.1 p.155; §15.34.1 p.611] |
| Fn8000_000A_EAX[7:0] | SVM revision number (SvmRev); 31:8 reserved. `[Vol3/not verified locally]` | — |
| Fn8000_000A_EBX | "The value returned in EBX after executing CPUID Fn8000_000A is the number of ASIDs supported by the processor." Max ASID is implementation specific. | [APM2 §15.5.1 p.525] |

Vol2 explicitly defers the full CPUID list to Vol3 Appendix E. [APM2 §3.3 p.73]

### 3.2 CPUID Fn8000_000A_EDX

"Bit position" column: **Vol2** = bit number stated in Vol2; **V3** = name appears in Vol2 but bit number is `[Vol3/not verified locally]`; **V3-only** = neither name nor number appears in Vol2.

| Bit | Name | Pos. source | What it gates (VMCB fields / behaviors) | Citation |
|---|---|---|---|---|
| 0 | NP | V3 | Nested paging: NP_ENABLE (090h b0), N_CR3 (0B0h), G_PAT (save 268h), clean bit 4 (NP), VMEXIT_NPF (400h). Prerequisite for AVIC, SEV, VMSAVE/VMLOAD virtualization, SSS, PML. | [APM2 §15.25.3 p.571] |
| 1 | LbrVirt | V3 | LBR_VIRTUALIZATION_ENABLE (0B8h b0); save-area DBGCTL, BR_FROM, BR_TO, LASTEXCPFROM, LASTEXCPTO (+DBGEXTNCTL, LBR_STACK_*, LBR_SELECT on LBR-stack parts); clean bit 10 (LBR). Required by SEV-ES. | [APM2 §15.23.2 p.561; §15.35.2 p.617] |
| 2 | SVML | V3 | VM_CR.LOCK/SVMDIS writability, SVM_KEY MSR; STGI/SKINIT with SVME=0. | [APM2 §15.4 p.522; §15.31 p.608] |
| 3 | NRIPS | V3 | nRIP field (0C8h) written on #VMEXIT; required for correct software-interrupt (type 4) injection. | [APM2 §15.7.1 p.530; §15.20 p.552] |
| 4 | TscRateMsr | V3 | TSC Ratio MSR C000_0104h. | [APM2 §15.30.5 p.608] |
| 5 | VmcbClean | V3 | VMCB Clean field (0C0h). | [APM2 §15.15 p.547] |
| 6 | FlushByAsid | V3 | TLB_CONTROL encodings 03h and 07h (00h/01h always available). | [APM2 §15.16.1 p.550] |
| 7 | DecodeAssists | V3 | EXITINFO1 decode info for MOV CRx/DRx, INTn, INVLPG; guest instruction bytes (0D0h–0DFh) on #PF/NPF. | [APM2 §15.8 p.532] |
| 8 | PmcVirt | Vol2 | PMC virtualization enable (0B8h b3); save-area PERF_CTL0–5/PERF_CTR0–5 (0E0h–13Fh), INSTR_RETIRED_CTR, PERF_CTR_GLOBAL_STS/CTL (1C0h–1D7h). | [APM2 §15.39 p.648] |
| 9 | reserved | V3-only | — | `[Vol3/not verified locally]` |
| 10 | PauseFilter | Vol2 ("EDX[10]") | PAUSE Filter Count (03Eh). | [APM2 §15.9 Tbl.15-7 p.536; §15.14.4 p.546] |
| 11 | reserved | V3-only | — | `[Vol3/not verified locally]` |
| 12 | PauseFilterThreshold | V3 | PAUSE Filter Threshold (03Ch), advanced pause filtering. | [APM2 §15.14.4 p.546] |
| 13 | AVIC | Vol2 | AVIC Enable (060h b31), V_APIC_BAR (098h), backing page (0E0h), logical table (0F0h), physical table + max index (0F8h), exit codes 401h/402h, clean bit 11, Doorbell MSR. | [APM2 §15.29.7 p.600] |
| 14 | reserved | V3-only | — | `[Vol3/not verified locally]` |
| 15 | VMSAVEvirt (VMSAVE/VMLOAD virtualization) | Vol2 | 0B8h b1. | [APM2 §15.33.1 p.610] |
| 16 | VGIF | Vol2 | VGIF value (060h b9), VGIF_EN (060h b25). | [APM2 §15.33.2 p.610] |
| 17 | GMET | Vol2 | 090h b3 (ignored on processors without GMET). | [APM2 §15.25.13 p.576] |
| 18 | x2AVIC | Vol2 | 060h b30. | [APM2 §15.29.7 p.600; §15.29.10 p.604] |
| 19 | SSSCheck (Supervisor Shadow Stack) | Vol2 | SSSCheckEn (090h b4); NPF EXITINFO1 bit 37. | [APM2 §15.25.14 p.577; App.B Tbl.B-1 p.767] |
| 20 | SpecCtrl | Vol2 | Guest SPEC_CTRL (save 2E0h) swapped by VMRUN/#VMEXIT. | [APM2 §15.37.1 p.646] |
| 21 | ROGPT | Vol2 | Read-Only Guest Page Tables enable (090h b6). | [APM2 §15.25.5 p.572] |
| 22 | reserved | V3-only | — | `[Vol3/not verified locally]` |
| 23 | HOST_MCE_OVERRIDE | Vol2 | Host CR4.MCE=1 forces containable guest #MC to #VMEXIT(MC) even if guest CR4.MCE=0. | [APM2 §15.12.18 p.543] |
| 24 | TlbiCtl (name `[Vol3/not verified locally]`) | Vol2 ("EDX[24]") | TLBSYNC intercept bit (vector 5 bit 4 at 014h) and INVLPGB/TLBSYNC guest-enable (090h b7). Without this bit (or in SEV-ES), INVLPGB/TLBSYNC are always enabled in guests if supported. | [APM2 App.B Tbl.B-1 p.765, p.767] |
| 25 | VNMI | V3 | V_NMI (060h b11), V_NMI_MASK (060h b12), V_NMI_ENABLE (060h b26). | [APM2 §15.21.10 p.557] |
| 26 | IbsVirt | Vol2 | IBS virtualization enable (0B8h b2); save-area IBS fields 778h–7E7h. | [APM2 §15.38 p.647] |
| 27 | ExtLvtAvicAccessChg (name `[Vol3/not verified locally]`) | Vol2 ("EDX[27]") | Changes AVIC handling of Extended Interrupt LVT registers (xAPIC 500h–570h): 1 → read allowed / write trap; 0 → read fault / write fault. | [APM2 §15.29.3.1 Tbl.15-22 p.590] |
| 28 | NestedVirtVmcbAddrChk | V3-only | `[Vol3/not verified locally]` Guest VMRUN/VMLOAD/VMSAVE: intercept check takes priority over the #GP that the processor would otherwise raise for an rAX VMCB address in a host-reserved/illegal physical range, so a nested hypervisor receives the #VMEXIT instead of a #GP in L1. Not described anywhere in Vol2. | — |
| 29 | BusLockThreshold | Vol2 | Bus lock intercept (014h b5), Bus Lock Threshold Counter (120h), VMEXIT_BUSLOCK (A5h). | [APM2 §15.14.5 p.546] |
| 30 | IdleHltIntercept | V3-only (the intercept itself is in Vol2) | `[Vol3/not verified locally]` for the CPUID bit; the IDLE_HLT intercept is vector 5 bit 6, exit A6h. | [APM2 §15.9 Tbl.15-7 p.536; App.C p.785] |
| 31 | reserved | V3-only | — | `[Vol3/not verified locally]` |

### 3.3 CPUID Fn8000_000A_ECX

| Bit | Name | What it gates | Citation |
|---|---|---|---|
| 4 | PML | Page Modification Logging: 090h b11, PML_BASE (1C8h), PML_INDEX (1D0h), VMEXIT_PML_FULL (407h). (Text writes "Fn8000_0000A".) | [APM2 §15.25.15 p.578] |
| 5 | EnhancedTlbi | EFER.EnhancedTlbi (bit 24). | [APM2 §3.1.7 p.59] |
| 6 | x2AVIC_EXT | If 0: AVIC_PHYSICAL_MAX_INDEX must be ≤255 (xAVIC) / ≤511 (x2AVIC) and physical APIC ID table is one 4 KB page (max 512 vCPUs). If 1: table may be up to 8 consecutive 4 KB pages (count = AVIC_PHYSICAL_MAX_INDEX[11:9]+1). | [APM2 §15.29.4.3 p.593; §15.29.5.2 p.593] |
| others | reserved | — | `[Vol3/not verified locally]` |

### 3.4 CPUID Fn8000_001F (memory encryption) — only what Vol2 states

| Field | Meaning | Citation |
|---|---|---|
| EAX[1] | SEV | [APM2 §15.34.1 p.611] |
| EAX[2] | VMPAGE_FLUSH MSR | [APM2 §15.34.9 p.615] |
| EAX[3] | SEV-ES | [APM2 §15.35.1 p.617] |
| EAX[4] / EAX[5] | SEV-SNP / VMPL | [APM2 §15.36.1 p.624] |
| EAX[7] | VmplSSS | [APM2 §15.36.7 p.629] |
| EAX[10] | Coherency across encryption domains enforced | [APM2 §15.34.7 p.613] |
| EAX[16] | VTE | [APM2 §15.34.11 p.616] |
| EAX[17] | VmgexitParameter | [APM2 §15.35.6 p.621] |
| EAX[18] | VirtualTom MSR | [APM2 §15.36.8 p.629] |
| EAX[19] | IbsVirtGuestCtl | [APM2 §15.38 p.647] |
| EAX[20] | PmcVirtGuestCtl | [APM2 §15.39 p.648] |
| EAX[22] | GuestInterceptCtl | [APM2 §15.36.23 p.646] |
| EAX[23] | SegmentedRmp | [APM2 §15.36.22.1 p.643] |
| EAX[25] | SmtProtection | [APM2 §15.36.17 p.638] |
| EAX[26] | SecureAvic | [APM2 §15.36.21.1 p.640] |
| EAX[27] | AllowedSevFeatures | [APM2 §15.36.20 p.640] |
| EAX[29] | NestedVirtSnpMsr (VIRT_RMPUPDATE/VIRT_PSMASH, emulated by top-level HV) | [APM2 §15.36.19 p.639] |
| EAX[31] | IbpbOnEntry | [APM2 §15.36.17 p.638] |
| EAX[64BitHost] | Hypervisor must be in 64-bit mode to VMRUN an SEV guest (bit number not given in Vol2) | [APM2 §15.34.3 p.612] |
| EBX | C-bit position, physical-address-size reduction; EBX[15:12] number of VMPLs | [APM2 §15.34.1 p.611; §15.36.1 p.624] |
| ECX | NumEncryptedGuests (max SEV ASID) | [APM2 §15.34.3 p.612; §15.35.2 p.617] |
| EDX | Minimum ASID usable for SEV-without-ES guests | [APM2 §15.35.2 p.617] |

### 3.5 Other leaves referenced by SVM

| Field | Meaning | Citation |
|---|---|---|
| Fn8000_0021_EAX[ERAPS] (bit 24), EBX[RapSize] | ERAPS; ALLOW_LARGER_RAP / CLEAR_RAP (058h b40/b41). | [APM2 §15.37.2 p.647] |
| Fn8000_0021[NoSmmCtlMSR] | SMM_CTL not supported. | [APM2 §15.30.3 p.606] |
| Fn0000_0007_ECX[LA57] (bit 16) | 5-level paging (affects host/nested table depth). | [APM2 §5.3 p.140] |

---

## 4. Summary: feature → VMCB element map (for gating decisions)

| Feature (CPUID) | Control-area elements | Save-area elements | Exit codes |
|---|---|---|---|
| base SVM | 000h–014h intercepts, 040h, 048h, 050h, 058h ASID/TLB_CONTROL 00h/01h, 060h V_TPR/V_IRQ/V_INTR_PRIO/V_IGN_TPR/V_INTR_MASKING/V_INTR_VECTOR, 068h, 070h–088h, 0A8h | segment regs, CPL, EFER, CR0/2/3/4, DR6/7, RFLAGS, RIP, RSP, RAX, VMLOAD/VMSAVE set | 0h–A6h |
| NP | 090h b0, 0B0h | G_PAT | 400h |
| NRIPS | 0C8h | — | — |
| DecodeAssists | 0D0h–0DFh, EXITINFO1 content | — | — |
| VmcbClean | 0C0h | — | — |
| FlushByAsid | 058h TLB_CONTROL 03h/07h | — | — |
| PauseFilter / Threshold | 03Eh / 03Ch | — | 77h |
| LbrVirt | 0B8h b0 | 270h–298h, 670h–777h | — |
| VMSAVEvirt | 0B8h b1 | — | 82h/83h, 400h |
| VGIF | 060h b9, b25 | — | 84h/85h |
| VNMI | 060h b11, b12, b26 | — | 61h |
| AVIC / x2AVIC / x2AVIC_EXT | 060h b31/b30, 098h, 0E0h, 0F0h, 0F8h | — | 401h, 402h |
| GMET / SSSCheck / ROGPT / PML | 090h b3 / b4 / b6 / b11 (+1C8h, 1D0h) | — | 400h, 407h |
| TlbiCtl | 014h b4, 090h b7 | — | A4h |
| BusLockThreshold | 014h b5, 120h | — | A5h |
| IdleHltIntercept | 014h b6 | — | A6h |
| SpecCtrl | — | 2E0h | — |
| IbsVirt | 0B8h b2 | 778h–7E7h | — |
| PmcVirt | 0B8h b3 | 0E0h–13Fh, 1C0h–1D7h | −4 (SEV-ES) |
| ERAPS | 058h b40, b41 | — | — |
| SEV / SEV-ES / SNP | 090h b1/b2/b5, 0A0h, 108h, 110h, 118h, 134h, 138h, 140h, 150h | VMSA (Table B-4) | 403h, −2, −3 |
