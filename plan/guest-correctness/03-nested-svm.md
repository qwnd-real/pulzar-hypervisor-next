# Nested SVM: architectural differences visible without timing

Scope: the `nested` feature, primarily `crates/nested`, with supporting checks in `vcpu`, `exits`, `emulate`, `memory`, and `npt`. This is a static source audit of commit `97faccae` on 2026-10-10. No nested guest or physical AMD conformance probe was run for this report. The unfinished `vtpm` feature and timing measurements are excluded.

Terminology: L0 is pulzar, L1 is pulzar's guest acting as an SVM hypervisor, and L2 is the guest run by L1. Most findings require an L1 kernel, driver, or UEFI application able to execute SVM instructions. They do not imply that an ordinary unprivileged process can directly run the probe. A normal L1 hypervisor may also expose the discrepancy indirectly to its L2 workloads.

Architectural references below are to AMD64 Architecture Programmer's Manual, Volume 2, publication 24593, revision 3.45, July 2026. Page numbers are the printed page numbers. The distinction between an architectural contradiction and a hardware-profile fingerprint matters: a smaller SVM feature set is a fingerprint only with a suitable external baseline; bypassing an explicitly requested instruction intercept violates the interface advertised to L1.

## Severity and detection conditions

High means a deterministic architectural difference or serious guest correctness failure in an ordinary supported nested setup. Medium means a narrower mode, lifecycle phase, cross-context setup, or hardware capability is needed. Low means a boundary case or baseline-dependent fingerprint. Ease describes constructing a non-timing test after obtaining the privilege needed to run nested SVM. Confidence describes static evidence, not a successful reproduction on hardware.

| ID | Severity | Issue | Detection effort | Confidence |
|---|---|---|---|---|
| NS-01 | High | Invalid exception injection can escape nested validation and fail L0's guest-run path | Small malformed-VMCB probe | High |
| NS-02 | High | Learned CPUID answers bypass L1's requested CPUID intercept | Small two-execution probe | High |
| NS-03 | High | Unintercepted L2 VMLOAD/VMSAVE/INVLPGA decode their address from L1 RAX | Small register-sentinel probe | High |
| NS-04 | High | L2 VMLOAD/VMSAVE translate operands through NPT despite classic semantics being advertised | Nonidentity NPT and two backing pages | High; silicon comparison still needed |
| NS-05 | High | Nested return copies shared state from L1 instead of the L2 that just ran | Small CR2/DR6/PAT probe | High |
| NS-06 | High | Software L2 GIF does not consistently hold NMI/INIT/INTR or suppress breakpoint exceptions | Event synchronization or debug-register probe | High for the source mismatch; event routing needs hardware tests |
| NS-07 | High | Resynchronization may retain a composed NPT leaf after reserved bits become invalid | Requires an unsynchronized tracked page and explicit flush | High for the predicate defect; end-to-end reproduction pending |
| NS-08 | Medium | Clearing L1 NPT Accessed bits can be lost when composed mappings survive a flush | Requires retained composed mappings and A-bit sampling | High for the predicate defect; end-to-end reproduction pending |
| NS-09 | Medium | Address-size-overridden VMRUN loses the upper half of host RAX | One prefixed VMRUN | High |
| NS-10 | Medium | Unintercepted L2 INVLPGA ignores its target ASID and linear address | Requires a cached translation in another ASID | High source confidence; legal target cases need hardware comparison |
| NS-11 | Medium | Advertised five-level nested paging is limited to 48-bit L2 physical addresses | LA57 and physical address width above 48 bits | High, hardware conditional |
| NS-12 | Medium | Otherwise valid nested VMRUN is refused before ExitBootServices | UEFI SVM application | High |
| NS-13 | Low | Permission-map range checks use ignored low address bits | Physical-width boundary VMCB | High |
| NS-14 | Low | SVM/SEV/SKINIT capability reductions fingerprint the CPU profile | CPUID plus trustworthy same-model baseline | High for the changed profile; not standalone proof of virtualization |

## NS-01 — malformed EVENTINJ reaches L0's fatal invalid-entry handling

