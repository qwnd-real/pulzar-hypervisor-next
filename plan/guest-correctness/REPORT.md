# Pulzar guest correctness and non-timing observability audit

**10 October 2026 · revision `97faccae85a4481beb1d1ec7952d50cea177ef37`**

Pulzar is detectable without measuring execution time. The public diagnostic
VMMCALL ABI is already a direct unprivileged presence oracle. More important for
correctness, several paths can stop a guest processor, suppress valid instruction
effects, use state from the wrong nested level, omit MSR effects, or deliver
interrupts differently from the AMD machine the guest is told it has.
NPT also supplies no DMA boundary: on a platform where a guest-controlled device
can reach the reserved chunk, isolation fails beyond CPU-visible concealment.

This document records the identified defects, conditional risks, weaker
fingerprints, and unresolved validation targets, with current source evidence,
proposed mitigations, and checks for each. It is an audit and repair plan: no
production source was changed and no commit was created.

## Scope and how to interpret the results

The audit covers the default and `nested` builds: instruction emulation and
retirement; 16/32/64-bit execution; CPU/MSR state; memory and composed paging;
exceptions, APIC and AVIC; NVMe/Ethernet/PCI interposition; and firmware/platform
artifacts. The unfinished `vtpm` feature, its guest, and its TPM driver were
excluded.

Timing detection is excluded: no CPUID/RDTSC latency, clock drift, timer rate,
throughput, cache timing or statistical delay tests. Register availability and
readback, instruction/exception addresses, memory contents, non-cycle PMU events,
recorded sample addresses, interrupt ordering, and timer-register invariants are
architectural observations and remain in scope. A timestamp-related MSR appears
only where its access legality or advertised availability is the issue.

- **Critical, conditional:** a guest-controlled DMA device may read or corrupt
  host memory if platform DMA protection does not prevent it. This is an isolation
  boundary requiring platform work, not a universal working detector.
- **High priority:** guest-stop/corruption/isolation risk or a readily testable
  architectural contradiction. Preconditions still apply.
- **Medium priority:** narrower mode, feature, firmware phase, or more specialized
  observation; also significant gaps requiring a hardware comparison.
- **Low priority:** weak baseline-dependent fingerprints or uncommon boundaries.
- **Confirmed/source-confirmed:** the implementation and stated contradiction
  were established in source. This does **not** mean a Pulzar guest reproduction
  was executed.
- **Conditional/candidate/latent:** the body identifies the missing CPU/platform
  prerequisite, architectural proof, integration test, or reachable production
  caller. These must not be counted as universal working detectors.

Detection effort is reported separately. An ordinary process, a guest kernel,
a nested hypervisor, guest UEFI, and a guest controlling a DMA device have very
different powers. A changed CPU profile or memory map is weaker evidence than a
responding private ABI. An observer with a recorded native-machine baseline can
detect changes that an observer without that baseline cannot attribute uniquely.

In particular, **MEM-08/MEM-09 are latent API hazards without current production
callers**, MEM-10 lacks a complete guest trigger, MEM-C1 requires a native boundary
oracle, CTX-09 is an inherited-CET validation gap, and PLAT-06 is a lifecycle
coverage gap. Their inclusion records important limits of this audit; it does not
promote them to proven guest detectors. PLAT-07 concerns the outer QEMU fixture.
Mixed severity labels are placed in their higher band, with prerequisites retained.

AMD architectural claims were checked against the available text of *AMD64
Architecture Programmer's Manual*, Volume 2, publication 24593, revision 3.45,
July 2026. Device/model-specific and instruction-manual gaps are identified rather
than filled with assumptions. Existing older audit notes were used as a checklist;
findings here were checked against the revision above.

## Direct answers to the main questions

**RIP handling is substantially implemented, but not correct on every exit path.**
Normal instruction completion uses validated hardware nRIP (including zero) or a
full mode-aware decode, followed by common retirement. The old fixed-length
shortcut is no longer the general problem. Current problems include raw RIP
advancement when unsupported/refused MMIO is skipped, partial-operation outcomes
discarded by the caller, and feature-dependent AVIC fault-versus-trap
classification. Nested instruction paths also confuse selected versus primary
state. Legacy boundary behavior still needs an architectural native oracle.

**32-bit execution is not globally broken.** Hardware executes ordinary guest
code in its real mode, and the software decoder distinguishes compatibility,
32-bit, 16-bit and 64-bit code. Segment checks, narrow-index REP wrapping and
ordinary register merging are present. Concrete gaps include nested 32-bit CR8
source validation, AMD-specific decoder configuration, truncated host RAX after
address-size-overridden VMRUN, and mode-dependent memory/PDPTE behavior. Do not
assume that undocumented upper register bits must be preserved: local native
checks ruled out that blanket complaint.

**Some MSRs have real hardware-backed effects; others only appear to work.**
Guest PAT uses the hardware guest-PAT field; normal syscall and FS/GS-related
state is carried by VMLOAD/VMSAVE. Those should not be replaced with unnecessary
software shadows. In contrast, EFER validation disagrees with the existing
feature-aware policy, paging-relevant EFER and MTRR writes omit required
invalidation, and MTRR/routing shadows do not implement the requested effective
memory behavior. Guest/host ownership is incomplete for other physical-control,
debugging, sampling and model-specific registers. Correct readback is only one
part of correct virtualization.

**The emulator's error policy is a larger problem than its supported MOV subset.**
Unsupported valid instructions reaching a trapped BAR can become successful
no-ops, with wrong flags/registers or omitted device effects. The watched-RAM
path already has a native fallback for unsupported operations, so its limited
whitelist is not by itself the same defect. Fix instruction effects, restart
semantics and retirement together; simply adding more opcodes or hiding feature
bits does not repair that contract.

## Where detection is easiest, and where it is conditional

These are proposed guest checks backed by the source analysis, not executed
Pulzar reproductions. Use the detailed entry's exact preconditions.

