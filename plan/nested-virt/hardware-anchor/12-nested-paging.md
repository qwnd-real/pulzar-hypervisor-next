# 12 — Nested Paging (§15.25)

Primary source: [APM2 §15.25 pp.568–578].

---

## 1. Model [APM2 §15.25.1 pp.568–570]

* Two levels of translation: guest page tables (gPT, rooted at gCR3) map guest linear → guest physical; nested page tables (nPT, rooted at nCR3) map guest physical → system physical.
* "gCR3 and the guest page table entries contain guest physical addresses, not system physical addresses. Hence, before accessing a guest page table entry, the table walker first translates that entry's guest physical address into a system physical address."
* TLB caches combined guest-linear → system-physical translations.
* ASID 0 is reserved for the host; an NP guest's ASID tags its guest-physical address space (common to all its virtual address spaces on a processor).

## 2. Replicated state [APM2 §15.25.2 p.570]

* Replicated for host and guest: CR0, CR3, CR4, EFER, PAT. CR2 is not replicated but is loaded by VMRUN. MTRRs are not replicated.
* With NP enabled, guest MOV to/from CRn etc. access the guest copies; the VMM's copies "are untouched and continue to control the second level translations". With NP disabled, the VMM's paging registers live in the host save area and the guest's VMCB values are the only active copies.

## 3. Enabling [APM2 §15.25.3–15.25.4 p.571; §15.25.12 p.576]

* NP_ENABLE (VMCB 090h bit 0) = 1 enables NP for the VMRUN. "The VMCB contains the hCR3 value for the page tables for the extra translation." (N_CR3, 0B0h.)
* **"The extra translation uses the same paging mode as the VMM used when it executed the most recent VMRUN."** The other host paging-control bits (hCR4.PAE etc.) "remain the same as they were in the VMM at the time VMRUN was executed."
* "Nested paging is allowed only if the host has paging enabled." hCR0.PG=0 with NP_ENABLE=1 → VMEXIT_INVALID.
* Support: CPUID Fn8000_000A_EDX[NP]=1. NP is optional. [§15.25.3 p.571; §15.25.12 p.576]
* VMRUN with NP: saves host CR3 in host save area; loads guest CR3/paging state from VMCB; loads gPAT from G_PAT; loads nCR3 from N_CR3.
* Additional illegal states with NP: any MBZ bit of nCR3 set; any G_PAT.PA field has an unsupported type or any G_PAT reserved field non-zero (valid PAT encodings: 00h UC, 01h WC, 04h WT, 05h WP, 06h WB, 07h UC-; PA fields at bits 2:0, 10:8, …, 58:56, all other bits reserved) → VMEXIT_INVALID. [§15.25.4 p.571; §7.8.1 Fig.7-13, Tbl.7-9 pp.228–229]
* #VMEXIT with NP: writes gCR3, gCR0, "etc." back; "nCR3 is not saved back into the VMCB"; host paging state other than CR3 "need not" be reloaded. NP is disabled by #VMEXIT.

### Host paging mode ⇒ nested table format (derived)

Because the nested walk uses the host's paging mode at VMRUN [§15.25.3 p.571], the nested table format and page sizes follow the host's mode per Table 5-1 [APM2 §5.1.1 Tbl.5-1 p.130; §5.3 p.140]:

| Host mode at VMRUN | Nested table depth | Leaf page sizes | Notes |
|---|---|---|---|
| Legacy, CR4.PAE=0 | 2 levels (PD, PT), 32-bit entries | 4 KB; 4 MB if CR4.PSE=1 (PDE.PS) | Max 32-bit (40-bit with PSE-36) physical |
| Legacy PAE | 3 levels (PDPT, PD, PT), 64-bit entries | 4 KB, 2 MB | nCR3 → 4-entry PDPT (PDPE loading behavior for nCR3 unspecified, A-21) |
| Long mode, CR4.LA57=0 | 4 levels (PML4…PT) | 4 KB, 2 MB, 1 GB (if supported) | 52-bit architectural PA limit |
| Long mode, CR4.LA57=1 | 5 levels (PML5…PT) | 4 KB, 2 MB, 1 GB | CR3 points to PML5 [§5.3.2 p.141] |

Host EFER.NXE governs NX in nested entries: "if the EFER.NXE bit is cleared for the host, all nested page table mappings are executable at the underlying nested level." [§15.25.7 p.574] SSS requires host PAE and NXE. [§15.25.14 p.577]

## 4. Nested table walk [APM2 §15.25.5 pp.571–572]

