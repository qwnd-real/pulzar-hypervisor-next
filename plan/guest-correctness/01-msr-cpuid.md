# CPUID, MSR and control-state correctness audit

Audit date: 2026-10-10. Source revision: 97faccae85a4481beb1d1ec7952d50cea177ef37. This is a read-only architectural review of the current source. No guest boot, privileged guest probe, hardware MSR write, or timing experiment was performed. The unfinished vtpm implementation was excluded.

The most serious problems in this area are guest/host MSR ownership, feature-dependent EFER legality, and missing architectural side effects after successful writes. A register that reads back the requested value is not necessarily virtualized correctly. Conversely, an unintercepted MSR is not necessarily broken: SVM hardware handles several register families correctly, and some others can remain live when the host never uses them.

## Severity and detection model

“High” means a cheap architectural discriminator, a possible virtual-CPU stop, or a violation that can affect guest correctness. “Medium” means additional CPU/platform features, a second vCPU, or a specialized observation is required. Severity and ease are separate: device-visible cacheability problems can be severe but difficult to demonstrate without a suitable fixture.

Every probe below is conceptual and non-timing. Timestamp-related registers appear only where the question is availability, legality or readback; elapsed time, frequency, latency, drift and rate measurements are excluded.

| ID | Priority | Finding | Minimum access / detection ease | Confidence |
|---|---|---|---|---|
| MSR-01 | High | GHCB is a guest-only MSR left reachable by the nominally native guest | CPL0, one safe RDMSR on a supporting CPU | Confirmed missing intercept; ordinary non-SEV accessibility needs target-hardware validation |
| MSR-02 | High | Physical MSR ownership is incomplete, including SMM, routing and encryption controls | CPL0; impact depends on model and firmware locks | Confirmed forwarding policy; individual effects platform-dependent |
| MSR-03 | High | EFER WRMSR uses a different, weaker feature policy than the existing entry validator | CPL0, one unsupported-feature write; can stop guest | Confirmed |
| MSR-04 | High | Updating guest EFER paging state does not request the required TLB invalidation | CPL0, controlled translation/permission test | Confirmed architectural omission; stale-translation manifestation needs hardware |
| MSR-05 | High | MTRR WRMSR omits its implicit full TLB invalidation | CPL0, stale-PTE test using an inactive range | Confirmed architectural omission |
| MSR-06 | High | CPUID ignores HWCR.CpuidUserDis | CPL0 setup, CPL3 observation; simple feature-gated test | Confirmed |
| MSR-07 | High | CPUID APIC aliases and mode-dependent APIC IDs use physical state | CPL0 APIC mode change; cheap comparison | Confirmed for 8000001Eh; extended bit alias also needs CPU-table confirmation |
| MSR-08 | High | Default personality advertises STGI/SKINIT availability but always injects UD | CPL0 STGI; no measured launch needed | Confirmed on applicable feature profiles |
| MSR-09 | High / medium to observe | Guest MTRR and routing writes have no effective memory-type/routing implementation | CPL0 plus device/coherence fixture | Confirmed missing effects; observable result platform-dependent |
| MSR-10 | Medium | VM_CR.R_INIT has no effect without nested enabled | CPL0 on two vCPUs | Confirmed; nested path already implements it |
| MSR-11 | Medium | TSC_RATIO is advertised but all accesses fault in the default personality | CPL0, one RDMSR; no time measurement | Confirmed on TscRateMsr CPUs |
| MSR-12 | Medium | AVIC doorbell writes always fault although the default CPU advertises AVIC | CPL0, legal-value WRMSR in a disposable fixture | Confirmed handler behavior; native availability should be verified by CPU model |
| MSR-C1 | Investigation | EFER reserved RAZ bits are treated as MBZ | CPL0 feature/register fixture | Write semantics not established from RAZ alone |
| MSR-C2 | Investigation | MTRR range count and sharing assumptions are fixed rather than modeled | Supporting CPU / SMT sibling test | Conditional; no affected target demonstrated |
| MSR-C3 | Investigation | Hidden SVM-lock feature and writable VM_CR.SVMDIS may conflict | Nested build, CPL0 | Architectural profile question |
| MSR-C4 | Investigation | Raw CPUID/MSR passthrough retains outer-hypervisor and model fingerprint surfaces | Depends on deployment and reference CPU data | Conditional; not itself proof of Pulzar |

