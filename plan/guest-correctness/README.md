# Guest correctness audit

Start with [REPORT.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/REPORT.md).
It is the complete, severity-sorted document: assessment, direct answers about
RIP/32-bit/MSR/emulation behavior, detection prerequisites, source evidence,
proposed mitigations, validation plans, and explicitly unresolved candidates.

The audit covers revision `97faccae85a4481beb1d1ec7952d50cea177ef37`, dated
10 October 2026. Timing measurements and the unfinished vTPM feature are excluded.
No production source was changed and no fixes were implemented or committed.

The main index contains **96 audit entries**, spanning confirmed source defects,
hardware-dependent risks, fingerprints, latent API defects, and a boundary
candidate. These are not 96 independent, experimentally demonstrated detectors.
Additional unresolved candidates and correctly handled paths are retained in the
report's supporting-evidence section. Severity measures impact/repair urgency;
the separate effort and confidence fields describe how readily a guest can
observe each issue and what remains unverified.

Several observations are especially direct: the public diagnostic ABI,
unhandled VMMCALL stopping a default-build vCPU, silently skipped MMIO
instructions, APIC readback contradictions, suppressed L1-requested exits,
and inconsistent device identities. The conditional absence of DMA isolation is
the most serious isolation risk. The report explains each independently rather
than treating all differences as proof of virtualization.

Six specialist passes and two focused independent review passes contributed to
the assessment. Domain chapters retain the original detail:

| Domain | Report |
|---|---|
| CPUID, MSR legality and effects | [01-msr-cpuid.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/01-msr-cpuid.md) |
| Instruction emulation, RIP and mode handling | [02-emulation-rip.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/02-emulation-rip.md) |
| Nested SVM | [03-nested-svm.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/03-nested-svm.md) |
| CPU state, diagnostics and INIT | [04-state-context.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/04-state-context.md) |
| Memory, NPT, DMA and legacy paging | [05-memory-npt.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/05-memory-npt.md) |
| Interrupts, APIC and AVIC | [06-interrupts-apic.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/06-interrupts-apic.md) |
| NVMe, Ethernet, PCI and identity | [07-devices-identity.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/07-devices-identity.md) |
| Firmware and platform artifacts | [08-platform-firmware.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/08-platform-firmware.md) |

The focused reviews are [architecture](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/review-architecture.md)
and [platform/devices](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/review-platform.md).
Their accepted corrections are incorporated in the chapters and final report.

Default/nested image builds and targeted Clippy passed, formatting passed, and
**985 existing host tests across 16 crates passed**. Harmless local experiments
checked decoder/register/string behavior and demonstrated a MAC-transform
collision. **No Pulzar guest boot or privileged guest conformance test ran.**
See [validation.md](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/validation.md)
for exact scope and logs.

[findings.json](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/findings.json)
contains the machine-readable detailed index. The assembly check verifies entry
coverage, duplicate IDs, severity classification and source-link bounds; it does
not substitute for architectural review or hardware testing.
