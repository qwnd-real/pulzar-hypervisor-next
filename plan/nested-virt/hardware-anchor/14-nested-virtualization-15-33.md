# 14 — §15.33 "Nested Virtualization" and hardware accelerators for a nested hypervisor

---

## 1. §15.33 in full (paraphrased precisely) [APM2 §15.33 pp.609–610]

Intro [p.609]: Hardware support "for improved performance of nested virtualization, which is the act of running a hypervisor as a guest under a higher-level hypervisor, is provided through the features described here. These relieve the top-level hypervisor from performing certain common, high-overhead operations that can occur with nested virtualization."

Revision 3.44 notes "Clarified Section 15.33.1 'VMSAVE and VMLOAD Virtualization.'" [rev. history p.xxxvi]

Rev 3.45 §15.33 has exactly two subsections:

### 15.33.1 VMSAVE and VMLOAD Virtualization [p.610]
* Lets VMSAVE and VMLOAD execute in guest mode; "the guest specifies the VMCB address in RAX as a guest physical address. The VMCB address is translated to a host physical address, which is used to save or load the register state."
* Support: CPUID Fn8000_000A_EDX[15]=1.
* Enable: VMCB offset 0B8h bit 1 = 1.
* When enabled **and** the corresponding intercept bits are not set, the processor checks when the guest executes VMSAVE/VMLOAD: (1) nested paging must be enabled; (2) the hypervisor must be in 64-bit mode; (3) SEV must be disabled. Any failure → VMEXIT_VMSAVE / VMEXIT_VMLOAD.
* If the VMSAVE or VMLOAD intercept bit is set, the instruction is intercepted regardless of the virtualization enable.
* Translation fault on the VMCB address → #VMEXIT(NPF).
* Related (SNP): virtualized VMSAVE whose target page fails the RMP check → #VMEXIT(NPF) with RMP permission error; VMSAVE in SEV-ES/SNP-active guests → #VMEXIT(VMSAVE). [§15.36.12 p.635]

### 15.33.2 Virtual GIF [p.610]
* Lets STGI and CLGI execute in guest mode "and control virtual interrupts".
* Support: CPUID Fn8000_000A_EDX[16]=1.
* Enable: VMCB 60h bit 25 (VGIF_EN). VGIF value loaded on VMRUN from 60h bit 9 and saved on #VMEXIT.
* "Virtual interrupts are masked when VGIF is 0 and allowed to be taken if VGIF is 1."
* Non-intercepted guest STGI/CLGI set/clear VGIF.
* STGI/CLGI intercept bits take precedence over VGIF.
* §15.17 cross-reference: "Implementations may provide hardware support for virtualizing the GIF in nested virtualization scenarios". [§15.17 p.551]

### Not in §15.33 (Vol2)
* No "Nested Virtualization VMCB address check" feature is described anywhere in Vol2. `[Vol3/not verified locally]` CPUID Fn8000_000A_EDX[28] NestedVirtVmcbAddrChk: guest VMRUN/VMLOAD/VMSAVE check the intercept before raising #GP for an rAX in a host-reserved physical range.
* Nested-virtualization-specific SNP MSRs are in §15.36.19 (below).

## 2. §15.36.19 SEV-SNP Instruction Virtualization (nested SNP) [APM2 §15.36.19 pp.639–640]

* In a nested use case, a hypervisor running as a guest should replace RMPUPDATE and PSMASH with WRMSR to VIRT_RMPUPDATE (C001_F001h) and VIRT_PSMASH (C001_F002h).
* These MSRs and CPUID Fn8000_001F_EAX[NestedVirtSnpMsr] (bit 29) "are not implemented in the processor and are expected to be emulated by the top-level hypervisor."
* VIRT_RMPUPDATE inputs: RAX = 4 KB-aligned GPA; RDX = new RMP entry bytes 7:0; R8 = bytes 15:8. Output: RAX = RMPUPDATE return code.
* VIRT_PSMASH input: RAX = 2 MB-aligned GPA. Output: RAX = PSMASH return code.
* Both MSRs are outside the MSRPM ranges → always intercepted when MSR_PROT=1. [§15.11 p.539]

---

## 3. Every hardware feature that can accelerate a nested hypervisor (L0 hosting L1 which runs L2)