The public diagnostic hypercall, unknown VMMCALL behavior, PMU host/guest filtering, LBR/IBS contamination, and boot/INIT state preservation are covered by the separate state/context audit. They should be ranked alongside these findings in the final consolidated document.

## MSR-01 — A guest-only GHCB MSR is left reachable

**Expected behavior.** AMD APM Volume 2, publication 24593 revision 3.45, §15.35.7, printed page 621, says GHCB MSR C001_0130h can be read/written only in guest mode; access in host mode raises GP. Its value is saved/restored at VMCB offset 0A0h. A system claiming native execution should therefore reproduce host-mode access semantics for its OS, irrespective of the host-only bit that Pulzar must set in the hardware guest EFER.

**Current path.** [The mandatory MSR list](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:114) contains nine registers and does not include C001_0130h. [Additional interception](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:692) adds [only APIC and MTRR registers](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:727). C001_0130h is within an MSRPM-covered range, so its zero permission bits allow the processor to execute RDMSR in actual guest mode. There is no GHCB handler in exits.

**Non-timing observation.** On a processor exposing GHCB in ordinary non-SEV SVM guests, recover from GP around RDMSR(C001_0130h). A successful read under Pulzar contradicts the GP required for native host execution. The returned value need not be meaningful; success versus fault is the signal. No write or timing measurement is needed.

**Limits.** The manual statement is clear about guest versus host, but this audit did not test which exact processors permit the MSR in a non-SEV guest. Thus this is a high-priority, feature-gated candidate with a confirmed policy hole, not a claim that every supported AMD machine is already experimentally detected this way. SEV_STATUS is a different register: it is non-interceptable and reports encryption features, so a zero SEV_STATUS in an ordinary SVM guest is not by itself a presence oracle.

**Mitigation.** Explicitly classify and intercept GHCB for the primary guest, and return native host-mode GP without advancing RIP. Give it an explicit nested policy: a nominal L1 host and an L2 actually entitled to guest-mode register semantics are different cases. Do not merely filter CPUID, because RDMSR does not become unreachable when software ignores a feature bit.

**Validation.** Verify MSRPM coverage in every primary/merged map. Compare native CPL0 and Pulzar CPL0 reads on the target CPU with exception recovery. If supporting the register for L2, test ownership, reads/writes, save/restore, and reflection separately.

## MSR-02 — Physical-control MSRs are passed through without an ownership contract

**Current path.** [The map is allocated and only selected bits set](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:322); [MSR_PROT is enabled](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:359). Most covered MSRs therefore execute directly. Every intercepted index outside the three covered ranges is [forwarded to probe::read/write](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:627). [probe::write](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/probe/src/lib.rs:102) only catches GP; it does not neutralize a legal operation’s effects.

Even the explicitly intercepted SYSCFG register forwards all non-MTRR fields to real hardware: [SystemConfiguration::write](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:353), [prepare_write](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:367), and [the mask containing only bits 18–22](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:729).

**Concrete classes requiring ownership.**

- SMM_BASE and associated SMRAM configuration: APM2 §15.22.3 explicitly requires intercepting guest changes to SMRAM relocation when relying on this model. They determine real SMM memory, not merely guest readback.
- SMM_CTL C001_0116h: §15.30.3 describes real SMM entry/exit and SMI/NMI-mask operations. Firmware SmmLock can make writes fault, but the implementation neither requires that protection nor substitutes a guest model when it is absent.
- HWCR C001_0015h and SMM_KEY C001_0119h: these include execution policy and real SMM lock/key control. Their safety cannot be inferred from successful WRMSR.
- IORR base/mask and TOP_MEM/TOP_MEM2: APM2 §7.9 assigns actual memory-versus-bus routing to them. They are not included in the shadowed MTRR set, even while the SYSCFG enable fields governing them are shadowed.
- SYSCFG bits 23–26: APM2 §3.2.1 describes SME, SEV-SNP, VMPL and host multikey enablement, including one-way latches. These bits pass straight through the masked SYSCFG handler. On a capable/unlocked platform a guest can alter machine-wide state without a matching virtual platform.
- New or implementation-specific MSRs outside MSRPM coverage: the fallback executes in host context. A legal host-only operation can succeed there even when its guest-native context or side effects differ.

