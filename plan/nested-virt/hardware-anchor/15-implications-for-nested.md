# 15 — Implications for a nested SVM implementation

Terminology: **L0** = this hypervisor (runs on hardware); **L1** = guest hypervisor; **L2** = L1's guest. **VMCB01** = L0's VMCB running L1; **VMCB12** = L1's VMCB (in L1 guest-physical memory) describing L2; **VMCB02** = L0's VMCB actually used by hardware to run L2. "Architectural" means what L1 is entitled to observe on real AMD hardware per APM Vol. 2.

Every item cites Vol2; items marked *(inference)* are logical consequences of cited facts rather than sentences in the manual; `[Vol3/not verified locally]` marks Vol3-only knowledge.

---

## (a) What L0 must emulate for L1's VMRUN

**A1. L1's VMRUN always traps to L0.** The VMRUN intercept must be set in every VMCB that hardware runs (else VMEXIT_INVALID), so VMCB01 always intercepts VMRUN; hardware checks #GP(CPL) before the intercept. [§15.5.1 p.526; Tbl.15-7 p.536] L0 must emulate VMRUN completely.

**A2. #UD for L1's virtual EFER.SVME=0 must be synthesized.** Hardware requires guest EFER.SVME=1 (C1), so L1 always runs with SVME=1 in VMCB01 and hardware never raises the SVME #UD for L1. L0 must keep a virtual EFER.SVME for L1 (intercept EFER reads/writes via MSRPM) and inject #UD on VMRUN/VMLOAD/VMSAVE/CLGI/INVLPGA/VMMCALL (and STGI/SKINIT per §15.4 rules) when L1's virtual SVME=0; also #UD if L1 is not in protected mode. [§15.5.1 p.522, p.525; §15.4 p.521; §3.1.7 p.58] *(inference for the mechanism)*

