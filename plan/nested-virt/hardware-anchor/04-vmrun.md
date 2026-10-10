# 04 — VMRUN

Primary sources: [APM2 §15.5 p.522], [APM2 §15.5.1 pp.522–527], [APM2 §15.20 pp.552–553], [APM2 §15.25.3–15.25.4 p.571], [APM2 Tbl.15-7 p.536].

---

## 1. Operand, addressing, memory type

* "VMRUN takes, as a single argument, the physical address of a 4KB-aligned page, the virtual machine control block (VMCB)". [§15.5 p.522]
* Implicit operand [rAX]: "Software must load RAX (EAX in 32-bit mode) with the physical address of the VMCB … The portion of RAX used in forming the address is determined by the current effective address size." [§15.5.1 p.522]
* "The VMCB is accessed by physical address and should be mapped as writeback (WB) memory." [§15.5.1 p.522]
* "VMRUN is not supported inside the SMM handler and the behavior is undefined." [§15.5 p.522]
* The VMCB physical address is the identity of the guest vCPU for VMCB state caching ("the ASID is not a unique identifier"). [§15.15 p.547]

## 2. Preconditions and faults (before any state change)

| Condition | Result | Citation |
|---|---|---|
| Not in protected mode, or EFER.SVME=0 | #UD | [§15.5.1 p.522; §15.4 p.521] |
| CPL > 0 | #GP(0) | [§15.5.1 p.522] |
| rAX not 4 KB aligned, or address ≥ maximum supported physical address (or otherwise unsupported) | #GP(0) — `[Vol3/not verified locally]` (Vol2 only says the VMCB is a "4KB-aligned page") | [§15.5 p.522] |
| VM_HSAVE_PA = 0 | #GP(0) — stated in the SEV-SNP section; general applicability ambiguous (README A-01) | [§15.36.12 p.634] |
| SEV-SNP enabled and VMCB page not Hypervisor-Owned | #GP(0) | [§15.36.12 Tbl.15-40 p.634] |
| Executing in guest mode | VMRUN intercept is checked **after** the exception checks: "Checks exceptions (#GP) before the intercept." The intercept must always be set, so a guest VMRUN always exits with VMEXIT_VMRUN (80h). | [Tbl.15-7 p.536] |
| (NestedVirtVmcbAddrChk parts) | In guest mode the intercept takes priority over the address-range #GP. `[Vol3/not verified locally]` | — |

Relative order of #UD vs #GP(0) is not stated in Vol2 (A-28); Vol3 pseudocode checks #UD first `[Vol3/not verified locally]`.

## 3. Architectural steps in order (as far as Vol2 defines them)

Vol2 gives this order explicitly: save host state → load guest state (and read control bits) → consistency checks → (PDPE load for non-NP PAE) → set GIF=1 → inject event → run guest. [§15.5.1 pp.522–524; §15.20 p.552]

### Step 1 — Save host state to the host save area (VM_HSAVE_PA)

"VMRUN saves at least the following host state information" [§15.5.1 p.523]:

| Host state saved | Purpose |
|---|---|
| CS.SEL, NEXT_RIP | CS selector and rIP of the instruction following VMRUN; host resumes here on #VMEXIT |
| RFLAGS, RAX | host processor mode and the register used by VMRUN to address the VMCB |
| SS.SEL, RSP | host stack |
| CR0, CR3, CR4, EFER | host paging/operating mode |
| IDTR, GDTR | pseudo-descriptors |
| ES.SEL, DS.SEL | selectors |
| (not saved) | "VMRUN does not save or restore the host LDTR." |
| + LBR MSRs (5) | if LBR_VIRTUALIZATION_ENABLE: DebugCtl, LastBranchFromIP/ToIP, LastIntFromIP/ToIP [§15.23.1 p.561] |
| + DebugExtnCtl | on LBR-stack parts with LBR virtualization [§15.23.1 p.561] |
| + host CR3 with NP | "VMRUN saves the VMM's CR3 in the host save area." [§15.25.4 p.571] |

Implementations "may store only part or none of host state in the memory area pointed to by VM_HSAVE_PA MSR and may store some or all host state in hidden on-chip memory … may choose to save the hidden parts of the host's segment registers as well as the selectors … software must not rely on the format or contents of the host state save area, nor attempt to change host state by modifying the contents of the host save area." [§15.5.1 p.523]

`[Vol3/not verified locally]` The Vol3 VMRUN pseudocode lists the saved set as ES.sel, CS.sel, SS.sel, DS.sel, GDTR, IDTR, EFER, CR0, CR4, CR3, RFLAGS, RIP (next), RSP, RAX, with an explicit comment that host CR2 is not saved.

