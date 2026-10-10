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