**A3. Operand.** rAX (width = L1's effective address size: EAX in 32-bit mode) holds the L1-physical address of VMCB12; the VMCB is a 4 KB-aligned page. L0 translates it through its own NPT for L1. `[Vol3/not verified locally]` #GP(0) if not 4 KB aligned or ≥ L1's maximum physical address. [§15.5 p.522; §15.5.1 p.522] With NestedVirtVmcbAddrChk the real processor favors the intercept over the #GP for illegal ranges `[Vol3/not verified locally]`.

**A4. VM_HSAVE_PA.** L1 programs its own VM_HSAVE_PA (C001_0117h, inside MSRPM range 3, so interceptable). L0 must emulate WRMSR checks: #GP if bits 11:0 ≠ 0 or address ≥ max supported PA (use L1's advertised PA width). [§15.30.4 p.607] A value of 0 makes VMRUN #GP(0) on SNP systems; generality ambiguous (A-01). [§15.36.12 p.634]

**A5. Host-save semantics — L0 has full freedom of format and location.** VMRUN saves "at least" CS.SEL, NEXT_RIP, RFLAGS, RAX, SS.SEL, RSP, CR0, CR3, CR4, EFER, IDTR, GDTR, ES.SEL, DS.SEL; not LDTR. Implementations may store "part or none" of this in the VM_HSAVE_PA page, may keep it on chip, may include hidden segment state, and software "must not rely on the format or contents … nor attempt to change host state by modifying the contents of the host save area". [§15.5.1 p.523] ⇒ L0 may keep L1's host state in L0-private storage and need not write L1's hsave page at all; L1 cannot legitimately detect or depend on either. If L1's VMCB12 enables LBR virtualization (and L0 offers it), L1's five host LBR MSRs (+DebugExtnCtl) are also part of saved host state. [§15.23.1 p.561]

**A6. NEXT_RIP.** The saved host RIP is the instruction after VMRUN [§15.5.1 p.523]. L0 obtains it from VMCB01.nRIP on the VMRUN exit (NRIPS) or by decoding. [§15.7.1 p.530]

**A7. Control fields read from VMCB12 at VMRUN.** Intercept vectors, TSC_OFFSET, V_INTR_PRIO/VECTOR/IGN_TPR, V_INTR_MASKING, ASID, TLB_CONTROL, V_TPR, V_IRQ, IOPM/MSRPM bases, PAUSE count/threshold, EVENTINJ, NP_ENABLE/N_CR3, plus enabled-feature fields (VGIF, vNMI, LBR, …). Most are "not written back … since they cannot change during guest execution". [§15.5.1 p.524] ⇒ L0 may snapshot VMCB12 control fields at VMRUN; L1 writes to VMCB12 while L2 runs need not be observed. (Vol2 is silent on concurrent modification — A-23.)

**A8. Guest state loaded from VMCB12.** CS, RIP, RFLAGS, RAX, SS, RSP, CR0, CR2, CR3, CR4, EFER, INTERRUPT_SHADOW, IDTR, GDTR, ES, DS (with hidden state), DR6, DR7, V_TPR, V_IRQ, CPL; +G_PAT with NP; +CET state; +LBR/SPEC_CTRL/PMC/IBS when enabled. [§15.5.1 p.523–524; §15.25.4 p.571] Also: CPL forced 0 in real mode and 3 in v86 mode; segment bases, SSP, ISST_ADDR canonicalized (not rejected); only certain attribute bits are observed per register. [§15.5.1 pp.524–526] L0 builds VMCB02 from these; FS/GS/TR/LDTR/syscall MSRs come from L1's *live* register state (L1 used VMLOAD), not VMCB12. [§15.5.2 p.527]

**A9. Every consistency check, applied to VMCB12 values against L1's virtual feature set.** C1–C21 (§15.5.1) and each feature-conditional check whose feature L0 exposes (C22–C39) — see 04-vmrun.md §3. MBZ bits of CR3/CR4/EFER and "maximum supported physical address" (IOPM/MSRPM range, nCR3, AVIC pointers) must be evaluated against the CPUID/feature view L0 gives L1 *(inference)*. The VMRUN-intercept-clear (C13) and ASID=0 (C16) checks apply to VMCB12 even though L0 never uses L1's intercept/ASID values directly in hardware. [§15.5.1 p.526]

**A10. Check-failure result.** Emulate "#VMEXIT with error code VMEXIT_INVALID": no L2 instruction runs, L1 resumes after VMRUN with host state restored and GIF=0, EXITCODE=−1. [§15.5.1 pp.524–525; §15.6 p.528; §15.20 p.552] Whether guest-state fields of VMCB12 are rewritten is unspecified (A-03) — safest is to write only EXITCODE (EXITINFO1/2 are undefined).

**A11. Clean bits of VMCB12 are hints L0 may ignore.** "any given processor implementation may ignore bits that are set to 1"; consistency checks use "the final merged hardware state". [§15.15.1 p.547; §15.5.1 p.526] ⇒ L0 may treat VMCB12's clean field as 0 always. If L0 caches VMCB12 state, key it by VMCB12 guest-physical address **and** L1 vCPU, and honor L1's obligation to clear bits on first run, vCPU (core) migration, and VMCB relocation. [§15.15 p.547; §15.15.2 p.547]

**A12. TLB_CONTROL of VMCB12 is a command L0 must execute in L2's (virtual) ASID space** — see (d). It is "read but not changed" by VMRUN. [§15.16.1 p.550]

**A13. Event injection (VMCB12.EVENTINJ).** Validate (reserved TYPE, TYPE=3 with non-exception vector incl. 2, event impossible in L2's mode → VMEXIT_INVALID) [§15.20 pp.552–553]; then deliver to L2 "unconditionally before executing the first guest instruction", not subject to L1's intercepts, but secondary exceptions during delivery are subject to intercepts (L1's and L0's). [§15.20 p.552] Software-interrupt (type 4) injection consumes VMCB12.nRIP — L0 must propagate it to VMCB02. [§15.20 p.552] *(inference that nRIP is consumed)*

**A14. GIF.** After VMRUN completes, L1's (virtual) GIF=1 while L2 runs; L1 is expected (not required) to have executed CLGI first. [§15.5.1 p.524]

**A15. V_INTR_MASKING capture.** If VMCB12.V_INTR_MASKING=1, "The host EFLAGS.IF at the time of the VMRUN is saved and controls physical interrupts while the guest is running" — L0 must record L1's RFLAGS.IF at VMRUN and use it to gate L1-level ("physical" from L1's view) interrupts while L2 runs. [§15.21.1 p.554]

**A16. Nested paging mode capture.** If VMCB12.NP_ENABLE=1, L1's NPT format is fixed by L1's paging mode (CR0.PG, CR4.PAE/PSE/LA57, EFER.LMA/NXE) at the time of this VMRUN; L1's CR0.PG must be 1 (else VMEXIT_INVALID); nCR3 MBZ and G_PAT validity are checked. [§15.25.3–15.25.4 p.571; §15.25.7 p.574]

**A17. PAE L2 without NP.** If L2's loaded state is PAE paging and VMCB12.NP_ENABLE=0, VMRUN reads L2's four PDPEs (through L1's CR3 value as an L1-physical address) and reserved bits → #VMEXIT. [§15.5.1 p.524] (Conflicts with §5.5.3's on-demand statement — A-06.)

**A18. Legal oddities L0 must accept.** CR0.PE=0 with PG=1 (paged real mode) [§15.5.1 p.526; §15.19 p.552]; RIP outside CS limit / non-canonical (→ #GP in L2 at first fetch) [§15.5.1 p.524]; non-canonical segment bases (canonicalized) [p.526]; attribute bits not observed by hardware [p.525].

**A19. Debug flags across the emulated VMRUN.** If L1's RFLAGS.TF=1 at VMRUN, L1 gets a #DB trap after the VMRUN "completes on the host side (i.e., after the #VMEXIT from the guest)"; L1's RF suppresses an instruction breakpoint on VMRUN and is cleared on completion. L2's RF=1 from VMCB12 suppresses an instruction breakpoint on L2's first instruction; L2's TF traps after the first L2 instruction. [§15.5.1 pp.526–527]

**A20. VMRUN in (L1's virtual) SMM is undefined** — L0 may reject. [§15.5 p.522]

---

## (b) What L0 must emulate for #VMEXIT to L1

**B1. Guest-state writeback to VMCB12**: exactly the VMRUN-loaded subset (ES, CS, SS, DS, GDTR, IDTR, CPL, EFER, CR0, CR2, CR3, CR4, DR6, DR7, RFLAGS, RIP, RSP, RAX), plus V_TPR, V_IRQ, INTERRUPT_SHADOW; plus, when the feature is enabled in VMCB12 and offered: VGIF, V_NMI, V_NMI_MASK, G_PAT (A-11), LBR fields, SPEC_CTRL, PMC/IBS fields, Bus Lock counter, PML_INDEX. [§15.6 p.528; §15.33.2 p.610; §15.21.10 p.558; §15.23.1 p.561; §15.37.1 p.646; §15.14.5 p.546; §15.25.15 p.578] Values come from VMCB02 (hardware already canonicalized them).

**B2. Exit information**: EXITCODE; EXITINFO1/2 where defined (undefined otherwise); EXITINTINFO (event in delivery, else V=0); nRIP (next RIP for instruction/MSR/IOIO/#BP/#OF/#BR exits, **0 otherwise**) if NRIPS offered; decode-assist bytes on #PF/NPF (count byte **cleared** on all other exits) if DecodeAssists offered. [§15.6 p.528; §15.7.1–15.7.2 pp.529–531; §15.8.4 p.533]

**B3. Fields NOT to write back**: TLB_CONTROL ("does not change"), PauseFilterCount ("not written"), N_CR3 ("not saved back"), intercept vectors and other control bits. [§15.16.1 p.550; Tbl.15-7 p.536; §15.25.4 p.571; §15.5.1 p.524]

**B4. L1 host-state reload**: from L0's saved copy (A5): CS/SS/DS/ES (selectors; hidden state may be restored or re-read from L1's GDT — both are architecturally permitted), GDTR, IDTR, CR0 (PE forced 1), CR3, CR4, EFER, RFLAGS (VM forced 0), RSP, RAX (the VMCB12 address L1 passed), RIP = NEXT_RIP; CPL=0; DR7 with all breakpoints disabled; if L1 host is PAE, reload PDPEs; failures → L1 **shutdown**. [§15.6 p.528]

**B5. GIF=0 for L1**; L1-level intercept state cleared, V_IRQ/V_INTR_MASKING/TSC_OFFSET of the L2 context no longer in effect; L1 resumes under VMCB01 (ASID "0" from L1's view). [§15.6 p.528]

**B6. Registers NOT switched must show L2's values to L1** *(inference from the minimal save lists)*: GPRs other than RAX/RSP; FS, GS, TR, LDTR ("Immediately after #VMEXIT, the processor still contains the guest value for LDTR"), KernelGsBase, STAR/LSTAR/CSTAR/SFMASK, SYSENTER_* (until L1's VMSAVE); x87/SSE/AVX, XCR0, DR0–DR3; CR2 and DR6 (not in the host-save list; A-12); PAT when VMCB12.NP=0 (L2's non-intercepted PAT writes change L1's PAT). [§15.5.1 p.523; §15.5.2 p.527; §15.6 p.528; §15.25.8 p.574] L0 must therefore migrate these from the L2 hardware context into L1's context on emulated exit.

**B7. EXITINTINFO fidelity.** When an L2 exit is reflected, VMCB12.EXITINTINFO must equal what hardware reported in VMCB02 for the L2 event in delivery. [§15.7.2 p.530] If L0 had an L2 event pending (re-injection from an earlier L0-handled exit, or an injection L1 requested that has not yet been delivered because L0 decides to exit to L1 first), L0 must surface it in VMCB12.EXITINTINFO rather than lose it — hardware semantics are that an event in delivery is recorded there, and EVENTINJ events are "recorded in EXITINTINFO". [§15.20 p.552] Exact ordering between a pending EVENTINJ and a simultaneous interrupt exit is unspecified (A-19).

**B8. Exception-intercept reflection details**: EXITINFO1 = error code for #NP/#SS/#GP/#AC/#SX/#CP (and #PF with EXITINFO2 = fault address; CR2 **not** written); #DB: DR6/DR7 already updated; #MF/#XF: status already written; #DF rIP undefined; INT3/INTO/BOUND: RIP = the instruction, nRIP = next. [§15.12 pp.540–543]

**B9. Shutdown in L2 with VMCB12 SHUTDOWN intercept**: reflect #VMEXIT(7Fh); VMCB12 control area valid except 60h, 61h, 68h; save area undefined (L0 may leave it). [§15.14.3 p.546]

**B10. VMEXIT_INVALID for VMCB02 caused by L0's own merge bug must not be forwarded as if L1 erred** *(design inference)*: hardware VMEXIT_INVALID on VMCB02 means L0 built an illegal state; only failures of the architectural checks on VMCB12 values should become L1-visible VMEXIT_INVALID.

---

## (c) Unavoidable exits while running L2, and features that avoid exits

**C1. All L2 exits go to L0 first.** Hardware only knows VMCB02; there is no reflect-to-L1 hardware path. L0 decides per exit whether L1's VMCB12 intercept applies. [§15.6 p.528] ⇒ VMCB02 intercepts ⊇ (VMCB12 intercepts ∪ L0's own needs), bitwise OR; MSRPM02 = MSRPM01-needs OR MSRPM12; IOPM02 = IOPM01-needs OR IOPM12 *(design inference from bitmap semantics [§15.10.1 p.537; §15.11 p.539])*.

**C2. MSRs outside the three MSRPM ranges are always intercepted with MSR_PROT** — L0 sees them; forward to L1 only if VMCB12.MSR_PROT=1 (for L1 they are then intercepted by definition); if VMCB12.MSR_PROT=0, L1 expects **no** MSR exits, so L0 must emulate the access against L1's MSR state as if L2 had executed it directly. [§15.11 p.539]

**C3. IOPM covers 64K+3 bits; multi-byte accesses check every byte's bit.** L0 must evaluate L1's IOPM over all bytes of the access (including bits 65536–65538). [§15.10.1–15.10.2 pp.537–538]

**C4. Mandatory L0 exits**: L1 VMRUN (always); L1 VMLOAD/VMSAVE unless VMSAVE/VMLOAD virtualization (needs NP for L1, L0 in 64-bit mode, SEV off) [§15.33.1 p.610]; L1 STGI/CLGI unless VGIF [§15.33.2 p.610]; L1 INVLPGA (hardware ASIDs are L0's) *(inference)*; L1/L2 SKINIT *(inference)*; VMMCALL whenever L0 or L1 wants it (else #UD) [§15.18 p.552]; NMI intercept whenever vNMI is used [§15.21.10 p.557]; SHUTDOWN (see H14).

**C5. Physical events.** L0 must keep INTR, NMI (and normally SMI, INIT) intercepted in VMCB02 for its own host duties; they arrive as L0 exits and remain pending until L0 sets GIF. [§15.13 p.543; Tbl.15-12/13 p.557] Use V_INTR_MASKING=1 in VMCB02 so L2's IF cannot block host interrupts. [§15.21.1 p.554]

**C6. Exit-avoiding features** (details in 14 file): VMSAVE/VMLOAD virtualization and VGIF for L1's own instructions; V_IRQ/V_INTR_MASKING and vNMI for L1-level event injection; AVIC for L1's APIC; clean bits for VMCB01/VMCB02 VMRUN cost; decode assists and NRIPS for emulation; FlushByAsid for precise flush emulation; pause filter; TSC ratio. [§15.33 p.610; §15.21 pp.553–558; §15.29; §15.15; §15.8; §15.7.1; §15.16.1; §15.14.4; §15.30.5]

**C7. Clean bits on VMCB02.** L0 must clear the relevant VMCB02 clean bits whenever it rewrites fields from VMCB12 (every emulated VMRUN potentially), and clear all bits if VMCB02 is reused for a different L1 vCPU/VMCB12, run on another core, or moved. Hardware keys its cache by VMCB PA, so a single VMCB02 alternating between different VMCB12s must have its clean field zeroed on each switch. [§15.15–15.15.3 pp.547–549]

**C8. INTR intercept semantic for L1.** A pending L1-level interrupt while L2 runs must produce #VMEXIT(INTR) to L1 iff VMCB12 intercepts INTR and the interrupt is recognizable under L1's rules: masking by L1's saved IF if VMCB12.V_INTR_MASKING=1, by L2's IF if 0, plus L1's virtual GIF (=1 while L2 runs) and L1's TPR. If VMCB12 does not intercept INTR, the interrupt is delivered **into L2's IDT** ("Physical interrupts take priority over virtual interrupts, whether they are taken directly or through a #VMEXIT"). [§15.21.1 p.554; §15.21.4 p.555; §15.13 p.543] Whether a masked interrupt triggers the intercept is unspecified (A-16).

---

## (d) TLB / ASID constraints

**D1. ASIDs are a per-processor hardware tag; L1's ASIDs are just numbers in VMCB12.** "the same ASID may or may not be associated with the same address space across all processors"; ASID 0 = host; number of ASIDs = CPUID Fn8000_000A_EBX (L0 chooses what to report to L1). [§15.25.1 p.570; §15.5.1 p.525] L0 must map (L1 VM, L1 vCPU, L1-ASID [, L1's nCR3/CR3 context]) → physical ASID(s) or flush on change.

**D2. L1's TLB_CONTROL semantics must be emulated** on whatever physical ASID backs L2: 00h none; 01h "flush entire TLB (all entries, all ASIDs)" — from L1's view this includes L1's own (host) translations and all its guests' translations, so L0 must flush L1's physical ASID(s) and every physical ASID backing any of that L1's L2 contexts; 03h flush all entries of L2's ASID; 07h non-global entries only; other encodings reserved (A-26). 03h/07h only if L0 advertises FlushByAsid. [§15.16.1 Tbl.15-9 p.550]

**D3. INVLPGA by L1** (rAX = L2 virtual address, ECX = L1-ASID): L0 must translate L1's ASID to the physical ASID(s) and invalidate (INVLPGA on the physical ASID, or a full ASID flush). ECX=0 means L1's own host translations. INVLPGA "does not provide a means to invalidate a nested translation by guest physical address". [§15.16.2 p.551]

**D4. World-switch writes don't flush.** VMRUN/#VMEXIT load CR0/CR3/CR4/EFER without flushing; L1 is responsible for flushing when it changes L2's paging mode in VMCB12 (CR0.PG/WP/CD/NW, CR3, CR4.PGE/PAE/PSE, EFER.NXE/LMA/LME). L0 may flush more (conservative) but must not rely on L1 doing so for L0's own shadow structures. [§15.16 pp.549–550]

**D5. NPT changes need a flush or new ASID before re-entering the same ASID** when permissions decrease, present bits clear, or translations change; upgrades need no invalidation (hardware re-walks on fault). [§15.16.1 p.550; §5.5.3 p.161] ⇒ L0's shadow of L1's NPT (see E1) must treat L1's TLB_CONTROL/ASID changes as sync points and must also tolerate L1 *not* flushing after upgrades (resolve by re-walking L1's NPT on a spurious NPF).