**Guest-visible result.** This is broader than hiding an address: a guest can observe model-dependent effects against the wrong physical machine, mutate state shared with Pulzar, or trigger a host failure rather than an architectural guest exception. It is not claimed that all listed writes are available on all firmware, nor that reading an ordinary hardware status MSR is inherently a bug.

**Mitigation.** Maintain an explicit model-backed MSR policy with these categories: automatically hardware-virtualized; truly guest-exclusive live state; software-context-switched; emulated; unavailable in the exposed CPU model. Unknown out-of-map indices require that same policy. Preserve legitimate guest behavior rather than returning zero for everything. Reuse the existing permission-map builders and probe recovery for approved accesses. Host encryption/SMM/routing controls require separate guest state or a coherent unavailable feature profile.

**Validation.** Audit map/handler coverage from one source of truth; verify no pass-through entry can alter host-private state. Use mocks for irreversible/one-way controls and a dedicated recoverable hardware fixture for model-specific semantics. Blind live-host WRMSR fuzzing is not an appropriate validation method.

## MSR-03 — EFER WRMSR does not use the existing feature-aware policy

**Current path.** [write_efer](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:296) validates only the static EFER_RESERVED mask, LME while paging, LMA preservation, and SVME policy. [EFER_RESERVED](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/msr.rs:203) deliberately allows every x86_64 EferFlags bit plus MCOMMIT, INTWB, UAIE and AIBRSE even when unsupported. Conversely it excludes EnhancedTlbi bit 24.

The workspace already has the needed feature-sensitive foundation: [processor::registers::Leaves::efer](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/processor/src/registers.rs:132) checks NX, LMSLE unsupported, FFXSR, TCE, MCOMMIT, INTWB, UAI, automatic IBRS and EnhancedTlbi. [Limits::host](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/invalid.rs:379) uses it; [the entry validator](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/invalid.rs:492) rejects bits outside that mask. The MSR handler and entry validator disagree.

**Examples.**

1. On a CPU with CPUID 80000008h:EBX[20] set, setting EFER.LMSLE must GP. Pulzar accepts and stores it.
2. Unsupported EFER feature enables similarly pass the static write mask. Hardware may then refuse VMRUN; [the run loop returns an Invalid error](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:578) instead of delivering the guest’s write-time GP.
3. On a CPU supporting EnhancedTlbi, the non-nested CPUID view leaves 8000000Ah:ECX[5] visible, but a legal write to EFER[24] faults. The existing processor policy knows that bit.
4. The nested view intentionally clears SVM ECX, and [nested entry limits remove EnhancedTlbi](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/lib.rs:207). A fix must respect that narrower exposed profile rather than copy the host mask blindly.

**Architecture.** APM2 §3.1.7, pages 56–59: unsupported feature enable bits GP; LMSLE explicitly faults when EferLmsleUnsupported is set; EnhancedTlbi is bit 24 and has the cited CPUID gate.

**Mitigation.** Reuse processor::implemented() as the host basis, then derive a guest-exposed EFER mask used consistently by WRMSR, nested validation and CPUID. Keep guest-visible SVME separate from the forced hardware bit. Validate fully before mutating nested state or the VMCB.

**Validation.** Synthetic CPU profiles and supported-hardware one-bit writes, checking success/fault, RIP, unchanged state after failure and continued execution. Cover both unsupported bits accidentally accepted and supported bits accidentally refused.

**Already correct.** LMA-different writes now GP at [msr.rs:310](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:310). That matches AMD revision 3.45 §3.1.7 page 58; treating LMA writes as universally ignored would be an incorrect Intel-derived fix. Setting SVME while virtual VM_CR.SVMDIS is set also now faults at [msr.rs:322](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:322).

## MSR-04 — EFER paging-state changes dirty the VMCB but do not flush translations

