# 10 — Events, interrupts, EVENTINJ, EXITINTINFO, virtual interrupts, NMI, AVIC

---

## 1. EVENTINJ (VMCB 0A8h) [APM2 §15.20 pp.552–553]

### 1.1 Format (Figure 15-5, same encoding as EXITINTINFO)

| Bits | Field | Meaning |
|---|---|---|
| 7:0 | VECTOR | IDT vector. "If TYPE is 2 (NMI), the VECTOR field is ignored." |
| 10:8 | TYPE | 0 = external or virtual interrupt (INTR); 2 = NMI; 3 = exception (fault or trap); 4 = software interrupt (INTn). "Values not indicated are unused and reserved." |
| 11 | EV | Error Code Valid: 1 if the exception should push an error code. |
| 30:12 | — | Reserved, SBZ |
| 31 | V | Valid: 1 = inject an event. |
| 63:32 | ERRORCODE | Pushed if EV=1; ignored otherwise. |

### 1.2 Semantics

* "When an event is injected by means of this mechanism, the VMRUN instruction causes the guest to take the specified exception or interrupt **unconditionally** before executing the first guest instruction." (Not gated by guest IF, TPR, interrupt shadow, or VGIF.) [§15.20 p.552]
* "Injected events are treated in every way as though they had occurred normally in the guest (in particular, they are recorded in EXITINTINFO)" with these exceptions [§15.20 pp.552–553]:
  1. "Injected events are not subject to intercept checks. (Note, however, that if secondary exceptions occur during delivery of an injected event, those exceptions are subject to exception intercepts.)"
  2. "An injected NMI does not block delivery of further NMIs." (Without vNMI. With vNMI, EVENTINJ of an NMI makes VMRUN set V_NMI_MASK. [§15.21.10 p.558])
  3. Event impossible for the guest mode (e.g. #BR in 64-bit mode) → injection fails, no guest instruction executed, VMRUN exits with VMEXIT_INVALID.
  4. TYPE=3 with vector 3 or 4 "behaves like a trap raised by INT3 and INTO instructions, respectively, in which case the processor checks the DPL of the IDT descriptor before dispatching to the handler."
  5. "Software interrupts cannot be properly injected if the processor does not support the NextRIP field. Support is indicated by CPUID Fn8000_000A_EDX[NRIPS] = 1. Hypervisor software should emulate the event injection of software interrupts if NextRIP is not supported." (I.e., VMRUN consumes VMCB nRIP (0C8h) as the return address for type-4 injection; `[Vol3/not verified locally]` also for type-3 vectors 3/4.)
  6. "Event injection does not support injection of intercepted #DB faults that are the result of a guest ICEBP instruction. ICEBP does not perform DPL checks, as does INTn injection. Hypervisor software should emulate the injection of ICEBP."
* VMEXIT_INVALID if "Reserved values of TYPE have been specified" or "TYPE = 3 (exception) has been specified with a vector that does not correspond to an exception (this includes vector 2, which is an NMI, not an exception)". [§15.20 p.553]
* SEV-ES: software interrupts and exception vectors 3 and 4 may not be injected (VMEXIT_INVALID). [§15.35.8 p.622]
* SNP Restricted Injection: only #HV (vector 28) as TYPE=3 without error code; SNP Alternate Injection: EVENTINJ in VMCB ignored, taken from VMSA EventInjCtrl (3E0h). [§15.36.16 p.636]
* Not stated: whether EVENTINJ.V is cleared by the processor after injection (A-04); exact EV-bit validity rules and which reserved vectors count as "exceptions" (A-05).

---

## 2. EXITINTINFO (VMCB 088h) [APM2 §15.7.2–15.7.3 pp.530–532]

* Same bit layout as EVENTINJ (Figure 15-1): 7:0 VECTOR, 10:8 TYPE (Table 15-1: 0 INTR, 2 NMI, 3 exception, 4 software interrupt), 11 EV, 30:12 reserved, 31 V, 63:32 ERRORCODE ("If EV is set to 1, holds the error code that the guest exception would have pushed; otherwise is undefined").
* V=1 "if the intercept occurred while the guest attempted to deliver an exception through the IDT"; EV=1 "if the guest exception would have pushed an error code".
* **INT1 (ICEBP), INT3 and INTO (F1h, CCh, CEh) are recorded as exceptions (TYPE=3), not software interrupts; only INTn (CDh) is TYPE=4.** [§15.7.2 p.531]
* Multiple exceptions: EXITINTINFO "records the aggregate information on all exceptions but the last (intercepted) one." [§15.7.2 p.531]
* Purpose: recover lost events (e.g. an external interrupt already acknowledged via INTACK). The VMM can "transparently complete the delivery" by re-injecting. [§15.7.1 p.529; §15.7.2 p.530]
* If the VMM reflects the intercepted exception to the guest instead, "it must combine the event in EXITINTINFO with the intercepted exception according to x86 rules" (e.g. #DF + #PF → shutdown). [§15.7.2 p.531]
* Pseudo-code of event delivery: see 05-vmexit.md §4. [§15.7.3 pp.531–532]

x86 combination rules used for "combine" (Table 8-3): contributory = #DE, #TS, #NP, #SS, #GP (plus #CP, #VC, #SX per Table 8-2); contributory→contributory = #DF; #PF→#PF or #PF→contributory = #DF; a third event while delivering #DF = shutdown. Benign: #DB, NMI, #BP, #OF, #BR, #UD, #NM, #MF, #AC, #MC(abort), #XF, #HV, INTR. [APM2 §8.2.9 Tbl.8-3 pp.252–253; Tbl.8-2 p.248]

---

## 3. Physical interrupt masking and V_INTR_MASKING [APM2 §15.21.1–15.21.2 p.554]

| Guest runs with | Physical INTR masked by | Virtual INTR masked by | CR8 write | CR8 read |
|---|---|---|---|---|
| V_INTR_MASKING = 0 | Guest EFLAGS.IF ("controls both virtual and physical interrupts") | Guest EFLAGS.IF | APIC TPR **and** V_TPR | As without SVM (APIC TPR) |
| V_INTR_MASKING = 1 | **Host EFLAGS.IF at the time of VMRUN** ("saved and controls physical interrupts while the guest is running") | Guest EFLAGS.IF | V_TPR only | V_TPR |
| AVIC enabled | (as V_INTR_MASKING) | — | V_TPR + backing page TPR | V_TPR |

* "The APIC's TPR always controls the task priority for physical interrupts, and the V_TPR always controls virtual interrupts." [§15.21.2 p.554]
* AVIC Enable changes CR8 behavior "independent of V_INTR_MASKING". [§15.29.4.1 p.592]
* On #VMEXIT the processor clears its internal V_IRQ and V_INTR_MASKING, "so virtual interrupts do not remain pending in the VMM, and interrupt control reverts to normal." [§15.21.4 p.555; §15.6 p.528]
* With INTR intercept set, a recognized physical interrupt causes #VMEXIT(INTR) and stays pending. Without the intercept, a recognized physical interrupt is delivered through the **guest's** IDT ("Physical interrupts take priority over virtual interrupts, whether they are taken directly or through a #VMEXIT"). [§15.13 p.543; §15.21.4 p.555]
* Whether a physical interrupt masked by the saved host IF (V_INTR_MASKING=1, host IF=0) triggers the INTR intercept is not stated (masked interrupts are normally not recognized) — A-16.
* Physical interrupt recognition also requires GIF=1 (always 1 in guest mode). [§15.5.1 p.524; Tbl.15-10 p.551]

---

## 4. Virtual interrupts (V_IRQ) [APM2 §15.21.4 p.555]

* Fields: V_IRQ (pending flag), V_INTR_PRIO (4-bit priority), V_INTR_VECTOR (8-bit), V_IGN_TPR, V_TPR; loaded by VMRUN into on-chip registers.
* The processor takes a virtual INTR if **all**: (a) V_IRQ set and V_INTR_PRIO > V_TPR (priority compare skipped if V_IGN_TPR=1); (b) EFLAGS.IF=1; (c) "virtual interrupts are enabled with VGIF"; (d) not in an interrupt shadow.
* Delivery uses V_INTR_VECTOR (no INTACK cycle).
* "When the processor dispatches a virtual interrupt (through the IDT), V_IRQ is cleared after checking for intercepts of virtual interrupts and before the IDT is accessed."
* "On #VMEXIT, V_IRQ is written back to the VMCB, allowing the VMM to track whether a virtual interrupt has been taken."
* "Physical interrupts take priority over virtual interrupts."
* V_IGN_TPR can be used to inject ExtINT-type interrupts.
* AVIC enabled: V_IRQ, V_INTR_PRIO, V_IGN_TPR, V_INTR_VECTOR are ignored. [§15.29.4.1 p.592; §15.29.8.3 p.601]

### VINTR intercept [APM2 §15.13.5 p.545; §15.21.6 p.556]
* "taken just before a guest takes a virtual interrupt. When the intercept triggers, the virtual interrupt has not been taken, and remains pending in the guest's VMCB V_IRQ field."
* Used when the VMM must gain control "at the moment interrupts become enabled in the guest (i.e., just before the guest takes a virtual interrupt)". Not needed for fixed local APIC interrupts; useful for ExtINT or auto-EOI PICs.
* Combined with a dummy V_IRQ (+V_IGN_TPR) this yields an "interrupt window" exit when IF=1, VGIF=1 and no shadow (inference from the conditions above).

### Interrupt shadow [APM2 §15.21.5 pp.555–556; §8.1.4 p.245]
* "a single-instruction window during which interrupts are not recognized. For example, the instruction after an STI instruction that sets EFLAGS.IF (from zero to one) does not recognize interrupts or certain debug traps." MOV SS / POP SS also inhibit external interrupts and debug exceptions until the next instruction completes. [§8.1.4 p.245]
* VMCB INTERRUPT_SHADOW (068h bit 0) "is saved on #VMEXIT and loaded on VMRUN". Explicitly not covered by clean bits. [§15.15.3 p.549]
* Virtual INTR and virtual NMI are not taken in a shadow. [§15.21.4 p.555; §15.21.10 p.558] "NMI interrupts (and SMIs) may be blocked for one instruction following an STI." [§15.13.2 p.543]
* GUEST_INTERRUPT_MASK (068h bit 1) = RFLAGS.IF value for SEV-ES guests. [App.B p.767]

### TPR access in 32-bit mode [APM2 §15.21.3 p.554]
MOV to/from CR8 via LOCK-prefixed MOV CR0 encoding is available in 32-bit mode (even with SVME=0), so 32-bit guests can use V_TPR virtualization; memory-mapped TPR accesses otherwise need #PF/NPF-based emulation (or AVIC).

---

## 5. NMI [APM2 §15.21.9–15.21.10 pp.557–558; §8.1.4 p.245; §8.2.3 p.250]

### 5.1 Without NMI virtualization
* NMI intercept: NMI causes #VMEXIT(NMI) and stays pending (taken in the host when GIF=1). [Tbl.15-13 p.557]
* Native rule: "the occurrence of an NMI masks further NMIs until an IRET instruction is executed to completion" (or completion of the outgoing TSS update on task-switch IRET); an exception during IRET before that point keeps NMI masked through that handler's IRET. [§8.1.4 p.245; §8.2.3 p.250]
* **An NMI injected with EVENTINJ does not block further NMIs** [§15.20 p.552] → the VMM must track guest NMI blocking itself; the IRET intercept (74h) exits **before** the IRET executes (intercept "takes priority over any exceptions") [Tbl.15-7 p.535], so the guest's NMI-blocked window is still open at that exit; it ends only after that IRET completes.
* Vol2 is silent on the physical NMI-blocking state across VMRUN/#VMEXIT (A-17).

### 5.2 NMI virtualization (vNMI)
* Support: CPUID Fn8000_000A_EDX[VNMI]; enable V_NMI_ENABLE (060h bit 26). **Requires the NMI intercept bit**, else VMEXIT_INVALID. "When NMI Virtualization is enabled, NMI intercepts only apply to physical NMIs, not virtual NMIs." [§15.21.10 p.557]
* V_NMI (060h bit 11): virtual NMI pending; cleared when the processor takes it.
* V_NMI_MASK (060h bit 12): virtual NMIs masked; set when taken; "cleared when the guest successfully completes an IRET instruction or #VMEXIT occurs while delivering the virtual NMI".
* VMRUN loads V_NMI and V_NMI_MASK when V_NMI_ENABLE=1.
* Taken if: not masked; "virtual interrupts are enabled with VGIF"; not in an interrupt shadow.
* On recognition: V_NMI cleared and V_NMI_MASK set **before** the IDT is accessed.
* On #VMEXIT: V_NMI and V_NMI_MASK written back; if the exit occurs during vNMI delivery, EXITINTINFO is set and V_NMI_MASK saved as 0.
* EVENTINJ of an NMI with vNMI enabled: VMRUN sets V_NMI_MASK.
* Physical NMI takes priority over virtual NMI. [§15.21.10 p.558]
* IBS and PMC virtualization need AVIC or vNMI for guest interrupt delivery. [§15.38 p.648; §15.39 p.649]

---

## 6. SMI, INIT, #MC

* SMI: intercept semantics and EXITINFO in 06-intercepts.md; Table 15-14; SMI ignored-intercept with SmmLock; SEV-ES always exits. [§15.13.3 p.543; §15.22 pp.558–560; §15.35.11 p.623] Not intercepting SMI lets SMM run in the guest context with guest state in the SMM save area; the SMM save area contains SVM fields: FED8h SVM Guest flag, FEE0h guest VMCB PA, FEE8h guest virtual interrupt, FF20h guest PAT, FF28h–FF40h host EFER/CR4/CR3/CR0. [§15.22.3 p.559; §10.2.3 Tbl.10-1 p.330] SMI and RSM flush all ASIDs' TLB entries. [§15.16.1 p.550]
* INIT: INIT intercept (63h) → INIT remains pending until GIF=1; VM_CR.R_INIT redirects non-intercepted INIT to #SX (vector 30, contributory fault, error code 1). [§15.13.4 pp.544–545; §15.21.8 pp.556–557; §15.28 p.585] "The processor does not recognize INIT while in SMM." [§10.3.3 p.337]
* #MC: see 06-intercepts §5 and Table 15-10. [§15.12.18 pp.542–543]

---

## 7. AVIC — what a nested design needs to know [APM2 §15.29 pp.585–605]

### 7.1 Enabling and VMCB fields
* CPUID: AVIC = Fn8000_000A_EDX[13]; x2AVIC = EDX[18]; x2AVIC_EXT = ECX[6]; ExtLvtAvicAccessChg = EDX[27]. [§15.29.7 p.600; §15.29.4.3 p.593; Tbl.15-22 p.590]
* AVIC Enable (060h b31) per vCPU; "Any guest configured to use AVIC must also enable nested paging." x2AVIC Enable (060h b30) requires AVIC Enable (else VMEXIT_INVALID). [§15.29.4.1 p.592]
* V_APIC_BAR (098h) — guest-physical APIC base (default FEE0_0000h); VMM should intercept APIC_BAR MSR (1Bh) writes and update it and the NPT. Not used in x2AVIC mode. [§15.29.3 p.588; §15.29.4.2 p.592; §15.29.10 p.605]
* AVIC_BACKING_PAGE pointer (0E0h, HPA), LOGICAL_TABLE pointer (0F0h, HPA), PHYSICAL_TABLE pointer + AVIC_PHYSICAL_MAX_INDEX (0F8h). Pointers must be legal PAs (checked at VMRUN), 4 KB aligned, WB. [§15.29.4.2–3 pp.592–593]
* Clean bit 11 (AVIC) covers APIC_BAR, backing page, physical and logical table pointers. [§15.15.3 p.548]

### 7.2 Data structures
* **vAPIC backing page** (per vCPU, SPA, pinned for VM lifetime; "some fields are updated even when the guest is not running"). The VMM must map the guest APIC GPA in the NPT with read/write permission; hardware walks the NPT for permission but uses the VMCB backing-page pointer, not the NPT leaf address. [§15.29.3 pp.587–588]
* **Physical APIC ID table** (per VM; indexed by guest physical APIC ID): entry = [63] V, [62] IR (IsRunning), [61:52] reserved, [51:12] backing page HPA, [11:0] host physical APIC ID (valid only if IR). xAVIC: lower half of one 4 KB page, IDs 0–254 (FFh = broadcast, reserved); with x2AVIC_EXT up to 8 pages. [§15.29.5.2 pp.593–595]
* **Logical APIC ID table** (per VM): entry = [31] V, [30:8] reserved, [7:0] guest physical APIC ID; flat mode offset 4·log2(id); cluster mode offset 16·c + 4·log2(ix), cluster 0Fh reserved. Not used in x2AVIC mode (logical ID derived from x2APIC ID). [§15.29.5.3 pp.595–598]

### 7.3 Access behavior (Table 15-22 summary) [§15.29.3.1 pp.588–591]
* Reads allowed for most registers; writes trap (after access) or fault (before access).
* TPR write: allowed + accelerated — backing page updated and upper 4 bits copied to V_TPR; CR8 writes update backing page TPR[7:4] (TPR[3:0]=0). [p.590–591]
* EOI write: accelerated (clear highest ISR bit, re-evaluate) unless the ISR vector is level-triggered → #VMEXIT (AVIC_NOACCEL). [p.591]
* ICRL write: fixed, edge-triggered IPIs (physical/logical, self/broadcast shorthand) accelerated; others → #VMEXIT. ICRH write allowed. [p.591]
* PPR write → #VMEXIT without update; hardware maintains PPR. [p.591]
* Registers not in the table: reads/writes go to the backing page. Unaligned byte ranges within a 16-byte register slot: undefined. [p.590]

### 7.4 IPI and interrupt delivery [§15.29.6 pp.598–600; §15.29.8 pp.600–601]
* IPI algorithm: self-shorthand → set own IRR, doorbell self; logical destinations resolved via logical table (invalid → #VMEXIT); physical table lookup (invalid directed entry → #VMEXIT; broadcast skips invalid); set IRR atomically in each destination's backing page; doorbell to running destinations; any non-running destination → #VMEXIT (AVIC_INCOMPLETE_IPI).
* Device interrupts: IOMMU sets IRR in backing page and rings doorbell if IsRunning.
* Doorbell: MSR C001_011Bh write (physical APIC ID); received in guest mode → hardware evaluates backing page and injects. Doorbell is recognized even if it can't be injected immediately; evaluated on next VMRUN.
* On VMRUN: IRR evaluated and highest-priority interrupt delivered if allowed; doorbells during VMRUN recognized after entry.
* IsRunning does not distinguish guest mode from host mode on that core. [§15.29.5.2 p.594]
* Multi-vCPU VM in xAVIC mode: when a core runs a different vCPU of the same VM than last time, VMRUN must use TLB_CONTROL=3h to avoid stale backing-page mappings. [§15.29.4.3 p.593]

### 7.5 Exit codes
AVIC_INCOMPLETE_IPI (401h) and AVIC_NOACCEL (402h) — EXITINFO layouts in 07-exit-codes.md §2. [§15.29.9 pp.601–604]
