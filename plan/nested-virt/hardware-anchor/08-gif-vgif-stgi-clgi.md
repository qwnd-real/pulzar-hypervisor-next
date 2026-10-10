# 08 — GIF, STGI/CLGI, and Virtual GIF (VGIF)

Primary sources: [APM2 §15.17 p.551], [APM2 §15.33.2 p.610], [APM2 §15.5.1 p.524], [APM2 §15.6 p.528], [APM2 Tbl.15-12/13/14 pp.557–559].

---

## 1. GIF definition

"The global interrupt flag (GIF) is a bit that controls whether interrupts and other events can be taken by the processor. The STGI and CLGI instructions set and clear, respectively, the GIF." "Implementations may provide hardware support for virtualizing the GIF in nested virtualization scenarios; see Section 15.33". [APM2 §15.17 p.551]

### Table 15-10 — Effect of GIF [APM2 §15.17 p.551]

| Interrupt source | GIF == 0 | GIF == 1 |
|---|---|---|
| Debug exception or trap due to breakpoint-register match | **Ignored and discarded** | Normal |
| Debug trace trap due to EFLAGS.TF | Normal operation | Normal |
| RESET | Normal operation | Normal |
| INIT | **Held pending until GIF==1** | Normal, see Table 15-12 |
| NMI | **Held pending until GIF==1** | Normal, see Table 15-13 |
| External SMI | **Held pending until GIF==1** | Normal, see Table 15-14 |
| Internal SMI (I/O trapping) | **Ignored and discarded** | Normal, see Table 15-14 |
| INTR and vINTR | **Held pending until GIF==1** | Normal |
| #SX | n/a (INIT is simply held pending; conversion to #SX only happens when GIF==1) | Normal |
| Machine Check | **If possible (implementation-dependent), held pending until GIF==1, otherwise shutdown** | Normal |
| A20M | Normal (VM_CR.DIS_A20M controls A20 masking) | Normal |
| Other implementation-specific non-architectural interrupts (STPCLK, IGNNE toggle, ECC scrub) | Normal | Normal |

### Tables 15-12/15-13/15-14 — INIT, NMI, SMI handling vs GIF and intercept

| GIF | Intercept | INIT (R_INIT=0) | INIT (R_INIT=1) | NMI | Internal SMI | External SMI |
|---|---|---|---|---|---|---|
| 0 | x | Hold pending until GIF=1 | Hold pending until GIF=1 | Hold pending until GIF=1 | Lost | Hold pending until GIF=1 |
| 1 | 1 | #VMEXIT(INIT), INIT still pending | #VMEXIT(INIT), still pending | #VMEXIT(NMI), NMI still pending | Exit guest, #VMEXIT(SMI), SMI **not** pending | #VMEXIT(SMI), SMI still pending |
| 1 | 0 | Taken normally | #SX, INIT no longer pending | Taken normally | Taken normally | Taken normally |

[APM2 Tbl.15-12 p.557; Tbl.15-13 p.557; Tbl.15-14 p.559] "If redirection is enabled without the INIT intercept being enabled, an INIT that asserts during guest execution will result in #SX being asserted within the guest, with the INIT being cleared." [§15.21.8 p.557] SMI handling in guest when not intercepted: SMM runs in the guest context outside virtualization controls; RSM returns to the guest. [§15.22.3 p.559] With a pending SMI caused by an I/O instruction, executing STGI in the hypervisor has undefined effect. [§15.22.3 p.559]

---

## 2. GIF across VMRUN / #VMEXIT

* VMRUN: "After all guest state is loaded, and intercepts and other control bits are set up, the processor reenables interrupts by setting GIF to 1. It is assumed that VMM software cleared GIF some time before executing the VMRUN instruction, to ensure an atomic state switch." [APM2 §15.5.1 p.524]
* #VMEXIT: "Disables interrupts by clearing the GIF, so that after the #VMEXIT, VMM software can complete the state switch atomically." [APM2 §15.6 p.528]
* Consequences: intercepted INTR/NMI/SMI/INIT that caused the exit remain pending and are taken (or re-evaluated) when the host executes STGI. [§15.13 p.543; §15.13.4 p.544; §15.22.3 p.559]
* SKINIT clears GIF (disables all interrupts incl. NMI, SMI, INIT); "If the processor enters the shutdown state (due to a triple fault for instance) while GIF is clear, it can only be restarted by means of a RESET." [§15.27.6 p.582] APs responding to a Startup IPI after SKINIT also clear GIF. [§15.27.8 p.583]
* SEV-ES: SMI during an SEV-ES guest → #VMEXIT(SMI), SMI taken in hypervisor context "after STGI is executed". [§15.35.11 p.623]