SEV-ES guests: only this minimal legacy host state is saved; hypervisor must place any additional host state (GPRs, FS, STAR…) into the host save area itself. [§15.35.8 p.622]

### Step 2 — Read control fields and load guest state from the VMCB

Control fields read (most "are not written back to the VMCB on #VMEXIT, since they cannot change during guest execution") [§15.5.1 p.524]:
* TSC_OFFSET; V_INTR_PRIO, V_INTR_VECTOR, V_IGN_TPR; V_INTR_MASKING; guest ASID; TLB_CONTROL; the intercept vectors. [§15.5.1 p.524]
* V_TPR, V_IRQ (loaded into on-chip registers). [§15.5.1 p.524; §15.21.4 p.555]
* VGIF value (if VGIF_EN) [§15.33.2 p.610]; V_NMI, V_NMI_MASK (if V_NMI_ENABLE) [§15.21.10 p.558].
* IOPM_BASE_PA / MSRPM_BASE_PA ("loaded into the processor by the VMRUN instruction", low 12 bits ignored). [§15.10.1 p.537; §15.11 p.539]
* PAUSE_FILTER_COUNT copied into an internal counter (threshold too, if supported). [Tbl.15-7 p.536; §15.14.4 p.546]
* Bus Lock Threshold Counter loaded into internal count register. [§15.14.5 p.546]
* EVENTINJ. [§15.20 p.552]
* NP_ENABLE, N_CR3 (nested paging) [§15.25.3–4 p.571]; LBR_VIRTUALIZATION_ENABLE etc.
* Clean bits decide whether cached copies may be used; "The descriptions below assume all fields are loaded." [§15.5.1 p.524; §15.15.1 p.547]

Guest state loaded [§15.5.1 p.523–524]:
* CS, rIP ("Guest begins execution at this address. The hidden state of the CS segment register is also loaded"), RFLAGS, RAX, SS (hidden state), RSP, CR0, CR2, CR3, CR4, EFER ("Writing paging-related control registers with VMRUN does not flush the TLB since address spaces are switched"), INTERRUPT_SHADOW, IDTR, GDTR, ES and DS (hidden state), DR6, DR7, V_TPR, V_IRQ, CPL (forced 0 in real mode, 3 in v86 mode).
* With NP: "VMRUN loads the guest paging state from the guest VMCB into the guest registers … The guest PAT register is loaded from G_PAT field"; nCR3 loaded from N_CR3; "The other host paging-control bits (hCR4.PAE, etc.) remain the same as they were in the VMM at the time VMRUN was executed." [§15.25.4 p.571]
* With LBR virtualization: guest DebugCtl + 4 LBR MSRs (+DebugExtnCtl, LBR stack MSRs) loaded. [§15.23.1 p.561]
* With SpecCtrl: guest SPEC_CTRL loaded. [§15.37.1 p.646]
* With PMC/IBS virtualization: guest PMC/IBS registers from the save area. [§15.38 p.647; §15.39 p.648]
* Canonicalization of segment bases, SSP, ISST_ADDR, PL0–3_SSP. [§15.5.1 p.526]

### Step 3 — Consistency checks → #VMEXIT(VMEXIT_INVALID)

"The processor checks the loaded guest state for consistency. If a consistency check fails while loading guest state, the processor performs a #VMEXIT." [§15.5.1 p.524] "Illegal guest state combinations cause a #VMEXIT with error code VMEXIT_INVALID." [§15.5.1 p.525]

"note that some checks may be subject to VMCB Clean field settings" and "On processor models that support designation of clean fields, the final merged hardware state is used for consistency checks. This may include state from fields marked as clean, if the processor chooses to ignore the indication." [§15.5.1 p.525–526]

#### 3a. The §15.5.1 list (20 bullets, verbatim conditions) [§15.5.1 p.525–526]