The injection validator rejects a type-3 event only when `Vector::is_exception()` is false. That helper accepts every vector below 32, including vector 2. AMD §15.20, pp. 552–553, explicitly requires `VMEXIT_INVALID` for type-3 vector 2: NMI is not an exception-type injection.

Evidence:

- [Injection validation](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/invalid.rs:694) checks the broad helper at line 701.
- [Vector classification](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/descriptors/src/vector.rs:103) is a numeric `< 32` test.
- [Nested validation](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/vmrun.rs:188) accepts this VMCB; [merge](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/merge.rs:359) carries its injection into the hardware VMCB.
- [Hardware entry result](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:578) converts hardware INVALID into `VcpuError::Invalid` before the nested exit callback can reflect it. [Exit-loop handling](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:257) treats INVALID as an L0 mistake.

**Non-timing probe.** Prepare an otherwise valid VMCB with EVENTINJ.Valid=1, Type=3, Vector=2. A physical SVM processor must return `VMEXIT_INVALID` to its host. Pulzar's software validation accepts it, after which the hardware rejection takes L0's error path instead of returning the expected nested exit. This is an availability/correctness defect in addition to a discriminator; no memory-isolation escape is claimed.

**Mitigation.** Give event-injection validation its own architecturally accurate predicate rather than changing a general interrupt-vector classification without checking its callers. Explicitly reject vector 2 as an exception injection. Audit other processor-defined/reserved vectors against the actual SVM rules rather than assuming that every reserved vector must be rejected. Add a defensive path that can reflect a hardware INVALID caused by guest-provided VMCB state to L1. Preserve diagnostics for genuine L0-generated invalid combinations so the fallback does not hide merge bugs.

**Verification.** Unit-test the validator with valid exception, NMI, reserved-type, type-3 vector 2, and mode-dependent #BR cases. Run a hardware differential VMCB-injection test and assert that L1 continues after receiving INVALID.

## NS-02 — CPUID recall removes architecturally requested exits

[Exit selection](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/handle.rs:117) checks the response cache even when routing has already concluded `Routed::Reflect`. A matching cached response becomes `Answer::Recalled`. [The inner exit handler](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/inner.rs:177) applies the answer directly rather than running L1's intercept handler.

[Recall implementation](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/recall.rs:128) remembers questions and learns answers after L1 resumes the L2 at the expected RIP without an injection. Its question contains leaf/subleaf, selected execution state, and CPL; its answer stores the CPUID output registers. This cannot establish that an arbitrary L1 exit handler has no other effects. L1 may count exits, return a new answer each time, update shared memory, change other registers or flags, or use intercepted CPUID as a synchronization operation. AMD's instruction-interception contract in §15.8 does not allow L0 to omit the exit because a previous response happened to match.

**Non-timing probe.** L1 requests CPUID interception. L2 executes the same CPUID twice. L1 increments a shared counter on every intercept and returns an incrementing value. Both invocations must reach L1. A recalled second answer changes the counter and register results without measuring elapsed time.

**Mitigation.** Always reflect a CPUID for which L1 requests interception. A cache can serve only L0-owned answers or an explicitly negotiated interface in which L1 agrees to pure, cacheable responses. Guest behavior cannot supply that agreement implicitly.

**Verification.** Add an integration test in which repeated identical CPUID questions have intentionally different answers and independent shared-memory effects. Check that both exits are reflected, and that L1 modifications outside EAX/EBX/ECX/EDX survive.

## NS-03 — L2 SVM operands come from the wrong RAX

[SVM extension dispatch](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/extension.rs:72) obtains the effective address with `decoded.address_size.truncate(vcpu.primary_save().rax)`. The primary save area belongs to L1. [The L2 handler](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/inner.rs:216) uses this same dispatch for SVM operations not intercepted by L1. The selected save area, accessible through `vcpu.save()`, belongs to the currently running level; [VMCB selection](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:470) makes this distinction explicit.