---

## 3. STGI / CLGI instructions

| Property | Fact | Citation |
|---|---|---|
| Effect | STGI sets GIF, CLGI clears GIF. | [§15.17 p.551] |
| Enabling | CLGI: #UD unless EFER.SVME=1. STGI: usable if EFER.SVME=1 or Fn8000_0001_ECX[SKINIT]=1 (§15.4); or with SVM-Lock support even when SVME=0 (§15.31). | [§15.4 p.521; §15.31 p.608] |
| Privilege | CPL0 (Table 6-1 marks STGI/CLGI as CPL=0 instructions); #GP otherwise `[Vol3/not verified locally]` for exact fault. | [§6 Tbl.6-1 p.171] |
| Intercepts | STGI → 84h, CLGI → 85h; "Checks exceptions (#GP) before the intercept." | [Tbl.15-7 p.536; App.C p.785] |
| In guest, not intercepted, no VGIF | Not described by Vol2 (presumably operates on the physical GIF) — README A-14. | — |

---

## 4. Virtual GIF (§15.33.2) [APM2 §15.33.2 p.610]

* Purpose: "allows STGI and CLGI instructions to execute in guest mode and control virtual interrupts."
* Support: CPUID Fn8000_000A_EDX[16]=1.
* Enable: VMCB offset 60h bit 25 (VGIF_EN).
* State: "Virtual GIF (VGIF) is loaded on VMRUN from VMCB offset 60h, bit 9, and saved on #VMEXIT."
* Masking: "Virtual interrupts are masked when VGIF is 0 and allowed to be taken if VGIF is 1."
* STGI/CLGI: "When Virtual GIF is enabled and not intercepted STGI and CLGI instructions are executed by the guest, VGIF is set or cleared, respectively."
* Intercept precedence: "If the STGI or CLGI intercept bits are set, the corresponding instructions are intercepted regardless of Virtual GIF enablement."

What VGIF gates (from other sections):
* Virtual INTR is taken only if "virtual interrupts are enabled with VGIF" (plus V_IRQ/priority > V_TPR, EFLAGS.IF, no interrupt shadow). [§15.21.4 p.555]
* Virtual NMI is taken only if "virtual interrupts are enabled with VGIF" (plus not masked, no interrupt shadow). [§15.21.10 p.558]
* The VINTR intercept is "taken just before a guest takes a virtual interrupt" — i.e. only once all the above conditions (including VGIF=1) hold. [§15.13.5 p.545] Hence V_IRQ=1 + VINTR intercept yields an exit when the guest's VGIF becomes 1 **and** its IF=1 and no shadow (and priority/V_IGN_TPR allows). This is an inference combining §15.21.4 and §15.13.5; Vol2 does not describe it as a "GIF-set notification" mechanism.
* To learn about GIF=1 transitions independent of IF, the VMM can instead set the STGI intercept, which takes precedence over VGIF. [§15.33.2 p.610]

What VGIF does **not** do (per Vol2's description, which mentions only virtual interrupts):
* It does not hold pending *physical* INTR/NMI/SMI/INIT — while the guest runs, the physical GIF is 1 (VMRUN set it) and physical events are governed by intercepts and host IF (V_INTR_MASKING). [§15.5.1 p.524; §15.21.1 p.554]
* Nothing in Vol2 states that VGIF=0 causes breakpoint-register #DBs, internal SMIs, or #MC to be discarded/held as Table 15-10 specifies for the real GIF. A hypervisor exposing GIF semantics to a guest via VGIF therefore gets only the "virtual interrupt" part of Table 15-10 in hardware.
* Vol2 does not specify VGIF_EN=1 behavior on processors without VGIF, nor reserved-bit behavior (A-22).

---

## 5. Interaction with pending virtual interrupts

* V_IRQ pending + VGIF=0 → not taken; stays pending in V_IRQ. [§15.21.4 p.555; §15.33.2 p.610]
* V_NMI pending + VGIF=0 → not taken; stays pending. [§15.21.10 p.558]
* EVENTINJ is not gated by VGIF: injection happens "unconditionally before executing the first guest instruction". [§15.20 p.552]
* SNP Alternate Injection: of the VMCB 60h word only V_INTR_MASKING, "Virtual GIF Mode", and AVIC Enable are used; VGIF value comes from the VMSA VIntrCtrl. [§15.36.16 pp.636–637]
