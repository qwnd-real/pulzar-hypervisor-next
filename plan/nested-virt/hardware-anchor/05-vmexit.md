# 05 — #VMEXIT

Primary sources: [APM2 §15.6 p.528], [APM2 §15.7–15.7.3 pp.529–532], [APM2 §15.14.3 p.546], [APM2 §15.25.4 p.571], [APM2 App.C pp.784–786].

---

## 1. The #VMEXIT operation, as listed in §15.6 [APM2 §15.6 p.528]

On #VMEXIT the processor:

1. **Clears GIF** ("Disables interrupts by clearing the GIF, so that after the #VMEXIT, VMM software can complete the state switch atomically").
2. **Writes back guest state** to the VMCB: "the same subset of processor state as is loaded by the VMRUN instruction, including the V_IRQ, V_TPR, and the INTERRUPT_SHADOW bits."
3. **Saves the exit reason** in EXITCODE; "additional information may be saved in the EXITINFO1 or EXITINFO2 fields, depending on the intercept. Note that the contents of the EXITINFO1 and EXITINFO2 fields are undefined for intercepts where their use is not indicated."
4. **Clears all intercepts.**
5. **Resets the current ASID register to zero** (host ASID).
6. **Clears the V_IRQ and V_INTR_MASKING bits inside the processor.**
7. **Clears the TSC_OFFSET inside the processor.**
8. **Reloads the host state previously saved by VMRUN.** Reloads host CS, SS, DS, ES "and, if required, re-reads the descriptors from the host's segment descriptor tables, depending on the implementation." Descriptor tables must be mapped present and writable by the host page tables and kept consistent with the segment registers. "Immediately after #VMEXIT, the processor still contains the guest value for LDTR. So for CS, SS, DS, and ES, the VMM must only use segment descriptors from the global descriptor table." Any exception while reloading host segments → **shutdown**.
9. If the host is in PAE mode, **reloads host PDPEs** from host CR3; illegal PDPE state → **shutdown**.
10. **Forces CR0.PE=1, RFLAGS.VM=0.**
11. **Sets host CPL to zero.**
12. **Disables all breakpoints in the host DR7 register.**
13. **Checks the reloaded host state for consistency**; any error → **shutdown**. Host rIP outside CS limit or non-canonical → #GP delivered inside the host.

Additional exit-time actions defined elsewhere:

| Action | Citation |
|---|---|
| Nested paging "automatically disabled by #VMEXIT"; guest paging state (gCR3, gCR0, "etc.") written back; **nCR3 not saved back**; host paging state other than CR3 need not be reloaded. | [§15.25.3–15.25.4 p.571] |
| VMRUN and #VMEXIT flush the write combiners. | [§15.25.8 p.575] |
| VMRUN/#VMEXIT write CR0/CR3/CR4/EFER but **do not flush the TLB**. | [§15.16 p.549] |
| LBR virtualization: #VMEXIT saves guest DebugCtl/LBR MSRs and loads host's; DebugExtnCtl saved/restored; LBR-stack MSRs only saved (SEV-ES: then cleared). | [§15.23.1 p.561] |
| SPEC_CTRL: guest value saved into VMCB/VMSA; only host SPEC_CTRL then in effect. | [§15.37.1 p.646] |
| V_NMI, V_NMI_MASK written back (vNMI); V_NMI_MASK saved as 0 if #VMEXIT occurs during virtual-NMI delivery. | [§15.21.10 p.558] |
| VGIF saved (VGIF enabled). | [§15.33.2 p.610] |
| Bus Lock Threshold Counter written to VMCB. | [§15.14.5 p.546] |
| PML index written to PML_INDEX. | [§15.25.15 p.578] |
| nRIP written (NRIPS) or reset to zero. | [§15.7.1 p.530] |
| Decode-assist instruction bytes on #PF/NPF; byte 0 cleared otherwise. | [§15.8.4 p.533] |
| AIBRSE without ERAPS: return-address predictor cleared on VMEXIT. | [§3.1.7 p.59] |
| SEV-SNP: in-use marking of VMCB and related pages cleared. | [§15.36.12 p.634] |
| SEV-ES AE: implicit VMSAVE, save GPR/FPU, checksum, VMLOAD host state, load host GPRs, re-initialize FPU. | [§15.35.9 p.622] |

---

## 2. Guest state written back to the VMCB (exact list)

From "same subset as VMRUN loads" [§15.6 p.528] + VMRUN load list [§15.5.1 p.523–524]:

| Written back | Offset (save area rel. 400h unless noted) |
|---|---|
| ES, CS, SS, DS (selector, attrib, limit, base) | 000h–03Fh |
| GDTR, IDTR (limit, base) | 064h/068h, 084h/088h |
| CPL | 0CBh |
| EFER | 0D0h |
| CR4, CR3, CR0, CR2 | 148h, 150h, 158h, 240h |
| DR7, DR6 | 160h, 168h |
| RFLAGS, RIP, RSP, RAX | 170h, 178h, 1D8h, 1F8h |
| S_CET, SSP, ISST_ADDR (implied, see 03 file) | 1E0h–1F7h |
| G_PAT (NP; implied by "etc.", A-11) | 268h |
| LBR/DBGCTL/DBGEXTNCTL/LBR stack (LBR virt) | 270h–298h, 670h–777h |
| SPEC_CTRL (SpecCtrl) | 2E0h |
| PMC and IBS guest state (if enabled) | 0E0h–13Fh, 1C0h–1D7h, 778h–7E7h |
| **Control area**: V_TPR, V_IRQ (060h), VGIF, V_NMI, V_NMI_MASK (060h), INTERRUPT_SHADOW (068h b0), EXITCODE (070h), EXITINFO1 (078h), EXITINFO2 (080h), EXITINTINFO (088h), nRIP (0C8h), instruction bytes (0D0h), Bus Lock counter (120h), GUEST_SEV_FEATURES (140h), PML_INDEX (1D0h), GHCB (0A0h, SEV-ES), VMGEXIT_RAX/CPL (110h/118h, VMGEXIT) | control area |