| Feature | CPUID bit | VMCB control | What it saves L0 | Citation |
|---|---|---|---|---|
| VMSAVE/VMLOAD virtualization | Fn8000_000A_EDX[15] | 0B8h b1 (+ VMLOAD/VMSAVE intercepts clear, NP on, L0 in 64-bit mode, no SEV) | L1's VMLOAD/VMSAVE run without exits | [§15.33.1 p.610] |
| Virtual GIF | EDX[16] | 060h b9 (VGIF), b25 (VGIF_EN) | L1's STGI/CLGI run without exits; L1-virtual interrupts respect L1's GIF in hardware | [§15.33.2 p.610] |
| NestedVirtVmcbAddrChk | EDX[28] `[Vol3/not verified locally]` | — | Guaranteed #VMEXIT (not #GP in L1) for L1 VMRUN/VMLOAD/VMSAVE with unusual rAX | — |
| Nested paging | EDX[0] | 090h b0, 0B0h, G_PAT | L1 runs without shadow paging; prerequisite for VMSAVE virt and AVIC | [§15.25 pp.568–578] |
| Virtual interrupts / V_INTR_MASKING | base | 060h | L0 injects L1 interrupts without exits on IF/TPR changes; physical interrupts keep going to L0 | [§15.21 pp.553–556] |
| vNMI | EDX[25] (VNMI) | 060h b11, b12, b26 (+ NMI intercept) | NMI injection/IRET-window without IRET intercepts | [§15.21.10 pp.557–558] |
| AVIC / x2AVIC | EDX[13] / EDX[18], ECX[6] | 060h b30/b31, 098h, 0E0h, 0F0h, 0F8h | L1's APIC (IPIs, EOI, TPR) virtualized without exits (for L1 itself) | [§15.29 pp.585–605] |
| VMCB clean bits | EDX[5] | 0C0h | Cheaper VMRUN of VMCB01/VMCB02 | [§15.15 pp.547–549] |
| Decode assists | EDX[7] | 0D0h; EXITINFO1 | Less instruction decoding when emulating CR/DR/INTn/INVLPG and #PF/NPF MMIO | [§15.8 pp.532–534] |
| NRIP save | EDX[3] | 0C8h | Next-RIP for emulation and for reflecting nRIP to L1; soft-int injection | [§15.7.1 p.530; §15.20 p.552] |
| Flush-by-ASID | EDX[6] | 058h TLB_CONTROL 03h/07h | Precise per-ASID flush when emulating L1's TLB_CONTROL / INVLPGA | [§15.16.1 p.550] |
| Pause filter / threshold | EDX[10] / EDX[12] | 03Eh / 03Ch | Fewer spin-loop exits | [§15.14.4 p.546] |
| TSC ratio MSR | EDX[4] | (MSR C000_0104h) | Hardware scaling of L1/L2 TSC | [§15.30.5 pp.607–608] |
| LBR virtualization | EDX[1] | 0B8h b0 | Hardware swap of DebugCtl/LBR MSRs | [§15.23 pp.560–561] |
| SPEC_CTRL virtualization | EDX[20] | save 2E0h | Hardware swap of SPEC_CTRL | [§15.37.1 p.646] |
| INVLPGB/TLBSYNC control | EDX[24] | 090h b7, 014h b4 | Let L2/L1 use broadcast TLB invalidation or force #UD | [App.B pp.765, 767] |
| GMET / SSSCheck / ROGPT / PML | EDX[17] / EDX[19] / EDX[21] / ECX[4] | 090h b3/b4/b6/b11 | NPT-based security and dirty logging | [§15.25.5, 13–15 pp.572–578] |
| Bus lock threshold / Idle HLT | EDX[29] / EDX[30] `[Vol3 bit]` | 014h b5/b6, 120h | Fewer/precise exits | [§15.14.5 p.546; Tbl.15-7 p.536] |
| IBS / PMC virtualization | EDX[26] / EDX[8] | 0B8h b2/b3 | Hardware swap of IBS/PMC state (needs AVIC or vNMI) | [§15.38–15.39 pp.647–649] |
| VIRT_RMPUPDATE / VIRT_PSMASH | Fn8000_001F_EAX[29] (emulated) | — | Paravirtual SNP RMP management for nested SNP | [§15.36.19 p.639] |

What no feature accelerates (always costs an L0 exit in Vol2's architecture):
* L1's VMRUN (mandatory intercept). [Tbl.15-7 p.536; §15.5.1 p.526]
* Every #VMEXIT of L2 (hardware exits to the VMCB it is running — VMCB02 owned by L0; there is no hardware "reflect to L1" path). [§15.6 p.528]
* L1's INVLPGA (targets hardware ASIDs), SKINIT, and — without the respective features — VMLOAD/VMSAVE/STGI/CLGI.