**D6. Hardware TLB entries for L2 are tagged with VMCB02's physical ASID and cache combined L2-linear → host-physical translations** (through the shadow/merged NPT). Any change to L0's own NPT for L1 that affects L1-physical pages backing L2 memory must flush every physical ASID used for that L1's L2s. [§15.25.1 p.569; §15.16 p.549]

**D7. Global pages are global only within an ASID**; MOV CR3 and CR4.PGE/PAE/PSE/CR0.PG changes by L2 flush only the current ASID; SMI, RSM, MTRR/IORR changes flush all ASIDs. [§15.16 p.549; §15.16.1 p.550]

**D8. INVLPGB/TLBSYNC.** With TlbiCtl (EDX[24]) L0 can make them #UD in L2 (090h b7=0) or intercept them (A0h/A1h/A4h); without TlbiCtl they are always enabled in guests if supported by the processor — then L0 must intercept (the broadcast semantics in L2 cannot be allowed to reach hardware with L2-controlled operands) or hide INVLPGB support. [App.B pp.765, 767] The ASID scoping of guest INVLPGB is Vol3-only (A-32).

**D9. AVIC and ASIDs.** In xAVIC mode, running a different vCPU of the same VM on a core requires TLB_CONTROL=3h regardless of ASID. [§15.29.4.3 p.593]