**Non-timing probe.** Put distinct addresses A and B in L1 and L2 RAX. Allow L2 VMLOAD or VMSAVE to execute without an L1 intercept. The instruction should use L2's B. It instead operates on the address derived from L1's A. A VMSAVE can modify the wrong L1-visible page; a VMLOAD can load the wrong syscall/segment-related state. INVLPGA also receives the wrong address, although NS-10 currently discards that address later.

**Mitigation.** Read RAX from the currently selected guest state, using the existing selected-state accessor. Apply effective address-size truncation only to that operand. Audit other primary-state reads in shared L1/L2 exit helpers by semantic ownership, without mechanically replacing primary-state access that intentionally represents shared state.

**Verification.** Exercise L1 and L2 VMLOAD/VMSAVE with different RAX values under 16-, 32-, and 64-bit effective address sizes. Fill source pages with different VMLOAD-set sentinels and use canaries around destination pages.

## NS-04 — classic VMLOAD/VMSAVE use the wrong physical address domain

AMD §15.5.2, p. 527, defines classic VMLOAD/VMSAVE's operand as a system physical VMCB address. The separate VMLOAD/VMSAVE virtualization facility changes these instructions to translate a guest-physical operand through nested paging when the feature and VMCB enable conditions are satisfied (§15.33.1, p. 610). Those are different instruction semantics.

[Advertised SVM features](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/advertise.rs:36) omit VMLOAD/VMSAVE virtualization, and the merged controls do not enable it. Nevertheless, [L2 software execution](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/svm_insn.rs:197) invokes `reached()`, whose [translation branch](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/svm_insn.rs:242) sends the VMCB address through L1's NPT whenever L2 nested paging exists. In L1's exposed SVM machine, the classic system physical address belongs to L1's physical domain. The current code applies the virtualized instruction's address-domain transformation without exposing that feature.

**Non-timing probe.** Configure nonidentity L1 NPT mapping L2 GPA B to L1 physical C. Put distinct VMLOAD/VMSAVE data at L1 physical B and C; leave the L2 instruction unintercepted. Classic VMLOAD with RAX=B must use B in L1's physical domain. The software path instead uses C. Isolate or fix NS-03 first so the wrong register source does not mask this test.

**Mitigation.** Model the classic operand through L1 physical memory directly. If VMLOAD/VMSAVE virtualization is implemented later, select the translated domain only when the advertised capability and architectural VMCB enables require it; carry the corresponding control and fault semantics together. Reuse the existing memory translation interfaces.

**Verification.** Compare intercept-clear VMLOAD/VMSAVE on AMD hardware with a nonidentity NPT and record both source state and destination memory. Cover NPT off, NPT on with virtualization disabled, and enabled virtualization only on hardware that supports it. The manual distinction is strong evidence, but this specific path has not been tested on silicon here.

## NS-05 — nested exit loses state that VMRUN does not restore

[Nested reflection](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/reflect.rs:115) selects `BlockId::Primary` at line 117 and then calls `resume_guest()`. [That helper](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/reflect.rs:226) starts with `let ran = *vcpu.save()`, which now reads L1's saved state, not the L2 state that just ran. Assignments intended to copy L2 DR6, CR2, SPEC_CTRL, and non-NPT PAT into L1 consequently copy old L1 values back to themselves.

AMD §15.5.1 and §15.6 distinguish VMRUN-loaded guest state from state restored on VMEXIT. CR2 and DR6 are not restored from host state. §15.25.2, p. 570, explicitly describes CR2 as not replicated. With nested paging disabled, PAT is also shared rather than independently exchanged. Pulzar's own helper documents this intended sharing. SPEC_CTRL must follow the exposed virtualization capability: pulzar hides the separate facility from L1 and initializes L2 from L1's shared value, so retaining the L2-written value is part of that model.

**Non-timing probe.** L1 sets CR2 to A; L2 writes CR2=B and exits through an L1-requested intercept. L1 must observe the post-L2 shared value B. Repeat with architecturally writable DR6 bits, and with PAT in an NPT-disabled L2. A SPEC_CTRL readback test should use only bits supported by the actual processor.

**Mitigation.** Capture the small set of architecturally shared L2 fields before changing the selected VMCB, then explicitly pass them to the L1-resume helper. Retain mode-specific PAT handling and applicable clean-bit updates. Avoid copying a whole VMCB merely to preserve a few fields.