| Observer / effort | Strong observations | Limits |
|---|---|---|
| Ordinary 64-bit process; trivial | Private diagnostic status from [CTX-01](#ctx-01) | Intentional ABI is already sufficient; [CTX-02](#ctx-02) can stop a CPU and is unsuitable as a casual live test |
| Guest kernel; a few legal operations | TPR low-nibble readback [APIC-02](#apic-02), APIC-base readback [APIC-03](#apic-03), MMIO flag effects [EM-01](#em-01) | Relevant software APIC/trapped mapping must be active |
| Guest driver; documented device queries | Same-register I/O/MMIO alias [DEV-19](#dev-19), current MAC write/read [DEV-01](#dev-01), NVMe identity forms [DEV-03](#dev-03) | Supported adopted controller and matching identity fields required |
| Guest L1 hypervisor; small conformance tests | Missing CPUID exit [NS-02](#ns-02), wrong L2 operand [NS-03](#ns-03), wrong returned shared state [NS-05](#ns-05) | `nested` build, controlled L1/L2 fixture |
| Guest kernel; specific CPU features | PMU mode filters [CTX-03](#ctx-03), GHCB access [MSR-01](#msr-01), PAE load-time fault [MEM-05](#mem-05) | Exact model legality and non-SEV GHCB reachability need the specified checks |
| Guest kernel; difficult fixture/interleaving | DMA isolation [MEM-01](#mem-01), NMI replay [APIC-04](#apic-04), NVMe publication [DEV-02](#dev-02) | Potentially severe, but hardware/domain/event setup is substantial |
| Guest firmware or known native baseline | Portal copy [PLAT-02](#plat-02), memory map [PLAT-03](#plat-03), boot evidence [PLAT-04](#plat-04) | Baseline artifacts have lower specificity than architectural contradictions |

## Recommended repair order

1. **Establish a DMA isolation boundary.** Host-owned IOMMU domains must exclude
   hypervisor memory before guest-controlled bus mastering. Treat this as urgent
   platform work when the guest is untrusted; CPU NPT permissions cannot supply it.
2. **Remove guest-triggered stops and silent instruction loss.** Handle unknown
   VMMCALL architecturally; validate guest-supplied VMCBs without stopping L0;
   preserve MMIO partial/committed outcomes; make fault/trap classification
   feature-aware. Route every actual software completion through common retirement.
3. **Establish complete CPU/MSR ownership.** Reuse the existing feature-policy
   and permission-map infrastructure. Cover guest-only/host-only controls, EFER
   legality and invalidation, MTRR effects, CPUID faulting, and PMU/LBR/IBS state.
   Decide explicitly whether diagnostic hypercalls belong in production.
4. **Repair nested architectural contracts.** Preserve L1-requested exits, use
   the running level's operands, distinguish address domains and raw saved
   registers, preserve shared state before changing VMCBs, and apply GIF rules
   before reflection as well as injection.
5. **Repair memory and event semantics.** Resolve software lazy-mapping misses,
   preserve correct fault provenance, use full validation during composed-table
   retention, and handle PAE/A20 differences. Correct NMI replay, ExtINT,
   APIC relocation/readback, AVIC register state, and physical interrupt ownership.
6. **Make device interposition protocol-complete.** Own completion publication,
   command limits, reset state and address translation; cover supported aliases
   and identity paths; constrain device matching to hardware actually implemented.
7. **Define deployment and lifecycle limits.** Preserve correct INIT state,
   handle inherited CPU state and firmware cleanup, specify power/SMM support,
   and acknowledge unavoidable artifacts against a trusted external baseline.

Use the existing crates, decoder options, state/retirement helpers, walkers,
MSRPM builders and invalidation machinery before adding abstractions. In
particular, a CPU capability must be advertised, validated, executed and reset
under one consistent policy. Dropping capability bits is a fallback with its own
fingerprint, not a substitute for required effects on features that remain exposed.

## Verification strategy

The eventual guest harness should record outcomes rather than durations: fault
vector/error code and saved RIP, GPRs/RFLAGS/DR6, memory and page-table bits,
interrupt ordering and APIC state, MSR readback plus effects, and device transaction
counts/publication. Compare the same controlled test on native AMD hardware and
under Pulzar, then run the relevant cases as L2. A QEMU-without-Pulzar baseline
separates outer-VM artifacts from Pulzar differences.

Cover 16-bit protected/real/v8086 where supported, 32-bit protected mode,
compatibility mode and 64-bit mode; paging off, legacy, PAE, long and supported
LA57; NRIPS/decode-assist on/off; software APIC/xAVIC/x2AVIC; vNMI/VGIF on/off;
single/multiple CPUs; and lifecycle transitions. Use synthetic device fixtures
and mock irreversible MSR controls before running destructive guest tests.

Passing existing unit tests or booting one OS does not validate these matrices.
No Pulzar guest boot or privileged guest experiment was run in this environment.

## Priority index

Severity ranks repair urgency and architectural impact. Detection effort and confidence remain separate. A high-severity conditional risk is not a confirmed universal detector. Overlapping mechanisms are cross-referenced in the detailed entries; identifiers count audit entries, not independent exploits.

| ID | Severity | Finding | Detection effort / prerequisites | Confidence |
|---|---|---|---|---|
| [MEM-01](#mem-01) | Critical, conditional | NPT concealment does not protect the chunk from device DMA | Guest controls a bus master and its DMA translation; platform dependent | High for the missing boundary; actual device reach requires hardware validation |
| [CTX-02](#ctx-02) | High | An ordinary unknown VMMCALL stops a vCPU in the default build | Trivial; CPL3, destructive outcome | Confirmed |
| [CTX-01](#ctx-01) | High | Public diagnostic hypercalls identify Pulzar and disclose host addresses | Trivial; CPL3 | Confirmed public ABI |
| [NS-01](#ns-01) | High | malformed EVENTINJ reaches L0's fatal invalid-entry handling | Small malformed-VMCB probe | High |
| [EM-01](#em-01) | High | Valid MMIO instructions become no-ops | Access to a trapped device mapping; usually guest kernel, or user mapping furnished by it; straightforward | Confirmed source path |
| [EM-03](#em-03) | Medium–high | Skipping an access bypasses debug/interruptibility retirement | TF or data breakpoint plus a skipped access; straightforward once EM-01 is reachable | Confirmed source path |
| [NS-02](#ns-02) | High | CPUID recall removes architecturally requested exits | Small two-execution probe | High |
| [NS-03](#ns-03) | High | L2 SVM operands come from the wrong RAX | Small register-sentinel probe | High |
| [NS-05](#ns-05) | High | nested exit loses state that VMRUN does not restore | Small CR2/DR6/PAT probe | High |
| [MSR-03](#msr-03) | High | EFER WRMSR does not use the existing feature-aware policy | CPL0, one unsupported-feature write; can stop guest | Confirmed |
| [MSR-05](#msr-05) | High | Successful MTRR writes omit an architecturally implicit full TLB flush | CPL0, stale-PTE test using an inactive range | Confirmed architectural omission |
| [APIC-01](#apic-01) | High | Extended-LVT AVIC traps can skip the next guest instruction | Easy ring 0; xAVIC and host SVM feature bit 27 | High, hardware-conditional |
| [APIC-02](#apic-02) | High | The software APIC path erases TPR subpriority | Easy ring 0; software APIC path | High |
| [APIC-03](#apic-03) | High | APIC_BASE relocation writes report success but do not move the APIC | Easy ring 0; xAPIC | High |
| [APIC-04](#apic-04) | High | An NMI interrupted during delivery can block its own replay forever | Moderate ring 0; no VNMI+VGIF and a first-touch NPT fault | High |
| [APIC-05](#apic-05) | High | RIP changes are not a valid IRET-completion detector | Moderate ring 0; no VNMI+VGIF | High |
| [APIC-06](#apic-06) | High | ExtINT delivery is incorrectly governed by APIC priority | Controlled legacy interrupt source and ring 0 | High |
| [APIC-07](#apic-07) | High | Legal LVT vectors silently fail, and passthrough devices can reach host exception gates | Ring 0 plus a controlled source; device capability dependent | High |
| [APIC-08](#apic-08) | High | Level-triggered interrupts in the top class lose their trigger and EOI semantics | Ring 0 and controlled level IOAPIC/LINT source | High |
| [CTX-03](#ctx-03) | High | PMU host/guest filters expose actual SVM execution mode | Simple CPL0, supported PMU | Confirmed missing mediation; hardware-dependent |
| [CTX-04](#ctx-04) | High | Guest branch-recording state is shared with host execution | CPL0, branch-recording hardware | Confirmed missing separation; observed addresses untested |
| [CTX-05](#ctx-05) | High | IBS sampling can collect host execution and addresses | CPL0, IBS hardware, sampling fixture | Confirmed missing separation; observed addresses untested |
| [DEV-01](#dev-01) | High | Current MAC writes do not read back; reset does not reproduce filter effects | Easy; adopted writable MAC registers | High |
| [DEV-02](#dev-02) | High | NVMe exposes completion before rewriting data | Hard; another observing vCPU | High mechanism; hardware scheduling dependent |
| [DEV-03](#dev-03) | High | NVMe identifies the same namespace differently through alternate forms | Easy; supported alternate Identify form | High |
| [DEV-04](#dev-04) | High | A legal batch of 17 Identifies exhausts tracking | Moderate; admin SQ/CQ capacity above 17 | High |
| [DEV-05](#dev-05) | High | PRP traversal uses CPU page size instead of NVMe CC.MPS | Moderate; CAP permits MPS above 4 KiB | High |
| [DEV-06](#dev-06) | High | Controller reset loses retained configuration and carries old CID filters into new queues | Moderate; documented controller reset | High |
| [DEV-07](#dev-07) | High | A no-op NSSR write destroys the queue shadow | Easy; CAP.NSSRS advertised | High |
| [DEV-08](#dev-08) | High | Ignoring CQ-head doorbells lets the observer miss an entire lap | Moderate/hard; independently consumed admin completions | High mechanism; integration validation needed |
| [DEV-10](#dev-10) | High | Device DMA addresses are treated as guest physical RAM | Moderate; nonidentity IOVA or supported controller memory | High |
| [DEV-11](#dev-11) | High | PCI relocation and lifecycle bypass fixed traps | Moderate; legal PCI relocation or new function | High |
| [DEV-14](#dev-14) | High | Vendor-only Ethernet matching is not a hardware support model | Hardware model dependent | High selection bug; model-dependent consequences |
| [DEV-19](#dev-19) | High | Intel indexed port I/O bypasses the MMIO overlay for the same register | Easy; Intel indexed I/O register alias | High for fixture; model-dependent hardware |
| [EM-02](#em-02) | High | The caller discards partial/committed outcome distinctions | A REP/device transfer plus later failure; more specialized | Confirmed error propagation; particular failure trigger needs integration test |
| [EM-04](#em-04) | Medium–high, nested | Nested 32-bit MOV-to-CR8 validates irrelevant high GPR bits | nested, L1 does not virtualize interrupt masking, compatibility/legacy r32 source with nonzero high half | High; native mode-transition premise verified |
| [EM-05](#em-05) | Medium–high, older hosts | The shared decoder does not select AMD semantics | nested CR8 route and missing hardware decode assist or missing NRIPS | Confirmed decoder experiment and source route |
| [MEM-02](#mem-02) | High | Lazy NPT misses are not resolved on ordinary software-memory paths | A valid emulated access reaches a RAM extent not previously populated | High for source path; practical allocation/ordering setup required |
| [MEM-03](#mem-03) | High | A refused nested page-table walk fabricates the wrong page fault | CPL0 maps one guest page-table level into the hidden zero facade | High |
| [MEM-04](#mem-04) | High, firmware phase | Execution of the exposed NX parameter page makes no progress | Guest firmware/boot code branches into the exposed parameter page before concealment | High |
| [MEM-05](#mem-05) | Medium–high | PAE PDPTE loading behavior reveals nested paging | CPL0 PAE test; no rare instruction or timing measurement | High, explicitly documented AMD behavior |
| [MEM-08](#mem-08) | High impact, latent API defect | Reclaimed NPT frames are reused without reestablishing the zero-table invariant | Requires release/unsink lifecycle and later table allocation; no current production caller found | High for local invariant failure; no current guest trigger established |
| [MEM-09](#mem-09) | High impact, latent API defect | Detached-frame reclamation is not tied to the barrier that covers it | Concurrent detaching mutations; same currently unused lifecycle paths | High for missing lifetime association; controlled interleaving test needed |
| [MEM-10](#mem-10) | Medium–high, restricted reachability | Software NPT lookup silently ignores GPA bits above bit 47 | A software physical-memory caller accepts the high GPA; ordinary guest walks often reject it earlier | High for arithmetic/API defect; no complete current detector established |
| [MEM-C1](#mem-c1) | Medium–high candidate | A split non-64-bit linear operand can continue above 4 GiB | Compatibility mode or unpaged mode, nonzero segment base, intercepted access | High for source arithmetic; native boundary oracle still required |
| [MSR-01](#msr-01) | High | A guest-only GHCB MSR is left reachable | CPL0, one safe RDMSR on a supporting CPU | Confirmed missing intercept; ordinary non-SEV accessibility needs target-hardware validation |
| [MSR-02](#msr-02) | High | Physical-control MSRs are passed through without an ownership contract | CPL0; impact depends on model and firmware locks | Confirmed forwarding policy; individual effects platform-dependent |
| [MSR-04](#msr-04) | High | EFER paging-state changes dirty the VMCB but do not flush translations | CPL0, controlled translation/permission test | Confirmed architectural omission; stale-translation manifestation needs hardware |
| [MSR-06](#msr-06) | High | CPUID ignores HWCR.CpuidUserDis | CPL0 setup, CPL3 observation; simple feature-gated test | Confirmed |
| [MSR-07](#msr-07) | High | CPUID uses physical APIC state for fields that should follow the virtual APIC | CPL0 APIC mode change; cheap comparison | Confirmed for 8000001Eh; extended bit alias also needs CPU-table confirmation |
| [MSR-08](#msr-08) | High | The default disabled-SVM profile still promises STGI/SKINIT it rejects | CPL0 STGI; no measured launch needed | Confirmed on applicable feature profiles |
| [MSR-09](#msr-09) | High / medium to observe | MTRR and routing writes only affect readback | CPL0 plus device/coherence fixture | Confirmed missing effects; observable result platform-dependent |
| [NS-04](#ns-04) | High | classic VMLOAD/VMSAVE use the wrong physical address domain | Nonidentity NPT and two backing pages | High; silicon comparison still needed |
| [NS-06](#ns-06) | High | software L2 GIF does not consistently control events | Event synchronization or debug-register probe | High for the source mismatch; event routing needs hardware tests |
| [NS-07](#ns-07) | High | composed NPT resynchronization can preserve invalid entries | Requires an unsynchronized tracked page and explicit flush | High for the predicate defect; end-to-end reproduction pending |
| [APIC-09](#apic-09) | Medium | A legal x2APIC-to-xAPIC cycle breaks physical logical destinations | Ring 0 plus logical device-interrupt source | High |
| [APIC-10](#apic-10) | Medium | Global APIC disable does not stop virtual NMI IPIs | Easy ring 0 on two CPUs | High source confidence; native model acceptance still needs verification |
| [APIC-11](#apic-11) | Medium | A guest-configured AMD error NMI is never raised | Easy ring 0; AMD LVT message-type behavior | High |
| [APIC-12](#apic-12) | Medium | SMI delivery is deliberately absent behind successful guest programming | Ring 0; firmware-specific observable SMM handler | High code confidence; platform-dependent detection |
| [APIC-13](#apic-13) | Medium | xAVIC LVT readbacks are stale after asynchronous physical state changes | Ring 0 and controlled PMI/LINT source; xAVIC | High |
| [APIC-14](#apic-14) | Medium | xAVIC lets absent register slots act like backing RAM | Easy ring 0; xAVIC and host-feature conditions | High |
| [APIC-15](#apic-15) | Medium | Lowest-priority delivery ignores AMD arbitration and focus | Ring 0 and at least two CPUs; validate model behavior | High code/spec discrepancy; model-qualified |
| [CTX-06](#ctx-06) | Medium | INIT/SIPI is treated as a fresh RESET and loses preserved state | CPL0, second CPU + startup trampoline | Confirmed |
| [CTX-07](#ctx-07) | Medium | INIT leaves resident DR0-DR3 values behind | CPL0, second CPU + startup trampoline | Confirmed source/spec mismatch; guest test outstanding |
| [CTX-08](#ctx-08) | Medium | Initial SPEC_CTRL is lost on CPUs with automatic SVM virtualization | Controlled firmware, supported SPEC_CTRL | Confirmed initial-state gap |
| [CTX-09](#ctx-09) | Medium | CET-enabled inherited firmware state has no complete transition | CET-enabled firmware | Validation gap |
| [DEV-09](#dev-09) | Medium | Completion acquisition still reads payload before status validity | Hard; split DMA publication | High missing acquisition sequence; manifestation conditional |
| [DEV-12](#dev-12) | Medium | Realtek MMIO adoption uses BAR0 even when BAR0 is port I/O | Fixture/real controller with BAR0 I/O | High |
| [DEV-13](#dev-13) | Medium | Alternative factory identity surfaces are still native | Easy; documented alternative identity interface | High coverage gap; detector conditional |
| [DEV-15](#dev-15) | Medium | Realtek EEPROM parsing assumes padding and ignores access mode | Easy on an adopted supported serial EEPROM | High; latent on fixture |
| [DEV-16](#dev-16) | Medium | Writable EEPROM effects are hidden behind an immutable snapshot | Hard; supported writable EEPROM, disposable fixture | High state omission; device conditional |
| [DEV-18](#dev-18) | Medium | Adoption starts from fictitious disabled queues; failures can leave partial interposition | Custom boot path or adoption failure | High |
| [DEV-20](#dev-20) | Medium | Two distinct valid MAC suffixes produce exactly the same replacement | Hard; two particular valid original MAC suffixes | Confirmed by compiled crate |
| [EM-06](#em-06) | Medium | F2 MOVS behavior differs from the audit Ryzen | Trapped device operand; kernel or supplied user mapping; easy controlled comparison | Native MOVSB behavior verified on audit machine; not claimed universal architectural guarantee |
| [EM-07](#em-07) | Medium, conditional | Watched-page writes omit alignment checking | nested, watched guest RAM mapped to CPL3, CR0.AM/RFLAGS.AC; NPF wins before guest #AC | Missing check confirmed; target CPU exception ordering unverified |
| [MEM-06](#mem-06) | Medium, device dependent | Passthrough MMIO cannot serve as the other emulated memory operand | Legal move between a trapped region and an unregistered device register | High for path; transaction legality must be established for the device |
| [MEM-07](#mem-07) | Medium, platform dependent | A20 control is stored or forwarded without a guest address-mask model | Real mode and a functioning platform A20 gate | High for missing implementation; unsuitable as a universal detector |
| [MSR-10](#msr-10) | Medium | VM_CR.R_INIT works only in the nested build | CPL0 on two vCPUs | Confirmed; nested path already implements it |
| [MSR-11](#msr-11) | Medium | TSC_RATIO availability disagrees with the default CPUID profile | CPL0, one RDMSR; no time measurement | Confirmed on TscRateMsr CPUs |
| [MSR-12](#msr-12) | Medium | AVIC doorbell write access is replaced with GP unconditionally | CPL0, legal-value WRMSR in a disposable fixture | Confirmed handler behavior; native availability should be verified by CPU model |
| [NS-08](#ns-08) | Medium | L1 NPT Accessed-bit clearing can disappear | Requires retained composed mappings and A-bit sampling | High for the predicate defect; end-to-end reproduction pending |
| [NS-09](#ns-09) | Medium | a32 VMRUN restores a truncated host RAX | One prefixed VMRUN | High |
| [NS-10](#ns-10) | Medium | L2 INVLPGA invalidates only the currently selected context | Requires a cached translation in another ASID | High source confidence; legal target cases need hardware comparison |
| [NS-11](#ns-11) | Medium | five-level L1 NPT is advertised but composition stops at 2^48 | LA57 and physical address width above 48 bits | High, hardware conditional |
| [NS-12](#ns-12) | Medium | nested VMRUN is rejected before the firmware handover | UEFI SVM application | High |
| [PLAT-01](#plat-01) | Medium | Portal notifications trust marker values rather than their origin | Guest UEFI before EBS | Confirmed trust gap |
| [PLAT-02](#plat-02) | Medium | Guest UEFI can inspect and retain the portal and hooked boot table | Guest UEFI; retain a copy | Confirmed exposure; cleanup failure conditional |
| [PLAT-06](#plat-06) | Medium | Suspend/resume and SMM require an explicit supported-platform boundary | Power/SMM hardware fixture | Coverage gap, not a demonstrated failure |
| [APIC-16](#apic-16) | Low | Current timer count can be larger than the guest's initial count | Easy ring 0 and sufficiently small nonzero initial count | High |
| [DEV-17](#dev-17) | Low | The transform is recognizable, only superficially format preserving, and not collision free | Known original identity or model-specific consistency knowledge | High algorithm facts; heuristic detection |
| [NS-13](#ns-13) | Low | permission-map bounds are checked before dropping ignored bits | Physical-width boundary VMCB | High |
| [NS-14](#ns-14) | Low | reduced SVM capability profile is externally recognizable | CPUID plus trustworthy same-model baseline | High for the changed profile; not standalone proof of virtualization |
| [PLAT-03](#plat-03) | Low | A distinctive persistent reservation changes the memory map | Firmware/kernel memory-map baseline | Fingerprint, not unique proof |
| [PLAT-04](#plat-04) | Low | Boot files, parent-image relationships, and measured boot persist | ESP/firmware access or trusted baseline | Boot artifacts; measurements platform-dependent |
| [PLAT-05](#plat-05) | Low | Logging shares guest-visible hardware; quiet does not skip probing | UART access / initial display | Configuration-dependent fingerprint |
| [PLAT-07](#plat-07) | Low | The QEMU fixture has independent outer-hypervisor fingerprints | Ordinary guest in QEMU fixture | Outer VM, not a bare-metal Pulzar defect |

## Critical priority findings

<a id="mem-01"></a>

### MEM-01 — NPT concealment does not protect the chunk from device DMA

**Priority: Critical, conditional. Access/effort: Guest controls a bus master and its DMA translation; platform dependent. Confidence: High for the missing boundary; actual device reach requires hardware validation.**

**Expected versus actual.** NPT translates CPU guest-physical accesses. A PCIe bus master ordinarily emits transactions in a device DMA address domain, subject to the IOMMU if one is configured; the CPU's NPT is not that translation. Pulzar passes the hardware through and relies on the NPT map to substitute a zero page for its own chunk. An adversarial guest with a usable bus master can therefore have a different view from a CPU load if its DMA domain still reaches the real chunk.

**Evidence.** [NPT's documented identity/zero-facade policy](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:79), [chunk registration](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:387), and [shadow leaf encoding](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/tree/entry.rs:254) only affect processor page tables. [Partition initialization](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/partition/src/lib.rs:120) establishes NPT/composition and devices; the audited platform and memory code has no IOMMU/IVRS domain manager or DMA protection setup. PCI access keeps [device bus mastering live](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/pci/src/lib.rs:329). Searching the non-TPM crates for `IOMMU`, `IVRS`, `IVHD`, and DMA-protection setup found no implementation.

**Non-timing observation.** In a controlled test environment, compare a CPU read of a candidate reserved page with the bytes a configured device can read from the corresponding DMA address into guest-owned output. A CPU sees zeroes; an unrestricted device may see the real image, VMCB, page tables, or other host data. Device writes can corrupt the hypervisor. The consequence is therefore stronger than a recognizable reservation. No such operation was performed by this audit.

**Limits.** Existing firmware DMA protection, a guest-configured IOMMU, device address-width limits, protected firmware regions, or unavailable bus masters may block a particular probe. Absence of an IOMMU implementation in Pulzar is not proof that every machine starts with identity DMA. Conversely, trusting a guest-owned IOMMU configuration does not establish a boundary against that guest if the guest can replace or disable it.

**Mitigation.** Establish host-owned AMD IOMMU domains before guest-controlled bus mastering. Exclude host-owned frames and explicitly map guest DMA buffers; account for device aliases, peer-to-peer routes, ATS/PASID/device translation caches, firmware-reserved regions, and device reset/hotplug. Keep the IOMMU's MMIO/control tables protected from guest reconfiguration, or virtualize a guest-visible IOMMU and compose its translations. Treat interrupt remapping as a related but distinct boundary. The device drivers must interpret DMA addresses through the same domain instead of assuming CPU GPA equals DMA address.

**Verification.** Add a domain/map model test proving host frames are never included, then use an isolated hardware fixture and an inert test frame to verify device reads/writes are blocked while ordinary guest DMA still works. Exercise reset/re-enable and attempted guest remapping. This is a substantial platform feature, not something a CPUID bit or NPT permission change alone can repair.


## High priority findings

<a id="ctx-02"></a>

### CTX-02 — An ordinary unknown VMMCALL stops a vCPU in the default build

**Priority: High. Access/effort: Trivial; CPL3, destructive outcome. Confidence: Confirmed.**

**High severity; one unprivileged instruction can stop execution; confirmed.**

[crates/exits/src/lib.rs:533-550](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:533) injects #UD for a stray call only when
`self.nested.is_some()`. With nested disabled it returns `Flow::Leave`. The
underlying hardware VMCB has EFER.SVME forced on and intercepts VMMCALL, so a
guest process can reach this branch even though the virtual SVM personality says
it is disabled. A legal guest exception-recovery path becomes a stopped processor.
This is primarily an availability/correctness bug; observing a machine hang is a
worse test than the harmless oracle in CTX-01.

**Mitigation:** Reuse the existing nested branch's #UD injection for all unknown
calls, preserving RIP and architectural exception priority. A failed portal
protocol must not make an arbitrary process's instruction fatal to the machine.

**Validation:** Controlled guest #UD handler around an unknown VMMCALL on every
vCPU and in each build. Verify the saved RIP and that the next instruction runs
after the handler advances it. Do not execute this probe on an unsaved live guest.

<a id="ctx-01"></a>

### CTX-01 — Public diagnostic hypercalls identify Pulzar and disclose host addresses

**Priority: High. Access/effort: Trivial; CPL3. Confidence: Confirmed public ABI.**

**High severity; trivial detection from a 64-bit unprivileged process; confirmed.**

[crates/exits/src/hypercall.rs:17-35](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/hypercall.rs:17) explicitly permits every CPL, including L2.
Its `exit` at lines 87-123 dispatches by the command register, returns a recognizable
status, and retires the instruction. [crates/hypercall/src/lib.rs:83](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hypercall/src/lib.rs:83) defines the
public `PULZ` selector; lines 265-282 return version/command/alignment/size errors
before accessing a buffer. A caller can therefore get an identifying response
without even supplying writable memory. The APIC/nested dumps additionally publish
physical addresses of host backing pages, VMCBs, permission maps, and composed
tables (`hypercall.rs:27-35`, dump filling functions).

The architectural default for an unhandled VMMCALL is an exception, not a Pulzar
status. CPUID concealment cannot coexist with this intentionally public ABI as a
claim of undetectability. CPL checking alone would only restrict detection to the
kernel; a magic selector or version is not authentication. Readable address values
are a disclosure, not by themselves proof that the guest can dereference the pages.

In nested execution the selector also overrides L1's requested VMMCALL intercept:
[crates/nested/src/handle.rs:134-151](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/handle.rs:134) returns `Answer::Hypercall` before testing
whether L1 requested reflection. An arbitrary L1 that counts or interprets every
VMMCALL therefore misses a required exit when L2 supplies this selector. L1 has
not agreed to reserve a word for L0's private ABI. This shares NS-02's broader
principle that private optimizations/protocols cannot suppress requested exits.

**Mitigation:** Make diagnostic exposure an explicit development-build policy.
Exclude the ABI from a production configuration that requires transparency, with
unrecognized calls taking the architecture's exception. Keep a boot-only portal
protocol restricted to its valid lifecycle and origin, and revoke it after use.
If diagnostics must stay available, document the resulting presence oracle and
remove host addresses from guest-readable structures unless they are necessary.

**Validation:** Try valid and wrong-version selector words at CPL3/CPL0 and in L2,
including a zero-capacity buffer. Production must take the expected fault at the
original RIP without modifying output memory; development must return its ABI
consistently. Also test the negative case of a random command.
For nested execution, enable L1's VMMCALL intercept and verify L1 receives the
exit regardless of L2's RAX selector, unless an explicit nontransparent diagnostic
contract intentionally says otherwise.

<a id="ns-01"></a>

### NS-01 — malformed EVENTINJ reaches L0's fatal invalid-entry handling

**Priority: High. Access/effort: Small malformed-VMCB probe. Confidence: High.**

The injection validator rejects a type-3 event only when `Vector::is_exception()` is false. That helper accepts every vector below 32, including vector 2. AMD §15.20, pp. 552–553, explicitly requires `VMEXIT_INVALID` for type-3 vector 2: NMI is not an exception-type injection.

Evidence:

- [Injection validation](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/invalid.rs:694) checks the broad helper at line 701.
- [Vector classification](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/descriptors/src/vector.rs:103) is a numeric `< 32` test.
- [Nested validation](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/vmrun.rs:188) accepts this VMCB; [merge](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/merge.rs:359) carries its injection into the hardware VMCB.
- [Hardware entry result](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:578) converts hardware INVALID into `VcpuError::Invalid` before the nested exit callback can reflect it. [Exit-loop handling](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:257) treats INVALID as an L0 mistake.

**Non-timing probe.** Prepare an otherwise valid VMCB with EVENTINJ.Valid=1, Type=3, Vector=2. A physical SVM processor must return `VMEXIT_INVALID` to its host. Pulzar's software validation accepts it, after which the hardware rejection takes L0's error path instead of returning the expected nested exit. This is an availability/correctness defect in addition to a discriminator; no memory-isolation escape is claimed.

**Mitigation.** Give event-injection validation its own architecturally accurate predicate rather than changing a general interrupt-vector classification without checking its callers. Explicitly reject vector 2 as an exception injection. Audit other processor-defined/reserved vectors against the actual SVM rules rather than assuming that every reserved vector must be rejected. Add a defensive path that can reflect a hardware INVALID caused by guest-provided VMCB state to L1. Preserve diagnostics for genuine L0-generated invalid combinations so the fallback does not hide merge bugs.

**Verification.** Unit-test the validator with valid exception, NMI, reserved-type, type-3 vector 2, and mode-dependent #BR cases. Run a hardware differential VMCB-injection test and assert that L1 continues after receiving INVALID.

<a id="em-01"></a>

### EM-01 — Valid MMIO instructions become no-ops

**Priority: High. Access/effort: Access to a trapped device mapping; usually guest kernel, or user mapping furnished by it; straightforward. Confidence: Confirmed source path.**

**Evidence.** [crates/emulate/src/mov.rs:156](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mov.rs:156) is a whitelist of MOV/MOVZX/MOVSX, selected SSE and non-temporal moves. `mov.rs:304` returns `EmulateError::Unsupported` for every other encoding. [crates/emulate/src/mmio/mod.rs:824](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mmio/mod.rs:824) chooses string moves or this whitelist. [crates/exits/src/npf.rs:210](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/npf.rs:210) dispatches, and `npf.rs:217` sends all errors to `unserviceable`. That function only distinguishes architectural faults (`npf.rs:308`); every other error reaches `step_over` at `npf.rs:319`. `step_over`, at `npf.rs:359`, decodes the length and writes RIP at `npf.rs:369` without performing the instruction. AVIC's software MMIO path shares this handling ([crates/exits/src/avic.rs:224](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/avic.rs:224)).

**Expected versus actual.** A device can constrain bus access size and alignment. That does not make every non-MOV instruction accessing that bus transaction architecturally undefined. For example, a valid aligned `TEST dword ptr [device_register], 0` performs a read and must set ZF=1 and CF=OF=0 regardless of the register's returned value. Pulzar's fallback leaves those flags unchanged. `CMP`, ordinary ALU reads with memory source, and `MOVBE` can similarly produce visible CPU-side discrepancies. Writes such as an allowed aligned `XCHG`, arithmetic update, or an available AVX store are not performed. A read into an unsupported register family leaves the old destination value. `CMPS` and `SCAS` are not among the supported string forms.

This is not a claim that every device accepts every read-modify-write, vector, unaligned or locked access. In particular, APIC access rules and individual device BAR rules matter. The strongest test uses a real device's documented harmless 32-bit read register and an instruction that generates that supported read. The `TEST ...,0` flags do not depend on undefined returned data. Use a device whose full BAR is trapped; a write-only trap will not intercept an ordinary read.

**Conceptual detection test.** Map a trapped, readable device register. Seed CF=1, OF=1, ZF=0; issue aligned `TEST dword ptr [reg],0`; capture flags immediately. The architecture requires CF=OF=0, ZF=1. Repeat using `MOV eax,[reg]; TEST eax,0` as a reference that should be equivalent in register effects. No elapsed time is needed. Extend the test to a documented device write with a benign readback, avoiding registers that initiate I/O.

**Proposed mitigation.** Remove the assumption in `npf.rs:273-290` that a trapped region makes all unsupported instruction forms undefined. Separate instruction semantics from admissible device transactions. Extend emulation to the actually reachable read/ALU/atomic/string families, preserving flags and register effects, or provide a synchronized native-execution fallback where device identity and isolation requirements permit it. The watched-RAM emulator already implements some ALU calculations, but its CAS-based memory update cannot simply be reused against arbitrary MMIO: a device read may consume data, and a bus transaction needs the device's explicit semantics. A deliberate unsupported-device access policy must still implement required CPU-side retirement and must not silently suppress a valid instruction.

**Validation.** Differential instruction matrices over a benign test peripheral: operand widths, read/write direction, prefixes, register destinations, flags, access counts, side effects and exception frames. Validate actual transaction counts, not merely final memory values. Passing MOV-only unit tests does not cover this policy.

<a id="em-03"></a>

### EM-03 — Skipping an access bypasses debug/interruptibility retirement

**Priority: Medium–high. Access/effort: TF or data breakpoint plus a skipped access; straightforward once EM-01 is reachable. Confidence: Confirmed source path.**

**Evidence.** [crates/exits/src/npf.rs:359-373](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/npf.rs:359) only assigns the decoded RIP. It never invokes `emulate::Retirement`, unlike [crates/exits/src/instruction.rs:27-29](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/instruction.rs:27). Normal retirement clears RF at [crates/emulate/src/retire.rs:143-145](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/retire.rs:143), updates DR6 at `retire.rs:148-155`, produces `Outcome::DebugTrap`, and clears the saved interrupt shadow at `retire.rs:216-220`. The skipped path is used for all EM-01/02 failures and `Outcome::Refused` writes to hidden memory (`npf.rs:47`).

**Expected versus actual.** A successfully executed/skipped instruction still has an architectural completion boundary. With TF set and BTF clear, the guest must receive its single-step event at that boundary; instead, Pulzar resumes at the next instruction, so a later hardware step may report a different RIP. Data watchpoints associated with the skipped memory operation are absent. RF and an existing STI/MOV-SS interrupt shadow can remain live for an extra guest instruction.

**Conceptual test.** Arrange a controlled trapped access that reaches the fallback, enable TF, and put two distinct marker instructions after it. Capture the exception frame and compare the address to the instruction immediately after the access. For shadow behavior, observe which marker has executed when a pending interrupt handler runs; compare instruction ordering, not time.

**Proposed mitigation.** Every intentionally completed instruction must go through the common retirement API, including a device-defined ignored write. Do not use retirement to hide EM-01: first implement the instruction's effects, then retire exactly once. Faults and retries retain RIP, RF and shadow according to architectural rules. Already-completed AVIC traps continue to avoid a second retirement.

**Validation.** TF, RF, data breakpoints, debug masks and STI/MOV-SS shadow combinations on normal MMIO, ignored-device writes, hidden-memory writes and partial REP. Check DR6, exception-frame flags/RIP and observable instruction order.

<a id="ns-02"></a>

### NS-02 — CPUID recall removes architecturally requested exits

**Priority: High. Access/effort: Small two-execution probe. Confidence: High.**

[Exit selection](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/handle.rs:117) checks the response cache even when routing has already concluded `Routed::Reflect`. A matching cached response becomes `Answer::Recalled`. [The inner exit handler](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/inner.rs:177) applies the answer directly rather than running L1's intercept handler.

[Recall implementation](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/recall.rs:128) remembers questions and learns answers after L1 resumes the L2 at the expected RIP without an injection. Its question contains leaf/subleaf, selected execution state, and CPL; its answer stores the CPUID output registers. This cannot establish that an arbitrary L1 exit handler has no other effects. L1 may count exits, return a new answer each time, update shared memory, change other registers or flags, or use intercepted CPUID as a synchronization operation. AMD's instruction-interception contract in §15.8 does not allow L0 to omit the exit because a previous response happened to match.

**Non-timing probe.** L1 requests CPUID interception. L2 executes the same CPUID twice. L1 increments a shared counter on every intercept and returns an incrementing value. Both invocations must reach L1. A recalled second answer changes the counter and register results without measuring elapsed time.

**Mitigation.** Always reflect a CPUID for which L1 requests interception. A cache can serve only L0-owned answers or an explicitly negotiated interface in which L1 agrees to pure, cacheable responses. Guest behavior cannot supply that agreement implicitly.

**Verification.** Add an integration test in which repeated identical CPUID questions have intentionally different answers and independent shared-memory effects. Check that both exits are reflected, and that L1 modifications outside EAX/EBX/ECX/EDX survive.

<a id="ns-03"></a>

### NS-03 — L2 SVM operands come from the wrong RAX

**Priority: High. Access/effort: Small register-sentinel probe. Confidence: High.**

[SVM extension dispatch](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/extension.rs:72) obtains the effective address with `decoded.address_size.truncate(vcpu.primary_save().rax)`. The primary save area belongs to L1. [The L2 handler](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/inner.rs:216) uses this same dispatch for SVM operations not intercepted by L1. The selected save area, accessible through `vcpu.save()`, belongs to the currently running level; [VMCB selection](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:470) makes this distinction explicit.

**Non-timing probe.** Put distinct addresses A and B in L1 and L2 RAX. Allow L2 VMLOAD or VMSAVE to execute without an L1 intercept. The instruction should use L2's B. It instead operates on the address derived from L1's A. A VMSAVE can modify the wrong L1-visible page; a VMLOAD can load the wrong syscall/segment-related state. INVLPGA also receives the wrong address, although NS-10 currently discards that address later.

**Mitigation.** Read RAX from the currently selected guest state, using the existing selected-state accessor. Apply effective address-size truncation only to that operand. Audit other primary-state reads in shared L1/L2 exit helpers by semantic ownership, without mechanically replacing primary-state access that intentionally represents shared state.

**Verification.** Exercise L1 and L2 VMLOAD/VMSAVE with different RAX values under 16-, 32-, and 64-bit effective address sizes. Fill source pages with different VMLOAD-set sentinels and use canaries around destination pages.

<a id="ns-05"></a>

### NS-05 — nested exit loses state that VMRUN does not restore

**Priority: High. Access/effort: Small CR2/DR6/PAT probe. Confidence: High.**

[Nested reflection](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/reflect.rs:115) selects `BlockId::Primary` at line 117 and then calls `resume_guest()`. [That helper](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/reflect.rs:226) starts with `let ran = *vcpu.save()`, which now reads L1's saved state, not the L2 state that just ran. Assignments intended to copy L2 DR6, CR2, SPEC_CTRL, and non-NPT PAT into L1 consequently copy old L1 values back to themselves.

AMD §15.5.1 and §15.6 distinguish VMRUN-loaded guest state from state restored on VMEXIT. CR2 and DR6 are not restored from host state. §15.25.2, p. 570, explicitly describes CR2 as not replicated. With nested paging disabled, PAT is also shared rather than independently exchanged. Pulzar's own helper documents this intended sharing. SPEC_CTRL must follow the exposed virtualization capability: pulzar hides the separate facility from L1 and initializes L2 from L1's shared value, so retaining the L2-written value is part of that model.

**Non-timing probe.** L1 sets CR2 to A; L2 writes CR2=B and exits through an L1-requested intercept. L1 must observe the post-L2 shared value B. Repeat with architecturally writable DR6 bits, and with PAT in an NPT-disabled L2. A SPEC_CTRL readback test should use only bits supported by the actual processor.

**Mitigation.** Capture the small set of architecturally shared L2 fields before changing the selected VMCB, then explicitly pass them to the L1-resume helper. Retain mode-specific PAT handling and applicable clean-bit updates. Avoid copying a whole VMCB merely to preserve a few fields.

**Verification.** Unit-test the restore helper with deliberately different primary and auxiliary values, followed by integration tests covering normal reflection, injected/reflected exits, NPT on/off, and single stepping. Verify independent L1 host state is restored while intentionally shared state persists.

<a id="msr-03"></a>

### MSR-03 — EFER WRMSR does not use the existing feature-aware policy

**Priority: High. Access/effort: CPL0, one unsupported-feature write; can stop guest. Confidence: Confirmed.**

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

<a id="msr-05"></a>

### MSR-05 — Successful MTRR writes omit an architecturally implicit full TLB flush

**Priority: High. Access/effort: CPL0, stale-PTE test using an inactive range. Confidence: Confirmed architectural omission.**

**Evidence.** [Mtrrs::write](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:232) updates fields only. [The caller](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:697) applies normal instruction completion and resumes. No translation invalidation is requested.

**Architecture.** APM2 §5.5.3, printed page 161, lists updating an MTRR with WRMSR as an implicit invalidation of the entire TLB, including global pages. §15.16.1 says an intercepted guest action does not perform its flush: the VMM owes it.

**Non-timing observation.** Map virtual address X to frame A and access it. Change X’s PTE to frame B without a separate invalidation. Perform a legal changed write to an unused variable-range base while its mask remains invalid. Then access X. The native MTRR WRMSR is the invalidation point; Pulzar can retain A. Keeping the range invalid avoids changing the actual memory type while testing the independent TLB side effect. Repeat with a global mapping and controlled processor placement. Eviction may conceal a failure, so a single correct read does not establish correctness.

**Mitigation.** Have the MTRR write result identify architectural invalidation effects and queue a full guest translation flush, including globals and every virtual ASID belonging to this exposed machine on the affected processor. APM2 §15.16.1 explicitly includes all ASIDs for MTRR modifications; flushing only the primary/current context leaves retained nested contexts stale. Reuse the existing `Vcpu::flush()` behavior, which already selects a full flush when auxiliary blocks exist ([crates/vcpu/src/vcpu.rs:648](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:648)), rather than adding a second invalidation subsystem. Distinguish actual MTRR writes from unrelated SYSCFG fields instead of flushing on every claimed MSR read. Faulting writes must not mutate the shadow.

**Validation.** State/effect tests plus the inactive-range stale-PTE test on hardware. Include writes whose value is unchanged if the model specifies invalidation for that operation; do not silently optimize away an architectural side effect.

<a id="apic-01"></a>

### APIC-01 — Extended-LVT AVIC traps can skip the next guest instruction

**Priority: High. Access/effort: Easy ring 0; xAVIC and host SVM feature bit 27. Confidence: High, hardware-conditional.**

**Expected.** Table 15-22 distinguishes fault-like accesses from trap-like accesses. On a host advertising `CPUID.8000000A.EDX[27]` (`EXT_LVT_OFFSET_FAULT_CHANGE`), writes to extended-LVT offsets `0x500..0x570` are traps: the instruction has already completed and guest RIP is already after it. Clearing the guest's advertised APIC extension does not change the host's AVIC hardware behavior.

**Actual.** `Register::avic_access` always classifies `0x480..=0xFFF` as `AvicAccess::Fault`, without consulting this host feature: [crates/vlapic/src/face/table.rs:311](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/face/table.rs:311), [crates/vlapic/src/face/table.rs:330](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/face/table.rs:330). The feature is represented at [crates/processor/src/svm.rs:145](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/processor/src/svm.rs:145) but is not used by this classifier. [crates/exits/src/avic.rs:120](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/avic.rs:120) supplies that answer to `Answer::of`; an xAVIC fault takes `Answer::Memory`, which calls the MMIO emulator. It decodes at the already advanced RIP and validates that next instruction against the old APIC access. A normal unrelated instruction fails that test; [crates/exits/src/npf.rs:296](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/npf.rs:296) treats the failure as a disposable device access, and [crates/exits/src/npf.rs:359](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/npf.rs:359) decodes and advances over the next instruction. [crates/emulate/src/lib.rs:267](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/lib.rs:267) deliberately does not trust nRIP for AVIC exits, so this second advance is obtained from the following instruction's bytes.

**Probe.** On a host with the feature and with xAVIC active, execute an aligned 32-bit store to LAPIC offset `0x500`, immediately followed by `inc` of a general register or a store to an ordinary RAM sentinel. The following instruction must execute even if the extended register is considered unavailable to the guest. Here the following instruction can be skipped. Use a supported aligned access and an ordinary RAM sentinel; undefined APIC access widths are unnecessary. On hosts without bit 27, the same store faults before execution and the sequence takes a different path.

**Mitigation.** Make trap/fault classification depend on the *host hardware's* extended-LVT behavior as well as the actual VMCB acceleration state. Treat a trap as completed even when guest policy declines its register effect. Restore the backing slot to the guest-visible value and record any guest-appropriate error without running the emulator at the next RIP. If the hidden extension cannot be contained while xAVIC is active, demote before allowing the problematic hardware behavior. Add a feature-matrix test and a guest sequence asserting both register behavior and execution of the instruction immediately after the access.

<a id="apic-02"></a>

### APIC-02 — The software APIC path erases TPR subpriority

**Priority: High. Access/effort: Easy ring 0; software APIC path. Confidence: High.**

**Expected.** LAPIC TPR stores eight bits. Bits 7:4 determine its priority class; bits 3:0 remain readable. A MOV to CR8 updates the class and clears the subpriority, but an unrelated exit is not a guest write to CR8. A guest that writes `TPR=0x35`, does not modify CR8, and reads TPR should read `0x35`.

**Actual.** Before dispatching every primary exit, [crates/exits/src/lib.rs:355](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:355) calls `observe_task_priority` with the four-bit `V_TPR`. The software path calls `Vlapic::observe_task_priority` at [crates/vlapic/src/machine/exits.rs:152](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/machine/exits.rs:152). That overwrites the entire stored TPR with `Priority::of_class(class)` at [crates/vlapic/src/registers/task_priority.rs:63](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/task_priority.rs:63). Consequently even the MMIO exit for the read destroys the written low nibble. The source's adjacent documentation explicitly describes `0x35` becoming `0x30`. xAVIC's backing page preserves the whole byte, so the result also fingerprints which implementation path is active.

**Probe.** With interrupts controlled and no intervening CR8 write, write `0x35` to the xAPIC TPR and immediately read it. Read `0x30` is an architectural state mismatch, with no timing test required. Repeat with several low nibbles. Use a class appropriate for the test harness, restore TPR afterward, and ensure xAVIC is inactive before interpreting a negative result.

**Mitigation.** Preserve the low nibble across unrelated exits and distinguish actual CR8 writes from unchanged V_TPR. Simply comparing old and new classes is insufficient: `mov cr8, same_class` must still clear the nibble. Intercept/emulate CR8 writes while software owns TPR, or use an equivalent mechanism that identifies those writes. Reuse the existing control-register decoding and priority types. Test MMIO/MSR TPR round trips, same-class and different-class CR8 writes, and transitions between software and AVIC ownership.

<a id="apic-03"></a>

### APIC-03 — APIC_BASE relocation writes report success but do not move the APIC

**Priority: High. Access/effort: Easy ring 0; xAPIC. Confidence: High.**

**Expected.** AMD 16.3.1 defines `APIC_BASE[51:12]` as a writable physical base address, limited by implemented physical-address width. A valid xAPIC relocation changes both MSR readback and the APIC MMIO aperture. This is independent of APIC_BASE bit 8, which the current AMD manual defines as read-only.

**Actual.** `ApicBase::written` checks reserved bits, then constructs the next value from enable bits, the old BSP flag and `Self::DEFAULT_PAGE`, discarding the supplied legal address: [crates/vlapic/src/registers/base/transition.rs:252](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/base/transition.rs:252), especially `:263`. No error reports the discarded address. The sole interposed page is fixed to the default location; installation rejects firmware that already relocated it at [crates/vlapic/src/machine/install.rs:96](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/machine/install.rs:96).

**Probe.** In xAPIC mode, select a valid unused, uncacheable physical page suitable for the target platform, change only the MSR base-address bits, and read MSR `0x1B`. Pulzar continues to report `0xFEE00000`. A controlled hardware comparison should establish that this processor allows that relocation. The readback alone is enough; testing arbitrary RAM as an APIC aperture is not necessary.

**Mitigation.** Store the guest base and make NPT/MMIO dispatch follow it per vCPU. Atomically retire the old aperture, establish the new one, and invalidate relevant translations before guest reentry. Keep host LAPIC addressing independent. Multi-CPU different guest bases and overlap with existing memory/device regions must be represented coherently. Rejecting an otherwise legal relocation with #GP would remain detectable and is only a containment policy, not an architectural fix.

<a id="apic-04"></a>

### APIC-04 — An NMI interrupted during delivery can block its own replay forever

**Priority: High. Access/effort: Moderate ring 0; no VNMI+VGIF and a first-touch NPT fault. Confidence: High.**

**Expected.** When an NPT fault interrupts NMI delivery, EXITINTINFO identifies the unfinished delivery. The VMM must finish it once the translation is repaired. The guest has not entered its handler or executed IRET yet. AMD's VNMI mechanism expressly clears `V_NMI_MASK` on VMEXIT during virtual-NMI delivery (15.21.10); the software fallback must implement the equivalent state transition.

**Actual.** `Pending::choose` calls `block_nmi` before injecting the NMI ([crates/inject/src/lib.rs:417](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/inject/src/lib.rs:417)). The non-VNMI fallback sets `nmi_blocked=true` at `:500`. When delivery exits with an NMI in EXITINTINFO, `harvest` only calls `raise_nmi` and returns (`:168`); it does not clear the software block. `nmi_deliverable` then rejects the replay through `inside_nmi` (`:475`). Hardware-assisted blocking is used only with both VNMI and VGIF (`:929`), so older machines reach this path. Ordinary NPT first-touch resolution at [crates/exits/src/npf.rs:44](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/npf.rs:44) resumes after filling the mapping, but the NMI still cannot be reinjected.

**Probe.** On the fallback path, use a valid NMI IDT entry or IST/stack page whose backing has not yet been touched through this guest's NPT. A boot-stage harness can prepare its contents before the relevant mapping is installed. Send a self NMI. A first-touch NPF during descriptor/stack access strands it; the NMI handler does not begin even after subsequent exits unless an unrelated IRET happens to release the block. Establishing that the chosen page is genuinely unmapped in NPT is the experimental precondition; ordinary already-used kernel pages may not reproduce it.

**Mitigation.** Distinguish “queued,” “being injected,” “delivery interrupted,” and “handler active.” Undo only the block associated with an interrupted injection and preserve the unfinished NMI as replay work. Do not count replay as an additional independent NMI. Test an NPF at every descriptor, TSS and stack access needed for NMI entry, with and without an already queued later NMI. Hardware VNMI is the preferable path where supported.

<a id="apic-05"></a>

### APIC-05 — RIP changes are not a valid IRET-completion detector

**Priority: High. Access/effort: Moderate ring 0; no VNMI+VGIF. Confidence: High.**

**Expected.** AMD 8.1.4 keeps NMI blocking until IRET completes, or until the specified outgoing-TSS update boundary on a task-switch return. An exception before those points leaves NMIs blocked throughout the exception handler until that handler executes a completing IRET.

**Actual.** `intercepted_iret` records only the original RIP and removes the IRET intercept ([crates/inject/src/lib.rs:234](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/inject/src/lib.rs:234)). `complete_iret` clears blocking whenever a later exit has a different RIP (`:244`), and the exit loop calls it before interpreting that exit ([crates/exits/src/lib.rs:371](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:371)). A faulting IRET can enter a #GP/#SS/#NP handler without completing. A CPUID in that handler exits at a different RIP and is falsely treated as proof of successful IRET. Conversely a valid IRET that returns to the same RIP cannot be recognized by this predicate. Nothing here guarantees an observation boundary immediately after successful IRET, so an NMI already queued during the handler can also remain withheld until a later unrelated exit.

**Probe.** Use the software blocking path. In an NMI handler arrange one pending additional NMI, then execute an IRET that deliberately faults before its architectural completion boundary. Have the exception handler execute CPUID before its own IRET. Pulzar can inject the pending NMI inside that exception handler, even though AMD says it must remain blocked. Log nested-handler order and saved CS:RIP, rather than comparing elapsed time. Also test a valid return to the intercepted IRET address and a normal return followed by a sequence containing no VM-exiting instructions.

**Mitigation.** Track the outcome of the specific IRET attempt, including faults and task-switch progress, rather than inferring it from arbitrary later RIP. Prefer VNMI. A fallback needs an audited instruction-completion mechanism or a correct IRET implementation and must preserve guest debug/TF semantics; simply clearing the block at the intercept is wrong under the cited AMD rule, and simply enabling TF is not a complete solution to all IRET forms. Test protected, compatibility, long and task-switch returns with faults at each boundary.

<a id="apic-06"></a>

### APIC-06 — ExtINT delivery is incorrectly governed by APIC priority

**Priority: High. Access/effort: Controlled legacy interrupt source and ring 0. Confidence: High.**

**Expected.** AMD 16.6.3 sends ExtINT directly to the processor instead of inserting it into ordinary APIC IRR/ISR. Section 15.13.5 explicitly says ExtINT is not masked by TPR. Guest IF/GIF and the legacy PIC's own masks still govern delivery.

**Actual.** `arrival::external` identifies arrivals with no physical APIC ISR bit but still calls `vlapic.accept(vector, Trigger::Edge)` ([crates/vlapic/src/lifecycle/arrival.rs:192](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/lifecycle/arrival.rs:192)). That sets the normal request bitmap at [crates/vlapic/src/registers/interrupts.rs:97](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/interrupts.rs:97). Its only special handling is suppressing the later ISR bit in `committed` (`:275`). Nomination still compares the vector with normal processor priority (`:433`), and [crates/inject/src/lib.rs:571](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/inject/src/lib.rs:571) arms a priority-filtered VINTR window. Thus a high guest TPR or an in-service higher-priority APIC vector can block a PIC interrupt which real hardware would deliver. An ExtINT can also appear as an ordinary IRR bit, and sharing the same vector with a fixed interrupt conflates the two ownership models.

**Probe.** With a known functioning virtual-wire legacy PIC path, set guest TPR above the PIC vector class, keep IF enabled and trigger a controlled PIC source. Compare handler delivery and IRR/ISR state against bare metal. Source-side/PIC state can establish that the interrupt was issued, without using duration as the detector. Do not assume every UEFI platform exposes a working legacy PIC path.

**Mitigation.** Keep ExtINT pending state distinct from fixed APIC requests. Schedule it with the architecture's event ordering and IF/GIF rules while ignoring TPR/PPR; use the SVM ignore-TPR mechanism when arming its window. Never insert it into LAPIC IRR/ISR/TMR. A fully mediated PIC/IOAPIC interrupt path also resolves vector ownership and source acknowledgment ambiguities.

<a id="apic-07"></a>

### APIC-07 — Legal LVT vectors silently fail, and passthrough devices can reach host exception gates

**Priority: High. Access/effort: Ring 0 plus a controlled source; device capability dependent. Confidence: High.**

**Expected.** The APIC rejects vectors 0–15. Vectors 16–31 are reserved for software's architectural use, but the controller's hardware legality threshold is still 16. Ordinary vectors such as `0xFE` and `0xFF` are valid interrupt vectors. A valid LVT programming operation must not appear armed while the physical source is silently masked for an undisclosed host reservation.

**Actual.** `sources::arms` requires both `!vector.is_exception()` and `!descriptors::is_claimed(vector)` ([crates/vlapic/src/hardware/sources.rs:436](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/sources.rs:436)). `program` turns a refusal into `HardwareEntry::masked` (`:241`), while the guest's stored LVT can remain unmasked. The timer uses the same restriction ([crates/vlapic/src/hardware/timer/mod.rs:337](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/timer/mod.rs:337)). Host error/spurious and IPI vectors are claimed in the top priority class; IPIs occupy dynamically assigned `0xF0..0xFD` ([crates/ipi/src/lib.rs:85](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/ipi/src/lib.rs:85)). The source comments at [crates/vlapic/src/hardware/sources.rs:79](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/sources.rs:79) correctly identify these as nonarchitectural restrictions.

The guest still programs passthrough IOAPIC/MSI sources without this check. A real fixed interrupt on a vector that the host IDT treats as an exception is therefore dispatched through that exception gate. A terminal vector follows [crates/descriptors/src/dispatch.rs:407](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/descriptors/src/dispatch.rs:407); ordinary claimed/unclaimed dispatch is at `:374`. Error-code-bearing host exception gates also cannot be treated as generic external-interrupt gates merely because their vector numbers match. This is a correctness/host-liveness risk in addition to detectable source restrictions.

**Probe.** Program a controlled LINT or performance interrupt with an ordinary host-reserved vector and inspect both guest LVT readback and actual delivered vector; compare with a neighboring usable vector under the same source conditions. A timer test may check delivery/state without measuring rate, but a controlled non-timer source is preferable here. Test vectors 16–31 only in a dedicated hardware harness with the necessary guest IDT layout; a production OS correctly reserves them, and their software reservation must not be confused with a guarantee that APIC hardware refuses them.

**Mitigation.** Mediate device interrupt routing and maintain guest/host vector identity separately, ideally using interrupt remapping. Every guest-programmable source must participate; translating only LAPIC LVT vectors is insufficient when IOAPIC/MSI can collide with them. Keep host exceptions on exception gates and route external vectors before choosing guest handling. As an interim explicit restriction, expose failures honestly, but understand that an extra #GP/ESR error is also not native behavior. Existing IPI/error/spurious handlers already forward distinguishable foreign arrivals, so this is not a claim that every use of a host vector is swallowed.

<a id="apic-08"></a>

### APIC-08 — Level-triggered interrupts in the top class lose their trigger and EOI semantics

**Priority: High. Access/effort: Ring 0 and controlled level IOAPIC/LINT source. Confidence: High.**

**Expected.** A level interrupt remains level-triggered in the guest's TMR, and its source's remote-IRR/EOI protocol is honored until the guest completes service. Guest IF or TPR can delay service without turning it into an edge interrupt.

**Actual.** `withholdable` permits withholding physical EOI only below the host's `0xF` priority class ([crates/vlapic/src/lifecycle/arrival.rs:244](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/lifecycle/arrival.rs:244)). Higher-class arrivals take `acknowledge`, which always calls `vlapic.accept(..., Trigger::Edge)` and issues a physical EOI immediately (`:254`). The accelerated delivery path reuses the same rule. This clears/omits the guest TMR bit, can clear IOAPIC remote IRR before the guest services the device, and allows an asserted line to request again. It is a deliberate host-progress compromise, not the guest's programmed controller behavior.

**Probe.** Use a real level source delivered at a top-class vector that is not claimed by the host, or a source whose foreign arrival is correctly forwarded. In its first guest handler inspect TMR and, where supported, the IOAPIC redirection entry's remote-IRR bit before guest EOI. Quiet the line at a controlled point to avoid an interrupt storm. Compare those bits with the same source at a lower-class vector. No time interval is measured.

**Mitigation.** Separate host and guest interrupt priorities and acknowledgments through device-source mediation/remapping. Preserve guest TMR even if the physical controller must be acknowledged early, and explicitly emulate the source's remote-IRR/retrigger contract. Merely setting the guest TMR bit fixes only the readback symptom. Sharing a physical controller's ISR class between untrusted guest service and host progress cannot provide full transparency by bookkeeping alone.

<a id="ctx-03"></a>

### CTX-03 — PMU host/guest filters expose actual SVM execution mode

**Priority: High. Access/effort: Simple CPL0, supported PMU. Confidence: Confirmed missing mediation; hardware-dependent.**

**High severity as a reliable privileged presence oracle; conditional on model
support; confirmed missing mediation, guest experiment outstanding.**

MSRPM begins zero and sets an enumerated intercept list
(`crates/vcpu/src/vcpu.rs:114-123,322-335`); additional intercepts are APIC/MTRR
([crates/hv-core/src/main.rs:727-729](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:727)). Performance controls and RDPMC are not
intercepted. The optional performance-counter virtualization control stays off
([crates/svm/src/control.rs:255](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/control.rs:255), [crates/hv-core/src/main.rs:682-714](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:682)). The world
switch at [crates/vcpu/src/switch.rs:227-320](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/switch.rs:227) does not swap or freeze PMU state.

APM2 §13.2.1, Table 13-4, pp415-416 gives PerfEvtSel.HG_ONLY[41:40] explicit
host/guest filtering. The underlying processor executes Pulzar's guest in guest
mode with physical EFER.SVME=1 even when virtual EFER.SVME reads zero. A guest can
select a supported **non-cycle event**, such as retired instructions, and compare
guest-only/host-only filtering with the personality it was told. It can also count
host instructions through an exit. This test uses event identity/counts, never
latency, elapsed time, throughput, or timer rates. Exact event numbers and counter
constraints must come from the CPU's PPR.

**Mitigation:** Define a complete PMU policy: translate host/guest filters into
the guest's virtual execution levels, mediate programming/readback, and ensure
only the intended level contributes events. Use hardware PMC virtualization when
available, but do not assume the enable bit alone makes HG_ONLY look like bare
metal. APM2 §15.39 requires AVIC/vNMI and a correctly configured performance LVT
for overflow delivery. Software switching needs coverage of all legacy/extended
aliases, global enables/status, and overflow interrupts. Consistently withdrawing
an unsupported facility is an alternative with an acknowledged CPU-profile change.

**Validation:** A controlled single-core non-cycle event/filter matrix at CPL0
and CPL3, with no exits versus CPUID/MSR exits, and L1 versus L2. Test readback,
overflow status, and interrupt routing separately. Counter skid/approximation must
not be mistaken for proof; mode-filter behavior is the stronger discriminator.

<a id="ctx-04"></a>

### CTX-04 — Guest branch-recording state is shared with host execution

**Priority: High. Access/effort: CPL0, branch-recording hardware. Confidence: Confirmed missing separation; observed addresses untested.**

**High severity where it exposes host instruction addresses; privileged,
model-dependent probe; confirmed missing isolation, returned records need testing.**

[crates/snapshot/src/lib.rs:50-56](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/snapshot/src/lib.rs:50) leaves branch state resident. The switch has no
branch-record save/restore, MSRPM does not intercept these registers, and no
production path sets `VirtualizationControl.last_branch_record` (declared at
[crates/svm/src/control.rs:556](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/control.rs:556)). [crates/emulate/src/retire.rs:176-184](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/retire.rs:176) even reads
live DebugCtl for branch-step behavior when the control is off.

APM2 §15.23-15.23.1 pp560-561 explicitly requires a VMM to preserve the four
control-transfer record MSRs across exits, or use LBR virtualization. Pulzar does
neither. Host branches/interrupts can replace records the guest expects to describe
its own execution. Modern LBR stacks/freeze controls can retain more history than
the single last-branch pair. A straight-line RDMSR immediately following a forced
exit can inspect records without first overwriting them with a guest branch.

**Mitigation:** On supported hardware initialize and enable the existing LBR
virtualization fields, including DebugCtl/DebugExtnCtl, branch/exception pairs,
stack, and selector. Cover native instruction retirement and emulated branches
consistently, including BTF/TF. On older hardware implement the ordered save,
disable, and restore required by the manual. Modern branch-sampling facilities
need their own inventory; support for the old four MSRs is not sufficient.

**Validation:** Known branch addresses followed by CPUID, MSR, MMIO, and physical
interrupt exits; inspect only recorded addresses and controls. Verify records
never name host code, and that the guest's expected records survive. Repeat across
nested entry/exit. No branch latency measurement is needed.

<a id="ctx-05"></a>

### CTX-05 — IBS sampling can collect host execution and addresses

**Priority: High. Access/effort: CPL0, IBS hardware, sampling fixture. Confidence: Confirmed missing separation; observed addresses untested.**

**High potential impact; privileged/model-dependent and probabilistic address
probe; confirmed missing separation, hardware validation required.**

The same MSRPM/switch facts as CTX-03/04 apply to IBS controls and sample records;
[crates/svm/src/control.rs:562](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/control.rs:562) defines IBS virtualization but production never
enables it. [crates/snapshot/src/lib.rs:50-56](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/snapshot/src/lib.rs:50) explicitly assumes sampling state
can stay live because the host does not program it. A guest can program it: host
exit handling then runs while the sampler is active. Valid sample RIP/data
addresses can belong to the host. A sampler's random sample selection makes a
single negative result inconclusive. This finding concerns sample addresses and
ownership only; sample latency/cycle fields are excluded.

**Mitigation:** Switch/freeze the complete sampling state or use hardware IBS
virtualization with the required AVIC/vNMI delivery path (APM2 §15.38 pp647-648).
The host's IBS enable bits should be zero at entry. Inventory newer IBS buffering
MSRs before advertising their feature bits; the current SaveArea has older fields
but not all of the new buffer registers listed in that section. Interrupt
ownership must prevent a guest's sampler from targeting a host exception path.

**Residual:** Hardware IBS virtualization makes physical-address sample fields
and validity bits read zero, according to §15.38. That isolates host physical
addresses but is itself a potential non-timing difference from bare metal. It
does not justify a claim of perfect transparency.

**Validation:** Sample only a known guest code/data region while causing exits;
validate all recorded addresses and delivery vectors. Check modern buffering,
disable/re-enable, overflow, and nested ownership. Do not inspect timing fields.

<a id="dev-01"></a>

### DEV-01 — Current MAC writes do not read back; reset does not reproduce filter effects

**Priority: High. Access/effort: Easy; adopted writable MAC registers. Confidence: High.**

**Evidence.** [crates/drivers/ethernet/src/intel.rs:142-145](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/intel.rs:142) stores only an immutable MAC. `intel.rs:159-166` overlays its six bytes on RAL0/RAH0 reads, while `intel.rs:176-181` forwards every write unchanged. The corresponding Realtek state and methods are [crates/drivers/ethernet/src/realtek.rs:224-230](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/realtek.rs:224), `245-251`, and `271-281`. Intel adoption reads the live address registers, not a separately modeled permanent-address source (`intel.rs:114-134`).

**Expected / actual.** A documented write to a programmable current receive address must be reflected in the same register's next read. Hardware receives the new address, but Pulzar keeps returning its boot-time replacement. Receive filtering can therefore use a different address from the one reported. After a device reset, hardware can reload its original permanent address while the shadow still returns the replacement; until a driver reprograms the address, the reported address and actual filter need not agree. Preserving the hardware RAH valid/control bits does not fix its six stale address bytes.

**Probe.** Quiesce reception and unlock configuration as required by the exact controller. Program a valid alternate locally administered unicast address with documented access widths, read back, then restore. A second receive-address slot, if documented, provides a useful control. A controlled frame-acceptance test after reset checks the effects independently of register readback. Realtek reachability is limited by DEV-12; Intel is directly implemented for the fixture.

**Mitigation.** Separate virtual permanent address from virtual current address. Track accepted current-address writes and device reset/autoload behavior, and program the physical receive filter consistently before reception can resume. Preserve control/valid bits and model write locks. Capture the permanent source deliberately, rather than assuming the firmware's current RAL0 is permanent.

**Validation.** Two distinct addresses; supported byte/dword forms; lock/unlock; RAH valid bit; reset/autoload; actual directed frame filtering. Check both the data returned and its effects. This is a deterministic register-semantic mismatch on an adopted controller.

<a id="dev-02"></a>

### DEV-02 — NVMe exposes completion before rewriting data

**Priority: High. Access/effort: Hard; another observing vCPU. Confidence: High mechanism; hardware scheduling dependent.**

**Evidence.** [crates/drivers/nvme/src/controller.rs:276-277](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:276) rings the real SQ and then observes its completion. `361-392` reads a DMA-published CQE, checks phase, then modifies the response in its original guest DMA buffer. [crates/drivers/nvme/src/lib.rs:68-77](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/lib.rs:68) acknowledges concurrent visibility. There are no shadow CQEs or private response buffers.

**Expected / actual.** Once a successful CQE is visible, the command's data is complete and stable until the guest permits reuse. Another vCPU can see a valid CQE, read the original identity and later read the replacement for the same completed command. The multi-byte replacement may also be observed partly applied. Worse, the guest can acknowledge and legitimately reuse the buffer after the visible completion, and Pulzar can subsequently overwrite the new owner's contents. Pausing only the submitting vCPU does not establish buffer ownership against other vCPUs or DMA observers.

**Probe.** Submit on one vCPU; route the completion interrupt to another or poll the CQ there. The observer checks phase normally and retains copies of completed data. A device model can stop at the publication boundary and exercise immediate acknowledgement/reuse deterministically. The finding is high-confidence ordering; natural occurrence on a given controller depends on the interleaving.

**Mitigation.** Own completion publication: private identity response DMA, shadow admin queues, rewrite first, copy final bytes to the guest, then publish the guest CQE with correct release ordering and deliver its interrupt. Include CID/buffer lifetime, guest CQ-head consumption, reset and abort cancellation. Interrupt suppression alone leaves polling and the original DMA bytes visible.

**Validation.** Polling and interrupt observers on another CPU; producer held immediately after physical completion; buffer reuse after guest CQE acknowledgement; concurrent controllers; reset/abort. Every guest-visible completed response must already be final and must receive no later interposer writes.

<a id="dev-03"></a>

### DEV-03 — NVMe identifies the same namespace differently through alternate forms

**Priority: High. Access/effort: Easy; supported alternate Identify form. Confidence: High.**

**Evidence.** [crates/drivers/nvme/src/command.rs:112-121](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/command.rs:112) recognizes only opcode Identify with CNS 0x00 or 0x01. Its claim that descriptors carry nothing replaced is false for NGUID/EUI64 descriptors. [crates/drivers/nvme/src/identify.rs:104-114](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/identify.rs:104) changes those identifiers in CNS 0x00. It changes only serial, NGUID and EUI64 (`identify.rs:4-11`).

**Expected / actual.** CNS 0x03 Namespace Identification Descriptor List may represent the same NGUID/EUI64 returned in CNS 0x00; CNS 0x11 can return the standard Identify Namespace structure for an allocated namespace. Those currently pass through unchanged. When both forms contain the same populated identifier, they disagree. UUID-only descriptor namespaces remain native, but do not necessarily offer a contradictory NGUID/EUI64 comparison.

**Probe.** Query supported CNS 0x00 and 0x03 for one namespace with a populated common identifier, then CNS 0x11 where supported. Compare only fields whose documented semantics identify the same namespace. Repeat across namespaces.

**Mitigation.** Keep one canonical virtual identity per namespace/controller and serialize it into every supported identity representation. Parse descriptors rather than patching unrelated fixed offsets. Include UUID and supported command-set-specific forms only where their defined payload carries identity. Keep zero/absent encodings, lengths, descriptor tags and terminators valid. Broader NQN/log coverage is DEV-13.

**Validation.** Cross-form equality; empty/zero identifiers; UUID-only cases; multiple namespaces; namespace creation/deletion/re-attachment; reset. This requires the device to support matching fields, not just any successful CNS query.

<a id="dev-04"></a>

### DEV-04 — A legal batch of 17 Identifies exhausts tracking

**Priority: High. Access/effort: Moderate; admin SQ/CQ capacity above 17. Confidence: High.**

**Evidence.** [crates/drivers/nvme/src/controller.rs:51](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:51) fixes `PENDING` at 16. `controller.rs:282-307` collects all commands before the hardware doorbell; `571-578` simply declines the seventeenth pending Identify. `276` still submits the complete guest batch. The existing overflow test explicitly expects the seventeenth command to pass unwatched.

**Expected / actual.** Identical successful queries to the same unchanged controller should return the same serial. With 17 outstanding valid requests, at most the tracked 16 get replacements; the remainder retain the native response. No delayed completion or elapsed-time observation is needed.

**Probe.** Use advertised/admin depths such as 32 that support at least 17 outstanding requests, with distinct CIDs and buffers, and ring once. Compare all successful responses. Avoid full-ring/tail-equals-head cases; this test needs no invalid queue state.

**Mitigation.** Size pending state from the accepted queue capacity at configuration time, or own shadow submission/backpressure so an identity command cannot reach hardware without tracked storage. Increasing one arbitrary constant only moves the discrepancy threshold.

**Validation.** Batches 1, 16, 17 and maximum legal depth; non-Identify commands interspersed; queue wrap; out-of-order completions; all response buffers receive one consistent identity.

<a id="dev-05"></a>

### DEV-05 — PRP traversal uses CPU page size instead of NVMe CC.MPS

**Priority: High. Access/effort: Moderate; CAP permits MPS above 4 KiB. Confidence: High.**

**Evidence.** CC only models EN ([crates/drivers/nvme/src/regs.rs:31-40](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/regs.rs:31)); `controller.rs:183` records only that bit. `regs.rs:101` fixes PAGE=4096, and [crates/drivers/nvme/src/identify.rs:238-253](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/identify.rs:238) uses it to split PRP1/PRP2. Queue alignment is also fixed to that constant (`controller.rs:689-690`).

**Expected / actual.** NVMe PRP interpretation uses the controller's accepted memory page size. With MPS=1 and an Identify buffer at an 8-KiB page base+0xff0, the complete 4096-byte transfer fits in that actual page and PRP2 is unused. Pulzar instead splits at the internal 4-KiB boundary. It reads/writes part of the serial or namespace IDs through PRP2, leaving real response bytes untouched and potentially corrupting unrelated guest RAM if that unused pointer names reachable writable RAM. With zero or unmapped PRP2, errors may prevent some writes; corruption is conditional, not inevitable.

**Probe.** Only on CAP.MPSMIN/MAX allowing a larger page: use valid larger-page queue bases and the above valid PRP1 geometry. Compare fields and place sentinels in reachable unused-PRP2 memory in a controller test model. Never assume an out-of-range CC.MPS setting is a valid test.

**Mitigation.** Track accepted CC.MPS, validate against CAP, and pass negotiated page size through a typed DMA-buffer traversal routine. Interpret PRP2 only if the actual transfer crosses its first controller page. Reuse that routine for every supported identity form.

**Validation.** Every supported MPS; true boundary versus a 4-KiB boundary internal to a larger page; page-aligned buffers; fields crossing a true boundary; unused PRP2; untouched external sentinels. A 4096-byte Identify transfer spans at most two legal pages, so the absence of a general PRP-list walker is **not** an independent current Identify defect.

<a id="dev-06"></a>

### DEV-06 — Controller reset loses retained configuration and carries old CID filters into new queues

**Priority: High. Access/effort: Moderate; documented controller reset. Confidence: High.**

**Evidence.** Falling CC.EN invokes `reset()` ([crates/drivers/nvme/src/controller.rs:501-505](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:501)), which erases AQA, ASQ and ACQ (`658-664`). Hardware controller reset preserves those configuration registers; current QEMU `nvme_ctrl_reset()` clears CC and transient queues but retains AQA/ASQ/ACQ. Pulzar then passes commands unwatched if its SQ is absent (`268-273`). Separately, `reset()` clears stragglers and completion state **before** calling `abandoned()` (`665-666`). `abandoned()` recreates old-CID stragglers at position zero because the completion queue is already gone (`624-640`); `378-385` and `606-616` can suppress a fresh command with the same CID at the first new CQ slot.

**Expected / actual.** After the documented disable/RDY-clear/reinitialize-queue-memory/enable sequence, software may reuse retained queue configuration. Hardware can operate while Pulzar no longer knows its queues. Even if all registers are rewritten, resetting with an outstanding tracked command can leave a stale CID rule in the new generation. The first new successful Identify with that CID is then ignored, and its real response remains.

**Probe.** On a disposable controller, disable/re-enable while retaining valid AQA/ASQ/ACQ register values and properly resetting queue memory, then compare Identify. Separately use a controller model to hold a command, reset, reprogram all queue registers, and complete a fresh reused CID at slot zero. Follow the device's RDY state protocol; do not use a duration as the observation.

**Mitigation.** Separate persistent register values from transient queue generation, cursors, phase and pending commands. Reconstruct queue state from retained registers on enable. Cancel old-generation pending/straggler state rather than treating reset commands as merely late. Distinguish controller, subsystem and PCI function reset domains.

**Validation.** No queue-register rewrite; partial rewrites with retained high halves; above-4-GiB queues; reset with outstanding commands; immediate CID reuse; different reset domains; no stale writes into a new buffer owner.

<a id="dev-07"></a>

### DEV-07 — A no-op NSSR write destroys the queue shadow

**Priority: High. Access/effort: Easy; CAP.NSSRS advertised. Confidence: High.**

**Evidence.** Every write starting at NSSR calls `admin.reset()` and marks the controller disabled ([crates/drivers/nvme/src/controller.rs:185-190](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:185)). No value or CAP.NSSRS check exists. `regs.rs:13-27` extracts only CAP.DSTRD. Microsoft's `NVME_NVM_SUBSYSTEM_RESET` definition states that 0x4e564d65 requests reset and other values have no functional effect; current QEMU's `NVME_REG_NSSR` switch corroborates this.

**Expected / actual.** On a controller advertising NSSR, a full-dword zero write changes no hardware state. Pulzar forgets its live queues, so subsequent Identifies can return original identities while the physical controller continues normally.

**Probe.** Check CAP.NSSRS, issue Identify, write zero to NSSR with the documented dword width, issue Identify on the same live queues, compare. **If CAP.NSSRS is clear, this range is reserved and is not a universally valid hardware no-op probe.** A specific emulated device's defined behavior can still be compared separately.

**Mitigation.** Apply a reset transition only for a supported, accepted reset value/access. For a real subsystem reset, invalidate the state of every controller in that subsystem. Preserve state for defined no-ops.

**Validation.** Supported nonmagic writes preserve queues and identity; magic reset has proper scope; unsupported NSSR follows its actual specified reserved-register policy. This is deterministic when its capability precondition holds.

<a id="dev-08"></a>

### DEV-08 — Ignoring CQ-head doorbells lets the observer miss an entire lap

**Priority: High. Access/effort: Moderate/hard; independently consumed admin completions. Confidence: High mechanism; integration validation needed.**

**Evidence.** All nonzero doorbell offsets, including admin CQ head, are forwarded without updating admin observation ([crates/drivers/nvme/src/controller.rs:219-227](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:219)). `answered()` returns after one harvest if no Identify is pending (`332-338`). `harvested()` stops at the first unexpected phase (`375-376`).

**Expected / actual.** Legal non-Identify commands can complete and be consumed between SQ doorbells. For example, an ASQ of depth 8 and ACQ of depth 4 can submit six non-Identify commands in one batch, drain CQEs through CQ-head updates, and then submit Identify. If the opportunistic harvest ran before those completions, Pulzar can remain at slot0/phase1 while the real CQ has reached slot2/phase0. It then stops at slot0's phase0 and never observes the later Identify at slot2, leaving the original response. The command itself succeeded; identity depends on unrelated prior queue history.

**Probe.** A controlled controller model supplies the above completion/consumption sequence, respecting CQ capacity and legal SQ occupancy. Verify the new successful Identify without measuring how long the interposer waits. Naturally reproducing the sequence on real controllers requires suitable scheduling.

**Mitigation.** Integrate CQ consumption and producer ownership so the observation cursor cannot be overtaken. Shadow queues are a robust solution. An occasional SQ-doorbell harvest and an assumption of serialized admin commands are insufficient.

**Validation.** Unequal SQ/CQ depths; non-Identify batches spanning a CQ lap; independent CQ consumer CPU; phase wrap; out-of-order completion; Identify after a long history of unrelated valid traffic. Reuse of CIDs must be tied to command/queue generation, not a guessed completion position.

<a id="dev-10"></a>

### DEV-10 — Device DMA addresses are treated as guest physical RAM

**Priority: High. Access/effort: Moderate; nonidentity IOVA or supported controller memory. Confidence: High.**

**Evidence.** ASQ/ACQ addresses go directly to `Partition::with_physical` ([crates/drivers/nvme/src/controller.rs:286-294](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:286), `356-363`). PRPs become `PhysAddr` ([crates/drivers/nvme/src/command.rs:126-140](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/command.rs:126)) and use generic `Physical::read/write` (`identify.rs:153-160`, `181-188`). That view translates through NPT ([crates/memory/src/physical.rs:42-45](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/physical.rs:42), `68-81`), not the device's IOMMU context. No IOMMU/IVRS runtime interposition was found in the current Rust source search.

**Expected / actual.** A guest using the real IOMMU can program nonidentity IOVAs for queues and buffers. Hardware follows device DMA translation; Pulzar instead uses the same numeric value as GPA, potentially reading unrelated RAM, missing commands or rewriting the wrong buffer. Supported controller-memory queue/data placement (CMB/PMR) is a separate valid address-space case: the physical controller may support it while the guest RAM view refuses it.

**Current correction.** The earlier assertion that a CMB/MMIO hole necessarily risks an unchecked host direct-map dereference is fixed for this path. `Physical::ram_span()` now validates actual host RAM membership and returns `NonRam` before access (`physical.rs:263-293`), and read/write use it. Supported CMB/PMR operation can therefore still cause fail-open identity behavior, but the earlier direct host-fault allegation is not carried forward.

**Probe.** Give one valid SQ, CQ or Identify buffer a nonidentity IOVA and compare the response to identity-mapped operation. Independently place only the queues/buffers explicitly supported by the device in its controller memory. In a model, use sentinels at the numeric-GPA alias to reveal mistaken writes.

**Mitigation.** Represent pointers as device DMA addresses and resolve the active device translation context, including changes/invalidation and permitted controller-memory regions. A shadow-queue design with owned DMA buffers supplies the natural publication boundary but still must translate guest queue/data addresses correctly. Do not equate NPT translation with DMA translation.

**Validation.** Independent mappings for SQ/CQ/data; remapping and invalidation; identity/nonidentity modes; supported CMB/PMR placements; rejection before host-pointer use; no modifications to unrelated GPA aliases. Overall DMA isolation is addressed in the memory chapter.

<a id="dev-11"></a>

### DEV-11 — PCI relocation and lifecycle bypass fixed traps

**Priority: High. Access/effort: Moderate; legal PCI relocation or new function. Confidence: High.**

**Evidence.** NVMe captures one BAR0, mapping and extent at adoption ([crates/drivers/nvme/src/controller.rs:132-138](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:132), `149-161`); its module explicitly omits relocation (`lib.rs:62-66`). Ethernet registrations are likewise fixed (`intel.rs:100-104`, `realtek.rs:107-138`). PCI is a one-time inventory and does not discover later functions ([crates/pci/src/lib.rs:7-8](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/pci/src/lib.rs:7), `44-49`). The drivers iterate only that snapshot (`nvme/src/lib.rs:147-152`, `ethernet/src/lib.rs:134-145`). No config-space observers follow BAR/decode/FLR/power changes.

**Expected / actual.** After a documented disable-decode/program-valid-BAR/re-enable sequence, hardware moves but Pulzar's trap remains at the old address. New-address access can expose the native identity; old-address access still meets a stale interposer and potentially a different device. Hot-added devices or newly enabled VFs are not adopted. PCI function reset and power transitions can also invalidate current state without informing the shadow.

**Probe.** Relocate an adopted device to a valid unused aperture with correct bridge windows/alignment and compare identity. Test new functions only where hotplug/SR-IOV is actually supported. A guest is allowed to perform legal reconfiguration even if a typical boot driver rarely does so.

**Mitigation.** Observe both ECAM and legacy CF8/CFC configuration mechanisms. Track BARs, decode bits, bridge windows, resets, power states and function creation/removal; update host mappings and traps transactionally with the required global translation synchronization. Reuse existing PCI inventory and capability types as input to a deliberate runtime state model.

**Validation.** Below/above-4-GiB relocation; split 64-bit BAR writes in both orders; bridge changes; decode disable/enable; FLR; D-state transitions; supported VF lifecycle. Confirm the old aperture stops answering for the old device.

<a id="dev-14"></a>

### DEV-14 — Vendor-only Ethernet matching is not a hardware support model

**Priority: High. Access/effort: Hardware model dependent. Confidence: High selection bug; model-dependent consequences.**

**Evidence.** [crates/drivers/ethernet/src/lib.rs:137-145](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/lib.rs:137) matches Ethernet class and vendor only. Intel always interprets BAR0+0x5400 as RAL0/RAH0 (`intel.rs:48-53`, `114-134`); Realtek always interprets the classic 256-byte register file and 0x50 serial control byte (`realtek.rs:51-65`). No PCI device/revision/layout check precedes either overlay.

**Expected / actual.** Intel's vendor space includes controllers whose MAC is read through an admin queue or VF mailbox, not this register pair. The checked Linux i40e implementation obtains MACs via `i40e_aq_mac_address_read()` from `i40e_get_mac_addr()`. On an incompatible model, adoption can replace unrelated register bytes or fail to interpose the actual identity path. Which wrong-register effect occurs requires that model's documentation; vendor matching alone does not prove every Intel device will malfunction. In particular, ixgbe's RAL0 is also 0x5400 and is not a sound example of a differing first-register offset.

**Probe.** For an affected device, compare the real driver's documented identity query with the assumed overlay, and inspect documented register semantics at the overlaid address. Use actual device capabilities; do not invent a register meaning for an unsupported family.

**Mitigation.** Explicit device/revision/family support table, including BAR selection and reset/write semantics. Adopt only known supported layouts. Add additional admin-queue/mailbox families deliberately, leaving unsupported models as reported coverage gaps rather than intercepting arbitrary offsets.

**Validation.** A matrix of supported device IDs and revisions, VFs, i40e/ice candidates and Realtek generations; no unrelated register bytes changed. Device ID tests alone are insufficient without lifecycle and alternate-interface tests.

<a id="dev-19"></a>

### DEV-19 — Intel indexed port I/O bypasses the MMIO overlay for the same register

**Priority: High. Access/effort: Easy; Intel indexed I/O register alias. Confidence: High for fixture; model-dependent hardware.**

**Evidence.** Only the MMIO filter page at BAR0+0x5000 is registered ([crates/drivers/ethernet/src/intel.rs:100-104](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/intel.rs:100)), with RAL0 at page offset 0x400 (`intel.rs:48-53`). Initial interception contains MSR protection and VMRUN, not IOIO ([crates/vcpu/src/vcpu.rs:359-360](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:359)), and there is no Ethernet port-I/O handler. Current QEMU `hw/net/e1000e.c` exposes IOADDR/IODATA: `e1000e_io_read()` resolves `ioaddr` and calls `e1000e_core_read()`; `e1000e_io_write()` updates the index or the same core registers. Its PCI I/O BAR is registered separately from the MMIO BAR. This is the `e1000e` device actually selected by [crates/xtask/src/vm.rs:237](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/xtask/src/vm.rs:237).

**Expected / actual.** Where the controller documents this indexed register window, both access mechanisms name the same RAL0/RAH0. MMIO returns the substituted MAC, while I/O returns the physical register's address. Unlike comparing permanent NVM against a changed current MAC, this compares two aliases of the **same current register** and has no legitimate permanent/current distinction.

**Probe.** Discover the supported I/O BAR from PCI. Read RAL0/RAH0 through documented MMIO dword accesses and through IOADDR/IODATA indices 0x5400/0x5404, with the normal index/data serialization. No EEPROM write or reset is needed. The exact I/O BAR and supported indirect range must be verified for each physical Intel family; the fixture implementation has been checked, but was not booted here.

**Mitigation.** Interpose the supported indexed port window and route both interfaces through the same register state, preserving index/data atomicity and concurrent index writers. Discover its BAR and follow its relocation. Cover other documented MMIO/flash/mailbox aliases per supported model.

**Validation.** Alias equality before and after current-MAC writes and reset; index readback; independent CPUs using serialized index/data pairs; relocation and I/O-decode disable/enable. This extends the earlier identity checklist with a stronger, direct alias comparison.

<a id="em-02"></a>

### EM-02 — The caller discards partial/committed outcome distinctions

**Priority: High. Access/effort: A REP/device transfer plus later failure; more specialized. Confidence: Confirmed error propagation; particular failure trigger needs integration test.**

**Evidence.** The emulator explicitly differentiates a retryable error from irreversible effects. [crates/emulate/src/string.rs:233-248](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/string.rs:233) wraps later failures in `EmulateError::Partial` after successful REP elements. `string.rs:282-291` returns `EmulateError::Committed` when the source is a device whose read has occurred and the destination write fails. Preflight (`string.rs:297`) does not reserve or pin the later translations; [crates/memory/src/linear.rs:145-174](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/linear.rs:145) checks and then rewalks mappings during copying. The caller at [crates/exits/src/npf.rs:300-319](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/npf.rs:300) makes no distinction among these variants and skips the entire instruction.

**Expected versus actual.** A partial REP must retain RIP at the instruction, with RSI/RDI/RCX describing completed elements, until the remainder completes or an appropriate fault is delivered. The emulator does preserve the registers, but the caller's generic fallback advances RIP despite the remaining count. An already-consumed device read cannot be turned into a successful no-op: discarding its value can leave a FIFO/clear-on-read source and destination describing different execution histories.

**Conceptual test.** Use a controlled MMIO source whose reads increment a counter, and a two-page destination whose second access fails or changes ownership after preflight. Record read count, bytes copied, RSI/RDI/RCX and saved RIP. A mock device/fault-injection harness can reproduce this deterministically before a guest integration test. A natural trigger based on racing guest page-table changes requires care because native x86 permits some translation-cache choices; do not classify an arbitrary race outcome alone as proof.

**Proposed mitigation.** Preserve `Partial`/`Committed` distinctions through the exit handler. Establish an explicit transaction contract: pin/reserve the destination where possible before consuming the device source; otherwise carry the consumed value and pending completion as state. Preserve the restart point for recoverable partial REP. Internal consistency failures need diagnostic handling distinct from the guest's architectural exception or device-defined refused transaction. Unconditional RIP advancement is not a valid recovery rule.

**Validation.** Inject failure before the first effect, between REP elements, and between a consuming device read and destination commit. Assert that no byte is consumed twice, no remaining repetition is silently lost, and a reported completed instruction has completed all of its architectural effects.

<a id="em-04"></a>

### EM-04 — Nested 32-bit MOV-to-CR8 validates irrelevant high GPR bits

**Priority: Medium–high, nested. Access/effort: nested, L1 does not virtualize interrupt masking, compatibility/legacy r32 source with nonzero high half. Confidence: High; native mode-transition premise verified.**

**Evidence.** [crates/exits/src/inner.rs:214](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/inner.rs:214) routes `Answer::TaskPriority`; `inner.rs:262-298` obtains only the GPR number and calls `nested::handle::task_priority`. [crates/nested/src/handle.rs:284-307](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/handle.rs:284) validates `u8::try_from(vcpu.gpr(register))`, then requires the whole value to be at most 15. The operand width is lost. AMD's alternate `F0 0F 22 /r` encoding is a 32-bit source in non-64-bit code. AMD APM Volume 2 revision 3.45, section 15.21.3, explicitly describes the alternate MOV-CR8 encoding in 32-bit code and says it is available in both 32-bit and 64-bit mode even with SVM disabled.

**Expected versus actual.** An L2 in compatibility mode can have nonzero upper RAX bits left by earlier 64-bit code. A MOV-to-CR8 through EAX reads only EAX. If RAX is `0xAABBCCDD_00000001`, the value written is legal priority class 1; the current handler instead attempts to convert the entire 64-bit value and injects `#GP(0)`.

**Reachability.** Requires `nested` and L1's virtual interrupt masking disabled, so CR8 affects L1's task priority and is handled by L0 rather than left entirely to hardware or reflected to L1. Hardware decode assists do not fix this: they give the source number but this handler still reads all 64 bits.

**Local experiment.** A harmless Windows user-mode leaf function entered the compatibility code segment from 64-bit code and returned. With no GPR write in compatibility mode, RAX retained `AABBCCDD11223344`. A compatibility-mode `MOV EAX,12345678h` produced `0000000012345678`. Thus the prerequisite nonzero upper half can survive a mode transition on the audit machine. The privileged CR8 instruction itself was not executed by this local process.

**Conceptual test.** In L2, seed RAX with nonzero high bits and low value 1 in 64-bit mode; enter compatibility mode without modifying EAX; issue the alternate MOV-to-CR8. Compare with the same sequence using zero high bits. Read back the priority after returning to a suitable mode and capture unexpected `#GP`.

**Proposed mitigation.** Use the execution mode/decoded operand width when extracting and validating the CR8 source: low 32 bits outside 64-bit code, the whole register in 64-bit code. Preserve the hardware-equivalent destination-width rule for reads. Keep the architectural CR8 value validation after truncation, not before.

**Validation.** Both directions, both alternate and REX encodings, 16/32-bit non-64-bit code where supported, compatibility and 64-bit code; values 0–15 and invalid low values; nonzero irrelevant upper GPR bits. Include L1 V_INTR_MASKING on/off and reflected versus L0-handled routes.

<a id="em-05"></a>

### EM-05 — The shared decoder does not select AMD semantics

**Priority: Medium–high, older hosts. Access/effort: nested CR8 route and missing hardware decode assist or missing NRIPS. Confidence: Confirmed decoder experiment and source route.**

**Evidence.** [crates/emulate/src/mmio/decode.rs:123](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mmio/decode.rs:123) creates iced-x86 with `DecoderOptions::NONE`. The dependency's `DecoderOptions::AMD` explicitly includes support for `LOCK MOV CR`. [crates/emulate/src/control.rs:37-45](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/control.rs:37) depends on the shared decoder for MOV-CR operands. [crates/exits/src/inner.rs:270-284](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/inner.rs:270) falls back to this routine when the hardware does not report MOV decode assistance. No-NRIPS completion also uses the shared decoder ([crates/emulate/src/lib.rs:168-183](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/lib.rs:168), [crates/exits/src/instruction.rs:38-49](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/instruction.rs:38)). Decode errors are not an architectural `#UD`: `instruction.rs:54-62` logs and returns `Flow::Leave`.

**Observed decoder experiment.** With the exact iced-x86 library built by this checkout, `F0 0F 20 C0` and `F0 0F 22 C0` are `InvalidInstruction` under `NONE` in both 32-bit and 64-bit mode. `AMD` produces `Mov_r32_cr` / `Mov_cr_r32` with CR8 in 32-bit mode and the corresponding r64 forms in 64-bit mode. The native encoding is explicitly documented by AMD APM2 section 15.21.3.

**Impact and limits.** This is a legal AMD instruction rejected by the software decoder, not an excuse to loosen all invalid-opcode checking. The demonstrated route is nested CR8 on hosts lacking relevant assists or NRIPS. Modern hardware supplies nRIP and operand assist for the ordinary path, so this is not a demonstrated universal CR8 failure. The default decoder also differs from AMD for some 16-bit branch/return forms and UD0, but those have not been traced to an equally concrete current exit path here.

**Proposed mitigation.** Select the AMD decoder option in the shared decode path and its bring-up sample, retaining normal invalid-encoding checks. Audit each other AMD-specific decoder difference against the CPU families the project actually supports. The existing dependency already supplies this functionality; no new emulator or hand-written prefix parser is needed.

**Validation.** Decode and execute the alternate MOV-CR8 forms with and without NRIPS/decode assistance, including redundant prefixes and page-ending encodings. Verify source number, width, completed RIP and the absence of a vCPU stop.

<a id="mem-02"></a>

### MEM-02 — Lazy NPT misses are not resolved on ordinary software-memory paths

**Priority: High. Access/effort: A valid emulated access reaches a RAM extent not previously populated. Confidence: High for source path; practical allocation/ordering setup required.**

**Evidence.** [Physical::translate](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/physical.rs:42) only calls `npt.translate` and returns `MemoryError::Undescribed` when no hardware entry exists. [Physical::read](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/physical.rs:68), `write`, `writable`, and page-table-entry reads inherit this. [Partition::with_running_memory](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/partition/src/lib.rs:492) constructs the view without populating mappings. In contrast, [Physical::own](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/physical.rs:172), used by nested table processing, already handles an `Undescribed` result by calling `npt.fault` and retrying.

Native execution gets an NPF and [Npt::fault fills the mapping](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:456). Software instruction emulation does not. `Undescribed` has [no architectural exception conversion](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/lib.rs:517); if it reaches [npf::unserviceable](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/npf.rs:300), the instruction is skipped. Diagnostic [buffer preflight](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/hypercall.rs:293) instead reports `Unreachable` for a buffer that is ordinary accessible guest RAM.

**Expected versus actual.** A missing entry in a demand-populated *host* translation is not a guest page fault and does not make a guest RAM operand invalid. It should be populated before deciding whether the instruction or service buffer is legal. Current behavior depends on whether another CPU access happened to populate the enclosing NPT extent earlier, and can change merely by touching that region first.

**Conceptual probe.** Begin an intercepted REP move whose later ordinary-RAM elements enter an otherwise untouched NPT extent. Compare memory, index/count registers, RIP, and status against the same operation after a harmless touch of that RAM. A firmware test or controlled guest physical allocator can arrange an extent that has not been used since NPT creation. A DMA-written source or a later REP destination is more useful than an ordinary source that the hardware necessarily accessed before the first exit. The lazy granularity can be 1 GiB, so merely allocating a new 4 KiB virtual page does not guarantee a missing NPT entry.

**Mitigation.** Share the existing resolve/retry operation with ordinary `Physical` access, while retaining region classification and RAM-membership validation. Resolve only a genuine `Undescribed` translation; do not turn trapped MMIO, hidden write refusal, or an unaddressable GPA into writable RAM. Preserve allocator/lock ordering. On transient host-resolution failure, do not claim the guest instruction completed; the instruction report's partial/committed-error handling is part of the same end-to-end repair.

**Verification.** A host test should construct an NPT with an unfilled RAM leaf, perform software read/write/writable/page-table access, and assert the same result before and after explicit native-style population. Add REP tests where the first element is already described and a later element first enters a new extent. Check that a failed host fill cannot silently retire the instruction or corrupt REP progress.

<a id="mem-03"></a>

### MEM-03 — A refused nested page-table walk fabricates the wrong page fault

**Priority: High. Access/effort: CPL0 maps one guest page-table level into the hidden zero facade. Confidence: High.**

**Evidence.** [Npt::hypervisors](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:1358) returns `WalkRefused` for a write during a guest page-table walk into a shadow/exposed page. [npf::walk_refused](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/npf.rs:243) injects `Fault::page(gpa, 0b11)`. The comments correctly acknowledge that this address is the guest-physical address of a paging structure, not the faulting guest-linear address. The code nevertheless places it in CR2 and describes a present supervisor write.

**Expected versus actual.** `#PF` describes a guest-linear access, with CR2 identifying the faulting linear address and error bits determined by the original access and guest page-table failure. NPT's refusal to permit an internal page-table write is not by itself a guest `#PF(P=1,W=1,U=0)`. AMD §15.25.5–6 makes this distinction explicit: without ROGPT, hardware treats guest table accesses as writes at the nested level even when the guest's instruction is a read. It then checks not-present/reserved entries in the guest tables separately.

A concrete contradiction is a guest page-table pointer into the hidden zero facade. The guest-visible entries are zero, so walking them should reach a not-present entry and fault at the original linear address. Instead, NPT's read-only facade can reject the table-walk access first; Pulzar reports a present write fault at the table GPA.

**Conceptual probe.** Keep the test code, exception handler, and stack mapped through ordinary guest page tables. Point only an otherwise unused branch of that hierarchy at a known hidden zero page, then perform a read through that branch. Record vector, CR2, PF error code, and saved RIP. The arbitrary branch linear address and the page-table physical address must differ. Do not put the handler's whole CR3 root in hidden memory, which would obscure the result with recursive faults.

**Mitigation.** Avoid forcing an artificial write-protection fault into guest exception metadata. A writable per-GPA backing facade, or an architecture-correct special handling path, can allow the hardware to derive the real guest fault. On CPUs with ROGPT, enabling it may let a zero/not-present guest paging entry be read without the unconditional nested-level write requirement, but that is only a feature-dependent part of a solution and does not implement valid writable guest page tables in the facade. If software synthesizes a `#PF`, it must recover the actual access, linear address, and correct fault ordering; using the reported GPA as CR2 is never a substitute. Any facade policy should be reconciled with MEM-01 and the instruction-skipping findings.

**Verification.** Compare supervisor/user read, write, and fetch cases with a zero table at each hierarchy level. Assert CR2 remains the access's linear address and check P/W/U/RSVD/I bits. Include a safe handler mapping and tests with ROGPT both available and unavailable.

<a id="mem-04"></a>

### MEM-04 — Execution of the exposed NX parameter page makes no progress

**Priority: High, firmware phase. Access/effort: Guest firmware/boot code branches into the exposed parameter page before concealment. Confidence: High.**

**Evidence.** Bring-up exposes the [portal entry page as ReadExecute and the parameter page as ReadOnly](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:295). [Exposure's permissions](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:1484) omit execute for `ReadOnly`, causing NX in the NPT leaf. On a subsequent execution NPF, [Npt::fault](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:493) fills the same already-correct leaf and calls `hypervisors`. That function [tests only write and page-table-walk](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:1358), returning `Filled` for every nonwrite. [The exit handler](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/npf.rs:46) resumes the same RIP.

**Observation.** A guest firmware component can deliberately branch to the parameter page with executable permissions in its own tables. The host NX denial persists, but the exit loop keeps treating it as a solved lazy fault. This is a liveness defect; no elapsed-time threshold is necessary to demonstrate it in an instrumented test, which can assert repeated identical RIP/NPF state with no new mapping or injected exception.

**Reachability limit.** [Firmware completion conceals the portal](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/firmware.rs:228), and ordinary hidden zero pages are executable in NPT. This particular NX loop is therefore a boot/firmware-phase issue, not a post-boot parameter-page detector. Executing data is not a useful application operation, but a deliberately controlled firmware guest can legally test it.

**Mitigation.** Make `Outcome::Filled` mean that the resulting mapping satisfies the fault's read/write/fetch rights. Classify a permanent host execution denial separately and give it a coherent guest-visible policy. If this page is meant to behave as ordinary executable physical RAM whose execution permission the guest controls, the host facade must support that; if it is a reserved nonexecutable resource, define the appropriate failure rather than endlessly retrying. A blind guest `#PF` still needs correct guest-linear metadata and is subject to MEM-03's warning.

**Verification.** Unit-test repeated fetch faults on `Exposure::ReadOnly` and require either a permission change or an explicit nonretry outcome. Add a firmware integration test that reaches the page while exposed, and confirm concealment does not leave stale access to the old parameter contents.

<a id="mem-05"></a>

### MEM-05 — PAE PDPTE loading behavior reveals nested paging

**Priority: Medium–high. Access/effort: CPL0 PAE test; no rare instruction or timing measurement. Confidence: High, explicitly documented AMD behavior.**

**Architecture.** AMD §15.25.10, printed page 576, explicitly states that a nested-paging guest's four legacy-PAE PDPEs are not loaded when CR3 is written. They are read on demand during a walk. Invalid bit combinations are therefore signaled when the faulty PDPE is used, instead of when CR3 is written. This is a hardware SVM semantic difference, even if every emulated instruction has perfect RIP handling.

**Evidence.** Pulzar [enables NPT for its primary guest](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:373). Initial [intercepts](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:355) do not intercept CR3 writes, and the audited primary-guest paths do not add a CR3/PDPTE shadow. [The software PAE walker](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/pae.rs:6) also reads the guest's in-memory pointer on each walk. There is a separate [PDPTE legality helper](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/invalid.rs:724), used for appropriate nested VMRUN validation, but it does not emulate primary guest MOV-CR3 behavior.

**Non-timing probe.** In legacy PAE mode, prepare a PDPT whose currently used slots and exception-handler mapping are valid but whose unused present slot has a reserved low bit. Load CR3 pointing to it. Native legacy PAE must perform the load-time PDPE check; a nested-paging guest can accept the CR3 write and fault only if the bad slot is later walked. Record the exception vector and instruction pointer at the CR3 operation, then at the separate memory access. All memory and handler mappings must be arranged so the distinction is not lost in a double fault.

Changing an in-memory PDPE after a valid CR3 load is another possible comparison, but is less clean because translation caching and required invalidation rules matter. The load-time reserved-bit test directly exercises the documented difference.

**Mitigation.** If legacy PAE transparency is a requirement, intercept the architectural transitions that load/reload the four PDPEs and preserve a per-vCPU effective PDPE image. Reuse the current format validator for the load-time legality decision. Preserving only the immediate `#GP` check is an incremental mitigation; preserving the hardware's cached-PDPE semantics across later memory edits requires shadowing the active PDPT or a different paging strategy. Include CR0/CR4/CR3 mode transitions, task/context changes as applicable, and software page walks in the same model. This is considerably more work than adding a decoder special case.

**Verification.** On a sacrificial guest fixture, compare valid and malformed PDPTs, present versus nonpresent invalid entries, each of the four slots, CR3 reloads, and mode transitions. Compare exact fault RIP/vector and original CR3 retention after a failed load. Test native AMD and Pulzar on the same CPU; no timing measurement is needed.

<a id="mem-08"></a>

### MEM-08 — Reclaimed NPT frames are reused without reestablishing the zero-table invariant

**Priority: High impact, latent API defect. Access/effort: Requires release/unsink lifecycle and later table allocation; no current production caller found. Confidence: High for local invariant failure; no current guest trigger established.**

**Status: Latent API defect; no current production caller found.**

**Status: latent API defect, not an established current guest detector.**

**Evidence.** [Tree::compact](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/tree/mod.rs:402) replaces a populated child table with a larger leaf and returns the child frame. [Npt::coarsen](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:1233) detains it. After a barrier, [FrameCache::restore](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/frames.rs:174) puts that frame directly into a local free list, without clearing it or returning it through the allocator's zeroing path. [Tree::link](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/tree/mod.rs:744) then takes and publishes a frame while explicitly assuming it was allocator-zeroed. [unsink](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:1073) can place an old writable sink page in the same reclamation list.

**Consequence.** If a reclaimed frame is used to extend an absent table branch, stale entries become live at a different address prefix. That can produce wrong physical mappings or reserved-bit/table-pointer failures. It can be worse than a content discrepancy if the recycled frame held arbitrary guest-writable sink bytes.

**Reachability qualification.** The relevant entry points are NPT `release`/`unsink`. Current production searches found only the partition wrapper for `unsink` and no live caller of either compaction lifecycle; firmware `conceal` explicitly does not coarsen. Thus this is a defect in reusable NPT infrastructure with a concrete unit-test route, not a proven detector available to today's ordinary guest. The normal allocator initially clears fresh pages, and `split`/`shadow` explicitly write a complete child page, so those facts should not be confused with the unsafe `link` reuse case.

**Mitigation.** Clear a safely reclaimed frame before placing it into a table free list, or clear it immediately before every fresh-table publication. Clearing must happen only after the barrier that makes old hardware references impossible. Distinguish recycled sink data from already-zero unused table frames if needed, while keeping the invariant simple and testable.

**Verification.** Build, populate, compact, and reclaim a child table; force that same frame to be reused for a new absent branch; assert every untouched new entry is zero and translates nowhere. Repeat with a sink containing nonzero bytes. This test should inspect actual table contents, not merely allocation counts.

<a id="mem-09"></a>

### MEM-09 — Detached-frame reclamation is not tied to the barrier that covers it

**Priority: High impact, latent API defect. Access/effort: Concurrent detaching mutations; same currently unused lifecycle paths. Confidence: High for missing lifetime association; controlled interleaving test needed.**

**Status: Latent API defect; no current production caller found.**

**Status: latent API/lifetime defect, not an established current guest detector.**

**Evidence.** [Npt::barrier](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:574) calls the coherence barrier and afterwards drains the shared detached list through `frames.restore()`. [The coherence epoch advances](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/coherence.rs:356) before collecting processors to evict. [Detachment](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:1245) records only a physical frame, and [restore](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/frames.rs:174) takes every currently detached frame; neither record carries the mutation's epoch or barrier ownership. The map write lock serializes individual tree mutations, but is not held across this barrier/reclamation pair.

**Problematic ordering.** CPU A advances the epoch for its mutation. A different CPU can enter using that new epoch while a table for another region is still live. CPU B subsequently detaches that table. When A completes and drains the list, it can also reclaim B's frame, even though A's epoch did not force a flush of translations populated after that epoch from B's still-live table. B's own later barrier would have provided the required lifetime boundary, but the frame has already become reusable. A completed barrier is not automatically a proof covering future mutations.

**Reachability qualification.** Like MEM-08, this depends on currently uncalled compaction/unsink lifecycle operations becoming active and concurrent. It should be fixed before exposing such operations dynamically, but should not be presented as a tested present-day guest exploit or detector.

**Mitigation.** Associate retired frames with a generation/batch whose barrier is known to postdate detachment, and reclaim only that completed batch. Alternatively serialize mutation plus detachment-batch extraction and barrier ownership, without violating the documented allocator/map lock order. Reuse the existing epoch/coherence machinery rather than adding an unrelated invalidation mechanism.

**Verification.** Build a deterministic interleaving test around epoch publication, guest entry, second detachment, first barrier completion, and frame allocation. The second frame must remain unavailable until a barrier covering its detachment completes. Include two simultaneous callers and a failed barrier, which must never free its frames.

<a id="mem-10"></a>

### MEM-10 — Software NPT lookup silently ignores GPA bits above bit 47

**Priority: Medium–high, restricted reachability. Access/effort: A software physical-memory caller accepts the high GPA; ordinary guest walks often reject it earlier. Confidence: High for arithmetic/API defect; no complete current detector established.**

**Status: Restricted API defect; no complete current guest detector established.**

**Evidence.** [Npt::translate](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:523) holds the map lock but never asks the map whether the GPA is addressable. `leaf` has the same pattern. [Level::index](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/tree/walk.rs:115) uses only nine bits per level at shifts 39/30/21/12, and [Tree::translate](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/tree/mod.rs:218) adds only the within-leaf offset to the selected frame. Consequently, for an already-mapped low address `a`, a software lookup of `a | (1 << 48)` selects the same entries and returns the same SPA. `PhysAddr` accepts up to 52 bits, so its construction alone does not reject the case.

The [map's limit](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/map/mod.rs:91) uses the CPU physical width, capped at 52, rather than the four-level tree's 48-bit input coverage. Thus even checking only that map limit would be incomplete on a CPU with more than 48 physical bits.

**Impact and qualification.** The local API defect is exact and testable. Many ordinary guest page walks reject a too-wide PTE before reaching it on today's <=48-bit CPUs, so this is not an unconditional primary-guest load/store alias. Software physical callers are a wider surface: for example, [NVMe queue-base conversion](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:690) uses `PhysAddr::try_new`, and [queue reads](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:293) use `Physical::read`. Such a caller can interpret a malformed or differently translated device address as low GPA RAM. A complete externally observable NVMe case also depends on device DMA and completion behavior and was not established here. Nested composition's separately bounded >2^48 limitation is NS-11, not an additional instance counted here.

**Mitigation.** Validate the supported GPA input domain before every tree lookup and mutation, separately from the SPA width stored in leaf entries. Reject an address outside the current tree's coverage without masking it. If the CPU profile exposes wider usable guest physical addresses, implement a compatible translation strategy or constrain the exposed supported profile coherently. Keep DMA/IOVA translation separate from this CPU-GPA validation.

**Verification.** For several mapped low GPAs, query every alias formed by bits 48–51 and require explicit rejection. Test `translate`, `leaf`, tracking, software page-table reads, and each external physical-address parser, with mocked physical widths below, at, and above 48. A lookup of a value above the CPU's width must not succeed just because a low-index entry exists.

<a id="mem-c1"></a>

### MEM-C1 — A split non-64-bit linear operand can continue above 4 GiB

**Priority: Medium–high candidate. Access/effort: Compatibility mode or unpaged mode, nonzero segment base, intercepted access. Confidence: High for source arithmetic; native boundary oracle still required.**

**Status: Candidate; native architectural boundary oracle required.**

**Status: strong source candidate awaiting a native architectural-boundary test.** This is also listed as an unresolved case in the instruction report. It is not counted as a confirmed detector solely from arithmetic.

**Evidence.** [operand::linear](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/operand.rs:362) masks a non-64-bit operand's starting linear address to 32 bits after adding the segment base. [checked_address](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/operand.rs:334) computes its final byte with a 64-bit addition. [plan::translated](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/plan.rs:546) likewise obtains the tail page through 64-bit addition, and [Linear::read/write/touch](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/linear.rs:98) advance at 64-bit width.

For a DS base of `0xffff_ffe0`, offset `0x1e`, and a four-byte operand, segment offsets `0x1e..0x21` fit a normal segment limit, but the starting linear address is `0xffff_fffe`. The software tail is `0x1_0000_0000`. If the native mode truncates each byte's linear address to 32 bits, the final two bytes should instead come from linear zero. This is independent of index-register wrapping and is not fixed by the REP stride/index-wrap checks.

**Mode qualification.** Legacy and PAE walkers mask their page-table indices to 32 bits, incidentally making the high-tail walk select the low mapping, although fault metadata can still carry the untruncated address. Compatibility mode uses the long-mode page-table shape, so bit 32 selects a different page-table branch; unpaged mode returns the unmasked linear tail as GPA. Those are the strongest paths to examine. A start near the segment limit with zero segment base would instead trigger a segment-limit fault, so it is a poor test of this hypothesis.

**Proposed test.** In a compatibility-mode fixture, use a nonzero DS/ES base, an offset safely within the segment limit, and map the last page below 4 GiB, page zero, and the page at 4 GiB to distinguishable backing (or leave the last one absent). Use a string move whose ordinary-RAM source spans the boundary and whose other endpoint forces emulation; verify exact bytes and PF address against native execution on the same AMD processor. Separately test unpaged protected mode and legacy/PAE fault metadata. No such native fixture was run here.

**Mitigation if confirmed.** Carry the linear-address width through the complete planned span and every subsequent memory transfer/touch. A wrap can make an operand consist of two discontiguous linear ranges; preflight and actual transfer must use the same ranges. Keep segment-limit checks on offsets distinct from linear wrapping. Reuse the existing range splitting and mode information rather than adding special cases only in the first-address helper.

<a id="msr-01"></a>

### MSR-01 — A guest-only GHCB MSR is left reachable

**Priority: High. Access/effort: CPL0, one safe RDMSR on a supporting CPU. Confidence: Confirmed missing intercept; ordinary non-SEV accessibility needs target-hardware validation.**

**Expected behavior.** AMD APM Volume 2, publication 24593 revision 3.45, §15.35.7, printed page 621, says GHCB MSR C001_0130h can be read/written only in guest mode; access in host mode raises GP. Its value is saved/restored at VMCB offset 0A0h. A system claiming native execution should therefore reproduce host-mode access semantics for its OS, irrespective of the host-only bit that Pulzar must set in the hardware guest EFER.

**Current path.** [The mandatory MSR list](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:114) contains nine registers and does not include C001_0130h. [Additional interception](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:692) adds [only APIC and MTRR registers](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:727). C001_0130h is within an MSRPM-covered range, so its zero permission bits allow the processor to execute RDMSR in actual guest mode. There is no GHCB handler in exits.

**Non-timing observation.** On a processor exposing GHCB in ordinary non-SEV SVM guests, recover from GP around RDMSR(C001_0130h). A successful read under Pulzar contradicts the GP required for native host execution. The returned value need not be meaningful; success versus fault is the signal. No write or timing measurement is needed.

**Limits.** The manual statement is clear about guest versus host, but this audit did not test which exact processors permit the MSR in a non-SEV guest. Thus this is a high-priority, feature-gated candidate with a confirmed policy hole, not a claim that every supported AMD machine is already experimentally detected this way. SEV_STATUS is a different register: it is non-interceptable and reports encryption features, so a zero SEV_STATUS in an ordinary SVM guest is not by itself a presence oracle.

**Mitigation.** Explicitly classify and intercept GHCB for the primary guest, and return native host-mode GP without advancing RIP. Give it an explicit nested policy: a nominal L1 host and an L2 actually entitled to guest-mode register semantics are different cases. Do not merely filter CPUID, because RDMSR does not become unreachable when software ignores a feature bit.

**Validation.** Verify MSRPM coverage in every primary/merged map. Compare native CPL0 and Pulzar CPL0 reads on the target CPU with exception recovery. If supporting the register for L2, test ownership, reads/writes, save/restore, and reflection separately.

<a id="msr-02"></a>

### MSR-02 — Physical-control MSRs are passed through without an ownership contract

**Priority: High. Access/effort: CPL0; impact depends on model and firmware locks. Confidence: Confirmed forwarding policy; individual effects platform-dependent.**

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

<a id="msr-04"></a>

### MSR-04 — EFER paging-state changes dirty the VMCB but do not flush translations

**Priority: High. Access/effort: CPL0, controlled translation/permission test. Confidence: Confirmed architectural omission; stale-translation manifestation needs hardware.**

**Evidence.** After an accepted change [msr.rs:329–330](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:329) stores EFER and calls soil(CONTROL_REGISTERS). [soil](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:629) only reaches [clean-bit bookkeeping](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:1214). Neither write_efer nor Nested::write_efer requests flush. [Entries::take](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:1257) returns subsequent entries to the cached/no-flush state.

**Architecture.** APM2 §15.16, pages 549–550, explicitly says VMRUN/VMEXIT writes of CR0/CR3/CR4/EFER do not flush the TLB. The VMM must flush guest translations when it changes relevant VMCB paging state, including EFER.NXE, LMA and LME. Reading the new VMCB value is separate from invalidating translations produced under the old value.

**Observation.** A guest can exercise a legal NXE transition around pre-populated instruction/data translations and check actual execution or PF behavior. Stale translations may preserve permissions or reserved-bit interpretations from the earlier NXE state. The missing action is confirmed; exact native comparison sequences must follow the CPU’s documented transition obligations rather than assume every arbitrary EFER write invalidates unrelated PTE edits. A stale-TLB result is hardware-dependent and can be hidden by eviction.

**Mitigation.** For accepted changes to the exposed paging-relevant EFER bits, request an appropriate guest-ASID flush including global mappings, using [Vcpu::flush / flush_block](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:639). Preserve the relevant scope in nested execution. Do not conflate CleanBits with TLB_CONTROL.

**Validation.** Test the flush decision for NXE changes and no-op/unrelated EFER changes, then execute hardware permission/reserved-bit transition tests. Include L2 writes that L1 leaves unintercepted and L1-intercepted writes reflected back to L1.

<a id="msr-06"></a>

### MSR-06 — CPUID ignores HWCR.CpuidUserDis

**Priority: High. Access/effort: CPL0 setup, CPL3 observation; simple feature-gated test. Confidence: Confirmed.**

**Evidence.** [CPUID handling](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:100) immediately obtains host CPUID and writes guest results, with no CPL/HWCR policy check. HWCR is absent from the intercepted MSR sets. CPUID 80000021h is passed through.

**Architecture.** APM2 §3.2.10, page 72: on CPUs reporting CpuidUserDis, HWCR[35]=1 requires GP(0) for CPUID at CPL>0 outside SMM. Table 15-7 gives CPUID interception priority over exceptions, so hardware does not supply the guest’s fault first. Running the forwarded CPUID at host CPL0 does not recreate it.

**Observation.** With a supported virtual CPU, enable CpuidUserDis through guest CPL0, then issue CPUID from CPL3 under an exception handler. Native execution faults; Pulzar returns register results. No timing needed.

**Mitigation.** Own the relevant HWCR policy and check it before CPUID results or retirement are committed. Inject GP at the original RIP. Hiding the feature requires matching the associated control’s unavailable semantics as well. Avoid using real host HWCR as accidental guest policy.

**Validation.** Feature present/absent × bit clear/set × CPL0/CPL3, checking vector, error code, RIP and result-register preservation. The probe currently mutates physical HWCR, so implement ownership before automating the test against a normal deployment.

<a id="msr-07"></a>

### MSR-07 — CPUID uses physical APIC state for fields that should follow the virtual APIC

**Priority: High. Access/effort: CPL0 APIC mode change; cheap comparison. Confidence: Confirmed for 8000001Eh; extended bit alias also needs CPU-table confirmation.**

**Evidence.** [cpuid.rs:126](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:126) rewrites only leaf 1 EDX.APIC using vlapic::apic_enabled. [The extended leaf](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:151) only clears ECX.ExtApicSpace; its EDX is untouched. Leaf 8000001Eh is not rewritten. [processor::cpuid](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/processor/src/lib.rs:343) executes on the physical processor.

**Architecture.** APM2 §16.12, pages 682–683, explicitly states that 8000001Eh:EAX reports full x2APIC ID in x2APIC mode, 8-bit APIC ID in xAPIC mode, and zero when APIC is disabled. Leaf 0Bh:EDX instead reports the full ID independently of APIC mode. AMD’s extended CPUID feature word also aliases the standard APIC bit; that alias should be checked against the target processor’s Volume 3/PPR CPUID table, which was not separately extracted during this review.

**Observation.** On a nonzero-ID AP, legally disable the virtual APIC and query 8000001Eh. Pulzar can still return the physical APIC’s nonzero ID. Guest xAPIC versus host x2APIC differences can expose the wrong ID width. The leaf 1 versus 80000001h APIC-bit comparison is an additional cheap discriminator on processors defining that alias.

**Mitigation.** Derive all mode-dependent fields from one virtual-APIC state snapshot while preserving each leaf’s distinct definition. Do not zero immutable topology IDs indiscriminately.

**Validation.** Disabled/xAPIC/x2APIC transitions, BSP and nonzero-ID APs, and >255-ID systems where supported. Compare only fields that the architecture says should change.

<a id="msr-08"></a>

### MSR-08 — The default disabled-SVM profile still promises STGI/SKINIT it rejects

**Priority: High. Access/effort: CPL0 STGI; no measured launch needed. Confidence: Confirmed on applicable feature profiles.**

**Evidence.** Without nested, [every extension exit goes to hidden_svm::refuse](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:459), which [always injects UD](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/hidden_svm.rs:14). STGI and SKINIT are intercepted at [main.rs:684](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:684). The default [CPUID view](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:151) does not remove SKINIT or the SVM-lock feature. Only [the nested Advertised view](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/advertise.rs:140) clears SKINIT.

**Architecture.** APM2 §15.4 page 521 permits STGI and SKINIT with SVME clear when the SKINIT capability is present. §15.31 page 608 also states that SVM-lock support allows these instructions with SVME clear. Thus “SVME is zero, therefore every SVM-related instruction UD” is overbroad.

**Observation.** On the applicable advertised profile, execute STGI at CPL0 in protected mode with guest-visible SVME=0. Pulzar produces UD although native execution is permitted. This checks availability without performing a measured launch. SKINIT itself has major platform effects and is not needed as a casual detector.

**Mitigation.** Keep the CPU profile coherent. The current default can emulate the allowed STGI semantics for its virtual global interrupt state; if removing SKINIT capability, reconcile the separate SVM-lock promise too. Supporting measured launch would require a separate complete platform design, not forwarding guest SKINIT to hardware. This report does not audit TPM/vtpm behavior.

**Validation.** Feature/profile matrix for SKINIT and SVML capabilities, virtual SVME, privilege and mode. Test STGI success/fault and retirement. Validate native exception priority at nonzero CPL because the real forced-SVME state can affect what faults before an intercept.

<a id="msr-09"></a>

### MSR-09 — MTRR and routing writes only affect readback

**Priority: High / medium to observe. Access/effort: CPL0 plus device/coherence fixture. Confidence: Confirmed missing effects; observable result platform-dependent.**

**Evidence.** [The module rationale](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:15) explicitly concludes that guest MTRRs need no effect because hardware NPT does not consult them. [Writes](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:232) store values without calling NPT/partition machinery. The virtual SYSCFG MTRR fields and fixed RdMem/WrMem values are similarly shadow-only.

**Architecture.** APM2 §15.25.8, pages 574–575, says there is no hardware support for guest MTRRs and the VMM can simulate their effect by altering memory types in nested page tables. It explicitly describes nested PAT types as the way to simulate guest MTRRs. Lack of automatic hardware implementation does not eliminate the virtual CPU’s obligation. §7.9 and §3.2.1 assign real memory/bus routing and TOP_MEM enable effects to the relevant fields.

**Observation.** The guest can read back UC/WC/WT/WP/WB or new fixed-range routing while accesses still use the old effective host/NPT policy. This can affect device transaction counts, combining, ordering, speculation and memory-versus-bus routing. An ordinary RAM load returning the expected bytes is not a proof of a memory type, and no timing-based cache test is being proposed here.

**Mitigation.** Implement an effective guest-memory-type resolver using default/fixed/variable precedence and defined overlap rules, then map that policy into NPT entries with existing split/update/coherence machinery. Handle SYSCFG controls and IORR/TOP_MEM coherently; do not shadow enables while forwarding the dependent physical routing registers. Coordinate affected processors and preserve host cacheability safety. Per-core ownership matters on CPUs that share these controls.

**Validation.** Pure effective-type tables, NPT entry inspection after guest writes, and a device/bus fixture with a defined transaction/ordering observation. Keep this work separate from MSR-05’s simpler mandatory TLB flush.

<a id="ns-04"></a>

### NS-04 — classic VMLOAD/VMSAVE use the wrong physical address domain

**Priority: High. Access/effort: Nonidentity NPT and two backing pages. Confidence: High; silicon comparison still needed.**

AMD §15.5.2, p. 527, defines classic VMLOAD/VMSAVE's operand as a system physical VMCB address. The separate VMLOAD/VMSAVE virtualization facility changes these instructions to translate a guest-physical operand through nested paging when the feature and VMCB enable conditions are satisfied (§15.33.1, p. 610). Those are different instruction semantics.

[Advertised SVM features](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/advertise.rs:36) omit VMLOAD/VMSAVE virtualization, and the merged controls do not enable it. Nevertheless, [L2 software execution](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/svm_insn.rs:197) invokes `reached()`, whose [translation branch](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/svm_insn.rs:242) sends the VMCB address through L1's NPT whenever L2 nested paging exists. In L1's exposed SVM machine, the classic system physical address belongs to L1's physical domain. The current code applies the virtualized instruction's address-domain transformation without exposing that feature.

**Non-timing probe.** Configure nonidentity L1 NPT mapping L2 GPA B to L1 physical C. Put distinct VMLOAD/VMSAVE data at L1 physical B and C; leave the L2 instruction unintercepted. Classic VMLOAD with RAX=B must use B in L1's physical domain. The software path instead uses C. Isolate or fix NS-03 first so the wrong register source does not mask this test.

**Mitigation.** Model the classic operand through L1 physical memory directly. If VMLOAD/VMSAVE virtualization is implemented later, select the translated domain only when the advertised capability and architectural VMCB enables require it; carry the corresponding control and fault semantics together. Reuse the existing memory translation interfaces.

**Verification.** Compare intercept-clear VMLOAD/VMSAVE on AMD hardware with a nonidentity NPT and record both source state and destination memory. Cover NPT off, NPT on with virtualization disabled, and enabled virtualization only on hardware that supports it. The manual distinction is strong evidence, but this specific path has not been tested on silicon here.

<a id="ns-06"></a>

### NS-06 — software L2 GIF does not consistently control events

**Priority: High. Access/effort: Event synchronization or debug-register probe. Confidence: High for the source mismatch; event routing needs hardware tests.**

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

<a id="ns-07"></a>

### NS-07 — composed NPT resynchronization can preserve invalid entries

**Priority: High. Access/effort: Requires an unsynchronized tracked page and explicit flush. Confidence: High for the predicate defect; end-to-end reproduction pending.**

The initial guest NPT walk contains substantial validity checks. The risky path is keeping an already composed mapping after a tracked table page was allowed to become unsynchronized.

[`compose::keeps`](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/compose.rs:56) calls [`guests_leaf`](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/compose.rs:90), which reconstructs a frame and page size but does not fully validate reserved bits or the permitted physical width. For nonlegacy large leaves, line 111 computes `entry & ADDRESS & !(span - 1)`. Invalid alignment bits are therefore discarded before comparing the frame. NX-with-NXE-clear is explicitly checked, but that one reserved-bit rule does not cover the remaining entry validity conditions.

**Concrete case.** Retain a composed 2 MiB mapping derived from a valid writable, user, accessed, dirty, present, PS-set L1 leaf. Let the table page become unsynchronized, then set reserved bit 13 in that leaf without changing the frame or permissions. The retention predicate masks bit 13 away and can keep the old composed leaf. An architecturally effective flush followed by access should walk the new L1 entry and produce a reserved-bit NPF. The composed mapping can instead remain usable.

Reachability is supported by [write tracking/flood handling](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/nested/mod.rs:564), the [existing unsynchronized-page test](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/nested/mod.rs:2409), and [entry-time synchronization](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/tree.rs:276). Repeated writes to an unrelated slot can release write tracking while retaining another slot's composed leaf. [Synchronization](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/nested/mod.rs:711) and pending-settlement paths reuse the incomplete keep predicate. [Root flush](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/nested/mod.rs:801) is not an unconditional deletion of every composed leaf.

**Mitigation.** Make retention contingent on the same complete validity constraints as a real walk, including the format, level, physical width, large-page alignment, and enabled paging features. Reuse the existing walker/entry validation instead of creating another independent interpretation. A conservative invalidation is correct when the retention predicate cannot prove validity. Pay particular attention to 2 MiB, 1 GiB, and legacy PSE/PSE-36 layouts.

**Verification.** Add a regression reproducing the existing unsync/flood transition, then alter the surviving target leaf to introduce each reserved-bit category, issue the guest-requested flush, and assert mapping removal and a correctly classified NPF on the next access. Exercise both synchronization and pending-settlement races. This audit did not run that end-to-end test; the retained-leaf predicate itself demonstrably omits the checks.


## Medium priority findings

<a id="apic-09"></a>

### APIC-09 — A legal x2APIC-to-xAPIC cycle breaks physical logical destinations

**Priority: Medium. Access/effort: Ring 0 plus logical device-interrupt source. Confidence: High.**

**Expected.** The legal sequence x2APIC → globally disabled → xAPIC restores a guest-programmable xAPIC LDR/DFR. Subsequent logically addressed device interrupts should follow those guest registers.

**Actual.** `hardware::mirror::promote` changes the real controller to x2APIC when the guest enters that mode ([crates/vlapic/src/hardware/mirror.rs:177](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/mirror.rs:177)), but there is no reverse path. A guest returning to xAPIC writes its own LDR/DFR; `LocalApic::set_logical_routing` returns false whenever the real interface remains x2APIC ([crates/apic/src/lib.rs:763](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/apic/src/lib.rs:763)). The mismatch is only logged at [crates/vlapic/src/hardware/mirror.rs:147](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/mirror.rs:147). Software-delivered guest IPIs use guest state, while a passthrough IOAPIC/MSI logical destination reaches hardware's derived x2APIC logical ID. The same issue exists from the outset if firmware left the real controller in x2APIC but policy seeds an xAPIC guest.

**Probe.** Perform the legal disable/re-enable sequence, assign an xAPIC logical destination that differs from the hardware-derived x2APIC identity, and trigger a controlled IOAPIC interrupt addressed logically to it. Compare destination CPU/IRR with a guest IPI addressed to the same guest logical ID. The two routing paths should agree.

**Mitigation.** Translate all device interrupt destinations according to guest mode and logical registers, or implement a safe physical mode transition with complete host interrupt quiescence/state restoration. The latter is complicated because returning hardware from x2APIC requires a disabling/resetting transition while host IPIs remain essential. Rejecting the guest's legal cycle would replace one deterministic deviation with another.

<a id="apic-10"></a>

### APIC-10 — Global APIC disable does not stop virtual NMI IPIs

**Priority: Medium. Access/effort: Easy ring 0 on two CPUs. Confidence: High source confidence; native model acceptance still needs verification.**

**Expected.** AMD 16.3.1 distinguishes software disable from APIC_BASE.AE=0. Software disable can still accept NMI/SMI/INIT/SIPI. This finding concerns NMI **IPI reception** by a globally disabled target, which must not be confused with a separate platform NMI input. Current KVM independently gates IPI target matching on hardware APIC presence before NMI routing; this corroborates the expected global-enable gate, but the exact target processor still needs a native comparison. Do not generalize this into a claim that global disable blocks every independently delivered event: the APM separately describes special ExtINT behavior while the APIC is disabled.

**Actual.** `delivery::raise` checks only whether pulzar owns the target, then unconditionally increments its NMI count ([crates/vlapic/src/delivery/mod.rs:271](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/delivery/mod.rs:271)). `targets` can still resolve a globally disabled target by physical ID ([crates/vlapic/src/delivery/destination.rs:55](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/delivery/destination.rs:55)). Neither the transfer to `Pending` nor NMI injection checks the target's APIC mode ([crates/exits/src/lib.rs:623](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:623), [crates/inject/src/lib.rs:417](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/inject/src/lib.rs:417)). INIT and SIPI also bypass ordinary acceptance, but their lifecycle behavior should be tested separately; this finding's simple probe is the NMI IPI.

**Probe.** CPU B disables its LAPIC globally and advertises readiness through shared RAM while continuing a controlled loop with a valid NMI handler. CPU A sends a physical-destination NMI IPI to B. An NMI handler record on B reveals the mismatch. Restore the APIC from B's ordinary code afterward; do not rely on an IPI to restore it.

**Mitigation.** Apply the target model's global-enable acceptance rule to NMI IPI reception while preserving its special behavior under software disable. Validate SMI/INIT/SIPI and ExtINT separately rather than applying a blanket gate to all event classes. Keep platform-originated NMI debt separate from LAPIC IPI reception so an APIC policy change does not accidentally suppress an independently delivered event.

<a id="apic-11"></a>

### APIC-11 — A guest-configured AMD error NMI is never raised

**Priority: Medium. Access/effort: Easy ring 0; AMD LVT message-type behavior. Confidence: High.**

**Expected.** AMD's error LVT has a message-type field (16.4.6, figure 16-15). A supported unmasked NMI configuration reports APIC errors through the guest's NMI handler; it does not become an ordinary fixed-vector delivery.

**Actual.** `Entry::has_delivery` permits the field on all entries except the timer, and `Entry::allows(NonMaskable)` accepts it ([crates/vlapic/src/registers/lvt/mod.rs:136](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/lvt/mod.rs:136), `:169`). Register writes/readbacks therefore accept an unmasked error-LVT NMI. But `delivery::error::raised` refuses every mode except `Fixed` ([crates/vlapic/src/delivery/error.rs:122](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/delivery/error.rs:122), especially `:132`) with only a host log message. ESR can show the new error while no corresponding NMI is delivered.

**Probe.** Establish the processor's AMD error-LVT NMI support. Program it to NMI, clear/latch ESR as required, and issue a fixed IPI with an illegal vector below 16. Read ESR and log NMI-handler entries. Repeat with a fixed error-LVT vector to prove the error source is enabled. All needed stimuli are guest-controlled register operations.

**Mitigation.** Deliver supported NMI error notifications through the existing NMI pending path, preserving ESR latching and avoiding recursive error reporting. Validate each LVT's allowed delivery modes from the specific AMD model's documentation. Do not accept/read back a mode while silently treating its event as undeliverable.

<a id="apic-12"></a>

### APIC-12 — SMI delivery is deliberately absent behind successful guest programming

**Priority: Medium. Access/effort: Ring 0; firmware-specific observable SMM handler. Confidence: High code confidence; platform-dependent detection.**

**Expected.** An architecturally supported SMI IPI or LVT delivery enters the appropriate SMM handling path. Its externally observable effect depends on platform firmware and may be a memory/mailbox/device state transition rather than a register the guest can read directly.

**Actual.** `Delivery::SystemManagement` only logs in [crates/vlapic/src/delivery/mod.rs:189](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/delivery/mod.rs:189). LVT SMI configurations retain their message-type bits but `Entry::allows` refuses them ([crates/vlapic/src/registers/lvt/mod.rs:173](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/lvt/mod.rs:173)); physical source programming substitutes a masked source ([crates/vlapic/src/hardware/sources.rs:241](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/sources.rs:241)). The writes themselves still complete. This is not fixed by forwarding a real SMI against the host's current state: SMM would then run against host context, with different correctness and isolation problems.

**Probe.** Only on a platform with a known, independently verified SMM handler that records a non-timing result for this SMI source, invoke it through the relevant legal APIC configuration and inspect that result. “No obvious response to arbitrary SMI” is not proof of virtualization: many firmware handlers intentionally do nothing for unrecognized sources. This is an implementation gap with platform-dependent detectability, not a universal one-instruction detector.

**Mitigation.** Either implement the architectural SMM virtualization/state-transfer path and source routing, or explicitly define this as an unsupported platform requirement. A narrow interception/forwarding scheme needs an audited model of which CPU context enters SMM and how RSM returns; changing only the ICR handler is insufficient.

<a id="apic-13"></a>

### APIC-13 — xAVIC LVT readbacks are stale after asynchronous physical state changes

**Priority: Medium. Access/effort: Ring 0 and controlled PMI/LINT source; xAVIC. Confidence: High.**

**Expected.** Delivery-status, LINT remote-IRR and, on applicable PMU hardware, automatic PMI mask changes reflect the controller's current state. A level LINT sets remote-IRR on acceptance and clears it at EOI (AMD 16.4.1); a guest read must reflect those transitions.

**Actual.** The software read path explicitly samples real LVT state: `lvt_readback` combines `real.pending()`, `real.remote_irr()` and automatic performance masking at [crates/vlapic/src/registers/lvt/table.rs:57](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/lvt/table.rs:57). A fresh AVIC page copies that sampled result ([crates/vlapic/src/avic/backing.rs:387](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/avic/backing.rs:387)), and a **guest trapped write** refreshes affected slots after programming ([crates/vlapic/src/avic/activation.rs:1944](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/avic/activation.rs:1944)). Subsequent xAVIC MMIO reads, however, are allowed directly from the backing page according to [crates/vlapic/src/face/table.rs:310](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/face/table.rs:310) and APM table 15-22. Physical delivery updates the real LAPIC; `arrival::arrived` publishes IRR/TMR/ISR-related state but does not refresh the corresponding backing LVT. EOI bookkeeping likewise does not resample the LINT LVT. No automatic AVIC mechanism copies physical-LAPIC LVT state into this host-allocated guest backing page.

The caveat is material: x2APIC LVT reads are intercepted by the current MSRPM (only TPR, EOI, ICR and SELF_IPI are passed through at [crates/vlapic/src/face/msr.rs:179](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/face/msr.rs:179)) and therefore can use the dynamic software readback. The defect is specifically xAVIC's direct MMIO reads while its page remains active, rather than a claim that all LVT reads are stale.

**Probe.** Use xAVIC and a level-sensitive LINT source. Read its LVT before the assertion, inside the first guest handler before EOI, and after EOI without rewriting the LVT or changing APIC mode. Expected remote-IRR transitions can be absent from the guest page. On a processor with automatic PMI LVT masking, perform the analogous mask-bit test after an independently established overflow. The physical PMI auto-mask behavior is model-specific and must first be confirmed.

**Mitigation.** Refresh dynamic LVT fields on physical delivery and EOI at the appropriate guest-controller boundaries, including all sources that can share a vector. Where the physical origin cannot be determined reliably, intercept those reads or demote the relevant acceleration rather than serve a stale projection. Test active-page reads specifically; tests that rebuild the backing page between samples hide this bug.

<a id="apic-14"></a>

### APIC-14 — xAVIC lets absent register slots act like backing RAM

**Priority: Medium. Access/effort: Easy ring 0; xAVIC and host-feature conditions. Confidence: High.**

**Expected.** The guest is explicitly presented an APIC without AMD extended space: capability/version indications are removed and software access treats that space as absent. A reserved aligned register offset must follow the relevant hardware error behavior; its existence should not change with the hypervisor's internal acceleration decision.

**Actual.** The model's table treats unknown offsets as absent ([crates/vlapic/src/face/table.rs:442](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/face/table.rs:442)) and the software MMIO path records illegal-register-address errors ([crates/vlapic/src/face/dispatch.rs:394](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/face/dispatch.rs:394)). AVIC allows any backing locations not explicitly named in table 15-22 to be read and written. The classifier preserves that behavior at [crates/vlapic/src/face/table.rs:337](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/face/table.rs:337). An aligned reserved offset such as `0x2A0` therefore behaves as ordinary backing memory in xAVIC: a write can survive a read without the model ever recording the access. This is not the undefined `register+4..+15` region; use an aligned, otherwise unimplemented register slot.

On hosts with extended-LVT fault-change support, reads of `0x500..0x570` also run directly despite the guest's hidden extension. Those backing slots are seeded with masked LVT reset values at [crates/vlapic/src/avic/backing.rs:121](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/avic/backing.rs:121), not the software face's absent-register behavior. Their writes also cause the more serious APIC-01 problem. A corrected-machine-check LVT at `0x2F0`, if exposed on a supported processor model, has no explicit AVIC row and likewise needs model-specific handling; ordinary AMD systems often do not expose that CMCI entry, so it is not claimed as a universal reachable failure.

**Probe.** Clear/latch ESR, access aligned reserved offset `0x2A0`, latch/read ESR and test a written pattern only where the bare-metal model defines its expected readback/error behavior. Repeat after a normal path change that demotes AVIC. On bit-27 hosts, compare extended-LVT read results with the guest's own APIC-extension claims. Do not elevate a reserved location's unspecified data value alone into an architectural proof; the documented illegal-address error and cross-interface consistency are the stronger checks.

**Mitigation.** Make the set of guest-exposed registers compatible with what hardware accelerates, and intercept/demote when the backing-page behavior cannot enforce the advertised absence. Clearing a CPUID bit does not make hardware stop accelerating the corresponding address. Sanitizing backing words once is insufficient because the guest can rewrite them without a VM exit.

<a id="apic-15"></a>

### APIC-15 — Lowest-priority delivery ignores AMD arbitration and focus

**Priority: Medium. Access/effort: Ring 0 and at least two CPUs; validate model behavior. Confidence: High code/spec discrepancy; model-qualified.**

**Expected.** AMD 16.6.2 specifies lowest arbitration priority for eligible logical destinations, focus-processor handling when enabled, and highest APIC ID as the tie break. The guest can read APR and control TPR/ISR state. Actual modern model behavior should still be checked against the relevant processor documentation before using a routing observation as a definitive hardware detector.

**Actual.** [crates/vlapic/src/delivery/arbitration.rs:79](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/delivery/arbitration.rs:79) rotates eligible CPUs by `vector % count`; it never consults APR, in-service/request focus, or APIC-ID tie breaking. `delivery::send` accepts the first target that can queue the request ([crates/vlapic/src/delivery/mod.rs:134](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/delivery/mod.rs:134)); `accept` does not reject a target merely because its TPR would hold the vector. The source comment says neither vendor specifies a choice, which contradicts the cited current AMD chapter. Guest SVR bit 9 is also discarded by `SPURIOUS_WRITABLE=0x1FF` ([crates/vlapic/src/registers/spurious.rs:99](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/spurious.rs:99)), so the readback claims focus checking enabled while delivery does not implement it.

**Probe.** On a model where these AMD xAPIC rules apply, configure two CPUs in one flat logical destination, no ISR/IRR focus, and distinct stable TPR/APR values. Send a legal lowest-priority IPI whose vector hashes to the higher-APR CPU. Inspect the resulting IRR/destination before enabling handlers. Repeat with equal APR and with an existing focus vector. Avoid lowest-priority x2APIC commands, which are reserved, and cluster configurations where this message type is unsupported.

**Mitigation.** Implement the target's applicable arbitration/focus rules with authoritative target priority state. The current reason for avoiding TPR is real: software copies can be stale while another guest CPU runs. Solving that requires intercepting/synchronizing relevant priority writes or using a hardware path with matching semantics, not applying the right formula to stale data. If a particular supported processor uses a different documented selection policy, model that policy explicitly and test it on hardware.

<a id="ctx-06"></a>

### CTX-06 — INIT/SIPI is treated as a fresh RESET and loses preserved state

**Priority: Medium. Access/effort: CPL0, second CPU + startup trampoline. Confidence: Confirmed.**

**Medium-to-high correctness severity; straightforward CPL0 multicore probe;
confirmed.**

[crates/exits/src/lib.rs:280-300](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:280) calls `start_at` or `restart` for virtual startup.
`crates/vcpu/src/vcpu.rs:985-996,1022-1034` constructs a fresh SaveArea, forces PAT
to its reset value, and replaces all old saved state. [crates/svm/src/save.rs:395-435](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/save.rs:395)
sets CR0 to `0x60000010`; zero initialization also discards saved syscall MSRs.

APM2 §14.1.3 Table 14-1 pp502-503 distinguishes INIT from RESET. In particular
CR0.CD/NW survive INIT. Ordinary MSRs, including the guest PAT/syscall state,
must follow their specified INIT behavior rather than a blanket zero/reset rule.
A previously running AP with CD=NW=0 comes back with both bits set, and the guest
can directly read this discrepancy. SIPI is not an independent reset of all state.
This is stronger than a boot-firmware fingerprint because the guest can create
and observe the state transition itself.

**Mitigation:** Give RESET, INIT, and SIPI separate state transformations. Apply
the INIT per-field preserve/reset table to the existing guest state, then update
only startup-specified state for SIPI. Cover VMCB state, MSR shadows, and resident
hardware state in one lifecycle inventory. Reuse existing SaveArea constructors
for actual RESET; do not duplicate an entire reset implementation.

**Validation:** Seed CR0.CD/NW, PAT, STAR/LSTAR/CSTAR/SFMASK, SYSENTER and feature-
dependent MSRs on an AP, INIT/SIPI it, and have a minimal trampoline record values
before OS initialization overwrites them. Compare with the same native processor.
Verify EFER's specified INIT reset and x87/SSE/XCR0/PKRU preservation separately.

<a id="ctx-07"></a>

### CTX-07 — INIT leaves resident DR0-DR3 values behind

**Priority: Medium. Access/effort: CPL0, second CPU + startup trampoline. Confidence: Confirmed source/spec mismatch; guest test outstanding.**

**Medium severity; easy CPL0 multicore register test; confirmed source/specification
mismatch, with guest execution still untested.**

DR0-DR3 remain resident across ordinary exits, which is sound while the host does
not use breakpoints and each guest CPU remains on its physical CPU. However,
[crates/vcpu/src/vcpu.rs:1022-1034](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:1022) only resets the VMCB and software GPRs. No guest
INIT path clears the live debug-address registers. AMD Table 14-1 lists zero for
DR0-DR3 after both RESET and INIT. The original rendered table on printed page
503 was checked to disambiguate its merged columns; the zero value spans both.
The current path preserves any pre-INIT nonzero addresses indefinitely.

**Mitigation:** Include live debug registers in the verified INIT state
transformation, using the existing x86_64 wrappers. Do not add unnecessary
DR0-DR3 switching on every exit. Inventory the model's breakpoint-mask MSRs and
their own INIT semantics at the same time.

**Validation:** Set four distinct canonical addresses, INIT/SIPI the AP, and read
them before enabling debug facilities; compare native and Pulzar. Check DR6/DR7
and breakpoint-mask behavior independently. A missing write in the world switch
alone is not a general runtime debug-register bug.

<a id="ctx-08"></a>

### CTX-08 — Initial SPEC_CTRL is lost on CPUs with automatic SVM virtualization

**Priority: Medium. Access/effort: Controlled firmware, supported SPEC_CTRL. Confidence: Confirmed initial-state gap.**

**Medium severity; conditional firmware-state probe; confirmed initial-state gap.**

[crates/snapshot/src/lib.rs:50-56](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/snapshot/src/lib.rs:50) groups SPEC_CTRL among fields supposedly inert
without optional virtualization controls. Capture does not read it; SaveArea
initializes it to zero ([crates/svm/src/save.rs:362](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/save.rs:362)), and
[crates/hv-core/src/main.rs:745-749](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:745) copies that state to the initial guest.

APM2 §15.37.1 pp646-647 says that on SpecCtrl-capable SVM processors VMRUN loads
guest SPEC_CTRL from the VMCB. No separate enable switch is described. Guest
WRMSR updates the guest copy and VMEXIT saves it. Thus a nonzero firmware value
is not preserved just because the host never rewrites the physical MSR. The host
value can still impose controls through OR composition; that does not make guest
readback correct. Steady-state native guest accesses on such CPUs are hardware
virtualized, so they are not all broken.

**Mitigation:** Feature-gated capture of the initial guest SPEC_CTRL, and explicit
lifecycle semantics. Keep host-imposed controls separate from guest readback.

**Validation:** Controlled firmware sets a supported nonzero value before the
loader; guest firmware reads it after entry. Then test guest writes/readback
across exits and INIT, using the processor's supported bit mask. No speculative
execution timing test is needed.

<a id="ctx-09"></a>

### CTX-09 — CET-enabled inherited firmware state has no complete transition

**Priority: Medium. Access/effort: CET-enabled firmware. Confidence: Validation gap.**

**Status: Inherited-state validation gap; no guest reproduction.**

**Medium potential boot correctness issue; uncommon platform prerequisite;
validation gap, not a demonstrated defect on the current machine.**

SaveArea contains S_CET/SSP/ISST_ADDR ([crates/svm/src/save.rs:176-181](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/save.rs:176)) but
initializes them to zero (lines 340-342). Firmware capture leaves them that way,
while retaining CR4. Seeding changes ordinary RIP/RSP for portal entry without a
matching shadow-stack transition ([crates/hv-core/src/main.rs:745-749](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:745)).
The APM VMRUN checks/CET clean group describe these as guest architectural state,
not fields controlled by the LBR/PMC enable bits. Firmware with supervisor CET
already active needs more than an assumption that untouched registers survive.

**Mitigation:** Define supported inherited CET states. Capture all relevant
state and transition normal/shadow stacks coherently, or detect and reject an
unsupported firmware configuration before takeover. Merely copying SSP without
accounting for the portal call chain is insufficient.

**Validation:** Controlled CET-enabled UEFI environment, before/after entry
register snapshots, and portal call/return fault behavior. An OS enabling CET
later in a normal boot does not validate this inherited-state case.

<a id="dev-09"></a>

### DEV-09 — Completion acquisition still reads payload before status validity

**Priority: Medium. Access/effort: Hard; split DMA publication. Confidence: High missing acquisition sequence; manifestation conditional.**

**Evidence.** [crates/drivers/nvme/src/controller.rs:361-375](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:361) reads a 16-byte CQE, then tests phase and uses the copied CID. [crates/memory/src/physical.rs:68-81](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/physical.rs:68) delegates the copy to `DirectMap::read`. For 16 bytes the current implementation uses opaque `rep movsb` ([crates/paging/src/direct.rs:275-279](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/paging/src/direct.rs:275), `434-441`), not a dedicated status-acquire followed by stable payload reads.

**Expected / actual.** A DMA consumer must establish the validity/phase publication before depending on the remaining fields. A producer can write the entry fields and publish status last; reading bytes before that publication can combine old content with a fresh phase. The current opaque assembly prevents the earlier ordinary-Rust-copy/compiler-aliasing issue, but it does not convert a multi-byte read begun before publication into an acquired complete CQE. A Rust mutex orders host threads, not device DMA.

**Probe.** Use a producer model that writes payload and then phase separately while the consumer copies the entry. Verify it never consumes an old CID with a fresh phase. Real controller manifestations depend on DMA transaction granularity and actual execution; this is not claimed to be a deterministic probe on every x86 build.

**Mitigation.** Introduce an appropriate foreign/DMA status read of its atomic width, followed by the platform's required compiler/hardware acquire ordering and stable field/data reads. Corresponding release publication is needed for shadow CQEs. Reuse the existing opaque foreign-memory boundary rather than returning to ordinary racing Rust copies.

**Validation.** Split producer publication, CQ reuse and phase wrap; optimized access inspection; never mix old/new CID or status; response reads only after acquired completion. **Correction:** the old `copy_nonoverlapping` premise is fixed and is not evidence for the current finding.

<a id="dev-12"></a>

### DEV-12 — Realtek MMIO adoption uses BAR0 even when BAR0 is port I/O

**Priority: Medium. Access/effort: Fixture/real controller with BAR0 I/O. Confidence: High.**

**Evidence.** [crates/drivers/ethernet/src/realtek.rs:91-99](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/realtek.rs:91) uses only BAR0's `memory_base()` and sizes slot0. [crates/pci/src/bar.rs:84-88](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/pci/src/bar.rs:84) refuses a port BAR as memory. The fixture selects `rtl8139` ([crates/xtask/src/vm.rs:242](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/xtask/src/vm.rs:242)); current QEMU `hw/net/rtl8139.c` registers BAR0 as I/O and BAR1 as MMIO. This was rechecked from current source.

**Expected / actual.** That fixture is rejected as `Unaddressed` before its Realtek MAC/EEPROM overlay exists. Conventional real controllers with that layout are likewise skipped. This is a coverage failure and explains why tests against the intended fixture may never exercise EEPROM emulation; a native Realtek identity alone does not prove Pulzar's presence.

**Probe.** Compare the PCI BAR inventory with registered interception and actual MMIO/PIO identities. The fixture's Realtek path should currently remain native.

**Mitigation.** For each explicitly supported model, select and validate its documented memory BAR using the existing typed BAR inventory. Interpose its I/O alias too; merely choosing BAR1 leaves an alternate path.

**Validation.** Actual RTL8139 BAR0-I/O/BAR1-MMIO layout; representative supported RTL8168/8169 layouts; unsupported revisions; both I/O and MMIO behavior. Fixing this exposes the latent Realtek correctness defects above, so adoption should not be treated as the only required fix.

<a id="dev-13"></a>

### DEV-13 — Alternative factory identity surfaces are still native

**Priority: Medium. Access/effort: Easy; documented alternative identity interface. Confidence: High coverage gap; detector conditional.**

**Evidence.** Intel NVM access is explicitly left untrapped ([crates/drivers/ethernet/src/intel.rs:23-32](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/intel.rs:23), `ethernet/src/lib.rs:61-67`). Realtek I/O is explicitly left native (`ethernet/src/lib.rs:69-74`). PCI DSN is read into inventory, not interposed ([crates/pci/src/extended.rs:552-554](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/pci/src/extended.rs:552)); no VPD/DSN rewrite is present in these driver registrations. NVMe only rewrites three fields and ignores other opcodes (`nvme/src/identify.rs:4-11`, `command.rs:112-121`).

**Expected / actual.** Native EEPROM/flash/mailbox factory addresses can remain available alongside claimed replacement permanent identities. NVMe subsystem NQN is unchanged, including devices whose NQN is derived from native identity; supported Persistent Event Log/vendor identity pages can carry additional original identity. PCI DSN/VPD may be independent values or additional representations. Most unhandled NVMe commands do not carry identity, and SMART alone is not asserted to contain a serial.

**Probe.** Enumerate documented advertised identity-bearing interfaces and compare fields only where the specification/device defines their relationship. Comparing current MAC against permanent MAC alone is inconclusive because native software can change current MAC; use reset/permanent semantics or the direct alias DEV-19 instead. Unrelated DSN and disk serial values need not be equal.

**Mitigation.** Decide exactly which identity is being replaced and enumerate all representations per supported controller. Use one canonical mapping, with serialization and checksums appropriate to each interface. Preserve unrelated native vendor/device identity when the goal is architectural transparency. Restricting support explicitly is preferable to promising universal concealment from a partial overlay.

**Validation.** Permanent-address queries, NVM dump APIs, documented flash/mailbox interfaces, port/MMIO aliases, advertised NVMe forms/logs/NQN, and actual documented DSN/VPD relationships. A missing replacement is high-confidence; strength as a virtualization detector is interface dependent.

<a id="dev-15"></a>

### DEV-15 — Realtek EEPROM parsing assumes padding and ignores access mode

**Priority: Medium. Access/effort: Easy on an adopted supported serial EEPROM. Confidence: High; latent on fixture.**

**Evidence.** [crates/drivers/ethernet/src/eeprom.rs:52-60](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/eeprom.rs:52) fixes command length at `5 + address_bits`; `148-179` counts every clock from select, rather than seeking the serial start bit. Decode occurs only at that fixed length (`209-218`). Input mode bits 7:6 are never inspected by `wrote()`, and `drives()` overrides output whenever selected (`203-205`). `realtek.rs:271-275` sends every write spanning the control byte to it, and `245-261` overlays output without a mode check. Existing tests generate the same fixed padding (`eeprom.rs:281-298`).

**Expected / actual.** Supported Microwire parts synchronize on the start bit and accept differing leading-zero counts. Pulzar can decode response clocks as command bits or return shifted/wrong data for otherwise equivalent legal reads, even for unchanged configuration words. The RTL8139 register's normal/autoload/programming/config-write modes also select different behavior; the current model can consume/drive serial state outside EEPROM programming mode. Current QEMU's parser waits for the first one, and its Cfg9346 access passes wires to the EEPROM only in programming mode (0x80).

**Probe.** On a genuinely adopted supported EEPROM, read a nonidentity word with the minimum legal start+opcode+address sequence and with extra leading zeros. Compare defined output/control behavior across documented access modes. Do not rely on undefined simultaneous chip-select/clock transitions.

**Mitigation.** Implement the exact supported chip's start/opcode/address/data state machine and controller mode gating, including deselect and autoload behavior. Keep native chip semantics separate from QEMU-specific stream behavior.

**Validation.** Several leading-zero counts, every address, partial command deselect, mode transitions, sequential reads and wrap as documented for the chip. **Correction:** sequential address advance/wrap now exists at `eeprom.rs:181-192`; it is not a currently missing implementation. Fixture reachability remains latent because of DEV-12.

<a id="dev-16"></a>

### DEV-16 — Writable EEPROM effects are hidden behind an immutable snapshot

**Priority: Medium. Access/effort: Hard; supported writable EEPROM, disposable fixture. Confidence: High state omission; device conditional.**

**Evidence.** EEPROM words are immutable ([crates/drivers/ethernet/src/eeprom.rs:69-78](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/eeprom.rs:69)). Only Read/Silent operations exist (`103-109`, `209-215`). `realtek.rs:271-281` forwards all physical wire writes; the shadow never performs accepted write, erase or protection operations. `drives()` always supplies its own output while selected, so hardware ready/busy signaling is not transparently forwarded either. Harvest modifies only three address words (`realtek.rs:216-220`).

**Expected / actual.** For a writable supported EEPROM, hardware may accept a write to a nonidentity configuration word while the guest keeps reading the original snapshot. A subsequent reload can change hardware behavior without changing the shadow's reported contents. Where the particular image format has a checksum over MAC words, changing those words alone also invalidates that checksum. No universal RTL8139 checksum requirement is asserted.

**Probe.** Prefer a device model. Use documented write enable, writable scratch/config word, ready protocol, readback, protection and reload. No physical EEPROM write was performed during this audit; an on-device write requires a sacrificial/recoverable test setup.

**Mitigation.** Either implement supported operations against a coherent virtual NVM image, including persistence and reload effects, or proxy accepted operations while keeping shadow and physical effects consistent. A read-only policy must reproduce documented write protection, not physically accept writes behind stale reads. Update only actual format-defined checksums.

**Validation.** Write/erase/protect/readback; ready state, without duration measurements; reset/autoload; identity and nonidentity words; checksum consistency for each supported image format. Conditional on the device being writable and successfully adopted.

<a id="dev-18"></a>

### DEV-18 — Adoption starts from fictitious disabled queues; failures can leave partial interposition

**Priority: Medium. Access/effort: Custom boot path or adoption failure. Confidence: High.**

**Evidence.** NVMe adoption reads CAP and constructs `Admin::new()` ([crates/drivers/nvme/src/controller.rs:117-138](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:117)), with disabled/empty queue state (`482-493`). It does not capture current CC/AQA/ASQ/ACQ or live cursors. Devices are adopted only at the firmware handoff ([crates/exits/src/firmware.rs:299-314](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/firmware.rs:299)). Failures log and continue (`nvme/src/lib.rs:153-186`, `ethernet/src/lib.rs:147-168`). `Partition::interpose()` protects NPT before registering a device and returns early on a later failure ([crates/partition/src/lib.rs:176-195](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/partition/src/lib.rs:176)); previous registrations and protection are not rolled back with their accumulated `Change`.

**Expected / actual.** A guest retaining a valid initialized controller across handoff can keep issuing commands through queues Pulzar never learned, then see different identity once it reprograms those registers. Successful adoption does not imply complete coverage of live state. On registration failure, a device reported as left alone may instead have part of its interception installed. BAR sizing also assumes the takeover boundary makes its temporary decode changes safe ([crates/pci/src/size.rs:55-64](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/pci/src/size.rs:55)); live DMA/controller ownership deserves explicit quiescence rather than inference from CPU ownership alone.

**Probe.** Controlled boot harness retains initialized queues and does no unnecessary reset after handoff. Fault-inject registration at each allocation/map/second-region step and inspect both NPT and registered device state. Before/after-boot identity comparison belongs jointly to the firmware chapter.

**Mitigation.** Adopt at a known owned/quiescent controller boundary, or capture all relevant live state coherently. Make installation transactional, or complete/roll back a documented safe state and pay required translation barriers even on error. Declare unsupported coverage instead of calling a partial interception native passthrough.

**Validation.** Already-enabled controller, retained queues, delayed reprogramming, outstanding DMA at takeover, per-step registration failures and multiple controllers with one failure. Exact hardware disturbance is conditional; absence of live queue capture and transactional installation is confirmed.

<a id="dev-20"></a>

### DEV-20 — Two distinct valid MAC suffixes produce exactly the same replacement

**Priority: Medium. Access/effort: Hard; two particular valid original MAC suffixes. Confidence: Confirmed by compiled crate.**

**Evidence.** [crates/drivers/ethernet/src/mac.rs:80-86](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/mac.rs:80) independently transforms only the final three MAC bytes with `spoof::bytes`; that function XORs them with a stream that itself depends on the input ([crates/spoof/src/lib.rs:98-107](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/spoof/src/lib.rs:98), `116-127`). This is not a permutation of the 24-bit suffix domain. A local harness linked against the current release `spoof` crate with the current `config::serial_seed()` bytes produced:

```text
00:03:a7 -> [28, 5f, 9e]
00:12:c2 -> [28, 5f, 9e]
collision: true
```

The result was executed, not inferred from a probability estimate. For any shared first three MAC bytes, those two distinct full input addresses become the same full output address. The harness is saved as `mac-collision.rs` in this report directory. Its successful build used `rustc --edition=2024 -C opt-level=3 -C lto=fat`, matching the existing release crate's LTO mode. An initial standalone link without LTO failed to consume that existing archive; the corrected link and executable both succeeded.

**Expected / actual.** Distinct valid addresses should remain distinct when both are exposed simultaneously. The transform can create duplicate current/permanent identities and, once the guest programs the advertised values into physical filters, ambiguous frame routing. Actual reachability requires matching original suffixes on interfaces with the same prefix; it is not claimed that arbitrary two installed cards collide. A firmware/device model can validly initialize the two current register addresses before adoption to demonstrate it without guessing physical serials.

**Probe.** Two same-prefix interfaces with these original suffixes; compare their advertised addresses after adoption and their receive-filter behavior after ordinary driver programming. The compiled suffix demonstration already establishes the mapping defect; no live network effect was tested. Duplicate MAC addresses alone are not proof of virtualization: native misconfiguration can produce them too. Attribution requires the controlled distinct-input/replacement comparison or corroborating interposition evidence.

**Mitigation.** Use a suitable established keyed permutation over the intended fixed suffix domain when preserving a shared prefix and global one-to-one mapping is required, or maintain a persistent canonical allocation with explicit collision detection for all jointly visible identities. A generic PRF truncated to 24 bits alone is not a uniqueness guarantee. Define how different machine keys and absent identities interact with the uniqueness domain.

**Validation.** Retain this pair as a regression example, check the intended domain for injectivity when practical, and test two-controller enumeration/filter programming. Validate zero and reserved encodings separately.

<a id="em-06"></a>

### EM-06 — F2 MOVS behavior differs from the audit Ryzen

**Priority: Medium. Access/effort: Trapped device operand; kernel or supplied user mapping; easy controlled comparison. Confidence: Native MOVSB behavior verified on audit machine; not claimed universal architectural guarantee.**

**Evidence.** [crates/emulate/src/string.rs:103-111](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/string.rs:103) rejects every `has_repne_prefix()` MOVS/STOS/LODS before reading a count or performing an element. [crates/exits/src/npf.rs:319](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/npf.rs:319) then skips the instruction as in EM-01. This is independent of whether the device transfer size itself is supported.

**Observed native behavior.** On the audit machine, reported as AMD Ryzen 7 7800X3D, direct user-mode `F2 A4` copied all four source bytes, advanced RSI/RDI by 4, and left RCX=0, exactly as `F3 A4`. This was normal RAM in a local Windows process, not a boot test of Pulzar. The machine's absence of any outer hypervisor was not independently established. The result is a concrete observed CPU profile; it is not asserted to be a cross-generation architectural guarantee for undocumented prefix combinations.

**Conceptual detection test.** In the guest, compare F2 and F3 string moves on ordinary RAM and on a safely mapped trapped device supporting the chosen transaction. The RAM case runs directly on the processor, whereas the MMIO case uses this prefix rejection. Capture destination contents, index registers and remaining count. An F2 instruction with a device operand currently advances RIP without any of those effects.

**Proposed mitigation.** Establish the intended AMD prefix semantics from the instruction manual and supported processor measurements, then implement F2 repetition where appropriate. At minimum do not conflate an unimplemented prefix combination with an architecturally completed no-op. Keep a documented CPU-profile qualification for genuinely undefined combinations.

**Validation.** F2/F3 MOVS/STOS/LODS for counts 0, 1 and several elements, both directions, 16/32/64-bit address size, ordinary RAM and MMIO, with TF and a cross-page stop. This audit experimentally verified MOVSB only; STOS/LODS need their own measurements.

<a id="em-07"></a>

### EM-07 — Watched-page writes omit alignment checking

**Priority: Medium, conditional. Access/effort: nested, watched guest RAM mapped to CPL3, CR0.AM/RFLAGS.AC; NPF wins before guest #AC. Confidence: Missing check confirmed; target CPU exception ordering unverified.**

**Evidence.** [crates/emulate/src/watched.rs:119-149](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/watched.rs:119) checks the decoded form, segment/address and page translations, then immediately stores or updates memory. It never constructs/checks `Plan::alignment_fault`, which is used by normal moves at [crates/emulate/src/mov.rs:334](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mov.rs:334) and strings at [crates/emulate/src/string.rs:178](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/string.rs:178). The alignment helper is [crates/emulate/src/plan.rs:191-209](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/plan.rs:191). The watched CAS container permits, for example, a word at an odd offset contained within an aligned doubleword (`watched.rs:355-371`). Stores have no alignment restriction beyond the ordinary memory helpers.

**Expected versus actual.** At CPL3, CR0.AM=1 and RFLAGS.AC=1, an unaligned ordinary word/dword access owes `#AC(0)` unless another architectural condition takes precedence. If a write to watched RAM first reaches L0 as an NPF, this emulator can write and retire it without checking that condition. A guest hypervisor can map its watched table page into user space; the page need not contain an important live table entry at the probe offset.

**Confidence limit.** The missing check is definite. NPF versus `#AC` ordering on the target CPU must be established before calling this a universal guest-visible failure. AMD APM2 section 8.5 groups some relevant data-access exceptions at the same priority and section 15.12.17 describes `#AC` interception; neither a unit test nor the source alone establishes the hardware route. It is a medium-priority conditional finding, not a claimed successful guest test.

**Proposed mitigation.** Reuse the existing ordinary alignment check for the watched access before any store or CAS. Where exact exception ordering is unknown, relinquishing the page watch and allowing hardware to execute the instruction is already an available correctness fallback ([crates/exits/src/npf.rs:142-148](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/npf.rs:142)). Do not inject an invented exception merely because the emulator cannot perform an otherwise valid operation.

**Validation.** A guest integration test enabling/disabling AM, AC and CPL3 separately, with aligned and unaligned watched stores/RMW operations. Compare vector, error code, memory changes, flags and RIP with the same untracked RAM page. Include a guest page fault competing with the alignment check.

<a id="mem-06"></a>

### MEM-06 — Passthrough MMIO cannot serve as the other emulated memory operand

**Priority: Medium, device dependent. Access/effort: Legal move between a trapped region and an unregistered device register. Confidence: High for path; transaction legality must be established for the device.**

**Evidence.** [Physical::ram_span](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/physical.rs:263) now proves that the actual direct-map page maps the expected SPA before dereferencing it. [checked_ram_span](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/physical.rs:281) correctly returns `NonRam` for a passthrough aperture or hole. This fixes a serious class of host pointer faults. However, [device classification](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/composed.rs:100) knows only regions registered with NPT as interposed/sunk devices. An unregistered device operand follows [the ordinary-memory load path](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/operand.rs:180), which calls `guest.read` and receives `NonRam`. The NPF caller again [skips the instruction](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/npf.rs:300).

**Expected versus actual.** It is correct to refuse an unsafe RAM pointer into MMIO. It is not an architectural completion of a valid guest move. A supported-width `MOVS` from a passthrough device register into a trapped region, or the reverse, can work on the physical machine but be dropped here. Whether a given device allows that transaction must be checked in its register specification; this is not a claim that arbitrary MMIO reads, widths, or side effects are interchangeable with RAM.

**Conceptual probe.** Use a harmless documented readable register on an unregistered BAR and a valid supported-width destination transaction in a trapped BAR. Execute one scalar string move with segment, page permissions, and alignment all valid. Compare destination/guest registers and, where a test device provides it, transaction count. A purpose-built test device provides the clearest oracle and avoids consuming a destructive hardware register.

**Mitigation.** Keep the RAM-membership check. Add a device-aware path for legitimate passthrough accesses, or a safe temporary native-execution fallback with the necessary NPT synchronization and instruction-commit accounting. Never repair this by blindly reopening arbitrary numeric addresses through the RAM direct map. The emulator needs to distinguish RAM, registered device, passthrough device, and invalid physical hole before performing irreversible accesses.

**Verification.** Test both directions between a trapped test region and an unregistered test aperture, successful versus unsupported widths, side-effecting reads, and RAM/MMIO boundary splits. An invalid hole must remain rejected without causing a host page fault, while a supported device transaction must not become a no-op.

<a id="mem-07"></a>

### MEM-07 — A20 control is stored or forwarded without a guest address-mask model

**Priority: Medium, platform dependent. Access/effort: Real mode and a functioning platform A20 gate. Confidence: High for missing implementation; unsuitable as a universal detector.**

**Architecture.** AMD §1.2.4 defines A20 masking for real-address mode and warns against using it in other modes. Section 15.25.11 says there is no provision for applying A20 masking to guest physical addresses; a VMM can emulate it through nested mappings. Section 15.30.2 defines VM_CR.DIS_A20M as disabling A20 masking.

**Evidence.** [write_vm_cr](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:343) explicitly stores the A20-related control while saying it is not acted on. The primary guest's [base interception setup](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:355) does not enable IOIO interception, and there is no platform A20-gate model or NPT bit-20-remapping path in the audited non-TPM code. The [unpaged software walk](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/mod.rs:81) simply treats the linear address as physical.

**Observation and limit.** On a machine where the chipset/controller really supports disabling A20, a real-mode guest can manipulate the gate, read back its control state, and compare distinct memory locations separated by bit 20. Without a guest mask, they remain distinct when native execution would alias. Clearing/setting the guest's DIS_A20M control supplies another consistency check, but only in combination with a supported asserted A20 source. Many modern platforms do not expose a functioning legacy gate; absence of aliasing on those machines is not proof of virtualization. Long-mode A20 tests are not valid substitutes.

**Mitigation.** Decide whether the exposed platform supports legacy A20. If it does, intercept and model its actual control source(s), combine them with the guest VM_CR state, and apply the resulting real-mode mapping change consistently to NPT and software memory access, with appropriate invalidations. Do not allow guest gate control to unexpectedly affect host addressing. If the platform omits the feature, expose a consistent unsupported/always-enabled platform behavior rather than successful contradictory controls.

**Verification.** Run a real-mode fixture on a known working A20 platform, using two safe guest scratch locations that differ in bit 20. Verify gate readback, aliasing, restoration, per-CPU behavior where applicable, DIS_A20M interaction, and consistency between hardware and software-emulated accesses. This overlaps the VM_CR effects finding in the MSR report; it is the memory-side implementation requirement for that control.

<a id="msr-10"></a>

### MSR-10 — VM_CR.R_INIT works only in the nested build

**Priority: Medium. Access/effort: CPL0 on two vCPUs. Confidence: Confirmed; nested path already implements it.**

**Evidence.** [The default VM_CR write](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:343) explicitly stores R_INIT, DPD and DIS_A20M without acting on them. On INIT, [lib.rs:645–647](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:645) chooses Init::Reset when Nested is absent. By contrast [Nested::guest_init](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/events.rs:375) reads virtual R_INIT and returns Redirect, which [the caller delivers](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:658).

**Architecture.** APM2 §15.21.8, §15.28 and §15.30.1: an un-intercepted native INIT with R_INIT set becomes SX, vector 30, error code 1. VM_CR remains accessible when SVME is clear.

**Observation.** Guest CPL0 sets R_INIT on another vCPU with a valid SX handler and sends INIT via virtual APIC. In the default build Pulzar resets/holds that vCPU instead of delivering SX. This is a functional difference independent of timing. The nested implementation should not be reported as missing the same logic.

**Mitigation.** Share the virtual INIT decision logic with the default Virtualization model, preserving the lock/disable personality. Reuse existing vlapic::redirect_init and events::redirected. DPD and DIS_A20M need explicit supported-platform policies too: connect A20 disable to any guest A20 mechanism, and define which guest-visible debug facilities DPD controls.

**Validation.** Two-vCPU R_INIT clear/set tests checking SX vector/code and preserved versus reset state. Test A20 aliasing in real mode only on a platform that actually exposes an A20 gate. DPD’s specific internal debug effects require the target PPR.

<a id="msr-11"></a>

### MSR-11 — TSC_RATIO availability disagrees with the default CPUID profile

**Priority: Medium. Access/effort: CPL0, one RDMSR; no time measurement. Confidence: Confirmed on TscRateMsr CPUs.**

This finding is only about whether an MSR access succeeds; no timestamp or rate measurement is involved.

**Evidence.** [Timestamp::of](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:387) recognizes TSC_RATIO, but [both reads](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:427) and [writes](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:445) always fault for Ratio. The non-nested CPUID handler leaves the hardware SVM feature word intact.

**Architecture.** APM2 §15.30 says these SVM MSRs exist regardless of EFER.SVME; §15.30.5 describes TSC_RATIO as an implemented R/W MSR when TscRateMsr is set. Disabling use of VMRUN does not remove the register.

**Observation.** A CPU advertises CPUID 8000000Ah:EDX[4]=1, yet RDMSR(C000_0104h) GP faults. This is a cheap feature/access contradiction. The nested view excludes TscRateMsr, so the same contradiction is not automatically present there.

**Mitigation.** In the disabled-SVM personality, keep a feature-gated virtual ratio register with correct reserved-bit validation and readback. Writes should not alter the primary guest’s hardware timing domain merely because it is physically in guest mode: in its exposed native-host personality the register controls guests it cannot launch. Alternatively define a coherent CPU profile that omits the feature and matches its unavailable-register behavior.

**Validation.** Presence/absence and legal/reserved-bit read/write tests; assert the physical host ratio remains unchanged. No rate test is necessary for this availability defect.

<a id="msr-12"></a>

### MSR-12 — AVIC doorbell write access is replaced with GP unconditionally

**Priority: Medium. Access/effort: CPL0, legal-value WRMSR in a disposable fixture. Confidence: Confirmed handler behavior; native availability should be verified by CPU model.**

**Evidence.** [msr.rs:168–173](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:168) faults both read and write access to C001_011Bh. The default CPUID view leaves AVIC advertised if hardware implements it.

**Architecture.** APM2 §15.29.8.2 page 601 distinguishes the directions: reads GP, whereas a legal write sends a physical-APIC-ID doorbell. It does not state that every write faults when the writing software is not currently running a guest. Exact availability under firmware-disabled SVM should be checked on the target CPU.

**Observation.** A supported native profile accepts a correctly formed doorbell write while Pulzar returns GP. This is less attractive than GHCB or ordinary CPUID probes because it requires a write to a hardware-delivery facility and the exact platform prerequisites must be established.

**Mitigation.** Model access legality separately from physical delivery. Never forward the guest’s destination to the real doorbell. A disabled-SVM guest has no running virtual AVIC destination of its own, so a legal virtual write may be an effect-free operation if that matches the chosen profile. When AVIC is hidden in the nested profile, follow the absent-feature behavior instead. Preserve the correct read GP and reserved-bit checks.

**Validation.** Handler tests for read, legal write, reserved bits and feature absence; target-hardware comparison only in a controlled fixture.

<a id="ns-08"></a>

### NS-08 — L1 NPT Accessed-bit clearing can disappear

**Priority: Medium. Access/effort: Requires retained composed mappings and A-bit sampling. Confidence: High for the predicate defect; end-to-end reproduction pending.**

[The retention predicate](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/compose.rs:56) checks Dirty before preserving write permission but does not check Accessed. [Structural comparison](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/nested/layout.rs:414) deliberately masks both A and D out. [Subtree synchronization](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/nested/mod.rs:1235) can consequently preserve a mapping when L1 cleared an Accessed bit while the page was unsynchronized.

Clearing A alone is not sufficient for a correct detection claim because processors can retain translations until software invalidates them. The distinguishing case includes an architecturally sufficient guest-requested flush. On hardware, the next access must rewalk and set required Accessed bits in the L1 NPT. Pulzar may rewalk only the retained composed table, so the L1-visible A bit stays clear.

**Non-timing probe.** Build and access the mapping, make the relevant table page unsynchronized, clear a leaf or ancestor A bit, issue a full relevant-ASID flush through VMRUN, access L2 memory again, then inspect the original L1 NPT. The result is a page-table bit comparison, not a timing measurement.

**Mitigation.** Invalidate composed mappings whose survival would bypass required A-bit updates after the guest's flush. This includes descendant mappings when an ancestor A bit was cleared. Alternatively, use existing synchronized page-table update infrastructure to set the required bits with the same validity and race handling as a real walk; conservative invalidation is easier to prove. Retain the existing first-write/D-bit handling rather than weakening it.

**Verification.** Test A clearing at every supported level, with and without unrelated entry writes that trigger the unsynchronized state, and with local versus cross-vCPU invalidation. Ensure tests include the explicit flush so they do not mistake architecturally allowed stale-TLB behavior for a defect.

<a id="ns-09"></a>

### NS-09 — a32 VMRUN restores a truncated host RAX

**Priority: Medium. Access/effort: One prefixed VMRUN. Confidence: High.**

AMD §15.5.1, pp. 522–523, distinguishes effective-address formation from saving/restoring the host RAX. An address-size override can select a 32-bit physical operand while the full host RAX remains architectural host state.

[Extension decoding](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/extension.rs:72) truncates RAX to obtain the physical address. [Nested entry](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/vmrun.rs:320) saves only that normalized address in `Host.vmcb12`. [Nested return](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/reflect.rs:229) restores it into RAX. [The INVALID return path](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/vmrun.rs:379) also overwrites RAX with the normalized block address.

**Non-timing probe.** In 64-bit L1 code, set RAX to a nonzero upper-half sentinel plus a valid low-32-bit VMCB address. Execute `67 0F 01 D8` (a32 VMRUN). The effective VMCB address is the low 32 bits, but the returning host must retain the original full RAX. Pulzar returns a zero upper half. Test a valid L2 exit first, then a rejected VMCB.

**Mitigation.** Save raw host RAX separately from the effective physical VMCB operand. Preserve both meanings through successful and invalid entry paths. Keep existing mode-aware next-RIP calculation.

**Verification.** Test long-mode default and a32 address sizes, legacy 16/32-bit forms where supported, successful entry, invalid VMCB return, and instruction-fault paths. Check unchanged upper bits separately from correct operand truncation.

<a id="ns-10"></a>

### NS-10 — L2 INVLPGA invalidates only the currently selected context

**Priority: Medium. Access/effort: Requires a cached translation in another ASID. Confidence: High source confidence; legal target cases need hardware comparison.**

[The L2 instruction handler](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/svm_insn.rs:214) matches `Instruction::Invlpga { .. }` and flushes the current L2 hardware block with `FlushGuest`, discarding both the requested linear address and ECX ASID. The [L1 instruction path](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/svm_insn.rs:158) already maps the requested guest ASID; [the ASID map](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/asid.rs:71) includes the exposed host ASID zero.

AMD §15.16.2, p. 551, defines INVLPGA using the rAX linear page and ECX ASID. A broader invalidation can be correct, but flushing only a different context cannot substitute for the requested invalidation. The source currently gives no effect to an alternate target ASID. This is independent of NS-03's earlier incorrect RAX source.

**Non-timing probe.** Cache a mapping in another exposed ASID, modify its page table, execute an otherwise legal, unintercepted L2 INVLPGA for that target ASID, then re-enter the target context without an additional flush. Compare the loaded page contents. An ASID-zero case can also test L1 host translations, subject to confirming the processor's exact guest-mode INVLPGA rules.

**Mitigation.** Reuse the same exposed-to-hardware ASID mapping and targeted invalidation policy as the L1 path, with the appropriate composed-NPT invalidation reconciliation. Overflushing the correct target is a correctness-preserving fallback. Do not flush only the current block when the requested target differs.

**Verification and qualification.** First establish legal alternate-ASID and ASID-zero guest-mode cases on AMD silicon. Then test current, alternate, zero, and unallocated ASIDs, including dormant cached contexts. The omitted operands are confirmed in source; hardware coverage of the distinguishing target cases remains necessary.

<a id="ns-11"></a>

### NS-11 — five-level L1 NPT is advertised but composition stops at 2^48

**Priority: Medium. Access/effort: LA57 and physical address width above 48 bits. Confidence: High, hardware conditional.**

[NPT format selection](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/tree.rs:85) selects Long5 when L1 uses LA57. [The guest NPT walker](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/nested.rs:340) supports that format. However, [the composed format limit](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/nested/layout.rs:61) returns `1 << 48` for both Long4 and Long5. [The NPF handler](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/npf.rs:108) rejects an L2 physical address beyond that implementation limit and synthesizes a nonpresent NPF, even when L1's five-level tables contain a valid mapping. CPUID does not consistently hide the corresponding LA57/address-width capability in this feature path.

**Non-timing probe.** On an AMD processor that actually advertises LA57 and a usable physical address width greater than 48, create an L1 five-level NPT mapping a high L2 GPA to ordinary low L1 physical RAM. No enormous installed RAM is needed. Access the high L2 GPA and observe the unexpected NPF. This finding is inapplicable on CPUs whose advertised capabilities cannot form such an address.

**Mitigation.** Extend composed NPT coverage to the advertised address space, including the hardware host paging mode/root arrangement needed to reach it. Alternatively, expose a coherent smaller CPU/address-width profile, after auditing all dependent CPUID, CR4, paging, and validation behavior. Capability capping is itself baseline-detectable and should not be described as complete concealment.

**Verification.** Cover the last page below 2^48, the first valid page above it, and upper limits for the advertised width, with both four- and five-level L1 formats and expected reserved-address failures.

<a id="ns-12"></a>

### NS-12 — nested VMRUN is rejected before the firmware handover

**Priority: Medium. Access/effort: UEFI SVM application. Confidence: High.**

[Nested entry](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/vmrun.rs:87) deliberately refuses VMRUN before the `handed` state is set and returns `VMEXIT_INVALID` via `BeforeHandover`. SVM has no architectural dependency on UEFI ExitBootServices. An otherwise valid SVM setup in a UEFI application can run an L2 before firmware services are torn down on physical hardware.

**Non-timing probe.** A UEFI application configures SVME, a valid host-save page and VMCB, then executes VMRUN before calling ExitBootServices. Under pulzar the entry is refused solely because of boot lifecycle. This is easier to detect in a preboot diagnostic than after the OS has started.

**Mitigation.** Support nested entry during the firmware phase, ensuring portal calls, firmware events, boot notifications, and processor handover are routed to the correct level. If this phase remains unsupported, document it as an exposed limitation. Merely announcing SVM later can move the discrepancy into changing CPUID feature availability and is not transparent emulation.

**Verification.** Boot a minimal UEFI nested-SVM probe, run L2 before and after ExitBootServices, and check identical architectural entry behavior across that transition. Include a normal OS boot afterward to verify portal/handover correctness.

<a id="plat-01"></a>

### PLAT-01 — Portal notifications trust marker values rather than their origin

**Priority: Medium. Access/effort: Guest UEFI before EBS. Confidence: Confirmed trust gap.**

**Medium correctness severity; guest-firmware prerequisite; confirmed trust gap.**

[crates/exits/src/firmware.rs:128-158](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/firmware.rs:128) dispatches notifications using RDX and
lifecycle stage. It does not require CPL0 or a RIP at a specific portal VMMCALL.
`loader` at lines 163-202 treats the `LoaderUnloaded` marker as sufficient reason
to wipe the loader; `handed` at lines 270-337 treats the successful-EBS marker as
authority to restore tables, mask controllers, adopt devices and start APs. An
arbitrary guest-firmware call can cause those actions while the real UEFI service
has not performed the claimed transition. The public markers are in
[crates/portal/src/lib.rs:367-388](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/portal/src/lib.rs:367).

This is not a post-boot arbitrary host-memory write: the target range and actions
are fixed and stages constrain when calls work. It is a way to force premature
boot-state changes and expose the portal protocol. Guest firmware already has
substantial control over its own boot, so the practical security impact depends
on whether pre-EBS guest code is trusted.

**Mitigation:** Validate lifecycle, expected CPL and the actual instruction origin
before accepting a marker. Keep state owned by the host and validate returned
status. Origin checks prevent accidental/spurious calls but do not authenticate
an adversarial guest that can jump into the portal; document that trust boundary
and avoid treating guest reports alone as proof that a destructive firmware
operation occurred. Use a protocol whose failure leaves the guest in a defined
state. Do not add a public secret marker and call it authentication.

**Validation:** In a controlled UEFI test image, issue each marker from outside
the portal, with wrong stage/status/CPL, and verify it cannot unload/wipe images,
start APs or retire boot services. Exercise genuine EBS retries and successful
handover as regression cases.

<a id="plat-02"></a>

### PLAT-02 — Guest UEFI can inspect and retain the portal and hooked boot table

**Priority: Medium. Access/effort: Guest UEFI; retain a copy. Confidence: Confirmed exposure; cleanup failure conditional.**

**Medium observability; easy with guest-firmware access, harder after OS boot;
confirmed temporary exposure.**

[crates/portal/src/portal.S:20-25](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/portal/src/portal.S:20) replaces ExitBootServices with an address in
the portal, and the stub contains recognizable VMMCALL sequences. Parameters
include the original service pointer and image handles
([crates/portal/src/lib.rs:292-325](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/portal/src/lib.rs:292)). The guest boot manager is itself executed
under this environment. It can enumerate LoadedImage protocols, inspect the
service address, and copy portal bytes before EBS. Erasing or hiding the original
pages later cannot erase a copy the guest already made.

Current code **does** recompute the boot-table CRC, restore the entire original
table after EBS (`lib.rs:228-250`), unload/wipe the loader when firmware accepts,
and conceal the portal after guest RIP has left it
([crates/exits/src/firmware.rs:222-249](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/firmware.rs:222)). Claims that the hook necessarily remains
installed after successful cleanup are stale. However, retirement advances to
`Gone` before a failed conceal/barrier and only logs failure; on that failure path
the recognizable pages remain readable with no retry.

**Mitigation:** Minimize the code/data exposed and enforce concealment completion
before claiming a clean handover. Cleanup failures need an explicit failure or
retry policy. Preserve the current CRC/table restoration and unload semantics.
A guest-firmware adversary can still record the bootstrap interface: eliminating
that observation requires changing the bootstrap trust model, not merely wiping
memory later.

**Validation:** A UEFI guest records table pointers, CRC and protocol handles
before/after EBS, saves a portal copy, and tests retry/error cleanup. Verify that
the original table bytes are restored and portal pages cease being readable
after successful retirement. Execute from aliases as a separate reachability
test; `Portal::holds` compares RIP numerically under an identity-map assumption.

<a id="plat-06"></a>

### PLAT-06 — Suspend/resume and SMM require an explicit supported-platform boundary

**Priority: Medium. Access/effort: Power/SMM hardware fixture. Confidence: Coverage gap, not a demonstrated failure.**

**Status: Platform lifecycle coverage gap; no demonstrated guest detector.**

**Potentially high lifecycle impact; currently a coverage gap, not a demonstrated
guest detector.**

The code establishes SVM, host-save pages, page tables, per-core descriptors and
interrupt ownership during boot (`crates/hv-core/src/main.rs:virtualize` and
[crates/vcpu/src/host.rs:109-154](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/host.rs:109)). No full ACPI S3 wake/reinitialization path was
found. Virtual APIC software intentionally does not carry arbitrary SMI delivery
into host execution; the interrupt chapter covers that behavior. A physical SMI
and firmware SMM execution are a different surface from a guest-requested SMI.

CPU and interrupt-controller state across sleep/resume, firmware management code,
warm reset and hotplug can invalidate boot-established invariants. Absence of a
named function is not proof that a particular sleep transition fails on every
platform; some transitions reboot through firmware or are unavailable.

**Mitigation:** State which power/hotplug/SMM scenarios are supported, implement
the necessary re-entry and state restoration before advertising them as supported,
and test firmware interactions per platform. Do not silently rely on SVM state
surviving a power transition when the hardware specification does not guarantee it.

**Validation:** A hardware matrix for S3, S4, warm/cold restart, firmware-triggered
SMIs and CPU online/offline, checking registers, memory/interrupt ownership and
functional outcomes. No wake-duration or SMI-duration measurements are required.


## Low priority findings

<a id="apic-16"></a>

### APIC-16 — Current timer count can be larger than the guest's initial count

**Priority: Low. Access/effort: Easy ring 0 and sufficiently small nonzero initial count. Confidence: High.**

**Expected.** In periodic countdown mode, the current-count register cannot exceed the nonzero initial-count reload value programmed by the guest, absent a subsequent write changing that value. This is a register-state invariant and requires no elapsed-time or rate measurement.

**Actual.** `physical_count` raises the physical reload count to a floor for an unmasked periodic timer ([crates/vlapic/src/hardware/timer/mod.rs:357](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/timer/mod.rs:357)). The guest initial-count field retains the smaller requested value ([crates/vlapic/src/registers/timer.rs:51](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/timer.rs:51)), while `remaining` returns the actual physical count ([crates/vlapic/src/hardware/timer/mod.rs:132](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/timer/mod.rs:132)). The code explicitly notes the unadjusted readback at `:389`. Consequently a read can show `CURRENT > INITIAL`.

**Probe.** Program periodic mode with a small legal nonzero initial count, read INITIAL and CURRENT, and report only an observed inequality. No durations, frequency estimates, iteration-rate comparisons or timestamp instructions are necessary. Some reads will occur late in a countdown and not show it, so a negative observation alone does not disprove the issue.

**Mitigation.** Maintain a consistent guest timer register model instead of exposing a physical reload altered by host policy. A mapped current-count value alone must still agree with reload, masking, divide and mode-change semantics. Removing the physical clamp without an alternative host-progress design is a separate performance/availability decision; it is not required to fix the register contract. All timing consequences of the clamp remain outside this audit.

<a id="dev-17"></a>

### DEV-17 — The transform is recognizable, only superficially format preserving, and not collision free

**Priority: Low. Access/effort: Known original identity or model-specific consistency knowledge. Confidence: High algorithm facts; heuristic detection.**

**Evidence.** A fixed public 16-byte seed is compiled into every machine ([crates/config/src/lib.rs:33-45](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/config/src/lib.rs:33)). [crates/spoof/src/lib.rs:82-90](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/spoof/src/lib.rs:82), `98-107`, `116-127`, and `163-167` implement deterministic character-class substitution/binary XOR with a noncryptographic SplitMix64-derived stream. MAC transformation covers only the final three bytes ([crates/drivers/ethernet/src/mac.rs:83-88](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/mac.rs:83)). All-zero binary inputs are left unchanged (`spoof/src/lib.rs:98-101`), and the text transform preserves zero positions (`133-142`).

**Expected / actual.** If the guest obtains an original identity from another path, it can calculate the exact replacement for this known build. A public transform over a 24-bit MAC suffix is enumerable and does not establish unlinkability. A valid zero MAC suffix is left unchanged even though it does not mean “absent MAC.” Character-class preservation does not preserve a vendor's prefix/check digit/serial grammar. Changing every NGUID/EUI64 byte ignores structure/allocation fields; whether a result is inconsistent requires the relevant identifier specification and actual manufacturer's rules. Nonzero outputs are not enforced; the independently demonstrated MAC collision is DEV-20.

**Probe.** Compare known original/replacement pairs or documented model relationships, not generic “random-looking serial” heuristics. The fixture retains its conventional `52:54:00` OUI ([crates/xtask/src/vm.rs:58-61](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/xtask/src/vm.rs:58)); this identifies the underlying QEMU fixture, not necessarily Pulzar. Native OUIs are expected on bare metal.

**Mitigation.** If identity pseudonyms are a product requirement, use a persistent per-machine secret and an established keyed primitive with explicit field domains, legal structured serialization and collision handling. Preserve genuine absent encodings, not every zero suffix or arbitrary original position. If the only objective is faithful hardware semantics, native identity is already the least surprising behavior; identity concealment is a separate design choice, not a prerequisite of virtualization correctness.

**Validation.** Known-input recognition, cross-boot stability, different machine keys, zero-suffix valid MACs, model grammar, structured NGUID/EUI64 rules, and generated collision/zero-output populations. Do not claim a secret or realistic serial removes other virtualization detectors.

<a id="ns-13"></a>

### NS-13 — permission-map bounds are checked before dropping ignored bits

**Priority: Low. Access/effort: Physical-width boundary VMCB. Confidence: High.**

AMD §15.9 and §15.10 specify that the low 12 bits of IOPM_BASE_PA and MSRPM_BASE_PA are ignored. The valid physical range check concerns the bitmap at the resulting aligned base. [Permission-map validation](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/invalid.rs:674) adds the map length to the raw VMCB field. In contrast, [actual bitmap resolution](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/slot.rs:642) aligns the base down.

**Non-timing probe.** For physical width P, use MSRPM_BASE_PA=`2^P - 8192 + 1`. Ignoring the low 12 bits gives a two-page bitmap ending at `2^P - 1`, within width. The raw-base range check instead computes an out-of-range last byte and returns INVALID. Keeping the corresponding intercept disabled can avoid consulting inaccessible high physical memory while still testing the unconditional VMCB consistency check.

**Mitigation.** Normalize ignored low bits using the existing alignment/address helper before checking the final byte. Apply the same rule to both map types. Retain required physical-width and overflow validation.

**Verification.** Boundary tests at the highest valid aligned IOPM/MSRPM base with all representative low-bit values, plus genuinely too-high bases. Compare at least one physical-hardware case so that ignored-bit and unconditional-validation assumptions are confirmed together.

<a id="ns-14"></a>

### NS-14 — reduced SVM capability profile is externally recognizable

**Priority: Low. Access/effort: CPUID plus trustworthy same-model baseline. Confidence: High for the changed profile; not standalone proof of virtualization.**

[SVM advertisement](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/advertise.rs:36) intersects native SVM capabilities with a supported subset. [CPUID rewriting](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/advertise.rs:130) also changes the ASID count, clears SKINIT, and removes SEV-related facilities other than SME while ordinary processor identity remains native.

A program that knows the exact physical CPU/firmware configuration, or recorded it before pulzar was installed, can compare these non-timing fields. A mismatch is a fingerprint. Without that baseline, features can vary for firmware, microcode, administrative, or platform reasons, so the fields alone are not universal proof of virtualization. Hiding a feature that is not correctly supported is preferable to claiming it and executing it incorrectly.

**Mitigation.** Implement additional exposed capabilities only with their full semantics, or provide a coherent explicitly selected virtual CPU profile. Audit related leaves and MSRs together. Neither selective bit clearing nor a fabricated coherent profile can guarantee that an observer with an external machine baseline sees no change.

**Verification.** Maintain a machine-readable CPUID/MSR capability consistency test covering SVM revision, feature bits, ASID limits, address widths, SEV/SME leaves, and the actual instructions/control bits accepted by nested validation.

<a id="plat-03"></a>

### PLAT-03 — A distinctive persistent reservation changes the memory map

**Priority: Low. Access/effort: Firmware/kernel memory-map baseline. Confidence: Fingerprint, not unique proof.**

**Low specificity; easy firmware/kernel fingerprint; confirmed.**

[crates/hv-loader/src/firmware.rs:287-314](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-loader/src/firmware.rs:287) reserves CHUNK_SIZE+CHUNK_ALIGN below
4 GiB, using EfiReservedMemoryType or EfiRuntimeServicesData as fallback. Alignment
slack remains reserved. [crates/paging/src/chunk.rs:53-65](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/paging/src/chunk.rs:53) defines 64 MiB for the
default build, 128 MiB for nested, with 2 MiB alignment: allocations are thus
66/130 MiB before rounding the interior base. Guest firmware and the OS inherit
that loss of usable memory and its location/type. The first EBS call also unloads
an image and can invalidate the guest's map key
([crates/portal/src/portal.S:112-126](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/portal/src/portal.S:112)).

Reserved holes and EBS retries happen on real machines for many reasons. A hole
alone is not proof of virtualization. Comparison with a known earlier native
memory map, or correlation with other Pulzar artifacts, is stronger.

**Mitigation:** Keep memory ownership honest; advertising those pages as usable
would corrupt the hypervisor. Reduce the reservation if measured resource needs
permit, and keep descriptors internally consistent. A supported firmware-integrated
reservation can make the map less distinctive but cannot restore RAM actually in
use. Treat remaining memory-map differences as a transparency limit.

**Validation:** Compare UEFI GetMemoryMap descriptors on the same machine with
and without Pulzar, and verify usable ranges cannot overlap host-owned pages.
Include the runtime-data fallback and nested size. Low-memory trampoline cleanup
is separate; it is now allocated as boot-services data, not a permanent hole.

<a id="plat-04"></a>

### PLAT-04 — Boot files, parent-image relationships, and measured boot persist

**Priority: Low. Access/effort: ESP/firmware access or trusted baseline. Confidence: Boot artifacts; measurements platform-dependent.**

**Low-to-medium specificity; easy with ESP/firmware access or a trusted baseline;
confirmed file/boot-chain exposure, measurements conditional on platform.**

[crates/hv-loader/src/firmware.rs:55](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-loader/src/firmware.rs:55) opens `\\pulzar.efi`, and lines 183-190 load
the guest with the loader handle as parent. Firmware starts a different image
chain from a native OS boot. On-disk PE contents, signatures/hashes, ESP directory
entries and firmware boot variables can identify the deployment. Renaming a file
does not change its code or signing identity. Current successful unload/wipe
removes the in-memory loader, not files, prior observations, or external records.

On a platform that measures boot, the event log and real hardware measurements
can record a changed loader chain. This is a property of the platform trust chain;
no vTPM code was inspected. A guest or verifier with a known-good native baseline
can observe a difference even if CPU instruction emulation is perfect.

**Mitigation:** Define the supported deployment and attestation policy, account
for the additional images and signatures, and expose truthful measurements to
authorized verifiers. Clean up temporary deployment artifacts when appropriate,
but do not promise that an active trusted verifier or preexisting copy can be
made unaware through runtime CPU fixes. Altering names alone is cosmetic.

**Validation:** Inspect only the intended boot volume, LoadedImage relationships
before unload, and the platform's ordinary boot evidence. Compare hashes/signatures
to an authorized native baseline. Do not confuse a file's presence with proof that
that image is currently executing underneath the OS.

<a id="plat-05"></a>

### PLAT-05 — Logging shares guest-visible hardware; quiet does not skip probing

**Priority: Low. Access/effort: UART access / initial display. Confidence: Configuration-dependent fingerprint.**

**Low specificity, potentially visible state interference; configuration-dependent;
confirmed.**

[crates/serial/src/lib.rs:252-273](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/serial/src/lib.rs:252) always probes debugcon or a standard COM port
and initializes the selected backend. `crates/serial/src/uart.rs:142-149,168-194`
configures the UART and performs its probe. `quiet` removes normal log records
through a static log level (`lib.rs:116-134`), but the initialization path itself
has no quiet early return. Guest port I/O is not generally intercepted. UART
configuration/loopback state or contention with a real guest UART driver can
therefore differ from the native boot.

The framebuffer backend is retired **before first guest entry**
([crates/hv-core/src/main.rs:476](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:476)), so continued host overwriting of the OS screen
is not an established defect. Pixels drawn during bring-up can still remain until
the guest redraws them. A normal UART receiver does not automatically receive its
own transmitter output; reading emitted log text from inside the guest requires
a loopback/reader arrangement. Port configuration is the simpler valid observation.

**Mitigation:** For a configuration promising minimal hardware disturbance, avoid
initializing an unused backend and restore/protect hardware state at handover.
Keep diagnostic logging on an explicitly owned device or mediated interface.
Retain the current screen retirement. Test quiet initialization as well as the
absence of log records.

**Validation:** Read UART settings before/after controlled loader entry, exercise
a guest serial driver, and compare initial framebuffer pixels. Separate debugcon
fixture behavior from real-hardware behavior; do not use output latency as a test.

<a id="plat-07"></a>

### PLAT-07 — The QEMU fixture has independent outer-hypervisor fingerprints

**Priority: Low. Access/effort: Ordinary guest in QEMU fixture. Confidence: Outer VM, not a bare-metal Pulzar defect.**

**Status: Outer-VM fixture artifact; not a bare-metal Pulzar defect.**

**Easy detection in the fixture; not evidence of a Pulzar defect on real hardware.**

[crates/xtask/src/vm.rs:175-182](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/xtask/src/vm.rs:175) selects Q35/KVM and OVMF; lines 217-241 add
emulated NVMe and Ethernet devices. ACPI/SMBIOS/PCI model details, OVMF and debugcon
can reveal the outer VM even if Pulzar masks the standard hypervisor CPUID range.
Pulzar does not implement a complete synthetic platform replacement.

**Mitigation/validation:** Use the same fixture without Pulzar to separate outer
VM artifacts from Pulzar regressions, and use native hardware for a claim about
bare-metal transparency. Replacing strings alone does not make an emulated
platform identical to the actual machine.

## Open verification targets, sound paths, and supporting evidence

The following domain notes retain uncertainties and counterexamples. They are part of the audit, but are not additional confirmed defects. Confirm the candidate's architectural premise and actual exit path before implementing a change.

*Domain source: [01-msr-cpuid.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/01-msr-cpuid.md).*

### Investigation items and limits

#### MSR-C1 — RAZ is not a synonym for MBZ

The [static EFER mask](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/msr.rs:203) treats bits 7:1 as must-be-zero. APM2 Figure 3-9 marks them reserved RAZ; the glossary only guarantees reads return zero regardless of previously written state. That alone does not prove either ignored writes or GP behavior. Validate the target model/PPR before classifying this as a confirmed mismatch. Do not “fix” it by guessing one behavior.

#### MSR-C2 — Fixed MTRR count and sharing assumptions

[Capability::ranges](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:486) clamps the physical capability to [MAX_RANGES=8](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:667), while capability readback remains unmodified. If a supported future model reports more than eight ranges, additional indices are passed to physical hardware rather than shadowed. No such affected AMD target was demonstrated here; require an explicit supported-model bound or model the advertised count.

The source describes MTRRs/SYSCFG as core-shared but stores separate [Mtrrs state per exit-loop instance](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:151). If the target PPR says sibling threads share a given register, writing on one thread and reading on its sibling must agree. That can be tested through readback without timing, but sharing differs by register and CPU family, so it is a verification item rather than a universal claim.

#### MSR-C3 — SVM-lock absent-profile semantics need one consistent definition

[The nested view](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/advertise.rs:36) omits SVM_LOCK. [VirtualSvm::write](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/virtual_svm.rs:135) drops LOCK but allows toggling SVMDIS while virtual SVME is clear. APM2 §15.31 describes SVMDIS as read-only when SVM-lock is unavailable. Establish exact CPU-profile behavior and either implement the advertised lock mechanism or model the no-lock profile consistently. This report does not assume that “feature hidden” makes every related access UD/GP.

#### MSR-C4 — Feature fingerprints and outer-hypervisor disclosure

CPUID only blanks 40000000h–400000FFh and clears the standard hypervisor bit. If Pulzar itself runs under another hypervisor exposing signatures or synthetic MSRs elsewhere, raw passthrough can retain those signatures. This is deployment-dependent, not a guaranteed detector on the intended bare-metal boot.

Likewise, hiding ExtApicSpace, x2APIC or most SVM acceleration features while retaining the exact family/model can be a fingerprint against a known CPU baseline. Feature differences alone are weaker evidence than an architectural contradiction because firmware, microcode and legitimate virtualization policies also alter exposed capabilities. CPUID identity forgery is not a substitute for fixing inconsistent execution semantics.

*Domain source: [01-msr-cpuid.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/01-msr-cpuid.md).*

### Correctly handled paths that should be preserved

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

*Domain source: [01-msr-cpuid.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/01-msr-cpuid.md).*

### Implementation order and verification strategy

1. Close context-dependent MSR presence/ownership holes first: GHCB, host-private SMM/encryption/routing controls, and the separate PMU/LBR/IBS findings.
2. Connect the existing feature-aware EFER policy to WRMSR; distinguish validation from effects.
3. Add required translation invalidation for intercepted EFER paging changes and MTRR writes using the existing vCPU flush machinery.
4. Unify dynamic CPUID with virtual HWCR/APIC state and the chosen SVM personality.
5. Implement effective MTRR/routing semantics with NPT coherence, then complete model-specific validation.

A reusable guest differential harness should record instruction bytes, execution mode/CPL, input registers, output registers, exception vector/error/RIP, memory values and relevant readback. Test native and Pulzar on the same model and firmware configuration. Run dangerous/irreversible platform-control cases as policy tests or dedicated hardware-fixture tests rather than production-host writes. No build/test success is claimed here: this task changed only the audit artifact, and runtime discrimination remains to be measured as explicit non-timing validation.

Architectural references used directly: AMD64 Architecture Programmer’s Manual, Volume 2, publication 24593, revision 3.45 (July 2026), especially §§3.1.7, 3.2.1, 3.2.10, 5.5.3, 7.9, 15.4, 15.11, 15.16, 15.21.8, 15.22.3, 15.23, 15.25.8, 15.28–15.31, 15.35.7, 15.37 and 16.12. Printed page numbers above identify the source independently of local extraction. Existing prior audit notes were used only as a checklist; current paths were re-read, and several previously reported defects are explicitly recognized as already corrected.

*Domain source: [02-emulation-rip.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/02-emulation-rip.md).*

### Important validation candidates and limits

#### VC-00 — Intercept-before-exception CPUID may accept an invalid LOCK prefix

This is a **high-priority candidate because a confirming test needs only CPL3**. AMD APM2 revision 3.45 Table 15-7 describes the CPUID intercept as taking priority over exceptions. [crates/exits/src/lib.rs:396](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:396) sends CPUID directly to the common completion path, and [crates/exits/src/cpuid.rs:105-173](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:105) answers without validating opcode prefixes. If hardware reports a CPUID intercept for `F0 0F A2` before reporting its otherwise required `#UD`, a host with NRIPS accepts nRIP without decoding ([crates/emulate/src/lib.rs:168-173](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/lib.rs:168)) and successfully emulates the invalid instruction. A no-NRIPS host instead sends the invalid software decode to `Flow::Leave` ([crates/exits/src/instruction.rs:54-62](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/instruction.rs:54)) rather than delivering `#UD`.

The missing validation and the table's broad priority statement are confirmed, but this audit did not establish whether prefix recognition rejects this exact encoding before it enters the CPUID intercept class on each supported CPU. Keep that predecode question explicit. A protected user-mode test with an invalid-opcode handler should compare `LOCK CPUID` against plain CPUID and verify exception vector, saved RIP, and unchanged result registers. If the intercept is observed, reproduce all exceptions that can be displaced by that intercept before applying CPUID's effects; do not infer successful execution solely from the exit class. Full decoding must use AMD semantics and retain faulting RIP. MSR privilege faults have a different ordering and should not be inferred from this CPUID case.

#### VC-01 — Legacy RIP boundaries are not established by the current fallback

[crates/emulate/src/plan.rs:579-609](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/plan.rs:579) advances using CS.D-derived 16/32-bit width outside 64-bit code while retaining the old bits above that width. Its own documentation at `plan.rs:571-577` explicitly leaves unusual legacy offsets unvalidated. Hardware nRIP bypasses this for supported instruction intercepts, but NPF/MMIO completion always uses the fallback. A 16-bit code segment can have a limit wider than 64 KiB; CS.D controls default operand/address size and should not be assumed, without validation, to prove every sequential EIP wrap. Likewise, preserving old high bits versus truncating them must match VMRUN's saved-state semantics, not an emulator convenience.

Do not present the ordinary 16/32/64 mode distinction as missing: it is implemented. Use a small ring-0 guest harness to compare sequential execution through offsets around 0xFFFF and 0xFFFFFFFF, including enlarged segments and prefixed intercepted instructions. Compare actual next instruction and exception-frame EIP/RIP. The mitigation is an architecture-validated sequential-pointer helper, preferably based on the relevant AMD guarantees, with hardware nRIP retained as authoritative where defined. No definitive boundary bug is claimed here.

#### VC-02 — A multi-byte linear span may miss the non-64-bit 4-GiB wrap

[crates/emulate/src/operand.rs:362-368](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/operand.rs:362) masks the starting linear address to 32 bits outside 64-bit code. `operand.rs:335` computes the final byte with u64 addition, [crates/emulate/src/plan.rs:535-564](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/plan.rs:535) translates a second page without applying that mode mask, and [crates/memory/src/linear.rs:99](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/linear.rs:99), `174`, `207`, `230` advance using only u64 wrapping. A nonzero segment base can make a valid in-segment operand begin at linear 0xFFFFFFFF without its **offset** exceeding the segment limit. The second byte needs the target CPU's exact legacy/compatibility wrap behavior. Unpaged or compatibility-mode long paging could otherwise address 0x1_0000_0000 rather than zero; two-level paging may mask index bits but still report an incorrectly widened fault address.

This is handed to the memory specialist for architectural validation. A flat segment operand at offset 0xFFFFFFFF is not a clean test because the segment limit can legitimately fault. Use a nonzero segment base and a legal offset span, mapping low, high and 4-GiB pages to distinguish the result. A fix, if confirmed, must make the whole span and its fault-address reporting follow the mode, not only the first byte.

#### VC-03 — Shadowed REP debug scheduling remains approximate

[crates/emulate/src/retire.rs:130-137](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/retire.rs:130) acknowledges that SVM's saved shadow bit does not distinguish STI from MOV SS, and suppresses synthetic partial-REP debug events whenever that bit is set. Completed instructions still report the event. Normal unshadowed REP TF/data-breakpoint behavior is much better covered. A precise test should observe single-step/data-breakpoint exception frames and number of completed elements after STI or MOV SS, with both directions and page/budget stops. This is an unresolved processor-ordering requirement, not evidence that all retirement is missing.

#### VC-04 — Fault priority must be validated beyond individual fault types

[crates/emulate/src/mov.rs:325-335](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mov.rs:325) resolves/translates both operands before checking mandatory alignment for MOVAPS/MOVDQA and related forms. Combined segment, canonicality, alignment and guest-page faults can therefore be reported in software's order. Hardware may have detected some faults before NPF, limiting which combinations can reach this code. AMD APM2 section 8.5 also makes some within-group ordering implementation dependent. Use a two-dimensional fault matrix on the supported processors before changing priorities. No claim is made that all misaligned SSE forms currently report the wrong fault.

#### VC-05 — Instruction bytes are not guaranteed stable on software refetch

[crates/emulate/src/mmio/decode.rs:18-36](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mmio/decode.rs:18) accurately describes the limitation: software fallback refetch can observe another processor's changes; matching direction and address is not an instruction-identity proof. Hardware assistance avoids the later software read but AMD APM2 section 15.8.4 does not promise an atomic snapshot against concurrent code modification. The fallback also fetches one required byte at a time.

This is a serious correctness boundary for sophisticated stress tests, but unsynchronized cross-modifying code is not a reliable standalone virtualization proof: native behavior itself has restrictions. Prefer hardware assistance, constrain unsupported host profiles if needed, and validate against the architecture's legal self/cross-modifying-code synchronization protocol. Stopping other vCPUs after the exit cannot recover bytes already overwritten. The same caution applies to preflight-versus-commit translation changes in EM-02.

#### VC-06 — Preserve supported atomicity and device access semantics

The current watched path uses aligned CAS for supported RMW and releases watches for unsupported forms. This is a sound strategy; an unsupported watched `CMPXCHG16B`, cross-container access or bit-index extension is **not** by itself a detector because [crates/exits/src/npf.rs:142-148](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/npf.rs:142) retries it natively. Conversely, extending that CAS method to MMIO without a device-specific contract would be wrong. Bus-lock-debug behavior, uncacheable aliases, and CPU-model-specific alignment behavior need coverage if those exposed features are meant to be indistinguishable, but no direct bus-lock failure was established in this scope.

*Domain source: [02-emulation-rip.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/02-emulation-rip.md).*

### Paths that already look sound

- `emulate::next_rip` accepts hardware nRIP=0, checks the actual feature and exit class, and excludes NPF/asynchronous or already-completed trap classes ([crates/emulate/src/lib.rs:168](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/lib.rs:168), `254-320`). This resolves the old shortcut/prefix concern for normal CPUID/MSR/hypercall completion.
- The fallback decoder selects 64-bit only when EFER.LMA and CS.L are active; otherwise CS.D chooses 32/16-bit ([crates/emulate/src/mmio/decode.rs:163-171](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mmio/decode.rs:163), [crates/memory/src/addressing.rs:266-269](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/addressing.rs:266)). Compatibility mode is not blindly decoded as 64-bit.
- Software instruction fetch uses CS base only outside 64-bit code, checks each needed byte's segment limit/canonicality/execute permissions, and does not require an unrelated byte past a complete instruction ([crates/emulate/src/mmio/decode.rs:94-116](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mmio/decode.rs:94), `174-204`). Hardware fetched bytes are trusted rather than mixed with refetched bytes. AMD APM2 section 15.8.4 supports their count/meaning and says other intercepts clear the count.
- `operand::effective` delegates effective-address arithmetic, address-size prefixes and RIP-relative calculations to iced-x86; FS/GS bases are read from the Vcpu's live VMLOAD state, and ignored segment bases are omitted in 64-bit code ([crates/emulate/src/operand.rs:349-383](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/operand.rs:349), [crates/emulate/src/machine.rs:201-205](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/machine.rs:201)).
- Segment validation covers access type, expanded limits, expand-down bounds, protected versus real/v8086 handling, and the documented LMSLE special case ([crates/emulate/src/segment.rs:14-91](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/segment.rs:14)). REP revalidates segmented operands and stops/rebuilds when a narrow index wrap invalidates the cached address ([crates/emulate/src/plan.rs:166-186](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/plan.rs:166), `291-311`).
- AH/CH/DH/BH writes preserve unrelated bits; REX low-byte register distinctions use the decoder; byte/word writes preserve upper bits, and dword writes zero-extend ([crates/emulate/src/gpr.rs:70-123](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/gpr.rs:70)). The audit's native compatibility MOV-EAX experiment is consistent with the current dword rule on the audit Ryzen. It would be wrong to publish unconditional “compatibility writes must preserve high bits” as a finding.
- `CMPXCHG` failure writes the accumulator and success leaves it unchanged ([crates/emulate/src/watched.rs:497-582](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/watched.rs:497)). Native CMPXCHG32 testing confirmed exactly this high-half behavior on the audit machine: success retained high RAX, failure zero-extended the loaded value. The implementation does not have the tempting unconditional-zero-extension-on-success bug.
- Normal supported emulation captures retirement before effects, matches data breakpoints over the full operand span, records relevant DR6 bits, preserves TF for exception entry, clears RF on completion, and consumes the saved shadow. REP keeps RIP at its instruction and count/index progress at a partial completion ([crates/emulate/src/retire.rs:71-159](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/retire.rs:71), `216-224`; [crates/emulate/src/string.rs:176-218](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/string.rs:176)).
- Supported move forms distinguish scalar SSE register merging from memory-load zero fill, sign/zero extension, and alignment requirements ([crates/emulate/src/mov.rs:156-278](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mov.rs:156)). Legacy SSE register writes use legacy MOVDQU and do not inherently zero the YMM upper half (`crates/emulate/src/xmm.rs`).
- AVIC bookkeeping classifies completed traps from the VMCB's actual acceleration state rather than a later global policy flag and does not re-execute/advance them twice ([crates/exits/src/avic.rs:102-178](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/avic.rs:102)).

*Domain source: [02-emulation-rip.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/02-emulation-rip.md).*

### Reproducible local experiments

The source files are [native-emulation-probes.rs](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/native-emulation-probes.rs) and [decoder-probes.rs](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/decoder-probes.rs). These are small audit probes, not project code or a guest test suite. The native executable performs only local user-mode memory/register operations. The compatibility probe allocates a local code page, executes a leaf function through Windows user code selectors, and frees it.

Observed output:

```text
cmpxchg32 memory_before=11223344 rax_after=aabbccdd11223344 memory_after=55667788 ZF=1
cmpxchg32 memory_before=11111111 rax_after=0000000011111111 memory_after=11111111 ZF=0
movsb prefix=f2 result=[1, 2, 3, 4] RSI_advance=4 RDI_advance=4 RCX_after=0
movsb prefix=f3 result=[1, 2, 3, 4] RSI_advance=4 RDI_advance=4 RCX_after=0
compatibility no GPR write RAX_after=Some(aabbccdd11223344)
compatibility EAX write RAX_after=Some(0000000012345678)
bitness=32 option=NONE bytes=[f0, 0f, 20, c0] error=InvalidInstruction code=INVALID
bitness=32 option=NONE bytes=[f0, 0f, 22, c0] error=InvalidInstruction code=INVALID
bitness=32 option=AMD bytes=[f0, 0f, 20, c0] error=None code=Mov_r32_cr operand0=EAX operand1=CR8
bitness=32 option=AMD bytes=[f0, 0f, 22, c0] error=None code=Mov_cr_r32 operand0=CR8 operand1=EAX
bitness=64 option=NONE bytes=[f0, 0f, 20, c0] error=InvalidInstruction code=INVALID
bitness=64 option=NONE bytes=[f0, 0f, 22, c0] error=InvalidInstruction code=INVALID
bitness=64 option=AMD bytes=[f0, 0f, 20, c0] error=None code=Mov_r64_cr operand0=RAX operand1=CR8
bitness=64 option=AMD bytes=[f0, 0f, 22, c0] error=None code=Mov_cr_r64 operand0=CR8 operand1=RAX
```

Commands used from the repository root:

```powershell
rustc .tmp/guest-correctness/native-emulation-probes.rs -o .tmp/guest-correctness/native-emulation-probes.exe
& .tmp/guest-correctness/native-emulation-probes.exe
& .tmp/guest-correctness/native-emulation-probes.exe --compatibility
rustc --edition=2024 -C opt-level=2 -C lto=thin .tmp/guest-correctness/decoder-probes.rs --extern iced_x86=target/release/deps/libiced_x86-69cc5968079cff38.rlib -L dependency=target/release/deps -o .tmp/guest-correctness/decoder-probes.exe
& .tmp/guest-correctness/decoder-probes.exe
```

The first decoder-link attempt without LTO failed because the existing release dependency was built for LTO; rerunning with `-C lto=thin` succeeded. No source was changed to get it through. No Pulzar boot, guest integration run, or privileged instruction comparison was performed by this sub-audit. Build/lint gates are not claimed as passed, and native probe success is not a substitute for the integration validations above.

*Domain source: [03-nested-svm.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/03-nested-svm.md).*

### Areas that already have useful correctness infrastructure

These observations limit the scope of the findings; they are not a claim of exhaustive correctness.

- [SVM instruction decoding](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/extension.rs:65) distinguishes effective address size and instruction forms in 16-, 32-, and 64-bit execution. Shared next-RIP computation wraps by the current instruction-pointer mode. NS-09 concerns host-register restoration after that decoding, not a blanket failure to decode prefixes.
- [Virtual SVM MSRs](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/virtual_svm.rs:135) keep software SVME state, apply VM_CR.SVMDIS relationships, and validate host-save alignment/width. Those mechanisms should be reused when strengthening edge-case behavior.
- ASID zero is rejected for guest VMRUN, nonzero ASIDs are range checked and mapped, and the L1 INVLPGA path already has explicit ASID-zero handling. NS-10 concerns the separate L2 path.
- VMCB validation covers major CR0, CR4, EFER, DR6, DR7, CET, and PAE-PDPTE consistency conditions. NS-01 and NS-13 are specific holes, not evidence that validation is absent.
- Classic VMLOAD/VMSAVE registers are intentionally shared through the primary state's VMLOAD set and world switch. Not copying that set into every auxiliary VMCB is appropriate. The defects are operand selection/domain, not the mere presence of primary-state writes in that implementation.
- The guest NPT walker supports legacy PSE, PAE, Long4, and Long5 and has permission/reserved-bit handling. Composed tables have dirty-bit first-write trapping, GMET support, tracking, and resynchronization. NS-07/08 concern retaining mappings without repeating all obligations of a walk.
- Treating guest page-table accesses as writes for nested-fault permission purposes is consistent with AMD §15.25 when the separate read-only guest-page-table feature is not advertised. Do not change that behavior merely because the triggering guest instruction was a read.

*Domain source: [03-nested-svm.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/03-nested-svm.md).*

### Unresolved candidates and explicit exclusions from confirmed findings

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

*Domain source: [03-nested-svm.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/03-nested-svm.md).*

### Recommended implementation order

1. Restore the advertised intercept and state-transfer contracts: NS-01, NS-02, NS-03, NS-05, and NS-09. These have compact deterministic regression cases and can affect ordinary nested hypervisors.
2. Establish silicon-backed SVM operand and event tests, then correct NS-04 and NS-06; include all 16-/32-/64-bit forms and classic/VGIF modes.
3. Extend existing composed-table tests to reproduce NS-07/08 and verify NS-10's alternate-ASID cases. Reuse paging validation and invalidation infrastructure.
4. Address advertised capability and lifecycle coverage, NS-11/12, and fix NS-13's boundary check. Keep the external-profile limitation in NS-14 explicit.

The proposed tests are recommendations, not tests run by this audit. A passing Rust unit suite or a build alone would not establish correct hardware SVM semantics for these cases; the decisive verification is observable architectural behavior against a supported physical AMD baseline.

*Domain source: [04-state-context.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/04-state-context.md).*

### Correct paths and scope boundaries

- No missing ordinary software GPR save was found: the switch stores fourteen
  GPRs; hardware carries RAX/RSP and the control/segment state specified by SVM.
- FS/GS/TR/LDTR, KernelGsBase, and syscall/SYSENTER state are moved by explicit
  VMLOAD/VMSAVE around every entry. These MSR effects are not just fake readback.
- Leaving x87/SSE/AVX/XCR0 resident is a valid strategy for a pinned guest CPU
  while the host target does not use vector registers. Lack of XSAVE on every
  exit is not itself a bug. The unfinished vTPM exchange path was excluded.
- Hardware executes ordinary 16/32/64-bit guest code in its actual mode. The
  software emulator and nested state transformations need their own conformance
  tests; neither a successful 64-bit boot nor a narrow emulator defect answers
  all 32-bit correctness questions.
- No privileged host MSR writes, guest INIT/SIPI, PMU programming, or Pulzar boot
  were performed for this report. Tests above are proposed controlled guest tests.

*Domain source: [05-memory-npt.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/05-memory-npt.md).*

### Independently rechecked composed-NPT issues

NS-07/NS-08 remain valid concerns in the nested report. [compose::keeps](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/compose.rs:56) checks present/user, permissions, dirty for writable leaves, NX/NXE, frame, and memory type, but never requires Accessed and does not perform the original walk's complete reserved-bit validation. [guests_leaf](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/nested/src/compose.rs:111) masks large-leaf low address bits, including invalid bit 13, before comparing frames. This permits the predicate to accept a changed 2 MiB/1 GiB leaf that the actual [walk validator](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/mod.rs:154) would reject.

The distinguishing experiment must include the unsynchronized/pending lifecycle and an architecturally sufficient flush, as NS-07/NS-08 describe. Simply editing an NPT entry and reading without an invalidation can observe a hardware-legal cached translation. A first walk is not implicated: the original walker validates large-page reserved bits and atomically records A/D. The repair is to invalidate/revalidate retained mappings and required ancestor A bits at synchronization, not to disable the original checks or broadly clear valid mappings for every unrelated change.

*Domain source: [05-memory-npt.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/05-memory-npt.md).*

### Areas that are already handled substantially better

- Guest walks support unpaged, legacy two-level, PAE, four-level, and five-level shapes. PAE roots have distinct reserved-bit and no-A/no-permission handling; legacy PSE reconstructs the split high physical address field.
- [Access checking](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/access.rs:46) accumulates U/S, R/W, and NX across levels, applies CR0.WP, explicit-access SMAP/AC and SMEP, and enforces PKRU for user pages when enabled. [Addressing::from_vcpu](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/addressing.rs:168) captures live protection-key rights and the actual VMLOAD-carried FS/GS bases.
- [Walks validate reserved physical and large-page bits](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/mod.rs:154) and preserve linear address/access metadata in ordinary software `#PF` errors. A/D updates use [compare/exchange with whole-walk retry](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/mod.rs:183). Introspection remains separate from architectural accesses.
- [The linear view](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/linear.rs:136) splits physically scattered RAM correctly. Scalar foreign RAM loads/stores now use [single width-specific MOVs](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/paging/src/direct.rs:216), so the earlier general claim that aligned scalar emulation always tears no longer applies. Wider/SIMD atomicity requires the actual processor's documented guarantee; a blanket 16-byte atomicity requirement would be unjustified.
- RAM membership is checked against the real host direct mapping before dereference. That safety fix must remain even when repairing MEM-06.
- NPT mutation uses atomic entry publication, map locks, per-CPU epochs, and guest-exit/entry barriers. Those mechanisms are useful and should be reused. MEM-08/09 concern the lifetime of the detached frame batch, not a blanket assertion that current permission shootdowns are absent.

*Domain source: [05-memory-npt.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/05-memory-npt.md).*

### Suggested implementation order

First establish the intended DMA and hidden-memory contract, because a correct CPU facade alone cannot protect host memory from a bus master. Then fix false completion and false-exception paths: lazy NPT population, permanent NX denial, page-table-walk refusal, and emulation's no-op fallback. Resolve the PAE and A20 guest-profile requirements explicitly; both need state beyond a correct instruction decoder. Repair the latent frame-reclamation invariants before adding dynamic region release or sink destruction. Finally run the native boundary and composed-resynchronization probes with exact exception/data comparisons, recording the tested CPU and supported platform features.

*Domain source: [06-interrupts-apic.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/06-interrupts-apic.md).*

### Additional uncertainties and architectural gaps requiring targeted validation

- **Event collision helper.** `combine_exceptions` returns the first event whenever either input is not an exception ([crates/inject/src/lib.rs:636](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/inject/src/lib.rs:636)). This is not by itself a confirmed reachable bug: the primary implementation usually lets hardware deliver secondary guest exceptions internally and calls this helper for host-emulated faults. If a device/hidden-memory NPF causes a new emulated fault while replaying an external/software interrupt, preserving the first event can discard the fault or loop. Construct that actual implicit IDT/TSS/stack access before claiming an exploit. Emulating the instruction at RIP for an implicit interrupt-delivery access is a related concern for the memory/emulation audit.
- **Reset of posted VNMI.** `Pending::reset` clears virtual IRQ and VNMI_MASK but not VNMI pending ([crates/inject/src/lib.rs:270](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/inject/src/lib.rs:270)). A queued VNMI posted behind GIF could survive a reset if no wider reset path clears it. Reachability depends on nested INIT/GIF ordering and requires tracing that owner; it is not promoted here without that trace.
- **NMI coalescing.** Both `Vlapic::raise_nmi` and `Pending::raise_nmi` allow two queued counts ([crates/vlapic/src/registers/startup.rs:82](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/startup.rs:82), [crates/inject/src/lib.rs:222](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/inject/src/lib.rs:222)), independently of whether another NMI is already active. Check the target model's NMI latch/coalescing guarantees before claiming that three eventual entries prove virtualization; the public rules establish blocking more clearly than exact loss/coalescing for arbitrary overlapping NMI sources.
- **Shared physical ISR debt.** A level interrupt kept in the physical ISR can hold off other real interrupts of the same/lower class even while guest-visible delivery state differs. Specific EOI support improves settlement but does not remove all priority coupling. The deferred fallback explicitly can retain debts across disable/reset ([crates/vlapic/src/lifecycle/ledger/deferred.rs:79](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/lifecycle/ledger/deferred.rs:79)). Validate with source/IRR/EOI state tests rather than interpreting ordinary latency as evidence.
- **Host-vector coincidence.** IPI/error/spurious handlers identify their own arrivals using mailboxes, ESR or physical ISR and otherwise pass them on ([crates/ipi/src/lib.rs:409](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/ipi/src/lib.rs:409), [crates/apic/src/lib.rs:1332](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/apic/src/lib.rs:1332), `:1370`). A simultaneous foreign arrival can be consumed or misattributed when those predicates also indicate a host event. This is a real source-provenance limitation, but a deterministic user-controlled coincidence needs a separately established host-event trigger. APIC-07 and APIC-08 are the stronger directly reachable manifestations.

*Domain source: [06-interrupts-apic.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/06-interrupts-apic.md).*

### Checked behavior that should not be reported as an unfixed defect

- The main interrupt window compares **priority classes**, not full vector bytes, and waits on both guest IF/shadow and the guest's global interrupt flag. TPR-blocked candidates are retained for VINTR rather than forgotten ([crates/vlapic/src/registers/interrupts.rs:433](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/interrupts.rs:433), [crates/inject/src/lib.rs:350](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/inject/src/lib.rs:350)). The low-nibble readback problem in APIC-02 does not mean ordinary class-based priority arithmetic is wrong.
- The current AMD manual defines APIC_BASE.BSC/BSP bit 8 as **read-only**. Ignoring changes to it is not an AMD defect. APIC-03 concerns the separately writable address bits.
- The x2APIC policy is reflected in `CPUID.1.ECX[21]` ([crates/exits/src/cpuid.rs:123](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:123)), so the policy's #GP on an unoffered x2APIC transition is not a CPUID/MSR contradiction. A known model's missing capability can remain a baseline fingerprint, addressed by the CPUID audit.
- x2APIC reserved bits are checked before committing effects, including the upper 32 bits of narrow registers and mode/read/write legality ([crates/vlapic/src/face/msr.rs:272](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/face/msr.rs:272)). Read-only LVT status bits are excluded from the reserved-bit mask. Do not recommend faulting on every non-writable bit; that would break legal read-modify-write code.
- The guest's APIC ID is read-only in this implementation. AMD explicitly makes xAPIC-ID writability **model dependent** (16.3.2), so a writable-ID probe must establish that specific processor's requirement. x2APIC ID is read-only.
- Non-32-bit or nonaligned APIC MMIO accesses, and accesses to bytes 4–15 of a register slot, have undefined hardware behavior. They are not reliable architectural detectors just because pulzar chooses a particular result. APIC-01 and APIC-14 use aligned 32-bit register slots.
- Normal AVIC traps are already protected against a concurrent machine-wide demotion by consulting the actual VMCB state ([crates/exits/src/avic.rs:120](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/avic.rs:120)). APIC-01 is the remaining **host-feature-dependent classification** hole, not a claim that every AVIC trap is advanced twice.
- Hardware VNMI injection does set `V_NMI_MASK` according to AMD 15.21.10, even though older generic EVENTINJ wording says injected NMIs do not block. That older wording alone is not evidence against the VNMI implementation.
- Guest fixed-IPIs use software model routing and can correctly use many vectors that cannot safely be programmed into real LVT sources. Do not infer APIC-07's physical-source restriction applies to every software IPI.
- The current timer implementation separates reconfiguration from initial-count reload and ignores initial-count writes in deadline mode. An accusation that every LVT/divide write simply restarts the timer is not supported by the current code. Only APIC-16's contradictory readback is claimed here; rate, quantization and latency analysis is excluded.

*Domain source: [07-devices-identity.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/07-devices-identity.md).*

### Claims rechecked and not counted as current confirmed detectors

- **PCIe Admin Identify with an SGL:** not a valid generic bypass. NVMe-over-PCIe Admin commands use PRPs; current QEMU `nvme_admin_cmd()` explicitly rejects non-PRP PSDT. This code's lack of an SGL parser does not justify a valid-Identify finding.
- **PRP lists for current Identify data:** 4096-byte responses and legal controller pages of at least 4096 bytes need at most two data pages. The confirmed defect is CC.MPS interpretation, not missing list traversal for this transfer size. Larger future responses require an appropriate walker.
- **A full SQ ring whose new tail equals its old tail:** not used as a detector; native ring capacity/empty-slot rules already constrain this. DEV-04 uses 17 requests in an adequately sized queue.
- **One-entry queue assumptions, out-of-range doorbells, arbitrary narrow/unaligned/locked/vector MMIO:** code comments/tests make assumptions, but those accesses are not universally defined for every physical device. Only documented supported access forms establish a conclusive native comparison. Common instruction emulation is covered separately.
- **Doorbell Buffer Config silently replacing all Admin MMIO doorbells:** current QEMU's admin-doorbell path quotes the requirement to update the corresponding controller doorbell property as well as the shadow entry. A broad claim that a compliant Admin Identify can omit all such writes is not substantiated here. Device-specific extensions would need their own contract.
- **An absent sequential EEPROM implementation:** no longer true; current `eeprom.rs:181-192` advances and wraps. Actual chip versus QEMU stream semantics still need the native model oracle.
- **Ordinary Rust bulk copying of device-produced data:** current `DirectMap` has an opaque foreign-memory assembly boundary. DEV-09 is specifically about acquire order, not the superseded ordinary-copy premise.
- **Unchecked host direct-map access for a supported CMB/MMIO buffer:** current `Physical::ram_span` checks mapping membership and rejects non-RAM. The remaining gap is valid device-DMA address interpretation and support, not that older unsafe hole.
- **A different layout for every Intel Ethernet family:** false. Match exact models; do not substitute vendor stereotypes for register documentation.

*Domain source: [07-devices-identity.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/07-devices-identity.md).*

### Verification plan and implementation order

1. Establish exact supported device/revision profiles and identity policy. Fix Realtek BAR selection only together with its protocol fixes; otherwise previously skipped hardware starts encountering the latent faults.
2. Fix simple deterministic contradictions first: current MAC read/write/effects, indexed I/O aliases, namespace cross-form identity, legal queue batch capacity and no-op NSSR transitions.
3. Build an owned NVMe command/completion lifecycle that resolves device DMA addresses, uses CC.MPS, retains reset-domain register state, and publishes final data before guest CQEs. This jointly addresses publication, cursor/lap, buffer lifetime and generation bugs; isolated patches cannot establish the missing ownership boundary.
4. Extend PCI runtime lifecycle handling so those guarantees survive BAR/decode/bridge changes, reset, power state and new functions. Registration needs a transactional failure policy.
5. Validate against a controllable device model before physical experiments: split DMA publication, intentional CQ laps, reset with commands in flight, immutable sentinels and deliberate mapping aliases reveal the state-machine failures without timing measurements. Then run the same valid command/register suite natively and under Pulzar on each supported controller. Existing pure unit tests and image builds are necessary but insufficient.

External source/spec references were reread on 2026-10-10 for corroboration. Implementation sources are not substitutes for the exact hardware specification:

- [Microsoft NVME_NVM_SUBSYSTEM_RESET](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_nvm_subsystem_reset) — nonmagic writes have no functional effect.
- [Microsoft NVME_CONTROLLER_REGISTERS](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_controller_registers) — register/capability context; NSSR use requires support.
- [QEMU NVMe controller](https://github.com/qemu/qemu/blob/master/hw/nvme/ctrl.c) — current PRP/MPS mapping, reset retention, NSSR no-op, descriptor forms, Admin SGL rejection and Admin doorbell-buffer handling.
- [QEMU e1000e](https://github.com/qemu/qemu/blob/master/hw/net/e1000e.c) — indexed port I/O reaches the same core register file as MMIO; separate PCI I/O BAR.
- [QEMU RTL8139](https://github.com/qemu/qemu/blob/master/hw/net/rtl8139.c) — BAR0 I/O/BAR1 MMIO, start-bit synchronization and controller EEPROM mode gating. Its chosen sequential-read behavior is not a universal chip specification.
- [Linux i40e common](https://github.com/torvalds/linux/blob/master/drivers/net/ethernet/intel/i40e/i40e_common.c) — admin-queue MAC-address retrieval rather than a universal vendor register layout.

*Domain source: [08-platform-firmware.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/08-platform-firmware.md).*

### Additional validation-harness observation

The current `xtask` staging table writes the core as
`EFI/Microsoft/Boot/bootmgfw.efi` ([crates/xtask/src/esp.rs:16-19](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/xtask/src/esp.rs:16)), while the loader
opens `\\pulzar.efi` and selects the Microsoft path as its guest. This is a staging
contract mismatch, not a non-timing guest detector. It should be resolved before
using a freshly staged fixture as boot-validation evidence. No deployment was
changed as part of this audit.

## Audit files and validation

Observed checks on the audited revision:

| Check | Observed result |
|---|---|
| `cargo build -p hv-loader -p hv-core` | Passed, no warnings reported |
| Same build with `--features hv-core/nested,hv-loader/nested` | Passed, no warnings reported |
| Targeted image Clippy, default and nested | Passed, no warnings reported |
| `cargo fmt --all -- --check` | Passed, no diff |
| Release host tests: emulate, inject, memory, nested, svm, vcpu, vlapic | 743 passed, 0 failed |
| Release host tests: ethernet, exits, hypercall, npt, nvme, paging, portal, processor, spoof | 242 passed, 0 failed |
| Harmless native user-mode register/string probes and exact-library decoder probe | Completed; details in the emulation chapter |
| MAC transform counterexample linked against the current compiled spoof crate | Two distinct suffixes produced the same replacement; details in DEV-20 |
| Pulzar guest boot / privileged guest conformance tests | Not run |
| vTPM tests/builds and workspace-wide Clippy that would include it | Excluded by audit scope |

The two host-test runs total **985 passing tests across 16 crates**. They exercise
existing coverage, not the new proposed conformance tests. The local processor
reports AMD Ryzen 7 7800X3D. Absence of an outer hypervisor was not independently
established for the native user-mode reference checks. QEMU was not found on PATH;
WSL reports that it is not installed. No driver was loaded and no privileged
live-host MSR/PMU/INIT experiment was attempted.

Logs and supporting files are in the same directory:

- [Host tests](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/host-tests.log)
  and [additional host tests](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/host-tests-additional.log).
- [Default build](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/build-default.log)
  and [nested build](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/build-nested.log).
- [Default Clippy](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/clippy-default.log)
  and [nested Clippy](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/clippy-nested.log).
- [Native probe source](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/native-emulation-probes.rs)
  and [decoder probe source](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/decoder-probes.rs).
- [MAC collision probe](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/mac-collision.rs)
  and its [observed output](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/mac-collision-output.txt).
- Domain reports `01` through `08` retain the specialist coverage notes;
  `findings.json` is the machine-readable detailed index.
- Focused independent reviews of [architecture/reachability](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/review-architecture.md)
  and [platform/devices](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/review-platform.md)
  challenged major premises and mitigations. Accepted refinements are incorporated.
  These are focused checks, not independent certification of every entry.

AMD reference: *AMD64 Architecture Programmer's Manual*, Volume 2, publication
24593, revision 3.45, July 2026. The vendor-authored edition is also available
from the [x86docs mirror](https://kib.kiev.ua/x86docs/AMD/AMD64/24593_APM_v2-r3.45.pdf).
Printed section/page numbers in individual findings refer to that edition.
Device findings identify the additional model/specification evidence they use.

All audit outputs are local ignored working files. The tracked working tree was
clean at the start; the final check is recorded separately. No production fixes,
dependency changes, lint exceptions, commits, or deployment changes were made.

The final [assembly check](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/assembly-validation.json)
records 96/96 numbered entries, no duplicate IDs, no unclassified priorities,
no missing domain reports and no out-of-bounds source links. The
[final artifact check](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/final-validation.json)
records local-link validation, observed host-test totals, the audited revision
and final tracked-tree status. These document checks establish packaging and
traceability, not that every proposed hardware test has passed.