**Evidence.** After an accepted change [msr.rs:329–330](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:329) stores EFER and calls soil(CONTROL_REGISTERS). [soil](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:629) only reaches [clean-bit bookkeeping](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:1214). Neither write_efer nor Nested::write_efer requests flush. [Entries::take](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:1257) returns subsequent entries to the cached/no-flush state.

**Architecture.** APM2 §15.16, pages 549–550, explicitly says VMRUN/VMEXIT writes of CR0/CR3/CR4/EFER do not flush the TLB. The VMM must flush guest translations when it changes relevant VMCB paging state, including EFER.NXE, LMA and LME. Reading the new VMCB value is separate from invalidating translations produced under the old value.

**Observation.** A guest can exercise a legal NXE transition around pre-populated instruction/data translations and check actual execution or PF behavior. Stale translations may preserve permissions or reserved-bit interpretations from the earlier NXE state. The missing action is confirmed; exact native comparison sequences must follow the CPU’s documented transition obligations rather than assume every arbitrary EFER write invalidates unrelated PTE edits. A stale-TLB result is hardware-dependent and can be hidden by eviction.

**Mitigation.** For accepted changes to the exposed paging-relevant EFER bits, request an appropriate guest-ASID flush including global mappings, using [Vcpu::flush / flush_block](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:639). Preserve the relevant scope in nested execution. Do not conflate CleanBits with TLB_CONTROL.

**Validation.** Test the flush decision for NXE changes and no-op/unrelated EFER changes, then execute hardware permission/reserved-bit transition tests. Include L2 writes that L1 leaves unintercepted and L1-intercepted writes reflected back to L1.

## MSR-05 — Successful MTRR writes omit an architecturally implicit full TLB flush

**Evidence.** [Mtrrs::write](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:232) updates fields only. [The caller](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:697) applies normal instruction completion and resumes. No translation invalidation is requested.

**Architecture.** APM2 §5.5.3, printed page 161, lists updating an MTRR with WRMSR as an implicit invalidation of the entire TLB, including global pages. §15.16.1 says an intercepted guest action does not perform its flush: the VMM owes it.

**Non-timing observation.** Map virtual address X to frame A and access it. Change X’s PTE to frame B without a separate invalidation. Perform a legal changed write to an unused variable-range base while its mask remains invalid. Then access X. The native MTRR WRMSR is the invalidation point; Pulzar can retain A. Keeping the range invalid avoids changing the actual memory type while testing the independent TLB side effect. Repeat with a global mapping and controlled processor placement. Eviction may conceal a failure, so a single correct read does not establish correctness.

**Mitigation.** Have the MTRR write result identify architectural invalidation effects and queue a full guest translation flush, including globals and every virtual ASID belonging to this exposed machine on the affected processor. APM2 §15.16.1 explicitly includes all ASIDs for MTRR modifications; flushing only the primary/current context leaves retained nested contexts stale. Reuse the existing `Vcpu::flush()` behavior, which already selects a full flush when auxiliary blocks exist (`crates/vcpu/src/vcpu.rs:648`), rather than adding a second invalidation subsystem. Distinguish actual MTRR writes from unrelated SYSCFG fields instead of flushing on every claimed MSR read. Faulting writes must not mutate the shadow.

**Validation.** State/effect tests plus the inactive-range stale-PTE test on hardware. Include writes whose value is unchanged if the model specifies invalidation for that operation; do not silently optimize away an architectural side effect.

## MSR-06 — CPUID ignores HWCR.CpuidUserDis

**Evidence.** [CPUID handling](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:100) immediately obtains host CPUID and writes guest results, with no CPL/HWCR policy check. HWCR is absent from the intercepted MSR sets. CPUID 80000021h is passed through.

**Architecture.** APM2 §3.2.10, page 72: on CPUs reporting CpuidUserDis, HWCR[35]=1 requires GP(0) for CPUID at CPL>0 outside SMM. Table 15-7 gives CPUID interception priority over exceptions, so hardware does not supply the guest’s fault first. Running the forwarded CPUID at host CPL0 does not recreate it.

**Observation.** With a supported virtual CPU, enable CpuidUserDis through guest CPL0, then issue CPUID from CPL3 under an exception handler. Native execution faults; Pulzar returns register results. No timing needed.