**Verification.** Unit-test the restore helper with deliberately different primary and auxiliary values, followed by integration tests covering normal reflection, injected/reflected exits, NPT on/off, and single stepping. Verify independent L1 host state is restored while intentionally shared state persists.

## NS-06 — software L2 GIF does not consistently control events

This finding concerns classic CLGI/STGI executed by L2 when L1 has **not** enabled virtual GIF in its VMCB and leaves those instructions unintercepted. Pulzar intercepts them physically and maintains L2's GIF in software. It must then reproduce classic physical-GIF behavior from L1's perspective.

[`set_inner_gif`](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/svm_insn.rs:263) stores the GIF and removes pending virtual IRQ/NMI delivery. However:

- [NMI selection](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/events.rs:562) immediately reflects an L1 NMI intercept before testing the inner GIF.
- [INTR selection](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/events.rs:581) reflects based on the configured gate and IF/shadow-related condition, without the inner software GIF check.
- [INIT processing](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/events.rs:307) reaches [INIT reflection/reset/redirection](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/events.rs:350) without an inner GIF guard.
- The inner software path does not add a #DB intercept or suppress debug-register breakpoint matches while GIF=0. The [outer software-GIF path](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/svm_insn.rs:315) does manipulate the DEBUG exception intercept for this reason.

AMD Tables 15-12 and 15-13, pp. 556–557, require GIF=0 to hold the corresponding physical events pending even when their intercept is enabled. Table 15-10, p. 551, treats debug-register breakpoint matches under GIF=0 differently from TF single-step exceptions: breakpoint matches are ignored/discarded; single stepping still applies.

**Non-timing probe.** Have L2 execute CLGI, publish a shared-memory marker, and later execute STGI. Another L1 CPU sends an NMI or INIT after the marker using a handshake. The corresponding L1 exit must not occur in the GIF-cleared window. Separately, execute a configured hardware breakpoint under CLGI and check that no debug-register #DB is delivered or reflected. A TF test supplies the required counterexample and must still single-step.

**Mitigation.** Centralize classic software-GIF eligibility and apply it before event reflection as well as before event injection/reset/redirection. Retain pending events until eligible. Intercept and correctly discard breakpoint-origin #DB while the simulated classic GIF is clear, without discarding TF/debug events that the architecture still allows. Share the existing outer-GIF rules where possible.

**Critical qualification.** Do not blindly apply this proposed physical-event mask when L1 actually enables VGIF. Virtual GIF primarily controls virtual interrupt eligibility; physical event interception has distinct rules. Test and implement the classic and VGIF cases separately.

**Verification.** Event tests should use memory handshakes and exit ordering, not latency. Cover NMI, INIT, maskable INTR with both IF values, breakpoint #DB, TF #DB, pending-event retention, and all intercept/VGIF combinations.

## NS-07 — composed NPT resynchronization can preserve invalid entries

The initial guest NPT walk contains substantial validity checks. The risky path is keeping an already composed mapping after a tracked table page was allowed to become unsynchronized.

[`compose::keeps`](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/compose.rs:56) calls [`guests_leaf`](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/compose.rs:90), which reconstructs a frame and page size but does not fully validate reserved bits or the permitted physical width. For nonlegacy large leaves, line 111 computes `entry & ADDRESS & !(span - 1)`. Invalid alignment bits are therefore discarded before comparing the frame. NX-with-NXE-clear is explicitly checked, but that one reserved-bit rule does not cover the remaining entry validity conditions.

**Concrete case.** Retain a composed 2 MiB mapping derived from a valid writable, user, accessed, dirty, present, PS-set L1 leaf. Let the table page become unsynchronized, then set reserved bit 13 in that leaf without changing the frame or permissions. The retention predicate masks bit 13 away and can keep the old composed leaf. An architecturally effective flush followed by access should walk the new L1 entry and produce a reserved-bit NPF. The composed mapping can instead remain usable.