**D10. VMCB caching is keyed by VMCB PA, not ASID** — don't use ASID identity to reason about clean-bit validity. [§15.15 p.547]

---

## (e) Nested paging composition constraints

**E1. Hardware composes only two stages.** For L2 with VMCB12.NP=1, hardware can only walk L2's gPT (gCR3) and one NPT. L0 must supply a merged NPT (L2-gPA → host PA) = L1-NPT (L2-gPA → L1-gPA) ∘ L0-NPT (L1-gPA → hPA), or fall back to other schemes. [§15.25.1 pp.568–570] *(design consequence)*

**E2. L1's NPT format is defined by L1's paging mode at L1's VMRUN** ("same paging mode as the VMM used when it executed the most recent VMRUN"; host paging bits stay as they were), and L1 must have paging enabled. So L0 must parse L1's NPT as legacy 2-level (4K/4M with PSE), PAE 3-level (4K/2M), 4-level or 5-level (4K/2M/1G) according to L1's CR0/CR4/EFER captured at VMRUN; L1's EFER.NXE decides whether NX in L1's NPT is honored; L1's CR0.WP is ignored at nested level. [§15.25.3–15.25.4 p.571; §15.25.7 pp.573–574; §5.1.1 Tbl.5-1 p.130]

**E3. Page-size combination.** The TLB entry size is the smaller of guest and nested page sizes; L0 may therefore map any merged entry at min(L1-NPT size, L0-NPT size) without architectural difference. [§15.25.9 p.576]