**Mitigation.** Own the relevant HWCR policy and check it before CPUID results or retirement are committed. Inject GP at the original RIP. Hiding the feature requires matching the associated control’s unavailable semantics as well. Avoid using real host HWCR as accidental guest policy.

**Validation.** Feature present/absent × bit clear/set × CPL0/CPL3, checking vector, error code, RIP and result-register preservation. The probe currently mutates physical HWCR, so implement ownership before automating the test against a normal deployment.

## MSR-07 — CPUID uses physical APIC state for fields that should follow the virtual APIC

**Evidence.** [cpuid.rs:126](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:126) rewrites only leaf 1 EDX.APIC using vlapic::apic_enabled. [The extended leaf](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:151) only clears ECX.ExtApicSpace; its EDX is untouched. Leaf 8000001Eh is not rewritten. [processor::cpuid](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/processor/src/lib.rs:343) executes on the physical processor.

**Architecture.** APM2 §16.12, pages 682–683, explicitly states that 8000001Eh:EAX reports full x2APIC ID in x2APIC mode, 8-bit APIC ID in xAPIC mode, and zero when APIC is disabled. Leaf 0Bh:EDX instead reports the full ID independently of APIC mode. AMD’s extended CPUID feature word also aliases the standard APIC bit; that alias should be checked against the target processor’s Volume 3/PPR CPUID table, which was not separately extracted during this review.

**Observation.** On a nonzero-ID AP, legally disable the virtual APIC and query 8000001Eh. Pulzar can still return the physical APIC’s nonzero ID. Guest xAPIC versus host x2APIC differences can expose the wrong ID width. The leaf 1 versus 80000001h APIC-bit comparison is an additional cheap discriminator on processors defining that alias.

**Mitigation.** Derive all mode-dependent fields from one virtual-APIC state snapshot while preserving each leaf’s distinct definition. Do not zero immutable topology IDs indiscriminately.

**Validation.** Disabled/xAPIC/x2APIC transitions, BSP and nonzero-ID APs, and >255-ID systems where supported. Compare only fields that the architecture says should change.

## MSR-08 — The default disabled-SVM profile still promises STGI/SKINIT it rejects

**Evidence.** Without nested, [every extension exit goes to hidden_svm::refuse](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:459), which [always injects UD](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/hidden_svm.rs:14). STGI and SKINIT are intercepted at [main.rs:684](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:684). The default [CPUID view](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:151) does not remove SKINIT or the SVM-lock feature. Only [the nested Advertised view](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/advertise.rs:140) clears SKINIT.

**Architecture.** APM2 §15.4 page 521 permits STGI and SKINIT with SVME clear when the SKINIT capability is present. §15.31 page 608 also states that SVM-lock support allows these instructions with SVME clear. Thus “SVME is zero, therefore every SVM-related instruction UD” is overbroad.

**Observation.** On the applicable advertised profile, execute STGI at CPL0 in protected mode with guest-visible SVME=0. Pulzar produces UD although native execution is permitted. This checks availability without performing a measured launch. SKINIT itself has major platform effects and is not needed as a casual detector.

**Mitigation.** Keep the CPU profile coherent. The current default can emulate the allowed STGI semantics for its virtual global interrupt state; if removing SKINIT capability, reconcile the separate SVM-lock promise too. Supporting measured launch would require a separate complete platform design, not forwarding guest SKINIT to hardware. This report does not audit TPM/vtpm behavior.

**Validation.** Feature/profile matrix for SKINIT and SVML capabilities, virtual SVME, privilege and mode. Test STGI success/fault and retirement. Validate native exception priority at nonzero CPL because the real forced-SVME state can affect what faults before an intercept.

## MSR-09 — MTRR and routing writes only affect readback

**Evidence.** [The module rationale](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:15) explicitly concludes that guest MTRRs need no effect because hardware NPT does not consult them. [Writes](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:232) store values without calling NPT/partition machinery. The virtual SYSCFG MTRR fields and fixed RdMem/WrMem values are similarly shadow-only.