Reachability is supported by [write tracking/flood handling](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/nested/mod.rs:564), the [existing unsynchronized-page test](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/nested/mod.rs:2409), and [entry-time synchronization](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/tree.rs:276). Repeated writes to an unrelated slot can release write tracking while retaining another slot's composed leaf. [Synchronization](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/nested/mod.rs:711) and pending-settlement paths reuse the incomplete keep predicate. [Root flush](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/nested/mod.rs:801) is not an unconditional deletion of every composed leaf.

**Mitigation.** Make retention contingent on the same complete validity constraints as a real walk, including the format, level, physical width, large-page alignment, and enabled paging features. Reuse the existing walker/entry validation instead of creating another independent interpretation. A conservative invalidation is correct when the retention predicate cannot prove validity. Pay particular attention to 2 MiB, 1 GiB, and legacy PSE/PSE-36 layouts.

**Verification.** Add a regression reproducing the existing unsync/flood transition, then alter the surviving target leaf to introduce each reserved-bit category, issue the guest-requested flush, and assert mapping removal and a correctly classified NPF on the next access. Exercise both synchronization and pending-settlement races. This audit did not run that end-to-end test; the retained-leaf predicate itself demonstrably omits the checks.

## NS-08 — L1 NPT Accessed-bit clearing can disappear

[The retention predicate](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/compose.rs:56) checks Dirty before preserving write permission but does not check Accessed. [Structural comparison](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/nested/layout.rs:414) deliberately masks both A and D out. [Subtree synchronization](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/nested/mod.rs:1235) can consequently preserve a mapping when L1 cleared an Accessed bit while the page was unsynchronized.

Clearing A alone is not sufficient for a correct detection claim because processors can retain translations until software invalidates them. The distinguishing case includes an architecturally sufficient guest-requested flush. On hardware, the next access must rewalk and set required Accessed bits in the L1 NPT. Pulzar may rewalk only the retained composed table, so the L1-visible A bit stays clear.

**Non-timing probe.** Build and access the mapping, make the relevant table page unsynchronized, clear a leaf or ancestor A bit, issue a full relevant-ASID flush through VMRUN, access L2 memory again, then inspect the original L1 NPT. The result is a page-table bit comparison, not a timing measurement.

**Mitigation.** Invalidate composed mappings whose survival would bypass required A-bit updates after the guest's flush. This includes descendant mappings when an ancestor A bit was cleared. Alternatively, use existing synchronized page-table update infrastructure to set the required bits with the same validity and race handling as a real walk; conservative invalidation is easier to prove. Retain the existing first-write/D-bit handling rather than weakening it.

**Verification.** Test A clearing at every supported level, with and without unrelated entry writes that trigger the unsynchronized state, and with local versus cross-vCPU invalidation. Ensure tests include the explicit flush so they do not mistake architecturally allowed stale-TLB behavior for a defect.

## NS-09 — a32 VMRUN restores a truncated host RAX

AMD §15.5.1, pp. 522–523, distinguishes effective-address formation from saving/restoring the host RAX. An address-size override can select a 32-bit physical operand while the full host RAX remains architectural host state.

[Extension decoding](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/extension.rs:72) truncates RAX to obtain the physical address. [Nested entry](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/vmrun.rs:320) saves only that normalized address in `Host.vmcb12`. [Nested return](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/reflect.rs:229) restores it into RAX. [The INVALID return path](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/vmrun.rs:379) also overwrites RAX with the normalized block address.

**Non-timing probe.** In 64-bit L1 code, set RAX to a nonzero upper-half sentinel plus a valid low-32-bit VMCB address. Execute `67 0F 01 D8` (a32 VMRUN). The effective VMCB address is the low 32 bits, but the returning host must retain the original full RAX. Pulzar returns a zero upper half. Test a valid L2 exit first, then a rejected VMCB.

**Mitigation.** Save raw host RAX separately from the effective physical VMCB operand. Preserve both meanings through successful and invalid entry paths. Keep existing mode-aware next-RIP calculation.

**Verification.** Test long-mode default and a32 address sizes, legacy 16/32-bit forms where supported, successful entry, invalid VMCB return, and instruction-fault paths. Check unchanged upper bits separately from correct operand truncation.

