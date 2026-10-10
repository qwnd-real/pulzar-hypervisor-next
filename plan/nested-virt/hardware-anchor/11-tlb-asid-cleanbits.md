# 11 — ASIDs, TLB control, INVLPGA/INVLPGB, VMCB state caching (clean bits)

---

## 1. ASIDs [APM2 §15.16 p.549; §15.25.1 p.570; §15.5.1 pp.524–525]

* "TLB entries are tagged with Address Space Identifier (ASID) bits to distinguish different guest virtual address spaces when shadow page tables are used, or different guest physical address spaces when nested page tables are used." [§15.16 p.549]
* Guest ASID is VMCB 058h[31:0], read by VMRUN. [§15.5.1 p.524; App.B p.766]
* **ASID 0 is reserved for the host**; VMRUN with guest ASID 0 → #VMEXIT(VMEXIT_INVALID). [§15.25.1 p.570; §15.5.1 p.526]
* #VMEXIT resets the current ASID register to 0. "The current ASID is 0 when the CPU is not inside a guest context." [§15.6 p.528; §15.16.1 p.550]
* Number of ASIDs: CPUID Fn8000_000A_EBX; maximum is implementation specific. [§15.5.1 p.525]
* Under nested paging an ASID is associated with the guest *physical* address space and "is common across all of the guest's virtual address spaces within a processor"; with shadow paging ASIDs tag individual guest virtual address spaces. [§15.25.1 p.570]
* "the same ASID may or may not be associated with the same address space across all processors in a multiprocessor system … this depends on how the VMM manages ASID assignment." [§15.25.1 p.570] (ASID state is per logical processor.)
* SEV: the ASID also selects the memory-encryption key; SEV ASIDs ≤ NumEncryptedGuests; SEV-without-ES ASIDs ≥ Fn8000_001F_EDX. [§15.34.2 p.611; §15.34.3 p.612; §15.35.2 p.617]
* For VMCB state caching "the ASID is not a unique identifier for a guest virtual CPU" (the VMCB PA is). [§15.15 p.547]

## 2. What the TLB caches under SVM

* "The most-recently used translations from guest linear to system physical address are cached in the TLB and used on subsequent guest accesses." [§15.25.1 p.569] (i.e. combined gVA→sPA entries.)
* Page splintering: when guest and nested mappings have different page sizes, "the TLB entry that is created matches the size of the smaller page." [§15.25.9 p.576]
* Global pages: "When running with SVM enabled, global page table entries (PTEs) are global only within an ASID, not across ASIDs." A page is global in the guest only if the guest PTE says so; nested PTE G bit and hCR4.PGE are irrelevant. [§15.16 p.549; §15.25.7 p.574]
* Upper-level (table-walk) caches are kept coherent by the same mechanisms as the TLB (INVLPG, MOV CR3, CR0/CR4 paging bits). [§5.5.3 p.161]
* Upgrades (removing a permission restriction) need no invalidation; other changes are "unpredictable" until invalidated. [§5.5.3 p.161]
* Speculative TLB fills may occur for any valid translation reachable from CR3; the A bit may be set speculatively, D bit never. [§5.5.3 p.161; §5.4.2 p.158]
* PCID: TLB contents may be PCID-tagged when CR4.PCIDE=1 [§5.5.1 p.159]; Vol2 does not describe PCID×ASID tagging explicitly — that TLB entries are tagged by both is an inference.

## 3. Flush behavior

* "The VMRUN instruction and #VMEXIT write the CR0, CR3, CR4 and EFER registers, but these writes do not flush the TLB. The VMM is responsible for explicitly invalidating any guest translations that may be affected by its actions." [§15.16 p.549]
* **Software rule**: when the VMM changes a guest's paging mode via VMCB fields, it must flush the guest's TLB entries. Relevant state: CR0.PG, WP, CD, NW; CR3 any bit; CR4.PGE, PAE, PSE; EFER.NXE, LMA, LME. [§15.16 pp.549–550]
* "TLB flush operations function identically whether or not SVM is enabled … TLB flush operations must not be assumed to affect all ASIDs." [§15.16.1 p.550]
* If an intercepted guest action would have flushed the TLB, the #VMEXIT happens and the TLB is **not** flushed; the VMM must flush as needed (a CR3-write intercept happens "before the TLB is flushed"). [§15.16.1 p.550; Tbl.15-7 p.534]
* Without per-ASID flush support, a VMM may flush a guest by assigning a new ASID and not reusing the old one until the entire TLB has been flushed at least once. [§15.16.1 p.550]
* MOV CR3, task switch changing CR3, setting/clearing CR0.PG or CR4.PGE/PAE/PSE "affects only the TLB entries belonging to the current ASID, regardless of whether the operation occurred in host or guest mode." [§15.16.1 p.550]
* "All TLB entries belonging to all ASIDs are flushed by SMI, RSM, MTRR modifications, IORR modifications, and access to other system MSRs that affect address translation." [§15.16.1 p.550] Native implicit full invalidations also include external INIT, A20M assertion, CR4.PKE 0→1, CR4.PCIDE 1→0. [§5.5.3 pp.160–161]
* Nested page table changes: "If a hypervisor modifies a nested page table by decreasing permission levels, clearing present bits, or changing address translations and intends to return to the same ASID, it should use either TLB command 011b or 001b." [§15.16.1 p.550]
* AVIC multi-vCPU (xAVIC): switching a core to another vCPU of the same VM requires TLB_CONTROL=3h regardless of ASIDs. [§15.29.4.3 p.593]
* SNP-active guests: hardware tracks VMSA movement via TLB_ID/PCPU_ID and flushes automatically; TLB_CONTROL 3h or 7h invalidates both global and non-global entries of the guest. [§15.36.15 pp.635–636]
* ERAPS: RAP cleared on implicit TLB invalidations, MOV CR3, INVPCID (non-single-address); host-mode return addresses not used in guest mode and vice versa. [§3.2.9 p.71]