**Architecture.** APM2 §15.25.8, pages 574–575, says there is no hardware support for guest MTRRs and the VMM can simulate their effect by altering memory types in nested page tables. It explicitly describes nested PAT types as the way to simulate guest MTRRs. Lack of automatic hardware implementation does not eliminate the virtual CPU’s obligation. §7.9 and §3.2.1 assign real memory/bus routing and TOP_MEM enable effects to the relevant fields.

**Observation.** The guest can read back UC/WC/WT/WP/WB or new fixed-range routing while accesses still use the old effective host/NPT policy. This can affect device transaction counts, combining, ordering, speculation and memory-versus-bus routing. An ordinary RAM load returning the expected bytes is not a proof of a memory type, and no timing-based cache test is being proposed here.

**Mitigation.** Implement an effective guest-memory-type resolver using default/fixed/variable precedence and defined overlap rules, then map that policy into NPT entries with existing split/update/coherence machinery. Handle SYSCFG controls and IORR/TOP_MEM coherently; do not shadow enables while forwarding the dependent physical routing registers. Coordinate affected processors and preserve host cacheability safety. Per-core ownership matters on CPUs that share these controls.

**Validation.** Pure effective-type tables, NPT entry inspection after guest writes, and a device/bus fixture with a defined transaction/ordering observation. Keep this work separate from MSR-05’s simpler mandatory TLB flush.

## MSR-10 — VM_CR.R_INIT works only in the nested build

**Evidence.** [The default VM_CR write](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:343) explicitly stores R_INIT, DPD and DIS_A20M without acting on them. On INIT, [lib.rs:645–647](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:645) chooses Init::Reset when Nested is absent. By contrast [Nested::guest_init](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/events.rs:375) reads virtual R_INIT and returns Redirect, which [the caller delivers](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:658).

**Architecture.** APM2 §15.21.8, §15.28 and §15.30.1: an un-intercepted native INIT with R_INIT set becomes SX, vector 30, error code 1. VM_CR remains accessible when SVME is clear.

**Observation.** Guest CPL0 sets R_INIT on another vCPU with a valid SX handler and sends INIT via virtual APIC. In the default build Pulzar resets/holds that vCPU instead of delivering SX. This is a functional difference independent of timing. The nested implementation should not be reported as missing the same logic.

**Mitigation.** Share the virtual INIT decision logic with the default Virtualization model, preserving the lock/disable personality. Reuse existing vlapic::redirect_init and events::redirected. DPD and DIS_A20M need explicit supported-platform policies too: connect A20 disable to any guest A20 mechanism, and define which guest-visible debug facilities DPD controls.

**Validation.** Two-vCPU R_INIT clear/set tests checking SX vector/code and preserved versus reset state. Test A20 aliasing in real mode only on a platform that actually exposes an A20 gate. DPD’s specific internal debug effects require the target PPR.

## MSR-11 — TSC_RATIO availability disagrees with the default CPUID profile

This finding is only about whether an MSR access succeeds; no timestamp or rate measurement is involved.

**Evidence.** [Timestamp::of](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:387) recognizes TSC_RATIO, but [both reads](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:427) and [writes](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:445) always fault for Ratio. The non-nested CPUID handler leaves the hardware SVM feature word intact.

**Architecture.** APM2 §15.30 says these SVM MSRs exist regardless of EFER.SVME; §15.30.5 describes TSC_RATIO as an implemented R/W MSR when TscRateMsr is set. Disabling use of VMRUN does not remove the register.

**Observation.** A CPU advertises CPUID 8000000Ah:EDX[4]=1, yet RDMSR(C000_0104h) GP faults. This is a cheap feature/access contradiction. The nested view excludes TscRateMsr, so the same contradiction is not automatically present there.

**Mitigation.** In the disabled-SVM personality, keep a feature-gated virtual ratio register with correct reserved-bit validation and readback. Writes should not alter the primary guest’s hardware timing domain merely because it is physically in guest mode: in its exposed native-host personality the register controls guests it cannot launch. Alternatively define a coherent CPU profile that omits the feature and matches its unavailable-register behavior.

**Validation.** Presence/absence and legal/reserved-bit read/write tests; assert the physical host ratio remains unchanged. No rate test is necessary for this availability defect.

## MSR-12 — AVIC doorbell write access is replaced with GP unconditionally