**Not** written back: FS, GS, TR, LDTR, KernelGsBase, STAR, LSTAR, CSTAR, SFMASK, SYSENTER_* (VMSAVE's job) [§15.5.2 p.527]; N_CR3 [§15.25.4 p.571]; TLB_CONTROL [§15.16.1 p.550]; PauseFilterCount [Tbl.15-7 p.536]; other control bits [§15.5.1 p.524]; GPRs other than RAX/RSP, FPU/SIMD state, XCR0, DR0–3 (never in the non-SEV-ES VMCB).

---

## 3. Host state after #VMEXIT (what the VMM sees)

| Item | Value after #VMEXIT | Citation |
|---|---|---|
| GIF | 0 | [§15.6 p.528] |
| RIP | Instruction following VMRUN (NEXT_RIP saved at VMRUN) | [§15.5.1 p.523] |
| RAX | Host RAX saved at VMRUN (the VMCB address operand) | [§15.5.1 p.523] |
| RSP, RFLAGS, CS/SS/DS/ES selectors (+hidden, implementation-dependent), GDTR, IDTR, CR0 (PE forced 1), CR3, CR4, EFER | Restored from host save | [§15.5.1 p.523; §15.6 p.528] |
| RFLAGS.VM | 0 | [§15.6 p.528] |
| CPL | 0 | [§15.6 p.528] |
| DR7 | "all breakpoints disabled" — Vol2 does not give the exact value (A-31) | [§15.6 p.528] |
| LDTR | Still the **guest's** LDTR | [§15.6 p.528] |
| FS, GS, TR, KernelGsBase, STAR/LSTAR/CSTAR/SFMASK, SYSENTER_* | Still the guest's values until the VMM executes VMSAVE/VMLOAD | [§15.5.2 p.527; §15.6 p.528] |
| CR2, DR6 | Not in the host-save list → presumably still guest values (A-12); `[Vol3/not verified locally]` Vol3 pseudocode comments that host CR2 is not saved. | [§15.5.1 p.523; §15.25.2 p.570] |
| GPRs other than RAX/RSP, x87/SSE/AVX, XCR0, DR0–DR3 | Guest's values (not switched) | [§15.5.1 p.522] |
| CR8 / APIC TPR | V_INTR_MASKING internal copy cleared → CR8 now accesses the physical TPR; with V_INTR_MASKING=0 the guest may have written the physical TPR | [§15.6 p.528; §15.21.2 p.554] |
| PAT | Host PAT (with NP, gPAT was separate; without NP, non-intercepted guest PAT writes changed the host PAT) | [§15.25.8 p.574] |
| DebugCtl + LBR MSRs | With LBR virtualization: host values restored from the host save area. Without it: not switched — whatever the guest left (VMM must save/restore itself). | [§15.23 p.561; §15.23.1 p.561] |
| CR0.TS | Host CR0 (incl. TS) as saved at VMRUN (CR0 is in the host-save set; PE forced to 1) | [§15.5.1 p.523; §15.6 p.528] |
| RFLAGS.IF | Host RFLAGS as saved at VMRUN; but GIF=0 blocks INTR/NMI/SMI/INIT until STGI | [§15.5.1 p.523; §15.6 p.528; Tbl.15-10 p.551] |
| TSC_OFFSET | Cleared | [§15.6 p.528] |
| ASID | 0 | [§15.6 p.528] |
| Host TF | If host TF was set at VMRUN, #DB trap after VMRUN completes (i.e. after #VMEXIT); host RF cleared on completion. | [§15.5.1 p.527] |
| TLB | Not flushed; guest entries remain tagged with the guest ASID | [§15.16 p.549] |
| Pending interrupts | Intercepted INTR/NMI/SMI/INIT remain pending, taken when the VMM sets GIF=1 (STGI) | [§15.7 p.529; §15.13 p.543; Tbl.15-12/13/14 pp.557–559] |
| SPEC_CTRL | Host value only | [§15.37.1 p.646] |

Vol2 does not describe the host's CR0.TS or physical NMI-blocking state across VMRUN/#VMEXIT beyond the above (CR0 is restored from the host save area, so host CR0.TS is the value at VMRUN).

---

## 4. EXITCODE / EXITINFO1 / EXITINFO2 / EXITINTINFO / nRIP / decode assists

* EXITCODE — Appendix C values (full table in 07-exit-codes.md). [App.C p.784]
* EXITINFO1/EXITINFO2 — per-intercept; undefined where not indicated. [§15.6 p.528]
* EXITINTINFO — "all intercepts indicate (in the EXITINTINFO field in the VMCB) whether they occurred during exception or interrupt delivery though the IDT". Format = EVENTINJ format (7:0 VECTOR, 10:8 TYPE {0 INTR, 2 NMI, 3 exception, 4 software int}, 11 EV, 30:12 reserved, 31 V, 63:32 ERRORCODE — undefined when EV=0). For multiple exceptions it holds the aggregate of all but the last (intercepted) one. [§15.7.2 Fig.15-1, Tbl.15-1 pp.530–531]
* nRIP — saved "on all #VMEXITs that are due to instruction intercepts, as defined in Section 15.9, as well as MSR and IOIO intercepts and exceptions caused by the INT3, INTO, and BOUND instructions. For all other intercepts, nRIP is reset to zero." It is the RIP a trap-style #DB would push; for control-transfer instructions it is the next sequential instruction, not the target. [§15.7.1 p.530]
* Guest state is "the processor state as of the moment the intercept triggers". Trap intercepts occur after the triggering instruction completes, so the saved state includes its effects (e.g. data-breakpoint #DB: CS:rIP points to next instruction, DR7 includes breakpoint-match effects). [§15.7.1 p.529]
* Decode assists (DecodeAssists): EXITINFO1 GPR info for MOV CR/DR, vector for INTn, linear address for INVLPG; guest instruction bytes on #PF/NPF. [§15.8 pp.532–534]

EXITINTINFO pseudocode (delivery of event E in the guest) [§15.7.3 pp.531–532]:
```
if E is an exception and is intercepted:            #VMEXIT(E)
E = combine(E, prior events)
if result is #DF and #DF intercepted:               #VMEXIT(#DF)
if result is shutdown and shutdown intercepted:     #VMEXIT(shutdown)
EXITINTINFO = E            // record event being delivered
attempt IDT delivery of E  // may raise secondary exceptions
on success: EXITINTINFO.V = 0; dispatch to handler
```
"When an exception triggers an intercept, the EXITCODE, and optionally EXITINFO1 and EXITINFO2, fields always reflect the intercepted exception, while EXITINTINFO, if marked valid, indicates the prior exception the guest was attempting to deliver when the intercept occurred." [§15.7.3 p.532]

Example [§15.7.2 p.531]: guest #GP → #NP during delivery (→ #DF), intercepted #PF while delivering #DF → EXITINTINFO = #DF; EXITCODE/EXITINFO1/2 = the #PF. VMM may fix the #PF and re-inject the #DF, or reflect the #PF by combining it with EXITINTINFO per x86 rules (#DF + #PF → shutdown).

---

## 5. Exits that occur during event delivery

* Any intercept (exception intercept, NPF, #PF, task switch, etc.) that occurs while delivering an interrupt/exception through the guest IDT sets EXITINTINFO.V=1 with the event. [§15.7.2 p.530]
* For external interrupts the INTACK has already happened, so the interrupt is no longer pending — the VMM must re-inject from EXITINTINFO to avoid loss. [§15.7.2 p.530]
* Virtual interrupts: V_IRQ is cleared after checking VINTR intercept and before the IDT is accessed, so a fault during vINTR delivery shows V_IRQ=0 and EXITINTINFO = INTR type with the vector. [§15.21.4 p.555]
* Virtual NMI: "If a #VMEXIT occurs during the virtual NMI delivery, EXITINTINFO is set appropriately and V_NMI_MASK is saved as 0." [§15.21.10 p.558]
* Injected events (EVENTINJ) are recorded in EXITINTINFO like normal events if an intercept occurs during their delivery. [§15.20 p.552]

---

## 6. VMRUN-failure exit codes

| Code | Name | Meaning | Citation |
|---|---|---|---|
| −1 | VMEXIT_INVALID | Invalid guest state in VMCB (consistency check or illegal injection). | [App.C p.786; §15.5.1 p.525] |
| −2 | VMEXIT_BUSY | BUSY bit set in VMSA VIntrCtrl (SNP Alternate Injection / Secure AVIC). | [App.C p.786; §15.36.16 p.637; §15.36.21.2 p.641] |
| −3 | VMEXIT_IDLE_REQUIRED | Sibling thread not idle (SNP SMT Protection). | [App.C p.786; §15.36.17 p.639] |
| −4 | VMEXIT_INVALID_PMC | Invalid PMC state (SEV-ES/SNP PMC virtualization). | [App.C p.786; §15.39 p.648] |

These are reported as EXITCODE values of a #VMEXIT that immediately follows the failed VMRUN; no guest instruction runs.

---

## 7. Shutdown and triple fault in the guest

* Shutdown intercept (00Ch bit 31): "any condition that normally causes a shutdown causes a #VMEXIT to the VMM instead. After an intercepted shutdown, the VMCB control area is valid (with the exception of offsets 60h, 61h, and 68h) and the VMCB state save area is undefined." [§15.14.3 p.546]
* Triple fault is a shutdown condition: "If a third interrupting event occurs while transferring control to the #DF handler, the processor shuts down." [§8.2.9 p.253] The EXITINTINFO pseudocode checks the shutdown intercept after combining events. [§15.7.3 p.531]
* Vol2 does not say what happens for a non-intercepted guest shutdown (presumably the physical processor enters shutdown) → README A-18.
* Host-state reload failures on #VMEXIT (segment reload exception, illegal host PDPEs, host consistency failure) cause **processor shutdown**. [§15.6 p.528]
* Other shutdowns: RSM with invalid SMRAM state [§10.4 p.341]; SKINIT/GIF=0 shutdown can only be left by RESET [§15.27.6 p.582]; #MC while GIF=0 may shut down [Tbl.15-10 p.551]; guest #MC with guest CR4.MCE=0 may shut down on some processors (unless HOST_MCE_OVERRIDE) [§15.12.18 p.542–543].

---

## 8. What the VMM must NOT assume after #VMEXIT

| Do not assume | Why | Citation |
|---|---|---|
| EXITINFO1/2 are meaningful for every exit | Undefined when not indicated | [§15.6 p.528] |
| nRIP is valid for every exit | Zero for non-instruction/MSR/IOIO/#BP/#OF/#BR exits | [§15.7.1 p.530] |
| Guest instruction bytes are present | Only #PF/NPF data faults; count byte cleared otherwise; other bytes may be stale | [§15.8.4 p.533] |
| Save area is valid after SHUTDOWN exit | Undefined; control bytes 60h, 61h, 68h invalid | [§15.14.3 p.546] |
| rIP is meaningful after #DF intercept | Undefined | [§15.12.9 p.541] |
| Host save area has a particular format | Not architectural | [§15.5.1 p.523] |
| Host LDTR/FS/GS/TR/syscall MSRs restored | Only via VMLOAD | [§15.5.1 p.523; §15.6 p.528] |
| Segment attributes encode CPL | Use VMCB CPL field | [§15.5.1 p.525] |
| An intercepted interrupt was consumed | It is left pending (INTR, NMI, SMI, INIT, VINTR) — except internal SMI with intercept (not pending) | [§15.7 p.529; Tbl.15-14 p.559] |
| An injected event was delivered | Check EXITINTINFO | [§15.20 p.552] |
| TLB flushed by the world switch | It is not | [§15.16 p.549] |
| ASID uniquely identifies VMCB cache entry | VMCB PA does | [§15.15 p.547] |
| EVENTINJ was cleared | Not stated (A-04) | — |