## NS-10 — L2 INVLPGA invalidates only the currently selected context

[The L2 instruction handler](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/svm_insn.rs:214) matches `Instruction::Invlpga { .. }` and flushes the current L2 hardware block with `FlushGuest`, discarding both the requested linear address and ECX ASID. The [L1 instruction path](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/svm_insn.rs:158) already maps the requested guest ASID; [the ASID map](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/asid.rs:71) includes the exposed host ASID zero.

AMD §15.16.2, p. 551, defines INVLPGA using the rAX linear page and ECX ASID. A broader invalidation can be correct, but flushing only a different context cannot substitute for the requested invalidation. The source currently gives no effect to an alternate target ASID. This is independent of NS-03's earlier incorrect RAX source.

**Non-timing probe.** Cache a mapping in another exposed ASID, modify its page table, execute an otherwise legal, unintercepted L2 INVLPGA for that target ASID, then re-enter the target context without an additional flush. Compare the loaded page contents. An ASID-zero case can also test L1 host translations, subject to confirming the processor's exact guest-mode INVLPGA rules.

**Mitigation.** Reuse the same exposed-to-hardware ASID mapping and targeted invalidation policy as the L1 path, with the appropriate composed-NPT invalidation reconciliation. Overflushing the correct target is a correctness-preserving fallback. Do not flush only the current block when the requested target differs.

**Verification and qualification.** First establish legal alternate-ASID and ASID-zero guest-mode cases on AMD silicon. Then test current, alternate, zero, and unallocated ASIDs, including dormant cached contexts. The omitted operands are confirmed in source; hardware coverage of the distinguishing target cases remains necessary.

## NS-11 — five-level L1 NPT is advertised but composition stops at 2^48

[NPT format selection](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/tree.rs:85) selects Long5 when L1 uses LA57. [The guest NPT walker](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/nested.rs:340) supports that format. However, [the composed format limit](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/nested/layout.rs:61) returns `1 << 48` for both Long4 and Long5. [The NPF handler](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/npf.rs:108) rejects an L2 physical address beyond that implementation limit and synthesizes a nonpresent NPF, even when L1's five-level tables contain a valid mapping. CPUID does not consistently hide the corresponding LA57/address-width capability in this feature path.

**Non-timing probe.** On an AMD processor that actually advertises LA57 and a usable physical address width greater than 48, create an L1 five-level NPT mapping a high L2 GPA to ordinary low L1 physical RAM. No enormous installed RAM is needed. Access the high L2 GPA and observe the unexpected NPF. This finding is inapplicable on CPUs whose advertised capabilities cannot form such an address.

**Mitigation.** Extend composed NPT coverage to the advertised address space, including the hardware host paging mode/root arrangement needed to reach it. Alternatively, expose a coherent smaller CPU/address-width profile, after auditing all dependent CPUID, CR4, paging, and validation behavior. Capability capping is itself baseline-detectable and should not be described as complete concealment.

**Verification.** Cover the last page below 2^48, the first valid page above it, and upper limits for the advertised width, with both four- and five-level L1 formats and expected reserved-address failures.

## NS-12 — nested VMRUN is rejected before the firmware handover

[Nested entry](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/vmrun.rs:87) deliberately refuses VMRUN before the `handed` state is set and returns `VMEXIT_INVALID` via `BeforeHandover`. SVM has no architectural dependency on UEFI ExitBootServices. An otherwise valid SVM setup in a UEFI application can run an L2 before firmware services are torn down on physical hardware.

**Non-timing probe.** A UEFI application configures SVME, a valid host-save page and VMCB, then executes VMRUN before calling ExitBootServices. Under pulzar the entry is refused solely because of boot lifecycle. This is easier to detect in a preboot diagnostic than after the OS has started.

**Mitigation.** Support nested entry during the firmware phase, ensuring portal calls, firmware events, boot notifications, and processor handover are routed to the correct level. If this phase remains unsupported, document it as an exposed limitation. Merely announcing SVM later can move the discrepancy into changing CPUID feature availability and is not transparent emulation.