**Evidence.** [msr.rs:168–173](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:168) faults both read and write access to C001_011Bh. The default CPUID view leaves AVIC advertised if hardware implements it.

**Architecture.** APM2 §15.29.8.2 page 601 distinguishes the directions: reads GP, whereas a legal write sends a physical-APIC-ID doorbell. It does not state that every write faults when the writing software is not currently running a guest. Exact availability under firmware-disabled SVM should be checked on the target CPU.

**Observation.** A supported native profile accepts a correctly formed doorbell write while Pulzar returns GP. This is less attractive than GHCB or ordinary CPUID probes because it requires a write to a hardware-delivery facility and the exact platform prerequisites must be established.

**Mitigation.** Model access legality separately from physical delivery. Never forward the guest’s destination to the real doorbell. A disabled-SVM guest has no running virtual AVIC destination of its own, so a legal virtual write may be an effect-free operation if that matches the chosen profile. When AVIC is hidden in the nested profile, follow the absent-feature behavior instead. Preserve the correct read GP and reserved-bit checks.

**Validation.** Handler tests for read, legal write, reserved bits and feature absence; target-hardware comparison only in a controlled fixture.

## Investigation items and limits

### MSR-C1 — RAZ is not a synonym for MBZ

The [static EFER mask](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/msr.rs:203) treats bits 7:1 as must-be-zero. APM2 Figure 3-9 marks them reserved RAZ; the glossary only guarantees reads return zero regardless of previously written state. That alone does not prove either ignored writes or GP behavior. Validate the target model/PPR before classifying this as a confirmed mismatch. Do not “fix” it by guessing one behavior.

### MSR-C2 — Fixed MTRR count and sharing assumptions

[Capability::ranges](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:486) clamps the physical capability to [MAX_RANGES=8](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:667), while capability readback remains unmodified. If a supported future model reports more than eight ranges, additional indices are passed to physical hardware rather than shadowed. No such affected AMD target was demonstrated here; require an explicit supported-model bound or model the advertised count.

The source describes MTRRs/SYSCFG as core-shared but stores separate [Mtrrs state per exit-loop instance](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:151). If the target PPR says sibling threads share a given register, writing on one thread and reading on its sibling must agree. That can be tested through readback without timing, but sharing differs by register and CPU family, so it is a verification item rather than a universal claim.

### MSR-C3 — SVM-lock absent-profile semantics need one consistent definition

[The nested view](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/advertise.rs:36) omits SVM_LOCK. [VirtualSvm::write](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/virtual_svm.rs:135) drops LOCK but allows toggling SVMDIS while virtual SVME is clear. APM2 §15.31 describes SVMDIS as read-only when SVM-lock is unavailable. Establish exact CPU-profile behavior and either implement the advertised lock mechanism or model the no-lock profile consistently. This report does not assume that “feature hidden” makes every related access UD/GP.

### MSR-C4 — Feature fingerprints and outer-hypervisor disclosure

CPUID only blanks 40000000h–400000FFh and clears the standard hypervisor bit. If Pulzar itself runs under another hypervisor exposing signatures or synthetic MSRs elsewhere, raw passthrough can retain those signatures. This is deployment-dependent, not a guaranteed detector on the intended bare-metal boot.

Likewise, hiding ExtApicSpace, x2APIC or most SVM acceleration features while retaining the exact family/model can be a fingerprint against a known CPU baseline. Feature differences alone are weaker evidence than an architectural contradiction because firmware, microcode and legitimate virtualization policies also alter exposed capabilities. CPUID identity forgery is not a substitute for fixing inconsistent execution semantics.

## Correctly handled paths that should be preserved