| # | Illegal condition |
|---|---|
| C1 | EFER.SVME is zero. |
| C2 | CR0.CD is zero and CR0.NW is set. |
| C3 | CR0[63:32] are not zero. |
| C4 | Any MBZ bit of CR3 is set. |
| C5 | Any MBZ bit of CR4 is set. |
| C6 | DR6[63:32] are not zero. |
| C7 | DR7[63:32] are not zero. |
| C8 | Any MBZ bit of EFER is set. |
| C9 | EFER.LMA or EFER.LME is non-zero and this processor does not support long mode. |
| C10 | EFER.LME and CR0.PG are both set and CR4.PAE is zero. |
| C11 | EFER.LME and CR0.PG are both non-zero and CR0.PE is zero. |
| C12 | EFER.LME, CR0.PG, CR4.PAE, CS.L, and CS.D are all non-zero. |
| C13 | The VMRUN intercept bit is clear. |
| C14 | The MSR or IOIO intercept tables extend to a physical address that is greater than or equal to the maximum supported physical address. |
| C15 | Illegal event injection (Section 15.20) — expanded in C22–C24 below. |
| C16 | ASID is equal to zero. |
| C17 | Any reserved bit is set in S_CET. |
| C18 | CR4.CET=1 when CR0.WP=0. |
| C19 | CR4.CET=1 and U_CET.SS=1 when EFLAGS.VM=1. (For non-SEV-ES guests U_CET is not a VMCB field — A-25.) |
| C20 | Any reserved bit set in U_CET (SEV-ES only): VMRUN results in VMEXIT(INVALID); "VMEXIT forces reserved bits to 0". |

Explicitly **legal**: "VMRUN can load a guest value of CR0 with PE = 0 but PG = 1, a combination that is otherwise illegal" (paged real mode) [§15.5.1 p.526; §15.19 p.552]. Guest rIP outside CS limit or non-canonical is **not** illegal state — "a #GP fault is delivered inside the guest". [§15.5.1 p.524]

#### 3b. Additional checks elsewhere in chapter 15