**Verification.** Boot a minimal UEFI nested-SVM probe, run L2 before and after ExitBootServices, and check identical architectural entry behavior across that transition. Include a normal OS boot afterward to verify portal/handover correctness.

## NS-13 — permission-map bounds are checked before dropping ignored bits

AMD §15.9 and §15.10 specify that the low 12 bits of IOPM_BASE_PA and MSRPM_BASE_PA are ignored. The valid physical range check concerns the bitmap at the resulting aligned base. [Permission-map validation](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/invalid.rs:674) adds the map length to the raw VMCB field. In contrast, [actual bitmap resolution](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/slot.rs:642) aligns the base down.

**Non-timing probe.** For physical width P, use MSRPM_BASE_PA=`2^P - 8192 + 1`. Ignoring the low 12 bits gives a two-page bitmap ending at `2^P - 1`, within width. The raw-base range check instead computes an out-of-range last byte and returns INVALID. Keeping the corresponding intercept disabled can avoid consulting inaccessible high physical memory while still testing the unconditional VMCB consistency check.

**Mitigation.** Normalize ignored low bits using the existing alignment/address helper before checking the final byte. Apply the same rule to both map types. Retain required physical-width and overflow validation.

**Verification.** Boundary tests at the highest valid aligned IOPM/MSRPM base with all representative low-bit values, plus genuinely too-high bases. Compare at least one physical-hardware case so that ignored-bit and unconditional-validation assumptions are confirmed together.

## NS-14 — reduced SVM capability profile is externally recognizable

[SVM advertisement](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/advertise.rs:36) intersects native SVM capabilities with a supported subset. [CPUID rewriting](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/advertise.rs:130) also changes the ASID count, clears SKINIT, and removes SEV-related facilities other than SME while ordinary processor identity remains native.

A program that knows the exact physical CPU/firmware configuration, or recorded it before pulzar was installed, can compare these non-timing fields. A mismatch is a fingerprint. Without that baseline, features can vary for firmware, microcode, administrative, or platform reasons, so the fields alone are not universal proof of virtualization. Hiding a feature that is not correctly supported is preferable to claiming it and executing it incorrectly.

**Mitigation.** Implement additional exposed capabilities only with their full semantics, or provide a coherent explicitly selected virtual CPU profile. Audit related leaves and MSRs together. Neither selective bit clearing nor a fabricated coherent profile can guarantee that an observer with an external machine baseline sees no change.

**Verification.** Maintain a machine-readable CPUID/MSR capability consistency test covering SVM revision, feature bits, ASID limits, address widths, SEV/SME leaves, and the actual instructions/control bits accepted by nested validation.

## Areas that already have useful correctness infrastructure

These observations limit the scope of the findings; they are not a claim of exhaustive correctness.

- [SVM instruction decoding](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/extension.rs:65) distinguishes effective address size and instruction forms in 16-, 32-, and 64-bit execution. Shared next-RIP computation wraps by the current instruction-pointer mode. NS-09 concerns host-register restoration after that decoding, not a blanket failure to decode prefixes.
- [Virtual SVM MSRs](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/virtual_svm.rs:135) keep software SVME state, apply VM_CR.SVMDIS relationships, and validate host-save alignment/width. Those mechanisms should be reused when strengthening edge-case behavior.
- ASID zero is rejected for guest VMRUN, nonzero ASIDs are range checked and mapped, and the L1 INVLPGA path already has explicit ASID-zero handling. NS-10 concerns the separate L2 path.
- VMCB validation covers major CR0, CR4, EFER, DR6, DR7, CET, and PAE-PDPTE consistency conditions. NS-01 and NS-13 are specific holes, not evidence that validation is absent.
- Classic VMLOAD/VMSAVE registers are intentionally shared through the primary state's VMLOAD set and world switch. Not copying that set into every auxiliary VMCB is appropriate. The defects are operand selection/domain, not the mere presence of primary-state writes in that implementation.
- The guest NPT walker supports legacy PSE, PAE, Long4, and Long5 and has permission/reserved-bit handling. Composed tables have dirty-bit first-write trapping, GMET support, tracking, and resynchronization. NS-07/08 concern retaining mappings without repeating all obligations of a walk.
- Treating guest page-table accesses as writes for nested-fault permission purposes is consistent with AMD §15.25 when the separate read-only guest-page-table feature is not advertised. Do not change that behavior merely because the triggering guest instruction was a read.