| Area | What is already sound in this source | Caveat |
|---|---|---|
| RDMSR/WRMSR common privilege checks | Hardware checks common exceptions, including CPL0, before MSRPM interception (APM2 §15.11). Absence of a second CPL check in the normal handler is not itself a bug. | Synthetic nested routing still needs correct exception ownership. |
| MSR operands/results | [msr.rs:158](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:158) takes low ECX; [written/answer](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:727) use EDX:EAX and zero-extended 32-bit result halves. | 16/32-bit mode transitions and instruction completion belong in the shared emulator tests. |
| MSR faults | [refuse](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:715) injects GP(0) at the unadvanced instruction. | Does not cure acceptance of unsupported EFER features. |
| VM_HSAVE_PA | Both directions are intercepted; guest state is separate; [writable](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/msr.rs:447) checks low 12 bits and physical width and allows zero as a WRMSR value. | Entry semantics and INIT persistence need separate validation. |
| EFER LMA/LME/SVME | Changed LMA faults; LME cannot change while paging; SVME cannot be set when virtual SVMDIS is set; real mandatory SVME remains hidden. | Feature mask and TLB effects are still wrong as above. |
| PAT | [Guest readback](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:237) uses gPAT; [writes](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:751) validate encodings and update the guest field, not host PAT. | Guest cache-transition obligations remain; MTRR policy still needs emulation. Do not claim every PAT write itself must flush from the evidence used here. |
| MTRR readback/validation | Read-only capability, unsupported range/fixed availability, reserved address/type bits and fixed-field access window are modeled. | Readback does not implement effective type or implicit TLB effects. |
| CPUID OSXSAVE/OSPKE | [cpuid.rs:110](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:110) and [cpuid.rs:135](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:135) derive these dynamic bits from guest CR4. | Other dynamic CPUID state, notably APIC/HWCR, remains incomplete. |
| XCR0 / IA32_XSS | XCR0 and XSS remain resident across ordinary world switches, so CPUID leaf D can use actual guest component enablement. The non-vtpm host does not use guest vector state. | Do not confuse this ordinary-exit observation with architectural INIT/RESET preservation or other features. |
| System-call and FS/GS MSRs | [VMLOAD/VMSAVE](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/switch.rs:252) carry guest FS/GS/TR/LDTR, KernelGsBase, STAR/LSTAR/CSTAR/SFMASK and SYSENTER fields and restore host state. Native accesses can have real guest effects. | Nested VMLOAD semantics are audited separately. |
| SPEC_CTRL | On CPUs with automatic SPEC_CTRL virtualization, hardware already maintains the guest copy. | Boot capture and INIT persistence are separate defects in the state/context report. |
| Ordinary CR0/CR3/CR4/XSETBV | The primary guest normally executes these natively; there is no blanket software emulation of every control instruction. [INVLPGB/TLBSYNC enablement](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:362) is explicitly configured where needed. | Missing software support for CPU features on memory-emulation paths can still create contradictions. |
| RIP completion | CPUID/MSR now use [Completion](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/instruction.rs:13), including valid zero nRIP, full decode fallback and shared retirement. | This correct refactor does not establish all opcode validation, mode wrapping, exception priority or debug behavior; see instruction audit. |

## Implementation order and verification strategy

1. Close context-dependent MSR presence/ownership holes first: GHCB, host-private SMM/encryption/routing controls, and the separate PMU/LBR/IBS findings.
2. Connect the existing feature-aware EFER policy to WRMSR; distinguish validation from effects.
3. Add required translation invalidation for intercepted EFER paging changes and MTRR writes using the existing vCPU flush machinery.
4. Unify dynamic CPUID with virtual HWCR/APIC state and the chosen SVM personality.
5. Implement effective MTRR/routing semantics with NPT coherence, then complete model-specific validation.

A reusable guest differential harness should record instruction bytes, execution mode/CPL, input registers, output registers, exception vector/error/RIP, memory values and relevant readback. Test native and Pulzar on the same model and firmware configuration. Run dangerous/irreversible platform-control cases as policy tests or dedicated hardware-fixture tests rather than production-host writes. No build/test success is claimed here: this task changed only the audit artifact, and runtime discrimination remains to be measured as explicit non-timing validation.

Architectural references used directly: AMD64 Architecture Programmer’s Manual, Volume 2, publication 24593, revision 3.45 (July 2026), especially §§3.1.7, 3.2.1, 3.2.10, 5.5.3, 7.9, 15.4, 15.11, 15.16, 15.21.8, 15.22.3, 15.23, 15.25.8, 15.28–15.31, 15.35.7, 15.37 and 16.12. Printed page numbers above identify the source independently of local extraction. Existing prior audit notes were used only as a checklist; current paths were re-read, and several previously reported defects are explicitly recognized as already corrected.