| # | Condition | Result | Citation |
|---|---|---|---|
| C21 | Guest in PAE paging mode (per loaded registers), NP disabled: the four PDPEs pointed to by guest CR3 are read; any reserved bit set | #VMEXIT (VMEXIT_INVALID implied) | [§15.5.1 p.524] |
| C22 | EVENTINJ: reserved value of TYPE (1, 5, 6, 7) | VMEXIT_INVALID | [§15.20 p.553] |
| C23 | EVENTINJ: TYPE=3 with a vector that is not an exception (includes vector 2) | VMEXIT_INVALID | [§15.20 p.553] |
| C24 | EVENTINJ: event impossible for the guest mode (e.g. #BR in 64-bit mode) | VMEXIT_INVALID, no guest instruction executed | [§15.20 p.552] |
| C25 | NP_ENABLE=1 and host CR0.PG=0 | VMEXIT_INVALID | [§15.25.3 p.571] |
| C26 | NP_ENABLE=1 and any MBZ bit of nCR3 set | VMEXIT_INVALID | [§15.25.4 p.571] |
| C27 | NP_ENABLE=1 and any G_PAT.PA field has an unsupported type encoding or any reserved G_PAT field non-zero | VMEXIT_INVALID | [§15.25.4 p.571; §7.8.1 p.229] |
| C28 | V_NMI_ENABLE=1 without NMI intercept | VMEXIT_INVALID | [§15.21.10 p.557] |
| C29 | x2AVIC Enable=1 with AVIC Enable=0 | VMEXIT_INVALID | [§15.29.4.1 p.592] |
| C30 | AVIC physical-address pointers outside legal, implementation-supported range | "#VMEXIT" (code not stated, A-30) | [§15.29.4.3 p.593] |
| C31 | AVIC_PHYSICAL_MAX_INDEX > 255 (xAVIC) or > 511 (x2AVIC with x2AVIC_EXT=0) | VMEXIT_INVALID | [§15.29.4.3 p.593] |
| C32 | SSSCheckEn=1 with NP disabled | VMEXIT_INVALID | [§15.25.14 p.577] |
| C33 | SEV=1 and: NP disabled; or HWCR.SmmLock=0; or ASID > Fn8000_001F_ECX[NumEncryptedGuests]; or (Fn8000_001F_EAX[64BitHost]=1 and hypervisor not in 64-bit mode) | VMEXIT_INVALID | [§15.34.3 p.611–612] |
| C34 | SEV-ES: any fault during the VMRUN flow or VMSA checksum mismatch; injection of software interrupt or exception vector 3/4 | VMEXIT_INVALID | [§15.35.8 p.622] |
| C35 | SNP: SNP-active guest while SNP not globally enabled; VMRUN page checks (Tbl.15-40); VmplSSS with VMCB SSS; Restricted+Alternate Injection both set; Restricted Injection with unsupported event or AVIC; Alternate Injection with AVIC; SecureAvic conflicts; SecureAvicEn with invalid backing-page gPA; PreventHostIBS with IbsFetchEn/IbsOpEn; SEV_FEATURES not ⊆ ALLOWED_SEV_FEATURES_MASK | VMEXIT_INVALID | [§15.36.12 p.634; §15.36.7 p.629; §15.36.16 p.636–637; §15.36.21.2 p.641; §15.36.17 p.638; §15.36.20 p.640] |
| C36 | SNP: VIntrCtrl[BUSY]=1 (Alternate Injection / Secure AVIC) | VMEXIT_BUSY (−2) | [§15.36.16 p.637; §15.36.21.2 p.641] |
| C37 | SNP SMT Protection: sibling thread not idle/in host mode | VMEXIT_IDLE_REQUIRED (−3) | [§15.36.17 p.639] |
| C38 | SEV-ES/SNP with IBS virtualization and IbsFetchEn/IbsOpEn set | VMEXIT_INVALID | [§15.38 p.647] |
| C39 | PMC virtualization not enabled by hypervisor but enabled in VMSA with PMC enable bits set | VMEXIT_INVALID_PMC (−4) | [§15.39 p.648] |

Counts: **20** bullets in the §15.5.1 list (C1–C20), **1** further check in §15.5.1 text (C21), **18** feature-conditional check rows elsewhere (C22–C39; C22–C24 refine C15).

Not in any list (and therefore not architecturally guaranteed to fail): non-zero SBZ/reserved VMCB fields other than those named (A-02); reserved TLB_CONTROL encodings (A-26); non-canonical segment bases (canonicalized instead).

#### 3c. What happens on VMEXIT_INVALID

* It is "a #VMEXIT" [§15.5.1 p.524], so the #VMEXIT actions apply: GIF cleared, host state reloaded from the host save area, execution continues after VMRUN with EXITCODE = VMEXIT_INVALID (−1). [§15.6 p.528; App.C p.786]
* No guest instruction executes; for failed injection "VMRUN will immediately exit with an error code of VMEXIT_INVALID". [§15.20 p.552]
* Vol2 does **not** state whether guest-state fields in the VMCB are written back (with partially loaded/canonicalized values) or which EXITINFO values are produced (EXITINFO1/2 are "undefined for intercepts where their use is not indicated" [§15.6 p.528]). → README A-03.
* #VMEXIT "performs the appropriate subset of these consistency checks on host state"; a failure there shuts down the processor. [§15.5.1 p.525; §15.6 p.528]

### Step 4 — TLB_CONTROL

* 00h no flush; 01h flush entire TLB, all ASIDs, global and non-global; 03h flush this guest's entries; 07h flush this guest's non-global entries; others reserved. "The VMRUN instruction reads, but does not change, the value of the TLB_CONTROL field." [§15.16.1 Tbl.15-9 p.550]
* Vol2 does not place the flush relative to the consistency checks; Vol3 pseudocode executes TLB_CONTROL after the checks and before GIF=1 `[Vol3/not verified locally]`.

### Step 5 — GIF set

"After all guest state is loaded, and intercepts and other control bits are set up, the processor reenables interrupts by setting GIF to 1. It is assumed that VMM software cleared GIF some time before executing the VMRUN instruction, to ensure an atomic state switch." [§15.5.1 p.524]

### Step 6 — Event injection before the first guest instruction

* If EVENTINJ.V=1, "the VMRUN instruction causes the guest to take the specified exception or interrupt **unconditionally** before executing the first guest instruction." Injected events are not subject to intercept checks (secondary exceptions are). [§15.20 p.552]
* With vNMI enabled, injecting an NMI via EVENTINJ causes VMRUN to set V_NMI_MASK. [§15.21.10 p.558]
* AVIC: on VMRUN the highest-priority pending IRR interrupt in the backing page is delivered if masking/priority allow; doorbells received during VMRUN are recognized immediately after entering the guest. [§15.29.8.3 p.601]
* ERAPS: CLEAR_RAP=1 → RAP cleared before entering guest mode. [§15.37.2 p.647] SNP IbpbOnEntry → IBPB before guest instructions. [§15.36.17 p.638]

### Step 7 — Guest runs until an intercept → #VMEXIT (see 05-vmexit.md)

"the processor now runs the guest code until an intercept event occurs, at which point the processor suspends guest execution and resumes host execution at the instruction following the VMRUN." [§15.5.1 p.523]

---

## 4. EFLAGS.TF / RF interaction [§15.5.1 p.526–527]

* Host view: VMRUN "acts like a single instruction". Host RF suppresses an instruction breakpoint on VMRUN; host TF causes a #DB trap "after the VMRUN completes on the host side (i.e., after the #VMEXIT from the guest)". Completion of VMRUN clears host RF.
* Guest view: guest RF=1 loaded from the VMCB suppresses a guest instruction breakpoint on the first guest instruction. Guest TF=1 does not trap between VMRUN and the first guest instruction, but after completion of the first guest instruction.
* "Host values of EFLAGS have no effect on the guest and guest values of EFLAGS have no effect on the host."
* See §15.7.1 regarding the RF value saved on #VMEXIT.

## 5. V_INTR_MASKING and host interrupts across VMRUN [§15.21.1 p.554]

* V_INTR_MASKING=0: EFLAGS.IF (the guest's) controls both virtual and physical interrupts.
* V_INTR_MASKING=1: "The host EFLAGS.IF at the time of the VMRUN is saved and controls physical interrupts while the guest is running." Guest IF controls virtual interrupts only.
* CR8: with V_INTR_MASKING=1 writes affect only V_TPR and reads return V_TPR; with 0, writes affect APIC TPR and V_TPR, reads behave as without SVM. [§15.21.2 p.554]

## 6. Nested paging and gPAT at VMRUN

* NP_ENABLE=1: extra translation "uses the same paging mode as the VMM used when it executed the most recent VMRUN"; host must have paging enabled. [§15.25.3 p.571]
* Host CR3 saved; guest CR3 etc. loaded from VMCB; gPAT loaded from G_PAT; nCR3 from N_CR3; other host paging bits unchanged. [§15.25.4 p.571]
* NP_ENABLE=0: "the VMM's paging control registers are stored in the host state save area and the paging control registers from the guest VMCB are the only active versions"; no gPAT (host PAT in effect). [§15.25.2 p.570; §15.25.8 p.574]
* "VMRUN and #VMEXIT flush the write combiners." [§15.25.8 p.575]

## 7. Paged real mode [§15.19 p.552]

VMRUN may load CR0.PE=0 with CR0.PG=1; RSM may also return to paged real mode. It behaves like real mode with paging applied; intended use is CPL0 with #PF intercepted. "The behavior of running a guest in paged real mode without intercepting page faults to the VMM is undefined."

## 8. VMRUN executed by a guest

* "The current implementation requires that the VMRUN intercept always be set in the VMCB." [Tbl.15-7 p.536] VMRUN intercept clear → VMEXIT_INVALID (C13). [§15.5.1 p.526]
* Hence hardware never executes a guest's VMRUN; it always produces #VMEXIT(VMRUN) (80h) after the #GP (CPL) check. A nested hypervisor must emulate VMRUN entirely.
* Guest EFER.SVME is always 1 in hardware (C1), so the processor will not raise the SVME #UD for a guest VMRUN; any "L1 has SVME=0" #UD must be synthesized by the emulator.

## 9. "VMRUN may cache the VMCB"

Vol2's statements on caching:
* VMCB state caching "allows the processor to cache certain guest register values in hardware between a #VMEXIT and subsequent VMRUN instructions"; VMRUN loads each value "either from the VMCB or from the VMCB state cache, as specified by the value of the VMCB Clean field". [§15.15 p.547]
* The cache is keyed by VMCB physical address; if no cached VMCB address matches, the clean field is treated as zero. [§15.15 p.547; §15.15.2 p.548]
* Explicitly uncached: TLB_CONTROL, interrupt shadow, VMCB status fields, event injection, RFLAGS, RIP, RSP, RAX. [§15.15.3 p.549]
* Vol2 is silent on modifying a VMCB (or IOPM/MSRPM/AVIC tables) while its guest is running (A-23); the AVIC backing page is explicitly updated while the guest is not running. [§15.29.3 p.588]

## 10. Vol3 pseudocode ordering (reference only)

`[Vol3/not verified locally]` Ordering as recalled from the Vol3 VMRUN page: #UD (SVME=0 or not PE) → #GP (CPL≠0) → #GP (rAX unsupported PA) → if intercepted, #VMEXIT(VMRUN) → remember VMCB address → save host state (ES/CS/SS/DS selectors, GDTR, IDTR, EFER, CR0, CR4, CR3, RFLAGS, next RIP, RSP, RAX; host CR2 not saved) → load control info (intercepts, TSC_OFFSET, V_* fields, EVENTINJ, ASID, NP_ENABLE, nCR3) → load guest state (ES/CS/SS/DS, GDTR, IDTR, EFER, CR4, CR3, CR0, CR2, gPAT if NP, RFLAGS, RIP, RSP, RAX, DR7, DR6, CPL, INTERRUPT_SHADOW, LBR state if enabled) → consistency checks → execute TLB_CONTROL → GIF=1 → inject EVENTINJ if valid → run guest.