## Unresolved candidates and explicit exclusions from confirmed findings

The following deserve targeted comparison with AMD Volume 3 or silicon. They should not be promoted to confirmed bugs from this audit alone.

1. **Zero VM_HSAVE_PA.** The virtual MSR can hold zero, but [VMRUN](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/vmrun.rs:81) rejects it. General SVM text requires a suitable host-save page without clearly establishing a universal zero-address ban; an explicit zero prohibition appears in an SNP-specific context. Determine whether ordinary non-SNP VMRUN with a backed physical-zero host-save page is legal on the target processor.
2. **Unaligned VMCB operands.** [Operand validation](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/svm_insn.rs:383) rejects the low 12 bits. Chapter 15's alignment requirement alone does not settle whether each instruction faults or ignores those bits. Check the full instruction-specific exceptions before reporting a discrepancy.
3. **SVM exception priority with software SVME disabled.** L0 physically forces SVME on while L1 sees it disabled. At CPL3 an SVM instruction might encounter hardware privilege checks before L0 can reproduce disabled-SVME #UD priority. The candidate needs instruction-specific exception precedence and a ring-3 hardware test.
4. **VGIF and #DB.** The outer software path suppresses breakpoint-origin #DB only when hardware VGIF is unavailable. The exact relation between real GIF, virtual GIF, and debug events needs silicon comparison. NS-06 deliberately isolates the classic software-GIF path.
5. **VM_CR side effects beyond storage.** DPD and DIS_A20M are stored/read back in [virtual SVM MSR state](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/virtual_svm.rs:146); INIT redirection is explicitly consumed elsewhere. Debug-port and A20 behavior depends on real processor/platform support, so a lack of obvious software use is not enough to prove a discrepancy.
6. **Live permission-map modification by another L1 CPU.** [MSRPM snapshot/rebuild](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/slot.rs:635) refreshes at nested entry. Determine what hardware guarantees when another CPU changes a bitmap during L2 execution, what synchronization is required, and whether the current tracking can update/force exit for the live merged map.
7. **EVENTINJ writeback.** [Reflection](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/reflect.rs:211) clears the recorded injection valid bit. The exact hardware writeback behavior should be checked before treating repeated-entry behavior as a bug. Do not infer it solely from the fact that the current core assumes consumption.
8. **Host-save memory contents.** AMD describes aspects of the physical host-save memory image as implementation dependent. Failure to expose a particular guessed memory layout is not a valid architectural finding. Test specified register restoration instead.
9. **Other CR3/reserved-bit entry rules.** Distinguish must-be-zero, ignored, and mode-specific bits. This report does not infer faults for every bit the implementation ignores.

More aggressive flushing is generally not an architectural discrepancy. Only missing an architecturally requested invalidation, bypassing required page-table side effects, or retaining an invalid translation is a finding here. No conclusion depends on timing, a missing timing optimization, or unpublished assumptions about hardware caches.

## Recommended implementation order

1. Restore the advertised intercept and state-transfer contracts: NS-01, NS-02, NS-03, NS-05, and NS-09. These have compact deterministic regression cases and can affect ordinary nested hypervisors.
2. Establish silicon-backed SVM operand and event tests, then correct NS-04 and NS-06; include all 16-/32-/64-bit forms and classic/VGIF modes.
3. Extend existing composed-table tests to reproduce NS-07/08 and verify NS-10's alternate-ASID cases. Reuse paging validation and invalidation infrastructure.
4. Address advertised capability and lifecycle coverage, NS-11/12, and fix NS-13's boundary check. Keep the external-profile limitation in NS-14 explicit.

The proposed tests are recommendations, not tests run by this audit. A passing Rust unit suite or a build alone would not establish correct hardware SVM semantics for these cases; the decisive verification is observable architectural behavior against a supported physical AMD baseline.