* Guest-page-table accesses: gCR3 and each guest PTE address are guest-physical, translated through the nPT; "Nested page table level faults can occur on these accesses, including write faults due to setting of accessed and dirty bits in the guest page table."
* Final guest-physical page: after guest permissions are checked, the gPA is walked in the nPT.
* **"Unless Read Only Guest Page Tables is enabled for a guest, table walks for guest page tables are always treated as user writes at the nested page table level."** Therefore:
  * "the page must be writable by user at the nested page table level, or else a #VMEXIT(NPF) is raised", and
  * "the dirty and accessed bits are always set in the nested page table entries that were touched during nested page table walks for guest page table entries."
* "A table walk for the guest page itself is always treated as a user access at the nested page table level, but is treated as a data read, data write, or code read, depending on the guest access."
* ROGPT (CPUID Fn8000_000A_EDX[21]; enable VMCB 090h bit 6): guest page table accesses are treated as nested-level writes **only when an A/D update in a guest page table is required**, allowing guest page tables to be mapped read-only in the nPT.
* Guest paging disabled (gCR0.PG=0): no guest walk; "the final guest-physical address is equal to the guest-linear address, and is still translated in the nested page tables."
* Legacy PAE guest under NP: guest PDPEs are **not** loaded at CR3 write; they are accessed on demand in the walk, so illegal PDPE bits are reported when used (as #PF), not at CR3 load. [§15.25.10 p.576; §5.5.3 p.162]
* A20 masking is not applied to guest physical addresses (emulate via nPT). [§15.25.11 p.576]
* SEV: guest-page-table walks and instruction fetches are always private (guest key); the C-bit is masked from the gPA before the nested walk and reapplied to the SPA. [§15.34.5–15.34.6 pp.612–613]

## 5. Fault ordering: nested vs guest page faults [APM2 §15.25.6 p.572]

Walk order (faults generated in the same order):
1. Walk the guest page table entries in the nested page table (A/D set as needed in nPT). Any nested fault → **#VMEXIT(NPF)**.
2. As the guest walk proceeds top to bottom, not-present entries or reserved bits in guest PTEs → **#PF in the guest**; guest A/D bits are set during the walk. Steps 1–2 repeat per guest level.
3. With the gPA known, check guest permissions; fault → **#PF in the guest**.
4. Final translation gPA → SPA in the nPT; fault → **#VMEXIT(NPF)**.

"Nested page faults are entirely a function of the nested page table and VMM processor mode." "Guest faults are entirely a function of the guest page tables and processor mode; they are delivered to the guest as normal #PF exceptions without any VMM intervention, unless the VMM is intercepting guest #PF exceptions." [§15.25.6 pp.572–573]

Setting a guest A/D bit is a nested-level write to the guest PT page; a nested fault on that write is a walk fault (bit 33). [§15.25.5 p.572; §15.25.6 p.573] Bus-lock-threshold exits caused by A/D updates on non-WB page tables are reported as VMEXIT_BUSLOCK, not NPF. [§15.14.5 p.547]

## 6. #VMEXIT(NPF) — exit code 400h [APM2 §15.25.6 pp.572–573; App.C p.786]

* EXITINFO2 = faulting guest physical address.
* EXITINFO1 = error code "similar to a #PF error code":

| Bit | Name | Meaning |
|---|---|---|
| 0 | P | 0 if the nested page was not present, 1 otherwise |
| 1 | RW | 1 if the nested-level access was a write ("host table walks for guest page tables are always treated as data writes") |
| 2 | US | 1 if the nested-level access was a user access ("nested page table accesses performed by the MMU are treated as user accesses unless there are features enabled that override this") |
| 3 | RSV | 1 if reserved bits were set in the corresponding nested PTE |
| 4 | ID | 1 if the nested-level access was a code read ("nested table walks for guest page tables are always treated as data writes, even if the access itself is a code read") |
| 5 | — | not defined for NPF in Vol2 |
| 6 | SS | 1 if caused by a shadow-stack access |
| 31 | RMP | (SNP) RMP/VMPL check failure — listed for #PF; "All RMP violations … will set this bit" [§15.36.10 p.632] |
| 32 | — | 1 if NPF occurred while translating the guest's **final** physical address |
| 33 | — | 1 if NPF occurred while translating the **guest page tables** |
| 34 | ENC | (SNP) guest's effective C-bit was 1 |
| 35 | SIZEM | (SNP) size mismatch between PVALIDATE/RMPADJUST and RMP |
| 36 | VMPL | (SNP) VMPL permission check failure |
| 37 | SSS | 1 if the leaf nested PTE marked a supervisor shadow-stack page and SSSCheck is enabled (§15.25.6); with VmplSSS: VMPL permission-mask SSS value (§15.36.10) |
| 63 | Not Restartable | (Secure AVIC) NPF on the guest's own APIC backing page by AVIC hardware |

[§15.25.6 p.573; §15.36.10 p.632; §15.36.21.4 p.642]

* Decode assists: "In the case of a Nested Page Fault or intercepted #PF, guest instruction bytes at guest CS:RIP are stored into the 16-byte wide field Guest Instruction Bytes located at offset 0D0h" — up to 15 bytes, fewer only if fetching faults; "This field is filled in only during data page faults. Instruction-fetch page faults provide no additional information." [§15.8.4 p.533] (§15.25.6 says "See Section 15.10" — wrong cross-ref, D-05.) SEV-ES: never saved for NPF. [§15.35.4 p.619]
* nRIP = 0 (not an instruction intercept). [§15.7.1 p.530]
* If the NPF occurs during event delivery, EXITINTINFO holds the event. [§15.7.2 p.530]
* GMET violations are not flagged with a separate bit; software must infer from the error code and the page's effective NX/U/S; on some implementations (erratum) the guest CPL must be read from the VMCB. [§15.25.13 p.577 incl. footnote 1]
* SEV-ES: NPF is an AE only if there was no reserved-bit error (PFCODE[3]=0); reserved-bit NPFs are NAE → #VC (hypervisors mark MMIO with reserved bits). [§15.35.4 p.619]

## 7. Combining nested and guest attributes [APM2 §15.25.7 pp.573–574]

* Writable only if writable at both levels. gCR0.WP affects only guest-level interpretation; "setting gCR0.WP cannot make a page writable at any CPL in the guest, if the page is marked read-only in the nested page table. **The host hCR0.WP bit is ignored under nested paging.**"
* Executable only if executable at both levels. Guest EFER.NXE=0 → all pages executable at guest level; host EFER.NXE=0 → all nested mappings executable.
* Global: guest level only; nested G bit and hCR4.PGE irrelevant; global only within ASID.
* User: "A page is considered user in the guest only if it is marked as user at the guest level. **The page must be marked user in the nested page table to allow any guest access at all.**"

## 8. Memory types [APM2 §15.25.8 pp.574–575]

* NP disabled: "the processor behaves as though there is no gPAT register"; the host PAT determines types and "guest writes to the PAT MSR that aren't intercepted by the VMM will alter the host PAT MSR" — the hypervisor must context-switch PAT.
* NP enabled — inputs: PCD/PWT/PATi in nested and guest PTEs; PCD/PWT in nCR3 and gCR3; gPAT type; host PAT type; MTRRs (system-physical address only); gCR0.CD and hCR0.CD. No hardware guest MTRRs (emulate via nPT memory types).
* Combination: (1) guest PAT type ⊗ host PAT type → "combined PAT type" (Table 15-19); (2) combined ⊗ MTRR type (Table 15-20); (3) either gCR0.CD or hCR0.CD can disable caching.
* Coherency aids: VMRUN and #VMEXIT flush write combiners; new WC+ type (uncacheable, write-combining, snoops caches) used when combining incompatible types.

Table 15-19 (guest PAT row × host PAT column → combined) [p.575]:

| Guest \ Host | UC | UC- | WC | WP | WT | WB |
|---|---|---|---|---|---|---|
| UC | UC | UC | UC | UC | UC | UC |
| UC- | UC | UC- | WC | UC | UC | UC |
| WC | WC | WC | WC | WC+ | WC+ | WC+ |
| WP | UC | UC | UC | WP | UC | WP |
| WT | UC | UC | UC | UC | WT | WT |
| WB | UC | UC | WC | WP | WT | WB |

Table 15-20 (effective PAT row × MTRR column) [p.575]:

| PAT \ MTRR | UC | WC | WP | WT | WB |
|---|---|---|---|---|---|
| UC | UC | CD | CD | CD | CD |
| UC- | UC | WC | CD | CD | CD |
| WC | WC | WC | WC | WC | WC |
| WC+ | WC | WC | WC+ | WC+ | WC+ |
| WP | UC | CD | WP | CD | WP |
| WT | UC | CD | CD | WT | WT |
| WB | UC | WC | WP | WT | WB |

(Reconstruction note: in the local extraction the rightmost ("WB") column of both tables is shifted upward and interleaved with the rows. Reading those values top-to-bottom gives, for Table 15-19, UC, UC, WC+, WP, WT, WB and, for Table 15-20, CD, CD, WC, WC+, WP, WT, WB. These readings are consistent with the stated design rule that "When combining nested and guest memory types that are incompatible with respect to caching, the WC+ memory type is used instead of WC". Still, re-check the WB column against the PDF if exact values matter (README D-01).)

SNP-active guests force coherent types (UC→CD, WC→WC+). [§15.36.14 p.635]

## 9. Page size combinations [APM2 §15.25.9 p.576]

"When an address is mapped by guest and nested page table entries with different page sizes, the TLB entry that is created matches the size of the smaller page." Any guest size (4K/2M/4M/1G) may be combined with any nested size supported by the host mode.

## 10. Extensions

### 10.1 GMET [APM2 §15.25.13 pp.576–577]
* CPUID Fn8000_000A_EDX[17]; enable VMCB 090h bit 3 (ignored if unsupported).
* Changes nested U/S interpretation for execution: NX=1 → no execute at any level; NX=0,U/S=1 → user code executes, **supervisor (CPL0–2) execution → #VMEXIT(NPF)**; NX=0,U/S=0 → both execute (Table 15-21).

### 10.2 Supervisor Shadow Stack check (SSS) [APM2 §15.25.14 pp.577–578]
* CPUID Fn8000_000A_EDX[19]; enable VMCB 090h bit 4. Requires NP (else VMEXIT_INVALID); requires host PAE and EFER.NXE (else "silently ignored" — wording, A-07). Independent of whether the guest uses shadow stacks.
* SSS page = leaf nPTE NX=1 and U/S=0, and R/W=1 in all non-leaf nPTEs on the path. Leaf R/W should be 0 (not enforced); supervisor shadow-stack writes to SSS pages complete even with leaf R/W=0.
* Supervisor shadow-stack access to non-SSS page → NPF with SS bit; code fetch from SSS page → NPF (like any NX page).
* Mutually exclusive with SNP VmplSSS (both → VMEXIT_INVALID). [§15.36.7 p.629]

### 10.3 Read-Only Guest Page Tables (ROGPT) — see §4. [§15.25.5 p.572]

### 10.4 Page Modification Logging (PML) [APM2 §15.25.15 p.578]
* CPUID Fn8000_000A_ECX[PML] (bit 4); enabled when VMCB 090h bit 11 = 1 **and** NP enabled.
* When a guest write sets the Dirty bit of a nested PTE, the processor first checks PML index ∈ [0, 1FFh]; if so it allows the write, sets D, writes the 4 KB-aligned gPA to PML_BASE + index·8, then decrements the index. Out of range → write not performed, D not set, #VMEXIT(VMEXIT_PML_FULL, 407h), RIP not advanced (AE for SEV-ES/SNP).
* #VMEXIT writes the current index to PML_INDEX (1D0h); software writes 1FFh to empty.
* Guest page-table writes (A/D updates) are also logged: one guest access may log multiple gPAs.

### 10.5 SNP RMP checks — occur after page-table and nested-page-table checks, lower priority than existing paging checks. [§15.36.10 p.632]

## 11. Reserved bits and physical-address width

* 52 bits is the architectural maximum PA; "If a processor implementation supports fewer than the full 52-bit physical address, software must clear the unimplemented high-order translation-table base-address bits to 0." [§5.4.1 p.155]
* Reserved bits set in a nested PTE → NPF with RSV=1. [§15.25.6 p.573]
* nCR3 MBZ bits → VMEXIT_INVALID at VMRUN. [§15.25.4 p.571]
* With memory encryption enabled the PA width may be reduced (e.g. 48→43); the now-reserved bits are "treated the same as other page table reserved bits, and will generate a page fault if found to be non-zero". The guest-physical space is not reduced by that reduction (only by the C-bit, if it is an address bit). [§15.34.1 p.611; §15.34.6 p.613]

## 12. Nested paging + VMRUN/#VMEXIT/TLB interplay

* NPT modifications that reduce permissions/clear present/change translation require TLB_CONTROL 03h or 01h (or a new ASID) before re-entering the same ASID. [§15.16.1 p.550]
* Virtualized VMLOAD/VMSAVE translate rAX through the nPT; a fault → NPF. [§15.33.1 p.610]
* AVIC needs NP; the NPT entry for the APIC page supplies permissions but not the SPA. [§15.29.3 p.587]