**E4. Access semantics to emulate for L1's NPT**: L2 guest-page-table walks are user **writes** at the nested level (unless L1 enabled ROGPT and L0 offers it), so L1's NPT must grant user+write for those pages or an NPF is due to L1; A and D bits are always set in L1's NPT entries touched for guest-PT walks; final accesses are user accesses of the actual type (read/write/execute). L0 must set the corresponding A/D bits in L1's NPT in memory when building/using merged entries. [§15.25.5 p.572; §15.25.6 p.572]

**E5. NPF classification to L1.** When an L2 access faults in the merged NPT because of **L1's** NPT, L0 synthesizes #VMEXIT(NPF) to L1 with EXITINFO2 = L2-gPA and EXITINFO1 bits P/RW/US/RSV/ID/SS computed against L1's NPT entries, and **bit 32** (final gPA translation) vs **bit 33** (translation of L2's page tables) according to the walk phase; faults due to **L0's** NPT are handled by L0. The hardware NPF on VMCB02 already reports bit 32/33 for the phase; EXITINFO2 is the L2-gPA in both cases. [§15.25.6 pp.572–573]

**E6. Fault ordering must be preserved** (walk-entry NPF → guest #PF for not-present/reserved → guest permission #PF → final NPF), so an L2 #PF must not be raised before an L1-NPT fault on an earlier walk step, and vice versa. [§15.25.6 p.572]

**E7. Memory types.** Hardware combines exactly two PAT levels (gPAT with host PAT, Table 15-19) plus MTRRs (Table 15-20) and CR0.CD of both levels. For L2 with VMCB12.NP=1 the architectural result L1 expects combines L2's gPAT (VMCB12.G_PAT) with L1's NPT PAT/PCD/PWT indexed through **L1's** PAT MSR, and then L1-level results with L0's; L0 must fold L1's nested memory type into the merged NPT entries (via L0's host PAT) — exact emulation is not always possible. [§15.25.8 pp.574–575] *(inference)*

**E8. VMCB12.NP=0 (L1 shadows L2 itself).** VMCB12.CR3 is an L1-physical address of L1's shadow tables; L0 runs L2 with hardware NP using L0's NPT for L1 (L1-gPA → hPA). Architecturally "the processor behaves as though there is no gPAT register" and L2's non-intercepted PAT writes "alter the host PAT MSR" — i.e. L1's PAT. So L0 must use L1's current PAT as VMCB02.G_PAT and propagate L2 PAT writes (VMCB02.G_PAT after exit) back into L1's PAT. [§15.25.8 p.574] *(inference for mechanism)* Paged real mode (PE=0, PG=1) is legal here. [§15.19 p.552]

**E9. nCR3 / G_PAT / RSV checks relative to L1's PA width**: nCR3 MBZ bits and NPT reserved bits (→ RSV=1 in NPF) depend on the physical-address width L0 advertises to L1; memory encryption can reduce PA width and reserve bits. [§15.25.4 p.571; §15.25.6 p.573; §5.4.1 p.155; §15.34.1 p.611]

**E10. Guest paging disabled**: L2 gPA = L2 linear, still translated through L1's NPT (merged). [§15.25.5 p.572] A20 masking is never applied to guest-physical addresses. [§15.25.11 p.576] Legacy-PAE L2 under NP: PDPEs are loaded on demand (reserved bits → #PF at use). [§15.25.10 p.576]

**E11. Optional NPT extensions offered to L1 (GMET, SSS, ROGPT, PML) each need emulation in the merged NPT**: GMET (supervisor fetch from U/S=1 page → NPF, no distinct EXITINFO bit), SSS (NX=1,U/S=0 leaf; SS-bit NPF; bit 37), ROGPT (write-only-when-A/D), PML (log L2-gPAs to L1's PML buffer, PML_FULL 407h, index writeback). Not advertising them is always architecturally valid. [§15.25.5, 13–15 pp.572–578]

**E12. Features that need NP in VMCB01**: VMSAVE/VMLOAD virtualization and AVIC for L1. [§15.33.1 p.610; §15.29.4.1 p.592]

---

## (f) Event delivery constraints

**F1. EXITINTINFO ↔ EVENTINJ round-trip is software's job.** Hardware records the event being delivered at any intercept; the VMM must re-inject (EVENTINJ) or combine and reflect. For L2 exits L0 handles itself, L0 re-injects into L2 via VMCB02.EVENTINJ; for reflected exits L1 does it. External interrupts in EXITINTINFO are already acknowledged and would be lost otherwise. [§15.7.1–15.7.2 pp.529–531]

**F2. Injection is unconditional.** EVENTINJ bypasses IF, TPR, interrupt shadow and VGIF. When L0 injects L1-level interrupts directly into L2 (C8), it must first check L2's interruptibility per L1's rules, or use V_IRQ/VINTR windows. [§15.20 p.552; §15.21.4 p.555]

**F3. One V_IRQ slot per VMCB.** VMCB12's V_IRQ/V_INTR_* (L1 injecting into L2) must be carried into VMCB02; L0 cannot simultaneously use VMCB02.V_IRQ for its own purposes without multiplexing. After exit, VMCB02.V_IRQ/V_TPR must be written back into VMCB12 only if they reflect L1's request, not an L0-internal window request. [§15.21.4 p.555; §15.6 p.528] *(inference)*

**F4. V_IRQ is cleared after the VINTR-intercept check and before IDT access.** A fault during vINTR delivery shows V_IRQ=0 with EXITINTINFO=INTR/vector; a VINTR intercept leaves V_IRQ=1. [§15.21.4 p.555; §15.13.5 p.545]

**F5. CR8/TPR.** VMCB02 should use V_INTR_MASKING=1 (host protection); if VMCB12.V_INTR_MASKING=0, L2's CR8 writes must also update L1's TPR (L1's APIC TPR as virtualized by L0) and L2's CR8 reads must return L1's APIC TPR — requires CR8 intercepts or post-exit sync. If VMCB12.V_INTR_MASKING=1, L2's CR8 is V_TPR only. With AVIC enabled in VMCB12 (if offered), CR8 always maps to V_TPR. [§15.21.2 p.554; §15.29.4.1 p.592]

**F6. Interrupt shadow**: VMCB12.INTERRUPT_SHADOW → VMCB02 → back; virtual INTR and vNMI are not taken in a shadow; not covered by clean bits. [§15.21.5 p.556; §15.15.3 p.549]

**F7. NMI.** Without vNMI, "An injected NMI does not block delivery of further NMIs" — L1 (and L0) must track NMI blocking in software and use the IRET intercept, which fires **before** IRET executes. With vNMI offered to L1: VMCB12.V_NMI_ENABLE requires the NMI intercept (else VMEXIT_INVALID); V_NMI/V_NMI_MASK load/writeback; injected NMI sets V_NMI_MASK; exit during vNMI delivery saves V_NMI_MASK=0 with EXITINTINFO. [§15.20 p.552; Tbl.15-7 p.535; §15.21.10 pp.557–558] Physical/L1-level NMI-blocking state across emulated world switches is not specified by Vol2 (A-17).

**F8. L1 GIF=0 window (between emulated #VMEXIT and L1's STGI).** L0 must hold pending for L1: INTR/vINTR, NMI, external SMI, INIT; discard DR-breakpoint #DB and internal SMI; hold #MC if possible. [Tbl.15-10 p.551] With VGIF in VMCB01, hardware only masks *virtual* interrupts (V_IRQ, V_NMI) by L1's GIF; L0 must still gate NMI/SMI/INIT delivery to L1 on VMCB01.V_GIF and cannot get the breakpoint-discard behavior from hardware. To learn when L1 sets GIF, intercept STGI (precedence over VGIF) or use V_IRQ+VINTR (fires only when V_GIF=1 and IF=1). [§15.33.2 p.610; §15.21.4 p.555; §15.13.5 p.545]

**F9. INIT for L1 while L2 runs**: if VMCB12 intercepts INIT → #VMEXIT(INIT) to L1 with INIT still pending (taken when L1 sets GIF); else INIT applies to L1 (or is redirected to #SX per L1's virtual VM_CR.R_INIT). L0 must emulate VM_CR for L1. [Tbl.15-12 p.557; §15.21.8 p.556; §15.30.1 p.605]

**F10. SMI**: L0 normally never exposes SMIs to L1; if it did, Table 15-14 semantics (internal SMI lost with GIF=0; pending otherwise) apply. [Tbl.15-14 p.559]

**F11. Software-interrupt / INT3 / INTO injection**: types and nRIP handling as in A13; ICEBP cannot be injected (must be emulated); INT1/INT3/INTO appear as TYPE=3 in EXITINTINFO, INTn as TYPE=4. [§15.20 pp.552–553; §15.7.2 p.531]

**F12. Combining exceptions when reflecting**: intercept checks happen before combining into #DF; #DF/shutdown intercepts are checked after combining; when L0 reflects an exception to L2 (not intercepted by L1) that occurred during delivery of another event, it must combine per x86 rules (possibly #DF or shutdown → SHUTDOWN handling). [§15.12 p.540; §15.7.3 p.531; §8.2.9 Tbl.8-3 p.253]

---

## (g) Architecturally undefined / implementation-specific behavior L1 might (wrongly) depend on

| # | Item | Citation |
|---|---|---|
| G1 | Host save area format and contents; whether the VM_HSAVE_PA page is written at all | [§15.5.1 p.523] |
| G2 | Clean bits set to 1 may be ignored; SEV-ES ignores bits 10:5 | [§15.15.1 p.547; §15.35.8 p.622] |
| G3 | EXITINFO1/2 undefined where not indicated; nRIP 0 for other exits | [§15.6 p.528; §15.7.1 p.530] |
| G4 | Instruction bytes beyond the count byte may be stale on non-#PF/NPF exits | [§15.8.4 p.533] |
| G5 | #DF intercept: saved rIP undefined | [§15.12.9 p.541] |
| G6 | SHUTDOWN intercept: save area undefined, bytes 60h/61h/68h invalid | [§15.14.3 p.546] |
| G7 | Exception-intercept bits for vectors 2 and 9: undefined effect | [§15.12.3, §15.12.10 p.541] |
| G8 | VMRUN in SMM: undefined | [§15.5 p.522] |
| G9 | Turning off EFER.SVME while a guest is running: undefined | [§3.1.7 p.58] |
| G10 | Paged real mode without #PF intercept: undefined | [§15.19 p.552] |
| G11 | Whether host segment descriptors are re-read from the GDT on #VMEXIT | [§15.6 p.528] |
| G12 | #MC while GIF=0: held pending if possible, else shutdown | [Tbl.15-10 p.551] |
| G13 | Guest #MC with guest CR4.MCE=0 may cause shutdown (processor-dependent) | [§15.12.18 p.542] |
| G14 | Pause-filter internal count reloads on "certain events, including SMI" | [Tbl.15-7 p.536] |
| G15 | Max ASID; number of cached VMCBs | [§15.5.1 p.525; §15.15.2 p.548] |
| G16 | STGI with a pending I/O-instruction SMI: undefined | [§15.22.3 p.559] |
| G17 | Failure to clear clean bits after first-run / migration / relocation: undefined | [§15.15.2 p.548] |
| G18 | Modifying an active VMCB/IOPM/MSRPM concurrently with guest execution: not specified (A-23) | — |
| G19 | GMET erratum: CPL may need to be read from VMCB | [§15.25.13 p.577 fn.1] |
| G20 | AVIC doorbell mechanism implementation-specific | [§15.29.8.2 p.601] |
| G21 | Whether EVENTINJ.V is cleared by hardware (A-04); VMCB12 contents after VMEXIT_INVALID (A-03) | — |

---

## (h) Gotchas nested implementations commonly get wrong

1. **VMRUN with L1's virtual EFER.SVME=0 must #UD** (hardware sees SVME=1 and just exits). Also VMLOAD/VMSAVE/CLGI/INVLPGA/VMMCALL/(STGI, SKINIT per CPUID). [§15.4 p.521; §15.5.1 p.525]
2. **VMCB12 guest EFER.SVME=0 → VMEXIT_INVALID**, not #UD — every L2 must run with SVME=1 in VMCB12. [§15.5.1 p.525]
3. **VMCB12 with VMRUN intercept clear → VMEXIT_INVALID**, even though L2's VMRUN would be handled by L0 anyway. [§15.5.1 p.526]
4. **VMCB12 ASID 0 → VMEXIT_INVALID**, even though L0 remaps ASIDs. [§15.5.1 p.526]
5. **Clean bits**: honoring L1's clean bits naively can use stale cached state if L1 forgot to clear them on vCPU migration / VMCB move; ignoring them is always legal. L0's own VMCB02 clean bits must be cleared for every field L0 rewrites. [§15.15.1–15.15.3 pp.547–549]
6. **TLB_CONTROL=01h from L1 must flush L1's own translations too**, not only L2's; 03h/07h need FlushByAsid semantics even if hardware lacks it (L0 can reallocate ASIDs). [§15.16.1 p.550]
7. **VMEXIT_INVALID must not run L2 and must leave L1 in post-#VMEXIT state (GIF=0, host state restored)**; don't write back half-merged guest state (A-03). [§15.5.1 pp.524–525; §15.6 p.528]
8. **CR8 ↔ V_TPR sync** across the V_INTR_MASKING=0/1 cases (F5), including VMCB02 using V_INTR_MASKING=1 while VMCB12 uses 0. [§15.21.2 p.554]
9. **Interrupt window with V_INTR_MASKING**: L1-level interrupt deliverability depends on L1's IF *at VMRUN* when VMCB12.V_INTR_MASKING=1, on L2's IF when 0; also on whether VMCB12 intercepts INTR (exit to L1) or not (deliver into L2). [§15.21.1 p.554; §15.21.4 p.555]
10. **NMI window**: IRET intercept is fault-like (before IRET executes) — the guest is still NMI-blocked at that exit; wait until the IRET retires (e.g. single-step or next exit) before injecting. Injected NMIs don't block further NMIs without vNMI. [Tbl.15-7 p.535; §15.20 p.552]
11. **IRET intercept semantics under vNMI**: V_NMI_MASK clears only on *successful* IRET completion or an exit during vNMI delivery. [§15.21.10 p.558]
12. **#DB / RF**: guest RF from VMCB12 applies to L2's first instruction; L1's TF produces a #DB *after* the emulated #VMEXIT; trap-type #DB intercepts save post-instruction state and updated DR6/DR7; fault-type save the faulting RIP; ICEBP is not a #DB intercept and can't be injected with EVENTINJ. [§15.5.1 pp.526–527; §15.12.2 pp.540–541; §15.20 p.553]
13. **INVLPGA**: operand address size, ECX ASID → physical ASID translation; ECX=0 = L1 host. [§15.16.2 p.551]
14. **Triple fault / shutdown in L2**: if VMCB12 intercepts SHUTDOWN → reflect 7Fh (save area undefined); if not, the architectural result is a shutdown of L1's (virtual) processor — L0 must treat it as an L1 shutdown, not reset L2 (non-intercepted case not stated by Vol2, A-18). Also L1 host-state reload failures → L1 shutdown. [§15.14.3 p.546; §15.6 p.528]
15. **CR2 / DR6 / LDTR / FS / GS / TR / syscall MSRs / GPRs after #VMEXIT hold L2 values**; L0 must not "helpfully" restore L1's. [§15.5.1 p.523; §15.6 p.528] (A-12 for CR2/DR6.)
16. **Host DR7 after #VMEXIT has all breakpoints disabled** (exact value unspecified, A-31). [§15.6 p.528]
17. **rAX width for VMRUN/VMLOAD/VMSAVE** follows the effective address size (EAX in 32-bit mode / with 67h). [§15.5.1 p.522]
18. **Paged real mode (PE=0, PG=1) in VMCB12 is legal**; don't reject. [§15.19 p.552]
19. **CPL comes from VMCB CPL, not CS/SS DPL**; forced 0/3 in real/v86 mode; attributes may contain illegal-but-ignored bits; bases canonicalized not rejected. [§15.5.1 pp.524–526]
20. **nRIP must be 0 on non-instruction exits and the count byte at 0D0h must be cleared** on non-#PF/NPF exits; stale values from a previous exit leak otherwise. [§15.7.1 p.530; §15.8.4 p.533]
21. **Software-interrupt injection needs nRIP propagation** from VMCB12 to VMCB02; INT1/INT3/INTO are TYPE=3. [§15.20 p.552; §15.7.2 p.531]
22. **EVENTINJ NMI vector field is ignored**; TYPE=3 vector 2 is invalid. [§15.20 p.553]
23. **MSRs outside MSRPM ranges and L1 without MSR_PROT** (C2). [§15.11 p.539]
24. **IOIO**: multi-byte port checks, +3 trailing bits, v86/IOPL/TSS-bitmap exceptions before the intercept, EXITINFO2 = next RIP. [§15.10.1–15.10.2 pp.537–538]
25. **PAUSE filter**: count not written back; L1's count/threshold semantics must be emulated (or both L0's and L1's needs combined, e.g. the stricter). [Tbl.15-7 p.536; §15.14.4 p.546]
26. **TSC**: guest TSC = P0·ratio·t + TSC_OFFSET + last_written·ratio; L2's view must compose L0's and L1's offsets/ratios (e.g. with L1 ratio R12 and L0 ratio R01: R02 = R01·R12, O02 = O01·R12 + O12) *(derived)*; TSC ratio is an MSR that L0 must switch between L1 and L2 contexts; TSC_OFFSET is cleared on exit. [§15.30.5 pp.607–608; §15.6 p.528]
27. **VMMCALL in L2 not intercepted by L1 → #UD in L2** — if L0 intercepts VMMCALL in VMCB02 for its own interface, it must inject #UD into L2 (or forward) rather than handle L2's VMMCALL as an L1 hypercall. [§15.18 p.552; Tbl.15-7 p.536]
28. **VMGEXIT in a non-SEV-ES L2 behaves as VMMCALL.** [§15.35.6 p.621]
29. **With VGIF, STGI/CLGI intercepts still take effect**; VGIF only masks virtual interrupts (F8). [§15.33.2 p.610]
30. **Virtual VMLOAD/VMSAVE needs NP in VMCB01, L0 in 64-bit mode, SEV off**; otherwise the instruction exits even with the enable set. [§15.33.1 p.610]
31. **SMI intercept is ignored when HWCR.SmmLock=1** — L0 cannot rely on SMI exits on locked platforms. [§15.13.3 p.544]
32. **#PF intercept does not write CR2**; EXITINFO1 uses protected-mode error-code format even in paged real mode. When reflecting to L2 (not intercepted by L1), L0 must write L2's CR2 itself. [§15.12.15 p.542]
33. **INTn vectors 0–31 and ICEBP are not exception-interceptable**; external interrupts never hit exception intercepts. [§15.12 p.540; Tbl.15-7 pp.535–536]
34. **Selective CR0 write**: CLTS doesn't trigger it; LMSW always does; non-selective wins when both set. [Tbl.15-7 p.535]
35. **MWAIT conditional vs unconditional exit code choice**; HLT beats IDLE_HLT. [Tbl.15-7 pp.536–537]
36. **CR3 write intercept precedes TLB flush and PDPE #GP checks** — L1 handling a reflected CR3 write cannot assume PDPEs are legal. [Tbl.15-7 p.534]
37. **Task-switch intercept EXITINFO fields** (TSS selector, error code, IRET/JMP/has-error/RF flags) and task switches are not restartable in general. [§15.14.1 p.545; §15.2.5 p.520]
38. **All VMCB12-referenced addresses are L1-physical** (VMCB, IOPM 12 KB, MSRPM 8 KB, N_CR3, AVIC tables, PML buffer): L0 must translate each page (they may be discontiguous in host memory) and re-validate if L1 remaps them. IOPM/MSRPM range check uses "last byte ≥ max PA". [§15.10.1 p.537; §15.11 p.539] *(translation requirement is inference)*
39. **VMCB12.G_PAT validity is checked only when VMCB12.NP=1**; when NP=0 there is no gPAT and L2 PAT writes hit L1's PAT (E8). [§15.25.4 p.571; §15.25.8 p.574]
40. **Unsupported-feature bits in VMCB12** (e.g. GMET is explicitly "ignored" if unsupported; SEV "ignored" when MemEncryptionModEn=0): L0 should mask bits for features it does not advertise rather than pass them to VMCB02; Vol2 does not require VMRUN to reject non-zero reserved fields (A-02, A-22). [§15.25.13 p.576; §15.34.3 p.612; App.B p.763]
41. **AVIC for L2** (if L0 advertises AVIC to L1): VMCB12's backing-page/table pointers are L1-physical and IsRunning/host APIC IDs in L1's tables refer to L1's virtual CPUs — hardware cannot consume them directly; L0 must shadow the tables or not advertise AVIC. [§15.29.4.2 p.592; §15.29.5.2 p.593] *(inference)*
42. **VM_CR / SVM_KEY for L1**: SVMDIS set while EFER.SVME=1 → #GP regardless of LOCK; LOCK ignores writes; key semantics (non-zero match). [§15.30.1 p.606; §15.31.1 p.608]
43. **Guest instruction bytes are only for data faults** — don't fabricate them for instruction-fetch NPFs reflected to L1. [§15.8.4 p.533]
44. **EXITINTINFO.ERRORCODE is undefined when EV=0**; EXITINTINFO for multiple exceptions is the aggregate of all but the intercepted one. [§15.7.2 p.531]