## 4. TLB_CONTROL (VMCB 058h[39:32]) [APM2 §15.16.1 Tbl.15-9 p.550; App.B p.766]

| Encoding | Function | Availability |
|---|---|---|
| 00h | Do not flush | all SVM processors |
| 01h | Flush entire TLB — all entries, all ASIDs, global and non-global ("Should be used only on legacy hardware" / "legacy hypervisors") | all SVM processors |
| 03h | Flush this guest's TLB entries | FlushByAsid (Fn8000_000A_EDX[6] `[Vol3 bit]`) |
| 07h | Flush this guest's non-global TLB entries | FlushByAsid |
| other | Reserved (behavior unspecified, A-26) | — |

* "The VMRUN instruction reads, but does not change, the value of the TLB_CONTROL field." [§15.16.1 p.550]
* TLB_CONTROL is explicitly uncached (not covered by clean bits). [§15.15.3 p.549]

## 5. INVLPGA [APM2 §15.16.2 p.551; §15.8.3 p.533; §5.5.3 pp.160, 162]

* "allows the VMM to selectively invalidate the TLB mapping for a given guest virtual page within a given ASID. The linear address is specified in the implicit register operand rAX; the ASID is specified in ECX."
* "The input address is always interpreted as a guest virtual address, so INVLPGA is typically meaningful only when used with shadow page tables; it does not provide a means to invalidate a nested translation by guest physical address."
* "INVLPGA may flush all upper-level entries regardless of the state of TCE." [§5.5.3 p.162]
* Requires EFER.SVME=1 (#UD otherwise); CPL0. [§15.4 p.521; Tbl.6-1 p.171]
* Intercept 00Ch bit 26 → exit 7Ah; exceptions (#GP) checked first; EXITINFO1 does not carry the address (it is in guest rAX). [Tbl.15-7 p.536; §15.8.3 p.533]
* `[Vol3/not verified locally]` The portion of rAX used depends on address size; ECX=0 targets host (ASID 0) entries.

## 6. INVLPGB / TLBSYNC / INVPCID in guests

* INVLPGB invalidates a range of TLB entries locally and broadcasts to remote processors; TLBSYNC synchronizes. Details in Vol3. [§5.5.3 p.160; §6.6.2 p.184]
* EFER.TCE on the executing processor governs upper-level-entry flushing for INVLPGB broadcasts. [§3.1.7 p.59]
* EFER.EnhancedTlbi adds IOMMU invalidation/sync arguments. [§3.1.7 p.59]
* VMCB 090h bit 7 (TlbiCtl, EDX[24]): 0 → INVLPGB and TLBSYNC raise #UD in the guest; 1 → allowed. "When in SEV-ES guest or this bit is not present, INVLPGB/TLBSYNC is always enabled in guest if supported by processor." [App.B p.767]
* Intercepts: INVLPGB all (014h b0 → A0h), illegal INVLPGB only (b1 → A1h), INVPCID (b2 → A2h), TLBSYNC (b4 → A4h, EDX[24]). INVLPGB/INVPCID intercepts have priority over all exceptions except #GP for CPL≠0; TLBSYNC checks #GP first. [App.B p.765; Tbl.15-7 p.537]
* Which ASID/PCID a guest-executed INVLPGB targets and how the broadcast is scoped is described in Vol3 only `[Vol3/not verified locally]` (A-32).

---

## 7. VMCB state caching and clean bits [APM2 §15.15 pp.547–549]

### 7.1 Model
* "VMCB state caching allows the processor to cache certain guest register values in hardware between a #VMEXIT and subsequent VMRUN instructions … VMRUN loads each guest register value either from the VMCB or from the VMCB state cache, as specified by the value of the VMCB Clean field". Support: Fn8000_000A_EDX[VmcbClean]. [§15.15 p.547]
* "The SVM architecture uses the physical address of the VMCB as a unique identifier for the guest virtual CPU for the purposes of deciding whether the cached copy belongs to the guest. For the purposes of VMCB state caching, the ASID is not a unique identifier for a guest virtual CPU." [§15.15 p.547]
* Clean field: VMCB 0C0h bits 31:0. "Each set bit … allows the processor to load one guest register or group of registers from the hardware cache; each clear bit requires that the processor load the guest register from the VMCB. **The clean bits are a hint**, since any given processor implementation may ignore bits that are set to 1 on any given VMRUN, unconditionally loading the associated register value(s) from the VMCB. **Clean bits that are set to zero are always honored.**" [§15.15.1 p.547]
* Backward compatible: older CPUs neither cache nor read the field; hypervisors that respect SBZ fields never enable caching. [§15.15.1 p.547]
* Consistency checks use "the final merged hardware state … This may include state from fields marked as clean, if the processor chooses to ignore the indication." [§15.5.1 p.526]

### 7.2 Clean-bit table (Figure 15-4) [APM2 §15.15.3 p.548]

| Bit | Mnemonic | Fields covered |
|---|---|---|
| 0 | I | Intercepts: all the intercept vectors, TSC offset, Pause Filter Count |
| 1 | IOPM | IOMSRPM: IOPM_BASE, MSRPM_BASE |
| 2 | ASID | ASID |
| 3 | TPR | V_TPR, V_IRQ, V_INTR_PRIO, V_IGN_TPR, V_INTR_MASKING, V_INTR_VECTOR (Offset 60h–67h) |
| 4 | NP | Nested Paging: NCR3, G_PAT |
| 5 | CRx | CR0, CR3, CR4, EFER |
| 6 | DRx | DR6, DR7 |
| 7 | DT | GDT/IDT Limit and Base |
| 8 | SEG | CS/DS/SS/ES Sel/Base/Limit/Attr, CPL |
| 9 | CR2 | CR2 |
| 10 | LBR | DebugCtl MSR, br_from/to, lastint_from/to |
| 11 | AVIC | AVIC APIC_BAR; AVIC APIC_BACKING_PAGE, AVIC PHYSICAL_TABLE and AVIC LOGICAL_TABLE Pointers |
| 12 | CET | S_CET, SSP, ISST_ADDR |
| 30:13 | — | Reserved |
| 31 | — | "a special bit reserved for the host that the CPU will never use for a clean bit" [p.549] |

(The local extraction of Figure 15-4 shifts the description column; mapping above follows the bit/mnemonic order, which is unambiguous.) **13 defined clean bits (0–12).**

Explicitly **not cached / not represented** by clean bits [§15.15.3 p.549]: TLB_Control; interrupt shadow; VMCB status fields (Exitcode, EXITINFO1, EXITINFO2, EXITINTINFO, Decode Assist, etc.); Event injection; RFLAGS, RIP, RSP, RAX.

Fields neither covered nor listed as uncached (A-13): NP_ENABLE and other 090h bits, 0B8h enables, PAUSE_FILTER_THRESHOLD, bus-lock counter, SPEC_CTRL, DBGEXTNCTL/LBR stack, PMC/IBS state, VGIF_EN/V_NMI*/AVIC enables (unless "Offset 60h–67h" means the whole qword), ALLOW_LARGER_RAP/CLEAR_RAP, PML fields, SEV fields. The rule "If any VMCB fields (excluding explicitly uncached fields) have been modified, all clean bits that are undefined (within the scope of the hypervisor) must be cleared to zero" governs them. [§15.15.3 p.549]

SEV-ES: "the VMRUN instruction ignores bits 10:5 of the VMCB clean bits and always reloads the full guest state." [§15.35.8 p.622]

### 7.3 Rules for the hypervisor [APM2 §15.15.2 pp.547–548; §15.15.3 pp.548–549]
1. "The hypervisor must clear specific bits in the VMCB Clean field every time it explicitly modifies the associated guest state in the VMCB."
2. "The guest's execution can cause cached state to be updated, but the hypervisor is not responsible for setting VMCB Clean bits corresponding to any state changes caused by guest execution." (State changed by the guest and written back at #VMEXIT stays consistent with the cache for the same VMCB/core.)
3. Clear the **entire** field to 0 when: (a) first run of a particular guest; (b) running the guest "on a different CPU core than one used the last time that guest was executed"; (c) the VMCB was moved to a different physical page. "Failure to clear the VMCB Clean bits to zero in these cases may result in undefined behavior."
4. "The CPU automatically treats the VMCB Clean field as zero on the current VMRUN when the hypervisor executes a guest that is not currently cached. The CPU compares the VMCB physical address against all cached VMCB physical addresses and treats the VMCB Clean field as zero, if no cached VMCB address matches." (Multiple VMCBs may be cached.)
5. SMM software or any other agent that changes a VMCB must adjust clean bits.
6. Forward compatibility: if nothing was modified, the hypervisor may write FFFF_FFFFh; write 0 for a new or potentially inconsistent VMCB (e.g. a recycled page that might recently have been another guest's VMCB).
