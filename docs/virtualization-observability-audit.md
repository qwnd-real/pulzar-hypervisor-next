# Pulzar: guest-visible virtualization audit

Audit date: 26 September 2026. Source revision:
`3f25ab7150e8e442261770d776e17bf4922647c2`.

This document audits non-timing observations of Pulzar from an ordinary guest
application, a guest kernel, and guest UEFI code. It covers instruction and
exception semantics, CPU state, MSR effects, interrupts, memory, device
interposition, and platform artifacts. It proposes changes; it does not apply
them. The source findings are static unless explicitly stated otherwise.
No privileged guest experiment or boot under Pulzar was performed.

Excluded are instruction latency, CPUID/RDTSC timing, clock drift, frequency,
throughput, cache timing, and timer-rate comparisons. Register availability,
recorded instruction addresses, fault frames, memory values, and interrupt
ordering remain in scope. Non-cycle PMU event attribution is discussed as
architectural state, separately from clocks.

## Assessment

Pulzar is observable without timing measurements. The public diagnostic
VMMCALL interface is already a direct presence oracle. Several other paths
have stronger consequences than detection: the guest can reach the physical
host-save MSR, the diagnostic buffer path does not enforce guest page
permissions, and there is no established DMA isolation boundary for
passthrough devices.

The important engineering problem is architectural consistency. Changing
CPUID strings or hiding one feature bit does not fix an instruction that
silently loses its effects, a shadow MSR that omits an invalidation, or an
interrupt controller that acknowledges the physical source too early.
Several proposed mitigations require a supported CPU/platform contract,
rather than isolated changes to individual answers.

### Direct answers

**RIP is not handled consistently.** The general decoder has mode-aware
next-RIP handling, but successful CPUID, MSR, VMMCALL and HLT exits use a
different helper. Its fixed fallback lengths omit legal prefixes and it
treats an architectural next RIP of zero as unavailable. Software completion
also lacks the required single-step and interrupt-shadow retirement boundary;
RF requires exit-specific validation. See I1 and I2.

**32-bit execution is supported, but software emulation has important gaps.**
Hardware executes ordinary guest instructions in their actual mode, and the
decoder distinguishes 16-bit, 32-bit, compatibility and 64-bit code. The
confirmed gaps include segmented REP bounds, cached addresses across index
wrap, scattered-page operands, fault metadata and the separate RIP shortcut.
Basic low-32-bit CPUID/MSR argument/result handling is present. An observation
of undocumented or undefined upper register bits should not be promoted to
an architectural defect. See I1, I4–I9 and I15.

**MSR handling is mixed.** PAT uses the hardware guest-PAT field; EFER uses
VMCB state; syscall and FS/GS registers have VMLOAD/VMSAVE support. Those
effects are real. In contrast, guest MTRRs and parts of VM_CR only retain
values, EFER accepts some writes that should fault, feature-dependent
legality is incomplete, and physical host-control MSRs remain exposed.
See M01–M10 and M13.

**A remaining SVM CPUID bit is not itself proof of a bug.** AMD expressly
allows a firmware-disabled SVM CPU to advertise SVM. The implementation's
comments and intended personality need reconciliation, but the stronger
findings are the instruction/MSR behaviors inconsistent with that personality.

### How to read the findings

- **Confirmed** means the relevant implementation and architectural
  contradiction are established in source. It does not mean a native-versus-
  Pulzar guest test was executed.
- **Conditional** identifies a CPU feature, firmware configuration, device
  model, delivery path or physical layout required for the observation.
- **Validation gap** identifies a missing guarantee or plausible discrepancy
  that needs a hardware/specification check before being called a definite bug.
- A **fingerprint** can indicate interposition without uniquely proving a
  hypervisor. Changed device identity, a reserved-memory hole and an installed
  EFI file are weaker evidence than a responding Pulzar ABI or host addresses
  in a branch recorder.

The detailed chapters retain concrete triggers, source references, proposed
fixes and validation for each issue. Their identifiers are stable within this
document: I for instructions/software memory, M for CPU identification/MSRs,
CE for context/events, A for APIC, DEV for devices, N for physical memory, and
P for platform artifacts. Conditional findings must not be counted as
unconditional detectors on every AMD machine.

## Finding index

The 92 entries below include confirmed issues, conditional risks,
policy/coverage gaps and explicit validation targets. They are not 92
unconditional detectors. N07 and N08 are latent API defects; A14-A20 and
I11-I15 require the qualifications in their entries.

| ID | Finding or validation target |
|---|---|
| [I1](#i1) | The main exit handlers use inconsistent RIP advancement |
| [I2](#i2) | Software-completed instructions have no common architectural retirement |
| [I3](#i3) | Valid unsupported instructions silently become no-ops |
| [I4](#i4) | An ordinary RAM operand is incorrectly required to be physically contiguous |
| [I5](#i5) | Guest access permissions and page-table reserved bits are not enforced in software |
| [I6](#i6) | Software memory accesses do not update guest Accessed/Dirty bits |
| [I7](#i7) | Segmentation checks are missing for additional software-executed accesses |
| [I8](#i8) | Cached REP addresses ignore index wrapping inside a linear page |
| [I9](#i9) | Software faults lose required error-code bits or disappear entirely |
| [I10](#i10) | Unregistered MMIO is mistaken for ordinary RAM on software memory paths |
| [I11](#i11) | Access shape restrictions create additional device fingerprints |
| [I12](#i12) | Ordinary-memory emulation does not guarantee native element atomicity |
| [I13](#i13) | Fallback instruction fetching is not equivalent to a hardware decode |
| [I14](#i14) | Five-level paging is recognized but cannot be walked |
| [I15](#i15) | Other mode/prefix cases need a native oracle before being called defects |
| [M01](#m01) | Guest directly reaches the host's VM_HSAVE_PA |
| [M02](#m02) | The default MSR ownership policy also leaves machine-wide controls exposed |
| [M03](#m03) | EFER writes silently discard two values which should fault |
| [M04](#m04) | EFER legality is neither feature-sensitive nor complete for current architectures |
| [M05](#m05) | MTRR writes omit their mandatory implicit TLB invalidation |
| [M06](#m06) | Guest MTRR and routing changes do not alter effective memory semantics |
| [M07](#m07) | VM_CR.R_INIT and other virtual controls only remember writes |
| [M08](#m08) | STGI and SKINIT fault despite independent advertised availability |
| [M09](#m09) | CPUID ignores HWCR's user-mode disable effect |
| [M10](#m10) | CPUID's APIC aliases and mode-dependent identifiers disagree |
| [M11](#m11) | The diagnostic hypercall is an explicit ring-three presence oracle and host-address disclosure |
| [M12](#m12) | Unrecognized VMMCALL stops a virtual CPU instead of faulting |
| [M13](#m13) | SPEC_CTRL is seeded/reset as zero despite automatic hardware virtualization |
| [M14](#m14) | Hidden-SVM and outer-hypervisor discovery policy remains inconsistent/incomplete |
| [CE-01](#ce-01) | Software NMI delivery can disappear after a nested fault during delivery |
| [CE-02](#ce-02) | IRET completion is inferred from changed RIP, which is not architectural completion |
| [CE-03](#ce-03) | An NMI pending while an AP waits for SIPI is thrown away |
| [CE-04](#ce-04) | Event-collision logic drops a newly raised exception when the prior event is an interrupt |
| [CE-05](#ce-05) | Software interrupt replay uses EVENTINJ even on hosts without NRIPS |
| [CE-06](#ce-06) | INIT is implemented as a blanket reset, destroying state that INIT preserves |
| [CE-07](#ce-07) | INIT fails to clear the four live debug address registers |
| [CE-08](#ce-08) | LBR/branch stack state is shared with hypervisor execution |
| [CE-09](#ce-09) | IBS and PMU remain active across host execution |
| [CE-10](#ce-10) | Inherited supervisor shadow-stack state is not captured |
| [A1](#a1) | Physical NMI in the host takes the fatal exception branch |
| [A2](#a2) | TPR's low four bits disappear at every software-mode exit |
| [A3](#a3) | APIC_BASE relocation is accepted but ignored |
| [A4](#a4) | Legal LVT vectors are rejected because the host owns the same vector namespace |
| [A5](#a5) | Passed-through interrupt controllers can inject into host exception gates |
| [A6](#a6) | Guest LVT error interrupts in NMI mode are stored but never delivered |
| [A7](#a7) | Architecturally valid SMI delivery is intentionally discarded |
| [A8](#a8) | A legal x2APIC-to-xAPIC round trip breaks logical device routing |
| [A9](#a9) | High-priority level IRQs are reported as edges and acknowledged before guest EOI |
| [A10](#a10) | Pending physical IRQs can be absent from the guest IRR |
| [A11](#a11) | Reset/disable/refusal can permanently strand a physical priority class |
| [A12](#a12) | ExtINT is incorrectly filtered through the normal local-APIC request path |
| [A13](#a13) | Host-vector sharing can lose or misattribute device events |
| [A14](#a14) | Lowest-priority selection ignores AMD APR and focus rules |
| [A15](#a15) | SVR focus-checking bit 9 is always cleared and faults through x2APIC |
| [A16](#a16) | AMD's x2APIC APR MSR is classified as absent |
| [A17](#a17) | xAPIC Remote Read and ICR ExtINT commands are treated as reserved |
| [A18](#a18) | The trigger-mode bit of a fixed IPI is always ignored |
| [A19](#a19) | A fixed IPI with no accepting target does not latch send-accept error |
| [A20](#a20) | xAPIC ID mutability and legacy extended-ID behavior are flattened |
| [DEV-01](#dev-01) | Current MAC register writes do not read back |
| [DEV-02](#dev-02) | NVMe publishes completion before identity rewriting |
| [DEV-03](#dev-03) | Alternate Identify forms expose contradictory namespace identities |
| [DEV-04](#dev-04) | The 17th Identify in one legal batch leaks the original |
| [DEV-05](#dev-05) | PRP splitting ignores the configured NVMe memory page size |
| [DEV-06](#dev-06) | Ordinary controller disable/re-enable loses queue configuration in the shadow |
| [DEV-07](#dev-07) | Every NSSR write resets the shadow, including defined no-ops |
| [DEV-08](#dev-08) | CQ-head doorbells do not keep the completion observer synchronized |
| [DEV-09](#dev-09) | Completion acquisition lacks a DMA publication protocol |
| [DEV-10](#dev-10) | NVMe DMA addresses are interpreted as GPA RAM addresses |
| [DEV-11](#dev-11) | PCI relocation, alternative access mechanisms and new functions bypass static traps |
| [DEV-12](#dev-12) | Realtek adoption chooses BAR0, which is the IO BAR on the fixture |
| [DEV-13](#dev-13) | Factory identities remain readable through alternate hardware paths |
| [DEV-14](#dev-14) | Vendor-only Ethernet matching applies one register layout to many unrelated devices |
| [DEV-15](#dev-15) | Realtek EEPROM parsing accepts one driver's padding, not the serial protocol |
| [DEV-16](#dev-16) | Realtek EEPROM writes affect hardware but never the shadow |
| [DEV-17](#dev-17) | Stable public seed and unstructured transforms are recognizable |
| [DEV-18](#dev-18) | Adoption assumes fresh guest controller configuration and fails open |
| [N01](#n01) | Writes to the hidden chunk skip the entire instruction |
| [N02](#n02) | A refused nested page-table walk becomes an architecturally false #PF |
| [N03](#n03) | NPT protection does not protect the hidden chunk from device DMA |
| [N04](#n04) | A missing lazy NPT entry is treated as failure on software memory paths |
| [N05](#n05) | Software NPT lookup silently aliases GPA bits above bit 47 |
| [N06](#n06) | Executing the read-only portal parameter page can livelock in NPF |
| [N07](#n07) | Reclaimed NPT frames are reused without clearing old contents |
| [N08](#n08) | A barrier drains detached frames that may belong to a later mutation |
| [P01](#p01) | The boot chain remains inspectable from the guest |
| [P02](#p02) | Guest firmware can observe and retain the boot-services portal |
| [P03](#p03) | A distinctive reservation survives in firmware's memory map |
| [P04](#p04) | Logging shares guest-visible UART/framebuffer hardware |
| [P05](#p05) | Measured boot and attestation are outside a transparent guest illusion |
| [P06](#p06) | Outer VMM artifacts survive in the QEMU test environment |
| [P07](#p07) | Platform lifecycle support needs an explicit boundary |

## Recommended implementation order

1. **Establish isolation and remove unintended public entry points.** Own
   VM_HSAVE_PA and other physical host-control MSRs; restrict diagnostic
   buffers to authorized guest RAM; establish DMA and interrupt-remapping
   ownership; make the diagnostic ABI an explicit deployment choice; validate
   portal calls by origin and boot phase.
2. **Make instruction completion and faults correct.** Reuse one validated
   next-RIP path, add shared architectural retirement, stop converting
   unsupported valid instructions into no-ops, and implement access-aware
   software translation with segment/permission/fault/A-D semantics.
3. **Make the virtual CPU contract coherent.** Derive CPUID, MSR legality,
   instruction availability, reset/INIT state and optional virtualization
   controls from the same supported profile. Apply mandatory MSR effects,
   especially MTRR TLB invalidation, before broader memory-type modeling.
4. **Repair event and device state machines.** Fix NMI replay and IRET
   completion, preserve INIT-wait arrivals, correct APIC register/routing
   behavior, and make identity replacement consistent across commands,
   lifecycle events and access paths.
5. **Validate on the actual supported processors and peripherals.** Build
   native differential fixtures before making claims of architectural
   transparency. Keep features that cannot yet be implemented behind an
   explicit supported-platform boundary. Arbitrary zero answers, blanket
   #GP injection and indiscriminate feature masking create new discrepancies.

The workspace already supplies iced-x86, raw-cpuid, x86_64, bitflags, MSRPM
helpers, event injection, guest PAT accessors, NPT splitting and coherence,
and VCPU flush operations. Reuse these. An implementation should assess
maintained instruction-emulation infrastructure before expanding the custom
emulator; this audit does not approve a new dependency or copy external code.

## Validation status and limits

The initial `cargo build` could not find Clang and selected MSVC for host C
compilation, which failed on GNU-style assembly in uACPI. LLVM was already
installed, so a second run supplied process-local `PATH`, `LIBCLANG_PATH`
and `CC=clang` settings without modifying repository configuration.

| Check | Observed result |
|---|---|
| `cargo build`, with installed LLVM selected | Failed compiling `descriptors`: `error: offset is not a multiple of 16` |
| `cargo clippy --all-targets`, same environment | Failed on existing Ethernet lints, including precedence, excessive bools, truncating casts, needless pass-by-value and constant assertions; 18 library errors and 26 library-test errors were reported |
| `cargo fmt --all -- --check` | Passed |
| `cargo test -p emulate -p memory -p svm -p inject -p vlapic`, same environment | Failed before tests ran with the same `descriptors` assembly error |
| Native/Pulzar differential probes | Not executed |

Representative existing Clippy locations are
[crates/drivers/ethernet/src/eeprom.rs:181](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/eeprom.rs:181),
[crates/drivers/ethernet/src/eeprom.rs:201](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/eeprom.rs:201),
[crates/drivers/ethernet/src/eeprom.rs:83](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/eeprom.rs:83), and
[crates/drivers/ethernet/src/intel.rs:133](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/intel.rs:133).
No gate was suppressed or downgraded. These failures mean the repository's
build definition of done is not satisfied; this is a completed source audit,
not a validated implementation of the proposed fixes.

The only pre-existing working-tree change observed was `.gitignore`; it was
left intact. No production source, dependency, toolchain pin, test or lint
configuration was changed. No fixes were committed.

This audit cannot establish that every implementation or processor-specific
issue has been found. In particular, family/model PPR rules, native device
behavior, uncommon mode transitions and races need the tests specified below.
The report distinguishes those remaining questions from source-confirmed
defects.

## Instruction and software-memory conformance audit

Scope: non-timing observations caused by instruction emulation, RIP advancement,
segmentation, software page walks, memory accesses, and instruction retirement.
The findings below are source-level findings, not claims that an exploit or a
hardware differential test has been run. A guest needs kernel control or a
legitimate user mapping of an intercepted device for most MMIO cases. CPUID
single-stepping and the existing diagnostic hypercall are reachable from user
mode without such a mapping.

### Findings with direct source evidence

<a id="i1"></a>

#### I1. The main exit handlers use inconsistent RIP advancement

Priority: high. Confidence: confirmed wrong prefix length on no-NRIPS hosts
and a zero-sentinel calculation mismatch; the externally visible consequence
of the latter still needs a hardware test.

[crates/exits/src/lib.rs:758-764](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:758) treats a zero `next_rip` as unavailable and
otherwise adds a fixed length at 64-bit width. This is the helper used by CPUID
([crates/exits/src/cpuid.rs:160](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:160)), successful intercepted MSR accesses
([crates/exits/src/msr.rs:166](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:166), `268`, `500`, `525`, `556`), HLT
([crates/exits/src/lib.rs:553-554](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:553)), diagnostic VMMCALL
([crates/exits/src/hypercall.rs:77](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/hypercall.rs:77)), and firmware VMMCALL handlers
([crates/exits/src/firmware.rs:143](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/firmware.rs:143), `275`).

Two distinguishable cases follow:

- The helper treats zero NextRIP as unavailable, although AMD APM2 section
  15.7.1 defines supported exit classes and the sequential return pointer
  without defining zero as an invalid sentinel. Given RIP=`0xFFFF_FFFE`,
  fallback length two and supplied NextRIP=0, it writes `0x1_0000_0000`
  instead of the supplied zero. This is a confirmed VMCB calculation mismatch;
  its guest-visible consequence depends on the processor's handling of legacy
  RIP at VMRUN. Do not infer that every 16-bit CS.D=0 code segment wraps
  sequential execution at 64 KiB; enlarged-limit cases remain unverified.
- On a supported SVM processor without next-RIP support, legal redundant
  prefixes make CPUID, RDMSR/WRMSR, HLT, and VMMCALL longer than the constants.
  The shortcut resumes within the intercepted instruction. Bare CPUID's two
  bytes do not establish that every encoding of CPUID is two bytes long.

The implementation already contains useful shared infrastructure:
`emulate::next_rip` checks processor support and exit class, accepts valid zero,
and decodes a fallback ([crates/emulate/src/lib.rs:165-174](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/lib.rs:165), `235-248`);
`plan::after` attempts instruction-width arithmetic
([crates/emulate/src/plan.rs:493-529](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/plan.rs:493)), but its CS.D-derived 16-bit wrap and
upper-bit preservation are themselves validation targets. Most CPU exit
handlers bypass this shared infrastructure.

Proposed mitigation: make all software-completed instructions use one
architecture-aware advancement/retirement path. Obtain validated nRIP when
available and decode the full instruction otherwise. Do not use zero as a
sentinel. Preserve faulting RIP on faults. Review the precise AMD guarantees
for high EIP/IP bits before treating the current `plan::after` arithmetic as a
complete architectural oracle.

Validation: differential tests with 16-bit, protected 32-bit, compatibility,
and 64-bit instruction streams; nRIP supported/unsupported; ordinary and
redundantly prefixed encodings; end-of-address-space instructions. Record the
next instruction reached and exception-frame RIP, not elapsed time.

<a id="i2"></a>

#### I2. Software-completed instructions have no common architectural retirement

Priority: high. Confidence: confirmed missing single-step delivery and
interrupt-shadow consumption; RF and some debug-priority details require
exit-specific hardware validation.

`Mmio::execute` only writes RIP when an instruction completes
([crates/emulate/src/mmio/mod.rs:823-833](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mmio/mod.rs:823)). The main `advance` helper likewise
only writes RIP ([crates/exits/src/lib.rs:758-764](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:758)). The MMIO caller resumes
immediately for both completed and partially repeated instructions
([crates/exits/src/nested.rs:64-70](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/nested.rs:64)). There is no emulator logic for TF,
RF, DR0-DR3/DR7 data-breakpoint matching, DR6 reporting, or consumption of the
STI/MOV-SS interrupt shadow. The sole flags consultation in string emulation
is DF ([crates/emulate/src/string.rs:113](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/string.rs:113)).

With guest TF set and ordinary single stepping enabled (BTF clear), successful
CPUID should deliver #DB before the following instruction executes. Resuming
that following instruction with TF still set instead traps after it executes.
AMD APM2 sections 15.7 and 15.5.1 establish that instruction intercepts precede
result commit and that VMRUN with TF=1 does not trap before the first resumed
guest instruction. Section 15.21.5 states that the single-instruction interrupt
shadow is saved on VMEXIT and restored on VMRUN.

Consequences include a missing or one-instruction-late single-step exception,
missing data-breakpoint traps for accesses performed entirely by software,
incorrect debug status, and an extra instruction of interrupt suppression
after an emulated instruction in an existing interrupt shadow. REP emulation
can perform as many as 64 device transactions in one pass without stopping at
the architectural debug boundary ([crates/emulate/src/string.rs:71](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/string.rs:71), `134-205`).
The hardware cannot retire an instruction that was intercepted before its
effects and then replaced by a software RIP increment. Already-completed trap
exits must be classified separately: their state can already contain the
instruction and DR6/DR7 effects (APM2 sections 15.7.1 and 15.12.2).

RF needs a narrower claim. APM2 section 3.1.6 defines clearing RF after
successful execution, with exceptions, and section 15.5.1 says a loaded RF=1
suppresses the next guest instruction breakpoint. If RF remains set at the
interception point, retirement must handle it or it can suppress a successor's
breakpoint. The saved RF value for each exit class was not established here;
do not assume the same RF outcome for every CPUID, MSR, NPF or trap exit.

Proposed mitigation: centralize software retirement separately from RIP
calculation. Carry whether the instruction completed, faulted, or completed a
REP iteration, then apply AMD's RF, TF, data-breakpoint, DR6, and interruptibility
rules. Deliver traps after committed effects at the correct saved RIP; deliver
faults before effects. Use the existing event queue for delivery after deriving
the architecturally correct event. Merely clearing TF is not a fix: the #DB
frame must preserve the guest's TF while exception entry clears it for the
handler (APM2 section 13.1.4). Avoid bulk REP execution when a debug event
must be observed between elements.

Validation: user-mode debugger single-steps CPUID followed by a sentinel
instruction and records every exception address. A kernel test places data
breakpoints on an intercepted MMIO address and on the ordinary RAM end of a
MOVS, checks DR6, and exercises RF. Test STI; intercepted-instruction;
sentinel with an already-pending interrupt and check the handler's interrupted
RIP. Test REP with TF and data watchpoints using exact iteration counts.

<a id="i3"></a>

#### I3. Valid unsupported instructions silently become no-ops

Priority: high. Confidence: confirmed.

The emulation table accepts a subset of ordinary, widening, and legacy SSE
moves plus MOVS/STOS/LODS ([crates/emulate/src/mov.rs:156-254](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mov.rs:156), `469-477`).
Everything else returns `EmulateError::Unsupported` at
[crates/emulate/src/mov.rs:303-306](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mov.rs:303). The top-level nested-fault path converts
every emulation error to `unserviceable`, logs it, and advances the guest past
the instruction ([crates/exits/src/nested.rs:64-70](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/nested.rs:64), `153-167`, `210-215`).

This is observable without modifying device state: a native `test` or `cmp`
against a readable intercepted device register must set arithmetic flags;
here the old flags survive. OR/AND/ADD/SUB/INC/DEC stores, XCHG, XADD,
CMPXCHG, MMX moves, VEX/EVEX vector moves, and other legal memory instructions
are similarly skipped. Not every possible device transaction is meaningful,
but a CPU instruction is not allowed to become an arbitrary no-op merely
because an emulator lacks its implementation. This also means a LOCKed
operation has neither the data result nor the required atomicity.

Proposed mitigation: establish an explicit supported architecture and device
transaction model, then implement the legal instruction families guests can
use with complete data, flags, fault, and locking semantics. Evaluate maintained
emulator libraries against the existing decoder before expanding a custom
emulator. A hardware-assisted retry must preserve device interposition and
prevent other vCPUs from using a temporary permissive mapping. Removing the
skip-on-error fallback is necessary, but replacing every unimplemented legal
instruction with #UD or #GP would still be architecturally wrong and detectable.

Validation: compare a read-only register's value through MOV against TEST/CMP
flags for the same value, then test allowed arithmetic and atomic operations
on a controlled test device. Cover all advertised vector encodings that can
access memory. Inspect registers, flags, memory, exceptions, and transaction
counts. Do not require timing measurements.

<a id="i4"></a>

#### I4. An ordinary RAM operand is incorrectly required to be physically contiguous

Priority: high. Confidence: confirmed.

Every memory operand goes through `plan::contiguous`, including an ordinary
RAM operand on the other side of MOVS ([crates/emulate/src/operand.rs:133-138](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/operand.rs:133)).
That function refuses a span crossing two guest virtual pages unless their
guest physical pages are adjacent ([crates/emulate/src/plan.rs:443-478](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/plan.rs:443)).
The refusal eventually invokes the no-op fallback described above.

A concrete valid case is MOVSQ from an aligned, trapped device register into
an unaligned ordinary RAM address four bytes before a page boundary, with the
two RAM pages mapped to nonadjacent physical pages and alignment checking off.
Native x86 performs the split ordinary-memory access; this emulator drops it.
The existing `Linear` copy path already walks each page independently
([crates/memory/src/linear.rs:69-78](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/linear.rs:69), `92-105`), so requiring physical adjacency
for an ordinary RAM operand is not necessary for reaching its bytes.

Proposed mitigation: build a span plan that distinguishes RAM pieces from
device transactions. Use independently translated pieces for ordinary RAM,
prevalidate all required pieces, and preserve architectural partial/fault
semantics. Cross-device and device/RAM spans need explicit transaction rules,
not blanket conversion to no-op.

Validation: MOVS loads and stores at every offset near a page boundary with
contiguous and scattered backing pages, one missing page, and one protected
page. Verify byte results, partial REP register state, fault codes, and absence
of duplicate device reads.

<a id="i5"></a>

#### I5. Guest access permissions and page-table reserved bits are not enforced in software

Priority: high. Confidence: confirmed missing checks. A diagnostic-hypercall
case is directly reachable; specific MMIO first-fault orderings need hardware
confirmation.

`Addressing` records CR0/CR3/CR4/EFER and segment bases, but has no current
privilege, RFLAGS.AC, PKRU/PKRS, or access direction
([crates/memory/src/addressing.rs:33-61](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/addressing.rs:33)). Walkers only require Present
([crates/memory/src/walk/mod.rs:91-118](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/mod.rs:91)), mask entry addresses, and traverse
large-page entries ([crates/memory/src/walk/long.rs:24-36](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/long.rs:24),
[crates/memory/src/walk/pae.rs:32-54](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/pae.rs:32), [crates/memory/src/walk/legacy.rs:38-58](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/legacy.rs:38)). They do not accumulate U/S and R/W,
enforce CR0.WP, SMAP or protection keys, or validate guest-mode reserved bits,
implemented physical-address width, large-page reserved address bits, and
NXE-related reserved encodings.

`Linear::writable` checks only the physical/NPT writable state
([crates/memory/src/linear.rs:120-132](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/linear.rs:120);
[crates/memory/src/physical.rs:133-145](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/physical.rs:133)). It is not a guest page-permission
check. The claim that hardware already checked the access does not hold for
the ordinary-memory end of an intercepted MOVS or for hypervisor service writes.

The diagnostic VMMCALL is explicitly callable by user mode
([crates/exits/src/hypercall.rs:63-78](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/hypercall.rs:63)). Its buffer preflight calls this
`writable` method and its output calls `Linear::write`
([crates/exits/src/hypercall.rs:188-207](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/hypercall.rs:188)). A user process can request a dump
into pages that are present in its guest CR3 but are read-only or supervisor
pages. No native write to those pages occurred to validate the permissions.
This is also a guest protection breach, not merely a virtualization fingerprint.

Proposed mitigation: retain an explicitly named introspection translation API
where needed, but add a guest-instruction access API with access kind, CPL,
segmentation, control bits, and relevant protection state. It must produce
architectural access rights and fault details. Hypercalls additionally need a
deliberate caller-privilege policy and user-buffer validation; NPT ownership
alone is not authorization to overwrite guest kernel memory.

Validation: present/user/read-only/supervisor combinations at every paging
level; CR0.WP on/off; SMAP and AC; protection keys where advertised; reserved
address and flag bits; large-page alignment. Test a CPL3 diagnostic request
against a read-only user page and a present supervisor page. A kernel harness
can verify that neither page changed. Test MOVS with a trapped source and a
protected ordinary destination, recording whether the hardware initially exits
on the source or reports the destination fault itself.

<a id="i6"></a>

#### I6. Software memory accesses do not update guest Accessed/Dirty bits

Priority: medium to high. Confidence: confirmed missing mechanism; exact MMIO
first-access hardware updates require a differential test.

The software walkers read entries and return GPA/span; they have no entry-write
path ([crates/memory/src/walk/mod.rs:91-118](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/mod.rs:91), `124-135`). Ordinary RAM writes
from MOVS and hypercalls use these walkers then write the target bytes
([crates/memory/src/linear.rs:92-105](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/linear.rs:92)). Any guest page-table A/D effects that
the hardware did not already perform are omitted. This is particularly clear
for memory writes originating only in a hypercall and the ordinary destination
of an MMIO-source MOVS when that destination had not yet been walked by the
processor. A guest can inspect its page tables and find new data in a page whose
dirty bit did not change.

Proposed mitigation: the guest-instruction access path should update the
appropriate A/D bits atomically, in the correct order and with retry on
concurrent entry changes. Preserve page-walk exceptions and do not clobber a
guest's concurrently changed PTE. Decide and document the memory-access
contract for hypercalls, then implement it consistently. Do not synthesize A/D
effects for purely diagnostic introspection reads.

Validation: clear A/D bits, invalidate the corresponding guest translations,
perform one software-emulated load/store, and inspect every affected paging
level and final PTE without first touching the target through native code.
Compare with equivalent native instructions. Include large pages and a
concurrent PTE update test.

<a id="i7"></a>

#### I7. Segmentation checks are missing for additional software-executed accesses

Priority: high for 16/32-bit conformance. Confidence: confirmed.

Only segment bases and CS.L/CS.D are retained in `Addressing`
([crates/memory/src/addressing.rs:33-61](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/addressing.rs:33)). `operand::address` asks iced-x86 for
a virtual address and supplies bases, but never validates segment limits,
types, access rights, expand-down rules, or which exception an invalid segment
access owes ([crates/emulate/src/operand.rs:298-330](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/operand.rs:298)). REP can continue for many
elements without returning to the processor
([crates/emulate/src/string.rs:134-205](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/string.rs:134)).

A clear trigger is a 16-bit or 32-bit REP MOVSB whose first intercepted element
is valid but whose next ordinary-memory destination crosses ES.limit within
the same 4 KiB linear page. Hardware did not execute that second element;
the emulator continues beyond the segment limit. A boundary inside a page is
necessary to avoid the existing batch-at-page-boundary stop masking the bug.
An analogous SS-selected access must produce #SS rather than #GP. A missing
or unsuitable segment on a software-only operand is also not validated.

Proposed mitigation: retain the segment identity, effective offset, limit, and
attributes in an operand access plan. Validate each element/span with the
current execution mode. End a REP batch before any segment-limit or
address-width boundary, and report the proper #GP/#SS/#NP/error code instead
of proceeding. Keep the correct long-mode rule that ordinary segment bases and
limits are ignored while FS/GS bases continue to apply.

Validation: segmented 16-bit protected mode, 32-bit protected mode, compatibility,
real mode, and expand-down segments. Place segment limits inside a page and
test forward/backward REP, one element at the limit, and an element straddling
the limit. Record exact partial indices/count and exception frame.

<a id="i8"></a>

#### I8. Cached REP addresses ignore index wrapping inside a linear page

Priority: high for segmented guests. Confidence: confirmed arithmetic defect.

String index updates correctly mask to address width
([crates/emulate/src/string.rs:400-404](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/string.rs:400)), but the next cached operand is obtained
by adding the stride to the old linear address
([crates/emulate/src/string.rs:200](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/string.rs:200); [crates/emulate/src/plan.rs:233-239](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/plan.rs:233),
`395-425`). The only boundary guard is a 4 KiB linear page change. An
address-size wrap is not necessarily at a linear page boundary when the segment
base is not page aligned.

Concrete example: 16-bit address size, DS.base `0x10`, SI `0xFFFF`, forward
REP MOVSB with count at least two. The first linear source is `0x1000F`.
After one element SI correctly becomes zero; the next architectural source is
`0x10`. The cached plan instead advances to `0x10010`, which is still in the
same linear page as `0x1000F`, so it accepts the wrong address. It can continue
reading the old device region while the architectural next source is RAM.
The same issue can affect 32-bit address-size wrapping with a non-page-aligned
segment base, including FS/GS-based addressing where applicable.

Proposed mitigation: bound cached strides by the original effective-offset
width as well as linear page/region/segment bounds. Stop the batch or rebuild
the address whenever an index wraps. Recomputing the next effective address
from updated indices before reusing a translated span is another simple option.

Validation: a fake-memory test using the exact DS/SI example above should
compare byte values from distinct source locations. Repeat for both directions,
each element width and each address size, including bases whose low 12 bits
are nonzero. Follow with a real segmented guest test.

<a id="i9"></a>

#### I9. Software faults lose required error-code bits or disappear entirely

Priority: high. Confidence: confirmed.

String-emulation conversion of an untranslated address unconditionally creates
`Fault::page(linear, 0)` ([crates/emulate/src/string.rs:272-280](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/string.rs:272)). A not-present
destination fault still needs W/R=1; a CPL3 fault needs U/S=1. The caller has
enough state to derive these facts, but the error type discarded which access
was being attempted. A supervisor write should report code 2 and a user write
code 6 for the basic not-present case, not zero.

Noncanonical addresses are a `MemoryError::NonCanonical`
([crates/memory/src/walk/mod.rs:61](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/mod.rs:61)), but are not converted to #GP/#SS by the
string path. Scalar move errors also lack this conversion. They reach
`nested::unserviceable` and are skipped. Misalignment-specific #GP for selected
SSE instructions is implemented ([crates/emulate/src/mov.rs:334-338](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mov.rs:334),
`380-388`), but it occurs after operand translation; combinations of alignment
and paging failure therefore need an exception-priority audit. General #AC
state is not represented.

Proposed mitigation: propagate a typed guest access fault containing vector,
error code, CR2 where applicable, faulting segment/access kind, and retirement
state. Derive #PF code from the attempted access and the actual page-walk
failure; preserve faulting RIP. Apply documented exception priority before
irreversible device effects. Distinguish emulator incapacity from a real guest
architectural fault.

Validation: MOVS to missing pages at CPL0 and CPL3, write-protection and reserved
PTE faults, noncanonical source/destination addresses with SS and other segment
selection, and SSE alignment combined with unmapped/protected pages. Compare
vector, code, CR2, RIP, memory, and partial count against native execution.

<a id="i10"></a>

#### I10. Unregistered MMIO is mistaken for ordinary RAM on software memory paths

Priority: high. Confidence: confirmed missing classification; host-fault outcome
depends on physical layout and whether the NPT entry was already populated.

An operand outside all interposed regions becomes `Place::Memory`
([crates/emulate/src/mmio/mod.rs:911-912](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mmio/mod.rs:911)). Reads and writes then call
`Linear`/`Physical` and ultimately the RAM-only direct map
([crates/emulate/src/operand.rs:180-183](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/operand.rs:180), `224-229`;
[crates/memory/src/physical.rs:70-80](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/physical.rs:70), `104-116`). The direct map's numeric reach
check does not check membership in mapped RAM
([crates/paging/src/direct.rs:31-37](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/paging/src/direct.rs:31), `131-143`, `199-208`, `223-231`). Holes
below its numeric extent have no host PTE.

A legal MOVS between an intercepted device and a different, unregistered
passthrough device can therefore dereference an absent host direct-map mapping.
If the device is above the direct-map extent, it instead gets a software error
and is skipped. A diagnostic hypercall output buffer mapped by the guest to
passthrough MMIO has the same classification problem. Pre-touching the
passthrough address can ensure its guest NPT translation exists, so failure is
not merely a missing lazy NPT mapping. A resulting host #PF is handled as a host
failure, not the guest's ordinary instruction semantics.

Proposed mitigation: distinguish guest RAM, passthrough MMIO, interposed MMIO,
and holes in the software physical-access API. Before a direct-map dereference,
prove membership in mapped RAM. Access permitted passthrough MMIO through an
appropriate cache-type mapping and transaction policy. Hypercall buffers should
normally be restricted to validated guest RAM and rejected safely otherwise.

Validation: use a controlled test peripheral with harmless read-only registers;
perform MOVS between one interposed aperture and one passthrough aperture both
below and above RAM's maximum physical address. Exercise diagnostic buffers in
RAM, an MMIO hole, and outside the direct-map extent. Verify no host exception,
and the correct guest result or explicit service error.

### Further hardware-dependent gaps and validation targets

<a id="i11"></a>

#### I11. Access shape restrictions create additional device fingerprints

Confidence: confirmed rejection behavior; whether each rejected access has a
defined native device result depends on the device.

All scalar device accesses must be naturally aligned; vectors must be 8-byte
aligned even for an unaligned vector instruction
([crates/emulate/src/mmio/mod.rs:236-273](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mmio/mod.rs:236)). Default scalar capabilities refuse
all 16-byte accesses (`181-185`, `218-221`); NVMe and both Ethernet device
implementations use that default ([crates/drivers/nvme/src/controller.rs:759-763](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:759),
`790-791`; [crates/drivers/ethernet/src/intel.rs:153-157](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/intel.rs:153);
[crates/drivers/ethernet/src/realtek.rs:239-243](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/realtek.rs:239)). Rejections reach the same no-op fallback. Crossing two
interposed regions or a device/RAM boundary is also rejected
([crates/emulate/src/mmio/mod.rs:903-911](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mmio/mod.rs:903)).

Mitigation: model each real device's supported byte enables, transaction widths,
split-access behavior, and boundaries rather than assuming a Rust volatile-load
alignment restriction describes the guest device. Avoid claiming that all
unaligned or 16-byte device operations are architecturally promised: validate
against device specifications and the actual physical device. Where splitting
is supported, preserve ordering and read side effects. A 16-byte non-atomic
access is not automatically incorrect merely because it is split; ordinary
legacy SSE moves do not universally guarantee 16-byte atomicity.

Validation: compare scalar/byte/split/vector reads of harmless identity/status
registers for every native-supported shape and retain the physical-device
baseline. Record values and exceptions, never elapsed time.

<a id="i12"></a>

#### I12. Ordinary-memory emulation does not guarantee native element atomicity

Confidence: design/code-generation risk, not an observed torn access.

The ordinary RAM ends of MOVS use byte-slice copying all the way down to
`ptr::copy_nonoverlapping` ([crates/paging/src/direct.rs:208](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/paging/src/direct.rs:208), `231`). The API
does not preserve the access's original scalar width or demand an atomic aligned
load/store. An aligned native 32-bit or 64-bit element can have stronger atomicity
than an arbitrary byte copy. Whether the current build emits an indivisible
machine access for each relevant size requires inspection of the actual image;
the source-level API does not guarantee it.

Mitigation: preserve scalar width/alignment through the guest-access API and use
appropriate low-level primitives for architecturally atomic element accesses.
Use byte-span copies only where their tearing behavior is allowed. No blanket
claim should be made that a multi-element REP or an arbitrary 16-byte move must
be one atomic operation.

Validation: inspect emitted code for each scalar size, then have one vCPU perform
the emulated scalar/REP element and another observe an aligned target word.
Look for values that native atomic stores cannot produce. This is a state-based
concurrency test, not a timing detector.

<a id="i13"></a>

#### I13. Fallback instruction fetching is not equivalent to a hardware decode

Confidence: conditional gaps; decode assist avoids them on its supported path.

The fallback fetch uses raw saved CS.base plus saved RIP
([crates/emulate/src/mmio/decode.rs:173-176](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mmio/decode.rs:173)), unlike operand addressing, which
explicitly ignores ordinary segment bases in 64-bit code
([crates/emulate/src/operand.rs:326-330](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/operand.rs:326)). Verify whether supported AMD hardware
can save a nonzero ignored CS base after a mode transition; if so, the fallback
fetch is wrong. The current code comments assume hardware always normalizes it.

Fallback bytes are also reread from guest memory after the exit and can change
under another vCPU or DMA ([crates/emulate/src/mmio/decode.rs:159-191](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mmio/decode.rs:159)). The
provenance check authenticates fault direction and inclusion of fault GPA
([crates/emulate/src/plan.rs:168-223](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/plan.rs:168)), not the complete original instruction:
two MOV forms can address the same byte with different destination registers,
widths, or lengths. Thus the comment that agreement proves identity is too
strong. This is a race/unsupported-feature exposure, not a deterministic
single-threaded finding on CPUs whose decode assist supplies the real bytes.

Mitigation: use hardware-fetched bytes wherever their validity is established.
Normalize fetch addressing through the same execution-mode rules as operand
addressing. Establish an explicit support/replay policy for machines without
sufficient decode assistance; do not treat address/direction agreement as a
complete instruction snapshot. Stopping other vCPUs after the exit alone cannot
recover instruction bytes already overwritten before the stop.

Validation: mode-transition tests with ignored nonzero segment descriptors;
instruction boundaries at page/address limits; and a controlled concurrent
self-modifying-code test that changes destination register or width while
leaving the effective MMIO address unchanged. Apply required instruction
synchronization when defining the native baseline.

<a id="i14"></a>

#### I14. Five-level paging is recognized but cannot be walked

Confidence: confirmed limitation, conditional on a supported physical processor
advertising LA57 and allowing the guest to enable it.

`Addressing::mode` returns `FiveLevel` for CR4.LA57
([crates/memory/src/addressing.rs:74-77](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/addressing.rs:74)), but the software walker always returns
`FiveLevelGuest` ([crates/memory/src/walk/mod.rs:63](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/mod.rs:63)). If CPUID advertises the
capability and guest control writes are allowed, native execution can use a
mode in which MMIO emulation, hypercall buffers, and instruction-fetch fallback
cannot operate. A refusal to boot when the host starts in LA57 does not prevent
the guest enabling it later.

Mitigation: implement the guest walker for every advertised/enabled paging mode,
or consistently constrain the exposed CPU model and its control-register/MSR
validation. Masking a CPUID bit alone is insufficient when architectural state
that enables the absent feature remains accepted.

Validation: only on hardware supporting LA57, switch the guest into five-level
paging and exercise an intercepted device access and service buffer at addresses
that require the fifth level. This is not a claim that current deployed AMD
hosts necessarily expose that feature.

<a id="i15"></a>

#### I15. Other mode/prefix cases need a native oracle before being called defects

The emulator unconditionally zero-extends 32-bit GPR writes
([crates/emulate/src/gpr.rs:105-110](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/gpr.rs:105)), including when called from compatibility
or legacy code. This is certainly correct for 32-bit operands in 64-bit mode;
the visibility/guarantees of upper halves across mode switches must be checked
against the exact AMD architectural contract. Similarly, `plan::after` preserves
old upper bits while wrapping a 16/32-bit pointer
([crates/emulate/src/plan.rs:508](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/plan.rs:508)); unusual enlarged 16-bit code segments and
mode-transition cases need a native test. Do not report either as a confirmed
zero-extension bug merely because the tests assert the implementation's rule.

REPNE-prefixed MOVS/STOS/LODS are rejected
([crates/emulate/src/string.rs:103-110](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/string.rs:103)). Physical processors often have specific
behavior for redundant/undocumented prefixes. Determine the AMD family's
documented and actual behavior before classifying this as a conformance defect;
if it executes the operation, the skip-on-error fallback remains an observable
fingerprint. Illegal LOCK prefixes should still raise the native #UD, not be
accepted to maximize emulation coverage.

### Positive findings

- Execution bitness is derived from CS.L and CS.D, so compatibility code is not
  indiscriminately decoded as 64-bit code
  ([crates/emulate/src/mmio/decode.rs:149-156](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mmio/decode.rs:149)).
- Operand addresses use iced-x86 rather than a home-grown ModRM/SIB decoder,
  including RIP-relative and address-size-sensitive calculations
  ([crates/emulate/src/operand.rs:298-315](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/operand.rs:298)). Long-mode ordinary segment bases
  are explicitly ignored, and FS/GS are retained (`326-330`).
- AH/CH/DH/BH are distinct from REX low-byte registers, with explicit high-byte
  merging ([crates/emulate/src/gpr.rs:83-90](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/gpr.rs:83), `159-163`). 8/16-bit partial writes
  preserve other bits; 32-bit zero extension is correct in 64-bit execution.
- Move forms specify exact encodings, widths, widening, alignment, and scalar
  XMM destination behavior ([crates/emulate/src/mov.rs:156-254](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mov.rs:156), `267-276`).
  Legacy scalar memory loads clear the appropriate XMM upper part; register
  scalar forms merge. Legacy SSE writes use legacy MOVDQU and do not inherently
  zero upper YMM/ZMM state ([crates/emulate/src/xmm.rs:177-189](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/xmm.rs:177)).
- Both ends are planned before a destination register is changed, so the
  ordinary `mov rax,[rax]` self-addressing trap is avoided
  ([crates/emulate/src/mov.rs:325-363](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mov.rs:325)).
- Intercepted access provenance checks direction, reported GPA, and final-access
  versus page-walk qualification ([crates/emulate/src/plan.rs:168-223](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/plan.rs:168)). These
  are valuable checks even though they do not prove instruction-byte identity.
- REP index/count updates use the decoded address width and DF, count zero
  stops without transfers, and partial REP keeps RIP on the original instruction
  ([crates/emulate/src/string.rs:112-135](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/string.rs:112), `184-205`, `400-419`;
  [crates/emulate/src/mmio/mod.rs:823-831](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/mmio/mod.rs:823)). The index-wrap defect concerns the
  cached next address, not the arithmetic written to the registers.
- The general `emulate::next_rip` helper already distinguishes instruction exits
  from NPF/event exits and accepts nRIP zero. Its implementation should be reused
  by the main instruction handlers after architectural edge cases are validated.

### Validation status

`cargo test -p emulate -p memory` was attempted in the default Windows shell.
It did not execute tests: the `uacpi-sys` C build used MSVC `cl`, emitted D9002
warnings for GCC-style options, then failed on `third_party/uacpi/source/sleep.c:430`
because `__asm__` was not recognized. This does not prove any guest behavior.
No production source or test implementation was changed by this audit.

## CPUID, MSR and hidden-SVM audit

This is a static source review. No guest probes, privileged MSR writes, or hardware execution were performed. Tests below are proposed validation cases, not observed runtime results. Timing measurements and timing concealment are excluded. Exact conclusions depend on the physical processor where explicitly indicated.

### Sources and interpretation

- AMD, *AMD64 Architecture Programmer's Manual, Volume 2: System Programming*, publication 24593, revision 3.45, July 2026. Retrieved from the [x86docs mirror](https://kib.kiev.ua/x86docs/AMD/AMD64/24593_APM_v2-r3.45.pdf). AMD's former `amd.com/system/files/TechDocs/24593.pdf` URL redirected to its documentation hub and a current guessed asset URL returned 404, so the vendor-authored PDF was read from the mirror. Printed page numbers below refer to this edition.
- AMD, *AMD64 Architecture Programmer's Manual, Volume 3: General-Purpose and System Instructions*, publication 24594, revision 3.38, July 2026, [mirror](https://kib.kiev.ua/x86docs/AMD/AMD64/24594_APM_v3-r3.38.pdf).
- Local reference copies and extracted text are in `%TEMP%/pulzar-audit-amd-vol2-r3.45.{pdf,txt}` and `%TEMP%/pulzar-audit-amd-vol3-r3.38.{pdf,txt}`. Text contains PDF-page markers; PDF page numbers differ from printed page numbers.
- The current Linux `arch/x86/kvm/svm/svm.c` and `arch/x86/kvm/x86.c` were used as a secondary cross-check, not as the architectural authority.

Two distinctions matter. A CPU advertising SVM while `VM_CR.SVMDIS=1` is legal: Volume 2 section 15.30.1 explicitly states that disabling SVM does not prevent CPUID from advertising it. Also, a register which survives a VM exit in hardware does not automatically need a software shadow; it needs either proven exclusive guest ownership, automatic hardware virtualization, or explicit context management. Merely intercepting every MSR and returning zero would introduce more observable incompatibilities.

<a id="m01"></a>

### M01 — Guest directly reaches the host's VM_HSAVE_PA

**Priority:** critical host-isolation defect; direct state disclosure. **Confidence:** high from source and architecture. **Precondition:** guest CPL0 on SVM hardware.

**Evidence:** [crates/vcpu/src/vcpu.rs:86-95](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:86) lists eight baseline intercepted MSRs and omits `VM_HSAVE_PA` (`0xC0010117`). The permission map begins zeroed at lines 236-249. `MSR_PROT` is enabled at 275-277. Additional interception in [crates/hv-core/src/main.rs:645-651](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:645) covers only LAPIC and MTRRs. The host writes its actual save-page address to this MSR in [crates/vcpu/src/host.rs:133-141](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/host.rs:133). The register is defined at [crates/svm/src/msr.rs:385-386](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/msr.rs:385).

**Trigger and observation:** guest `RDMSR` of `0xC0010117` reads the actual host save-page physical address, rather than guest state. A legal guest `WRMSR` can alter the register used for subsequent host state save/restoration. This is not ordinary NPT-protected guest memory access: the register belongs to the physical processor. The exact effect of changing it with a VM already active is implementation-dependent, and no destructive validation should be attempted on a working machine.

**Architecture:** Volume 2 sections 15.11 and 15.30 state the normal MSRPM interception rules and that SVM-related MSRs are available regardless of `EFER.SVME`. Section 15.30.4, printed page 607, identifies VM_HSAVE_PA as the 64-bit read/write physical address used by VMRUN and VMEXIT. There is no implicit interception for this register in ordinary SVM.

**Proposed fix:** intercept both directions. For a firmware-disabled-SVM guest personality, model the register as guest-owned state with hardware-correct alignment and physical-address-width validation; initialize/preserve it according to architectural reset/INIT rules. Do not expose the host address. A blanket `#GP` is not automatically native-equivalent because the MSR remains accessible while SVM is disabled. Reuse `msrpm_position`, `Vcpu::intercept_msrs`, and the existing MSR fault/injection helpers. The host's `HostSaveAddress` constructor rejects zero, so do not assume its extra host-use constraints are identical to guest WRMSR legality.

**Non-timing validation:** assert the read and write permission bits are set for every vCPU; in a controlled test fixture, guest writes/readbacks affect only guest shadow state and host RDMSR remains equal to its installed page. Check unaligned and out-of-range writes fault at the original instruction without modifying the shadow. Do not run an unprotected host-save-pointer mutation against the current implementation.

<a id="m02"></a>

### M02 — The default MSR ownership policy also leaves machine-wide controls exposed

**Priority:** critical/high depending on supported register and firmware locks. **Confidence:** high for the access path, hardware-dependent for individual consequences. **Precondition:** CPL0; relevant model-specific feature present.

**Evidence:** same zero-default MSRPM setup as M01. [crates/exits/src/msr.rs:145-155,479-507](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:145) forwards every intercepted out-of-map MSR to `probe::read/write` rather than consulting an ownership policy. The probe only catches a hardware `#GP`; it does not constrain legal side effects ([crates/probe/src/lib.rs:79-106](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/probe/src/lib.rs:79)). Even intercepted SYSCFG is partially forwarded: [crates/exits/src/mtrr.rs:344-371](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:344) reads the real register and writes every non-MTRR bit from the guest. Its protected mask at 729-745 only covers bits 18 through 22.

**Examples requiring explicit ownership:** `SMM_CTL` (`0xC0010116`), `IGNNE` (`0xC0010115`), `HWCR` (`0xC0010015`), IORR/TOP_MEM controls, memory-encryption/SNP enable fields in `SYSCFG`, and model-specific debug, performance and machine-check controls. These are not all alleged to be exploitable on every system. For example, SMM_CTL access faults when firmware has locked SMM or the register is not implemented. The source does not verify those platform protections before relying on them.

**Architecture:** Volume 2 section 15.30.3 describes SMM_CTL's live SMRAM remapping and NMI/SMI-mask effects, and its HWCR.SMMLOCK restriction. Section 15.22.3 explicitly requires guest SMRAM-relocation MSR writes to be intercepted. Section 3.2.1 pages 61-63 defines SYSCFG bits 23-26 as encryption, SNP, VMPL and host multikey controls, several with one-way latching semantics. Section 7.9 describes physical memory/bus routing controls. Successful hardware execution is therefore not proof an access is safe to forward.

**Guest-visible consequence:** physical host state can leak or change, causing behavior impossible for an isolated virtual CPU, host instability or corruption. This is first an isolation defect; a successful legal bare-metal register operation by itself is not proof of virtualization.

**Proposed fix:** establish a processor-model-specific MSR ownership table: hardware-virtualized, guest-exclusive resident, context-switched, shadowed/emulated, or architecturally unavailable. Intercept by default, then allow only accesses with a justified ownership contract. Out-of-map accesses need the same policy despite not having permission bits. Preserve genuine `#GP` behavior for unavailable registers; emulate supported guest controls' semantics instead of silently dropping them. Keep host encryption, SMM and memory-routing controls out of the forwarding path. Feature-gate immutable firmware protections if used as part of the contract.

**Non-timing validation:** pure permission-map coverage tests; intercepted-handler classification tests; fixture host-state snapshots around supported guest operations; platform-gated read tests for lock/availability. Dangerous or one-way hardware writes should be checked via mocks or a disposable dedicated hardware harness, not blind MSR fuzzing on the host.

<a id="m03"></a>

### M03 — EFER writes silently discard two values which should fault

**Priority:** high, cheap CPL0 architectural discriminator. **Confidence:** high against current AMD manuals.

**Evidence:** [crates/exits/src/msr.rs:428-444](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:428) checks a static reserved mask and changing LME while paging, then computes `(value & !(SVME | LMA)) | (current & LMA) | SVME`. This accepts attempts to change LMA and attempts to set guest-visible SVME. `VM_CR` is always exposed with LOCK and SVMDIS set (`msr.rs:383`, reads at 179-187).

**Trigger 1:** read EFER, flip LMA, write it back while preserving LME and every other field. Native AMD requires `#GP(0)`; Pulzar succeeds, preserves old LMA and advances RIP.

**Trigger 2:** read EFER, set SVME, and write it while `VM_CR.SVMDIS=1`. Native treats SVME as MBZ and faults; Pulzar succeeds and its next RDMSR still reports SVME clear.

**Architecture:** Volume 2 section 3.1.7, printed page 58, says writing an LMA value different from the hardware-determined state raises `#GP`. Section 15.30.1 page 606 says SVMDIS makes SVME MBZ. The manual's MBZ definition and Volume 3 WRMSR exception table (page 513) specify `#GP` when a system-register MBZ bit is set. Thus the source's description of both as silent write suppression is incorrect for the AMD personality.

**Proposed fix:** validate against the guest-visible EFER and VM_CR before constructing the hardware-only SVME-forced value. Reject LMA changes and setting SVME when virtually disabled. Keep the internal mandatory SVME bit separate from guest state so internal implementation requirements never weaken guest legality. Existing `refuse` already preserves RIP and injects `#GP(0)`.

**Non-timing validation:** table-driven legal/illegal EFER writes across long mode, compatibility mode and legacy protected mode; verify exception vector/code/RIP and no partial register changes. Include legal no-op EFER writes and legal LME changes with paging disabled to avoid over-restricting.

<a id="m04"></a>

### M04 — EFER legality is neither feature-sensitive nor complete for current architectures

**Priority:** high on affected CPUs. **Confidence:** confirmed model-validation omission; runtime manifestation depends on hardware.

**Evidence:** [crates/svm/src/msr.rs:203-218](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/msr.rs:203) deliberately allows all `EferFlags` plus MCOMMIT (17), INTWB (18), UAIE (20) and AIBRSE (21) without checking feature support. `write_efer` uses that mask only. [crates/vcpu/src/invalid.rs:347-348](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/invalid.rs:347) repeats the same mask, so the local pre-entry validator cannot detect unsupported feature bits. Conversely bit 24 is rejected as reserved while all CPUID functions including SVM ECX are passed through.

**Trigger and expected behavior:** on a CPU advertising `EferLmsleUnsupported` (CPUID `0x80000008:EBX[20]`), setting EFER.LMSLE must `#GP` but is stored. Unsupported FFXSR, TCE, UAIE, AIBRSE, MCOMMIT or INTWB writes need their model-specific legality checked. Accepted unsupported bits can read back incorrectly or cause hardware VMRUN rejection rather than a guest exception. Newer CPUs advertising `EnhancedTlbi` (`CPUID 0x8000000A:ECX[5]`) permit EFER bit 24; this implementation rejects it despite advertising the feature.

**Architecture:** Volume 2 section 3.1.7 pages 58-59 gives explicit LMSLE rejection and feature requirements; revision 3.45 adds EFER.EnhancedTlbi bit 24. CPUID passthrough is not a maintained guest-feature contract.

**Proposed fix:** derive and cache a guest EFER policy once per supported CPU model from `raw-cpuid`/existing `processor` queries. Distinguish writable feature bits, must-preserve LMA, MBZ fields, and reserved RAZ fields. Keep handler and VMCB validation synchronized. Either implement advertised EnhancedTlbi semantics or suppress the relevant guest capability coherently.

**Non-timing validation:** for each supported hardware profile, compare allowed feature masks with CPUID, attempt one-bit writes under exception recovery, check readback and continued guest execution. Tests must cover unsupported-bit faults and supported-bit success; no timing is needed.

**Additional verification gap:** the source calls all bits 7:1 MBZ, while the current EFER table marks them reserved RAZ. RAZ specifies read behavior and should not be assumed to imply MBZ write faults. Validate exact write behavior against each supported CPU/PPR before documenting this mask as universally correct.

<a id="m05"></a>

### M05 — MTRR writes omit their mandatory implicit TLB invalidation

**Priority:** high architectural correctness defect with a non-timing discriminator. **Confidence:** high.

**Evidence:** [crates/exits/src/mtrr.rs:232-262](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:232) only updates shadow fields. [crates/exits/src/msr.rs:546-557](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:546) immediately advances and resumes after the update. Neither requests a TLB flush. `Vcpu::flush` exists at [crates/vcpu/src/vcpu.rs:468-480](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:468); the entry path normally retains the ASID's TLB entries.

**Architecture:** Volume 2 section 5.5.3, printed page 161, lists updating an MTRR with WRMSR as an implicit invalidation of the entire TLB, including global entries. This is a functional MSR side effect independent of cache-access timing.

**Non-timing trigger:** arrange guest VA X to map frame A and read it; change X's PTE to frame B; write a different legal value to an inactive variable MTRR while keeping that range invalid; then read X without a separate INVLPG. On native hardware the MTRR write completes the required invalidation and X must refer to B. Pulzar can retain the old mapping to A. A spontaneous eviction can hide the failure, so absence of a stale read in one attempt does not prove correctness.

**Proposed fix:** report from MTRR emulation when an operation has architectural TLB effects and call existing `vcpu.flush()` before next entry, including global translations. Do not conflate TLB invalidation with MTRR cacheability/routing emulation; both are required. Faulting writes must leave both state and pending flush effects unchanged.

**Validation:** the remap test above with ordinary and global pages, a handler test that successful applicable writes request the required flush, and negative tests that RDMSR/faulting WRMSR do not inadvertently mutate state.

<a id="m06"></a>

### M06 — Guest MTRR and routing changes do not alter effective memory semantics

**Priority:** high functionality gap; hardware/bus-dependent non-timing observations. **Confidence:** high for missing emulation.

**Evidence:** [crates/exits/src/mtrr.rs:15-22](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/mtrr.rs:15) explicitly states no effect needs emulation. All updates in 232-262 are stored-only. Fixed-range `RdMem/WrMem` and SYSCFG MTRR fields are similarly shadowed (`344-371`, `450-468`, `729-745`). There is no call into partition/NPT from these handlers.

**Architecture:** Volume 2 section 15.25.8, printed pages 574-575, states: "there is no hardware support for guest MTRRs; the VMM can simulate their effect by altering the memory types in the nested page tables." It explicitly describes nested PAT types as intended to simulate guest MTRRs. Host MTRRs apply only to system physical addresses, so the native host register file cannot substitute for a changed guest register file. Section 7.9 assigns actual memory-vs-I/O routing behavior to fixed-range RdMem/WrMem and IORR/TOP_MEM controls.

**Guest-visible consequence:** RDMSR can report UC/WC/WT/WP/WB or new memory/bus routing while accesses retain the previous effective host/NPT behavior. This affects memory ordering, write combining, read speculation, device access transactions and platform RAM-vs-MMIO routing, not only speed. It is not correct to call an arbitrary ordinary-RAM load a deterministic non-timing detector of cache type; that requires an observable device/bus or a carefully specified memory-ordering test.

**Proposed fix:** implement an effective guest-memory-type resolver with architectural default/fixed/variable-range precedence and defined overlap rules. Update or split NPT entries at affected boundaries, map the guest's MTRR policy through supported host PAT encodings, and coordinate required invalidations across vCPUs. Preserve physical-host safety and caching compatibility. Model guest fixed-range routing where supported by the virtual platform; exposing changing routing bits with no effect is not sufficient. Reuse current NPT map/split/coherence infrastructure rather than write a parallel page-table implementation. Keep the guest's obligations for cache-transition synchronization distinct from the hypervisor's obligation to apply the guest's new type.

**Non-timing validation:** pure effective-type/overlap tests; NPT-entry inspection after guest writes; a device fixture whose transaction counts and ordering distinguish posted/combined accesses, or a controlled platform RAM/bus-routing fixture. Also run the independent M05 stale-translation test, which does not need cacheability measurements.

<a id="m07"></a>

### M07 — VM_CR.R_INIT and other virtual controls only remember writes

**Priority:** high for INIT architectural behavior. **Confidence:** high for R_INIT; platform-dependent for DPD/A20.

**Evidence:** [crates/exits/src/msr.rs:222-233](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/msr.rs:222) explicitly stores DPD, R_INIT and DIS_A20M without acting on them. Startup handling ([crates/exits/src/lib.rs:218-233](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:218)) resets/starts the virtual CPU and resets virtual VM_CR instead of consulting its R_INIT bit.

**Trigger:** guest CPL0 sets VM_CR.R_INIT on a target processor, arranges a vector-30 handler, then sends that virtual processor an INIT via the virtual APIC. A firmware-disabled but otherwise native AMD processor redirects the INIT to `#SX` with error code 1; this implementation follows its ordinary reset/startup lifecycle.

**Architecture:** Volume 2 sections 15.21.8 and 15.28 describe R_INIT redirection and vector 30 error code 1. Section 15.30.1 also gives DIS_A20M and DPD their actual meanings. Disabling SVM does not disable these MSRs.

**Proposed fix:** carry virtual VM_CR effects into startup/event handling. When R_INIT is set, deliver the architectural #SX instead of consuming INIT as reset. Connect DIS_A20M with the guest A20 gate if that platform feature is exposed; nested paging has no automatic guest-A20 application (section 15.25.11). Model debug-port disable only if a guest debug port/internal facility exists, and document the actual guest platform contract instead of silently promising effects absent from it.

**Non-timing validation:** two-vCPU INIT delivery tests with R_INIT clear/set, checking event vector, error code and preserved/reset state; A20 alias tests in real mode with gate and disable combinations if implemented. DPD needs supported-platform debug instrumentation.

<a id="m08"></a>

### M08 — STGI and SKINIT fault despite independent advertised availability

**Priority:** high for feature coherence. **Confidence:** high; applies when relevant feature is present.

**Evidence:** [crates/exits/src/lib.rs:334-340](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:334) routes STGI and SKINIT unconditionally to `hidden_svm::refuse`, which always injects `#UD` ([crates/exits/src/hidden_svm.rs:8-16](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/hidden_svm.rs:8)). The CPUID handler does not clear SKINIT in extended features or SVM-lock capabilities ([crates/exits/src/cpuid.rs:143-154](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:143)).

**Architecture:** Volume 2 section 15.4 says SKINIT and STGI can execute with SVME clear when CPUID `0x80000001:ECX[SKINIT]` is set. Section 15.31 also describes availability with the SVM-lock feature. Treating all listed SVM-related opcodes as requiring SVME is therefore incorrect.

**Trigger:** at CPL0 on a CPU advertising the capability, execute STGI under guest-visible SVME=0. Pulzar produces #UD, while native execution is permitted. SKINIT has large DRTM effects and should not be used as a casual probe; its incorrect availability can be established through a disposable architectural fixture.

**Proposed fix:** define one coherent guest CPU personality. If SKINIT/DRTM is unsupported, remove its advertised capability and account for the implications of the chosen SVM-lock personality. If the guest is presented as native firmware-disabled SVM with these capabilities, implement the allowed STGI semantics and the required SKINIT/DRTM platform support. Never execute guest SKINIT against the host as a shortcut. SVM instructions that really require SVME can continue to fault.

**Non-timing validation:** CPUID/VM_CR/EFER/instruction-result matrix for SVME=0 across each supported guest feature profile, with vector/exception precedence recorded. Legal STGI on a supported profile is a simple positive test.

<a id="m09"></a>

### M09 — CPUID ignores HWCR's user-mode disable effect

**Priority:** high on processors implementing CpuidUserDis. **Confidence:** high.

**Evidence:** CPUID always executes the host query and returns results ([crates/exits/src/cpuid.rs:97-161](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:97)), with no guest CPL or HWCR test and no exception path. HWCR is not in the intercepted set, so supported guest writes reach the actual hardware. The feature bit in CPUID `0x80000021:EAX[17]` is passed through.

**Architecture:** Volume 2 section 3.2.10, page 72, defines `HWCR.CpuidUserDis` bit 35: CPUID at CPL>0 outside SMM must #GP(0). Its instruction-intercept table 15-7 says CPUID interception takes priority over any exceptions. Consequently hardware does not supply this guest fault before the CPUID handler; executing the host CPUID at CPL0 cannot reproduce it.

**Trigger:** CPL0 sets supported HWCR.CpuidUserDis; CPL3 executes CPUID under an exception handler. Native faults, Pulzar returns values.

**Proposed fix:** explicitly own/shadow the relevant HWCR bits and reproduce CPUID's privilege check before modifying registers or advancing RIP. Alternatively remove the guest feature and match the unavailable-control behavior. Reuse the existing fault-injection machinery; do not expose a hardware-global HWCR mutation merely to learn the guest policy.

**Non-timing validation:** CPL0 versus CPL3 CPUID with the bit clear/set, asserting GP vector/code/RIP and unchanged result registers on faults; feature-absent hardware-profile tests.

<a id="m10"></a>

### M10 — CPUID's APIC aliases and mode-dependent identifiers disagree

**Priority:** high, inexpensive CPL0-triggered discriminator. **Confidence:** high.

**Evidence:** [crates/exits/src/cpuid.rs:118-124](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:118) derives only standard leaf 1 EDX.APIC from the virtual APIC enable state. Extended leaf `0x80000001` only loses ECX.ExtApicSpace (143-145), so its EDX.APIC remains the physical host's value. The mode-sensitive `0x8000001E:EAX` value is also passed through unchanged.

**Architecture:** Volume 3's CPUID extended-function table identifies `0x80000001:EDX[9]` as the same APIC value as `1:EDX[9]`, whose meaning is "exists and is enabled." Volume 2 section 16.12 says leaf `0x8000001E:EAX` returns full 32-bit x2APIC ID in x2APIC mode, only the 8-bit ID in xAPIC mode, and zero when APIC is disabled. Leaf `0xB:EDX`, in contrast, returns full ID regardless of enable state and should not be changed with the same rule.

**Trigger:** disable the guest virtual APIC using a legal IA32_APIC_BASE transition and query both feature leaves. Standard APIC bit becomes zero; the extended alias remains one because the host APIC is still enabled. On a nonzero-APIC-ID CPU, query leaf 0x8000001E while disabled and observe a nonzero host ID instead of zero. A host/guest xAPIC-vs-x2APIC mode difference can similarly expose the wrong width.

**Proposed fix:** derive every mode-dependent APIC CPUID field from the same virtual APIC state, following each leaf's distinct semantics. Reuse the virtual APIC ID/face/enable accessors. Do not rewrite all topology IDs blindly: some describe immutable physical/topological identity and intentionally do not follow APIC mode.

**Non-timing validation:** enumerate standard/extended APIC feature aliases and ID leaves in disabled, xAPIC and x2APIC states, on BSP and nonzero-ID APs; assert only architecturally mode-sensitive fields change.

<a id="m11"></a>

### M11 — The diagnostic hypercall is an explicit ring-three presence oracle and host-address disclosure

**Priority:** direct unconditional presence disclosure under current configuration. **Confidence:** high. **Precondition:** ordinary 64-bit guest code, no kernel driver needed.

**Evidence:** [crates/hypercall/src/lib.rs:71,79,129-130](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hypercall/src/lib.rs:71) defines the fixed `PULZ` selector, version and command layout. [crates/exits/src/hypercall.rs:63-78](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/hypercall.rs:63) recognizes it, returns a status and advances VMMCALL at any CPL. Even an unsupported-version request returns a recognizable status without needing a usable output buffer. A successful APIC_DUMP contains host AVIC backing/table physical addresses ([crates/exits/src/hypercall.rs:424-438](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/hypercall.rs:424)) and actual table contents (464-484).

**Expected versus actual:** with guest-visible EFER.SVME=0, native VMMCALL raises #UD. This handler deliberately implements a public diagnostic ABI, so any caller knowing its selector can identify Pulzar without measuring anything. The returned HPAs reveal internal placement, beyond the guest's architectural APIC state.

**Proposed mitigation:** make diagnostic exposure an explicit debug/development configuration and disable it in deployments whose requirement is architectural transparency. Merely changing the magic is obscurity, and restricting it to CPL0 only changes the detector's privilege requirement. Keep needed host diagnostics out-of-band. If a guest ABI is retained, treat presence disclosure as an accepted design property and expose only data appropriate for that ABI; do not claim concealment.

**Non-timing validation:** release-profile requests at CPL0 and CPL3 must produce the selected native exception semantics; debug-profile ABI tests should validate statuses and ensure only intended data is returned.

<a id="m12"></a>

### M12 — Unrecognized VMMCALL stops a virtual CPU instead of faulting

**Priority:** high correctness/availability defect and non-timing discriminator. **Confidence:** high.

**Evidence:** [crates/exits/src/lib.rs:330-333](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:330) sends foreign diagnostic calls to portal handling. An AP without a portal returns `Flow::Leave` at 381-386. A BSP's unknown portal marker returns `Flow::Leave` in [crates/exits/src/firmware.rs:86-106](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/firmware.rs:86); duplicate/out-of-order markers also stop processing. No origin check limits this dispatch to the actual boot portal before interpreting marker registers.

**Trigger:** ordinary guest code executes VMMCALL with arbitrary non-ABI RAX/RDX, possibly as part of another virtualization detector. Instead of a catchable #UD at the instruction, the vCPU leaves its run loop. On the BSP a guessed valid portal marker can also enter a stateful firmware notification path.

**Proposed fix:** only accept internal portal notifications from the expected boot stage, processor, execution privilege and validated portal instruction address. All other VMMCALLs should obey guest-visible CPU semantics (currently #UD) without advancing RIP. A malformed guest request must never be confused with a host-internal invariant failure that terminates the virtual CPU. Diagnostic behavior, if enabled, should remain an explicit separate policy.

**Non-timing validation:** arbitrary/foreign commands on BSP and AP after boot; legitimate portal notifications during their valid stage; replayed markers from other RIPs; verify unknown calls trap without state transitions or shutdown.

<a id="m13"></a>

### M13 — SPEC_CTRL is seeded/reset as zero despite automatic hardware virtualization

**Priority:** medium/high where firmware or guest has nonzero SPEC_CTRL. **Confidence:** high conditional on SpecCtrl virtualization support.

**Evidence:** [crates/snapshot/src/lib.rs:50-54](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/snapshot/src/lib.rs:50) groups speculation control with optional switched features it claims are unused and leaves them resident. Capture starts from `SaveArea::zeroed` (105-108); `model_specific` at 260-275 does not capture SPEC_CTRL. [crates/svm/src/save.rs:360](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/save.rs:360) zeroes `spec_ctrl`. [crates/hv-core/src/main.rs:669-673](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:669) copies this firmware snapshot into the VMCB. [crates/vcpu/src/vcpu.rs:748-759](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:748) resets the entire save area on virtual INIT/restart.

**Architecture:** Volume 2 section 15.37.1, printed page 646, says when `CPUID 0x8000000A:EDX[20]` supports SPEC_CTRL virtualization, VMRUN loads guest SPEC_CTRL from VMCB/VMSA, guest writes modify that guest register, and VMEXIT saves it. This is not conditional on setting the optional LBR/IBS virtualization controls. Initial firmware state is therefore not retained merely because the host does not touch the MSR.

**Guest-visible consequence:** a nonzero firmware value can disappear across the loader's transition; a guest-programmed value can disappear across INIT even though INIT normally preserves most MSRs. Beyond readback, the guest's requested protections may not be active as expected. This is a state-continuity issue, not a timing claim about mitigation cost or effectiveness.

**Proposed fix:** feature-gated capture of initial SPEC_CTRL into the guest VMCB field; preserve guest SPEC_CTRL across INIT according to the model's INIT/reset table. Recognize that ongoing direct guest access is already hardware-virtualized on supporting CPUs; do not replace working automatic switching with unnecessary software emulation. On unsupported hardware, separately establish ownership/context handling.

**Non-timing validation:** seed a supported legal nonzero guest SPEC_CTRL value in a disposable firmware/guest fixture and compare readback across first VMRUN, ordinary exits and INIT; separately confirm host control does not change.

<a id="m14"></a>

### M14 — Hidden-SVM and outer-hypervisor discovery policy remains inconsistent/incomplete

**Priority:** medium; several conditional feature-profile mismatches. **Confidence:** high source facts, not all facts are virtualization proofs.

- The prose says SVM is removed ([crates/exits/src/cpuid.rs:73-85](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:73), `msr.rs:45-59`) but ECX.SVM bit 2 is never cleared and leaf `0x8000000A` is passed through. This is not, alone, an architectural defect: native BIOS-disabled SVM legitimately still advertises SVM and its feature leaf. Choose whether the actual intended personality is a CPU without the facility or firmware-disabled SVM, then make comments and behavior match. The concrete EFER/STGI defects above remain defects under the current firmware-disabled profile.
- VM_CR always reports LOCK and SVM_KEY always reads zero, independent of CPUID.SVMLock support (`msr.rs:179-187,383`). Older SVM hardware without the lock facility needs its actual VM_CR/key availability and reserved-field behavior modeled. This is a hardware-profile gap, not a confirmed problem on the current unknown CPU.
- The TSC-ratio **MSR availability** can be queried without any timing experiment: `CPUID 0x8000000A:EDX[TscRateMsr]` is passed through while `msr.rs:286,303` always faults TSC_RATIO. Section 15.30 states those SVM MSRs exist regardless of EFER.SVME. If that feature is advertised on the host, the guest sees a capability/access mismatch. This entry concerns register existence only; timestamp-rate measurements and timing mitigation remain excluded. A fully disabled-SVM personality should retain consistent read/write availability for implemented non-executable controls or coherently hide the feature under a documented guest CPU model.
- Only hypervisor CPUID leaves `0x40000000..0x400000FF` are zeroed ([crates/exits/src/cpuid.rs:66-71,149-154](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:66)). If Pulzar itself runs under another VMM, vendor leaves outside that block (for example relocated secondary interfaces) and paravirtual MSRs can pass through. `msr.rs:493-507` forwards out-of-map MSRs into the outer environment. Native type-1 hardware has no such outer interface, so this is explicitly a nested/test-environment gap, not a guaranteed bare-metal signature. Filter complete known outer interfaces or expose the nesting honestly; never rely on clearing one presence bit alone.

**Validation:** compare full guest CPUID and supported-MSR profiles against the chosen CPU personality across supported bare-metal models and explicitly supported nested test configurations. Absence of a CPUID bit alone cannot prove an instruction/MSR has been safely hidden.

### Correct behavior and limits that should remain in the final assessment

- CPUID uses the low 32 bits of RAX/RCX and zero-extends EAX/EBX/ECX/EDX results ([crates/exits/src/cpuid.rs:98-100,155-159](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:98)), which is correct for 64-bit execution. AMD specifies the upper 32 bits of GPRs are undefined/inaccessible after leaving 64-bit mode (Volume 3 appendix B.1), so forcing those hidden halves to zero in legacy mode is not by itself a proven architectural detector.
- RDMSR splits its 64-bit result into zero-extended EAX and EDX (`msr.rs:571-576`). WRMSR uses low EAX/EDX and low ECX; high RDX bits are discarded naturally by the left shift (`128,578-580`). There is no demonstrated basic 32-bit register-half bug here.
- Generic RDMSR/WRMSR CPL violations precede the MSRPM check (Volume 2 section 15.11). The handler does not need to recheck ordinary CPL0 privilege simply because CPUID needs an extra feature-specific check.
- Rejected emulated MSR operations inject GP(0) without advancing RIP (`msr.rs:565-568`). The fallback instruction-length/RIP helper still needs its separate shared audit; correct fault RIP here does not establish correct success RIP for all prefixes/modes.
- EFER does genuinely alter VMCB EFER and marks control-register state dirty (`msr.rs:441-442`); accepted supported SCE, NXE, LME etc. are not merely disconnected readback shadows. The issues are legality and possible model-specific extra side effects, not a claim that all EFER writes do nothing.
- PAT is correctly virtualized through G_PAT: reads use `guest_pat`, writes use `set_guest_pat`, invalid encodings are rejected, and the NESTED_PAGING clean group is dirtied (`msr.rs:192,466-477`; [crates/vcpu/src/vcpu.rs:499-535](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:499)). Host PAT is not directly changed by guest WRMSR. Guest MTRR omission still prevents the combined guest memory-type model from being complete.
- STAR/LSTAR/CSTAR/SFMASK/SYSENTER and FS/GS/KernelGSBase have the existing VMLOAD/VMSAVE path ([crates/vcpu/src/switch.rs:15-17](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/switch.rs:15), actual switch assembly); they should not be labeled missing merely because the MSR exit handler has no branches for them.
- `XCR0` remains guest-resident and CPUID leaf 0xD is queried under that value; OSXSAVE and OSPKE are explicitly rebuilt from guest CR4 ([crates/exits/src/cpuid.rs:101-107,126-141](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:101)). These are useful correct pieces. Any XSAVE/xstate safety, INIT semantics, host-written registers, or new supervisor-state concerns belong to their separate context-switch audit.
- MSRPM byte/range encoding and read/write bit directions have existing helpers and tests; no new bit-map implementation or new dependency is required for the policy corrections.
- The architectural TLB side effects of other MSRs, notably PAT and EFER on each supported model, need PPR-specific verification. The source explicitly assumes PAT needs no flush and EFER only dirties clean bits. Unlike MTRR, the general APM list defers some WRMSR flush effects to the implementation's PPR, so this audit does not assert a universal additional PAT/EFER flush defect without that evidence.

### Implementation/reuse guidance

The existing workspace already has `raw-cpuid`, `x86_64`, `bitflags`, MSRPM helpers, `probe`, `Pending::raise_exception`, `Vcpu::flush`, guest PAT accessors, and NPT/coherence infrastructure. Proposed fixes should use those. The principal missing abstraction is an explicit, feature-derived guest CPU/MSR contract shared by CPUID, MSR validation, reset/INIT and instruction emulation, not more low-level instruction wrappers. Production changes were not made in this audit.

## CPU context, events and reset audit

Read-only source audit. No production files changed and no guest probe was executed. Findings below distinguish architectural contradictions visible in the code from hardware-dependent coverage gaps. Timing, clock rates, exit latency and elapsed-time tests are excluded. Instruction/event counts and recorded instruction addresses are discussed only as architectural state, not as clocks.

Primary architectural reference: AMD64 Architecture Programmer's Manual, Volume 2, document 24593, revision 3.45 (July 2026). Relevant sections: 8.1.4, 13.1.6, 13.2, 14.1.3/Table 14-1, 15.5–15.7, 15.20, 15.21.10, 15.23, 15.37–15.39 and 16.5.1. Local extracted reference: `C:/Users/qwnd/AppData/Local/Temp/pulzar-audit-amd-vol2-r3.45.txt`; page numbers below are the manual's printed numbers. The older revision 3.38 has a different INIT/CR8 table; use the current revision, which says INIT resets CR8 to zero.

<a id="ce-01"></a>

### CE-01 — Software NMI delivery can disappear after a nested fault during delivery

**Confirmed, high confidence; functional correctness defect; CPUs using the IRET fallback.**

Evidence: [crates/inject/src/lib.rs:334–338](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/inject/src/lib.rs:334) marks the NMI blocked before writing EVENTINJ; `379–391` sets `nmi_blocked = true` for the fallback. On a VMEXIT during its delivery, `131–142` turns EXITINTINFO.NMI back into a pending NMI count, but does not undo that blocking. `367–373` then rejects delivery while `nmi_blocked` is true. No handler has started and consequently no guest IRET exists to release this state.

A guest kernel can arrange for a first NMI delivery to touch an IDT/TSS/stack page not yet populated in the lazy NPT map, or a controlled harness can force such a nested fault. [crates/exits/src/nested.rs:31–35](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/nested.rs:31) repairs an ordinary missing NPT mapping and resumes, but the NMI has become permanently blocked in software. This is loss of an event, independent of timing.

The hardware-vNMI path should not be accused of this specific defect: APM 15.21.10, p558 explicitly says V_NMI_MASK is saved as zero on VMEXIT during virtual NMI delivery. The corresponding software state must reproduce that rule.

**Mitigation:** Keep interrupted NMI delivery as a replay operation with explicit delivery/blocking state, or clear the fallback blocking state when taking back an interrupted NMI, then replay it at the proper priority without consuming another pending request. Distinguish an NMI already owed from a fresh arrival.

**Validation:** Unit/model test `inject -> EXITINTINFO.NMI -> repair NPT -> next entry` on the fallback. Hardware test on a CPU with vNMI disabled/unavailable: make the first delivery fault at each of the IDT, TSS and stack stages; the handler must execute exactly once. Repeat with a second queued NMI to test no loss/duplication.

<a id="ce-02"></a>

### CE-02 — IRET completion is inferred from changed RIP, which is not architectural completion

**Confirmed, high confidence; functional correctness and event-order fingerprint; fallback only.**

Evidence: [crates/inject/src/lib.rs:209–219](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/inject/src/lib.rs:209) removes the IRET intercept and remembers only its RIP. `complete_iret` clears NMI blocking at any subsequent exit whose RIP differs. [crates/exits/src/lib.rs:289](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:289) invokes this before every exit handler. There is no single-step completion mechanism or exit qualification proving IRET completed.

Two opposite failures follow:

* After a successful IRET, already pending NMIs remain blocked until an unrelated exit. The guest can return from an NMI handler, store an observable marker, then execute CPUID; the pending NMI may be injected only after that CPUID instead of at the first permitted boundary after IRET. A host timer can eventually cause an exit, but does not repair the architectural ordering.
* An IRET that faults can enter an exception handler at a different RIP without completing. If that handler causes CPUID or another exit, this heuristic unmasks NMI prematurely. APM 8.1.4 says AMD NMIs stay masked when IRET faults before completion (or before the outgoing TSS update in a task switch). This differs from commonly quoted Intel behavior and must be tested against AMD rules.

It also misclassifies an IRET that successfully returns to the same numeric RIP in a different CS/context.

**Mitigation:** Prefer vNMI where supported. For fallback, use a proven completion protocol (controlled single stepping/intercepts with preservation of guest TF, RF and debug state, and explicit handling of faults/task switches) instead of RIP comparison. Reuse an existing proven architecture implementation where license/dependency constraints permit; a complete local implementation needs an explicit completion state machine.

**Validation:** Two-CPU event-order test with one NMI executing and a second already queued; verify no ordinary guest instruction executes before its next permitted delivery. Separately fault IRET and force an exit from the nested fault handler; verify NMI remains blocked until an architectural unblocking point. Include same-RIP/different-CS returns and 16/32/64-bit IRET forms.

<a id="ce-03"></a>

### CE-03 — An NMI pending while an AP waits for SIPI is thrown away

**Confirmed, high confidence; startup event-order defect.**

Evidence: guest NMI IPI delivery records the event even when the target is waiting ([crates/vlapic/src/delivery/mod.rs:270–277](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/delivery/mod.rs:270)). [crates/vlapic/src/lifecycle/settle.rs:65–71](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/lifecycle/settle.rs:65) explicitly discards the NMI count when SIPI starts the processor. [crates/exits/src/lib.rs:221–223](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:221) then also resets the exit-loop pending state.

APM 16.5.1, p666 states that while in INIT state the target responds only to STARTUP and all other interrupts, including SMI and NMI, are held pending until STARTUP is accepted. An event arriving after INIT has been applied belongs to the processor being started; it is not stale state from the previous incarnation.

**Mitigation:** Reset old event debt at INIT, retain arrivals during the wait-for-SIPI phase, and apply SIPI only to the startup execution state. Use an epoch/order distinction if INIT and new arrivals can race. Do not clear newly latched events a second time on SIPI.

**Validation:** Apply INIT, confirm the target is waiting, send NMI, send SIPI into a prepared real-mode environment with a valid vector-2 handler, and confirm one pending NMI is observed. Exercise repeated INIT and NMI concurrent with INIT to distinguish old from new debt. Ordinary external interrupts during this phase also require the same lifecycle checks.

<a id="ce-04"></a>

### CE-04 — Event-collision logic drops a newly raised exception when the prior event is an interrupt

**Confirmed logic defect; guest reachability depends on faulting vector-delivery memory.**

Evidence: [crates/inject/src/lib.rs:168–186](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/inject/src/lib.rs:168) takes either an interrupted event or a valid pending injection, then invokes `combine_exceptions`. At `505–508`, any pair where either event is not an exception returns the first event, discarding the second. Therefore an interrupted software/external interrupt followed by an emulator-generated #PF is reinjected as the original interrupt, never delivering the fault. The extraction also discards `Interrupted.next_rip`, so retaining a software interrupt through this branch loses the separately recovered return-IP metadata.

A concrete path exists when delivery encounters a page-table walk involving protected host memory: [crates/exits/src/nested.rs:34](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/nested.rs:34), `96–106` and `190–198` synthesize #PF while EXITINTINFO can still describe the original interrupt. The code loops back toward the original failing delivery. The separate architectural problems in that synthetic #PF are covered in the physical-memory chapter; they do not make dropping the new exception correct.

APM 15.7.2–15.7.3 requires combining the interrupted delivery with the exception actually reflected to the guest. An external/software interrupt is not a contributory exception; it does not justify ignoring the new fault.

**Mitigation:** Model interrupted delivery and new exceptions separately. Apply the exception-combination matrix only to genuine exception pairs; deliver the secondary fault for a fault during interrupt delivery, retaining/restarting the original event only where the architecture calls for it. Preserve next-RIP metadata when an interrupted software event is retained.

**Validation:** Model every event-kind × exception-class combination, including external interrupt + #PF, INTn + #PF, NMI + #PF, #GP + #NP, #PF + #GP, #DF + fault. End-to-end tests must examine pushed RIP/error code and absence of replay loops, not only the injected vector.

<a id="ce-05"></a>

### CE-05 — Software interrupt replay uses EVENTINJ even on hosts without NRIPS

**Confirmed conditional defect; older/masked-feature SVM hosts.**

Evidence: [crates/inject/src/lib.rs:153–158](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/inject/src/lib.rs:153) identifies interrupted INTn and INT3/INTO delivery, [crates/exits/src/lib.rs:290–306](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:290) recovers a next address, and [crates/inject/src/lib.rs:489–495](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/inject/src/lib.rs:489) writes it to the next-RIP field before EVENTINJ. There is no NRIPS prerequisite in the run/create path ([crates/vcpu/src/host.rs:109–117](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/host.rs:109), [crates/vcpu/src/vcpu.rs:221–303](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:221)); recovery with a decoder is treated as sufficient.

APM 15.20, p552 explicitly says software interrupts cannot be properly injected without NextRIP support, and the hypervisor must emulate their injection. Writing a field an older CPU does not implement does not supply that support. This is not fixed by more accurate instruction length decoding.

**Mitigation:** Either require NRIPS as an explicit platform prerequisite, or implement architectural software-event delivery for the no-NRIPS case (including 16/32/64-bit gate/stack/DPL/fault behavior). If the latter cannot be supported, reject that host before running a guest rather than allowing incorrect replay.

**Validation:** Mask NRIPS in an SVM test environment; force NPT faults during delivery of INTn, INT3 and INTO and compare saved frames/return addresses with native behavior. Ordinary successful INTn without an exit is not sufficient to test this.

**Related unresolved edge:** APM 15.20 p553 says EVENTINJ does not support injecting an intercepted ICEBP event. The current code has no ICEBP-specific replay path and only treats vectors 3/4 specially. However ICEBP itself is not intercepted, and APM 15.12.2 says trap-type #DB reflected in EXITINTINFO uses the following RIP. Consequently a claim that all ICEBP execution is broken would be incorrect. Force an exit during ICEBP delivery and test the exact frame/DPL/DR6 behavior before declaring a defect.

<a id="ce-06"></a>

### CE-06 — INIT is implemented as a blanket reset, destroying state that INIT preserves

**Confirmed, high confidence; ring-0 multicore probe.**

Evidence: [crates/vcpu/src/vcpu.rs:714–725](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:714) constructs fresh reset save areas for both INIT reset and SIPI; `748–760` replaces all save state and forces `g_pat = PAT_POLICY`. [crates/svm/src/save.rs:393–433](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/save.rs:393) starts from zero and sets CR0 to its RESET constant, rather than preserving the INIT-defined fields. [crates/exits/src/lib.rs:216–234](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:216) uses these paths in normal virtual CPU startup.

APM Table 14-1, pp502–503 distinguishes INIT from RESET:

* CR0.CD/NW must survive INIT; the code unconditionally forces the RESET setting 0x60000010.
* PAT and other ordinary MSRs are not modified by INIT. The code replaces guest PAT with 0x0007040600070406 and zeroes VMCB-carried STAR, LSTAR, CSTAR, SFMASK and SYSENTER state. These reads therefore differ after INIT from the values a native processor retains. EFER is an explicit exception and really is reset by INIT.
* SPEC_CTRL on supporting CPUs is another automatically carried field that is zeroed. M13 covers its independent initial-capture defect.

**Mitigation:** Separate `reset`, `init` and `sipi` transitions. Apply AMD's per-field INIT table to the prior guest state, preserving fields the architecture preserves. SIPI changes only the specified startup state after INIT. Keep all per-VCPU MSR shadows in the same lifecycle contract, and handle underlying live registers too.

**Validation:** On an AP, program distinctive legal PAT/SYSENTER/STAR-family values and CR0 CD/NW settings, issue INIT/SIPI from another CPU, and have a small real-mode/protected-mode trampoline record them before changing them. Compare against a native run on the same CPU family. Do not infer correctness from a normal OS boot, which tends to rewrite these fields immediately.

<a id="ce-07"></a>

### CE-07 — INIT fails to clear the four live debug address registers

**Confirmed, high confidence; ring-0 multicore probe.**

Evidence: [crates/vcpu/src/switch.rs:9–20](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/switch.rs:9) describes and implements the state it moves; DR6/DR7 are VMCB state, but DR0–DR3 remain live in the physical processor. [crates/vcpu/src/vcpu.rs:748–760](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:748) resets saved state and GPRs but never writes DR0–DR3. There are no other workspace writes to those registers during guest INIT.

APM Table 14-1 p503 requires DR0–DR3 to become zero on INIT. A kernel can set recognizable debug addresses on an AP, reset it with INIT/SIPI, and read the retained nonzero values before enabling breakpoints. No timing or host-address guessing is required.

**Mitigation:** Include live unswapped debug registers in the INIT transition using existing x86_64 debug-register facilities. Clear them only at the architectural lifecycle boundary; ordinary world switches need not overwrite them when one guest stays pinned to one core and host DR7 disables breakpoints.

**Validation:** Seed each DR0–DR3 differently before INIT and verify zero after startup. Also verify DR6/DR7 reset values and that x87/SSE/XCR0/PKRU remain unchanged, since INIT preserves those.

<a id="ce-08"></a>

### CE-08 — LBR/branch stack state is shared with hypervisor execution

**Confirmed missing isolation, high confidence on CPUs implementing the requested recording facility; recorded host addresses are hardware-test dependent.**

Evidence: [crates/snapshot/src/lib.rs:50–54](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/snapshot/src/lib.rs:50) intentionally leaves branch recording state in hardware. [crates/vcpu/src/switch.rs:173–287](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/switch.rs:173) does not save/disable/restore it. [crates/svm/src/control.rs:235](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/control.rs:235) initializes virtualization control to zero, and [crates/vcpu/src/vcpu.rs:271–303](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:271) never enables LBR virtualization. The default MSRPM is zero except enumerated intercepted registers ([crates/vcpu/src/vcpu.rs:246–249](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:246), `86–95`), which do not include DEBUGCTL or the branch record MSRs. Additional installed MSR intercept sets are APIC and MTRR sets ([crates/hv-core/src/main.rs:645–651](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:645)).

APM 13.1.6 p410 describes LBR updates on branches/interrupts; APM 15.23–15.23.1 pp560–561 explicitly requires saving guest records on exit and restoring them before reentry, or enabling hardware LBR virtualization. The code does neither. A privileged guest can enable recording, cause an exit, then read recorder state before another guest branch overwrites it. A host interrupt can also leave a LastInt* record. Modern branch stacks and freeze controls provide larger observation windows. These are address records, not timings.

**Mitigation:** On supporting hardware initialize and enable LBR virtualization, including DebugExtnCtl, LBR stack and select fields where present. Otherwise implement a correctly ordered save/disable/restore scheme covering the exact model's recorder state, or withdraw unsupported recording facilities consistently with CPUID/MSR behavior. Merely hiding the SVM CPUID bit does not hide recorder state.

**Validation:** Configure LBR, make a known guest branch, trigger CPUID/MSR/NPF exits, and read records with a straight-line sequence immediately afterward. Check every recorded address against known guest executable ranges; test host interrupts and BTF/TF behavior. Use model-specific PPRs for newer BRS facilities and do not assume all AMD models implement identical registers.

<a id="ce-09"></a>

### CE-09 — IBS and PMU remain active across host execution

**Confirmed missing isolation; externally observed data depends on the physical PMU/IBS model.**

Evidence: same switch and MSRPM facts as CE-08; [crates/snapshot/src/lib.rs:50–54](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/snapshot/src/lib.rs:50) explicitly leaves sampling/counters live; no code sets `VirtualizationControl.instruction_based_sampling` or `.performance_counters` ([crates/svm/src/control.rs:490–502](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/control.rs:490)).

For IBS, guest-programmed sampling can record an instruction or data address while exit-handling code runs. Inspect only sample IPs, address-valid flags and recorded addresses; elapsed time and sample latencies are out of scope. For PMU, a non-cycle event such as retired instructions includes host work when the guest requested all privilege/context events. APM 13.2/Table13-4 p416 also defines Host/Guest-only filters whose outcomes depend on actual SVM mode despite the hidden SVM feature. These are architectural event-count/filter discrepancies, not latency measurements, though the final report can omit counts entirely if interpreting the timing exclusion broadly.

**Mitigation:** Use hardware IBS/PMC virtualization where available with complete state initialization and interrupt delivery prerequisites. APM 15.38 pp647–648 and 15.39 pp648–649 require AVIC or vNMI for virtualized overflow/sample delivery; simply setting the control bits is insufficient. Stop/freeze host recording as required by those sections. Without hardware support, switch control/counter/sample state in the earliest safe entry/exit path and validate event attribution, or consistently stop exposing the feature.

**Residual limitation:** Hardware IBS virtualization returns zero physical address/valid fields for IbsFetchPhysAd/IbsDcPhysAd (APM 15.38 p648). This prevents host physical-address leakage but does not by itself reproduce bare-metal IBS behavior. Any transparency goal must account for the changed observation or explicitly restrict the exposed capability. Newer IBS Buffering fields are not in the current SaveArea, so enabling all host-advertised IBS features without inventorying them would be incomplete.

**Validation:** Sample a fixed known guest code/data region through repeated exits and verify all sample addresses belong to that region and no host samples survive. Separately test deterministic non-cycle PMU event/filter behavior, overflow status and delivery. Tests must use CPU-model-supported event definitions.

<a id="ce-10"></a>

### CE-10 — Inherited supervisor shadow-stack state is not captured

**Conditional boot-state gap, medium confidence; needs CET-enabled firmware validation.**

Evidence: [crates/snapshot/src/lib.rs:50–54](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/snapshot/src/lib.rs:50) treats shadow-stack registers as fields that are inert with optional virtualization controls disabled, but leaves them zero. [crates/hv-core/src/main.rs:669–673](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:669) copies that save area while retaining firmware CR4, then changes RIP/RSP for the portal. [crates/svm/src/save.rs:174–179](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/svm/src/save.rs:174) contains S_CET, SSP and ISST_ADDR but capture never fills them.

APM's VMCB clean group 12 contains these fields (15.15), and VMRUN validation/canonicalization includes S_CET/SSP/ISST_ADDR (15.5.1); they are not gated by the LBR/IBS/PMC control bits. If the platform enters with supervisor CET state enabled/nonzero, the blanket zero assumption needs a defined policy. Merely copying SSP would also be insufficient if the portal's altered stack/call sequence does not keep the shadow stack consistent.

**Mitigation:** Establish an explicit supported entry invariant: capture all hardware-loaded state and transition both ordinary and shadow stacks correctly, or detect and reject an unsupported inherited CET configuration before mutating firmware execution. Inventory advertised CET features against actual NPT and event-delivery support.

**Validation:** Boot from a controlled CET-enabled firmware environment and verify the portal's calls/returns, RDMSR values and shadow-stack enforcement before and after first entry. Ordinary CET-enabled OS execution after the guest programs its own state is not evidence that the initial firmware handoff was preserved.

### Handled correctly or not established as defects

* Fourteen software GPRs are saved/restored in [crates/vcpu/src/switch.rs:188–240](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/switch.rs:188); RAX and RSP are deliberately VMCB-owned. No missing ordinary GPR save was found.
* FS, GS, LDTR, TR, KernelGsBase and STAR/LSTAR/CSTAR/SFMASK/SYSENTER are explicitly VMLOAD/VMSAVE-managed ([crates/vcpu/src/switch.rs:210–217](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/switch.rs:210), `242–247`). Their steady-state passthrough MSR writes should affect guest execution and survive exits; they are not merely fake readback shadows. The host snapshot is separate from VM_HSAVE_PA ([crates/vcpu/src/host.rs:133–148](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/host.rs:133)).
* Hardware CR0/CR3/CR4/EFER/segment state switches are the right mechanism for native nonintercepted 16/32/64-bit code. Mode-specific defects in the software instruction/memory emulator are covered in the instruction chapter; they do not make all 32-bit guest execution incorrect.
* Leaving x87/SSE/AVX/XCR0 state resident is a deliberate strategy for a pinned one-vCPU-per-core, general-register-only host. The world switch's lack of XSAVE alone is not a bug. The explicit XMM helpers use legacy MOVDQU ([crates/emulate/src/xmm.rs:154–189](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/xmm.rs:154)), which preserves upper vector lanes for supported legacy operations. The instruction chapter covers operand/emulation limitations.
* Resident x87/SSE/XCR0/PKRU state remaining intact through INIT is correct according to Table14-1; do not propose clearing it as part of CE-07.
* The Rust UEFI target is asserted in comments to use soft-float. The C build only sets freestanding/no-red-zone flags ([crates/uacpi-sys/build.rs:88–123](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/uacpi-sys/build.rs:88)), so that assertion is not automatically a whole-binary guarantee. Current uACPI usage appears confined to pre-guest initialization and its interrupt installation is refused. No post-entry C vector clobber was established. Validation should disassemble the final image and confirm any vector instructions reachable at runtime are only the deliberate helpers.
* `Pending::harvest` is called before handling exits; ordinary interrupted exception/interrupt replay and valid-event retention exist. Contributory/contributory and page-fault/non-benign combinations synthesize #DF, and a fault during #DF sets shutdown ([crates/inject/src/lib.rs:505–519](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/inject/src/lib.rs:505)). The missing kind-collision cases are CE-04, not absence of any double-fault logic.
* Physical interrupts/NMIs are intercepted, GIF remains clear across the last preparation and world switch, host VMLOAD completes before STGI, and virtualized interrupt masking prevents guest IF from suppressing host maskable interrupts ([crates/vcpu/src/vcpu.rs:375–405](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:375), [crates/vcpu/src/switch.rs:210–253](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/switch.rs:210), `inject.rs:671–685`). These are important foundations already present.
* RIP advancement, TF/RF/DR6, debug data breakpoints, MOV-SS/STI shadow retirement and HLT completion are covered in I1 and I2. There is no common retirement helper in the paths inspected here; HLT's separate helper is [crates/exits/src/lib.rs:758–764](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:758).
* The generic unhandled-exit branch stops execution ([crates/exits/src/lib.rs:361–364](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:361)). Lack of a shutdown intercept is not by itself a clean virtualization fingerprint: native triple faults also shut down/reset. Treat lifecycle behavior separately from arbitrary claims that every unhandled exit is guest reachable.

## APIC and interrupt-routing audit

Scope: guest-observable architectural state and event delivery, excluding elapsed-time, rate, and timing probes. This is static source analysis, not a claim that hardware probes were executed. References to the architecture below are AMD64 Architecture Programmer's Manual Volume 2, publication 24593, revision 3.45 (July 2026), especially chapter 16. Some older APIC facilities remain in the generic APM but can vary with processor generation; those findings explicitly require a matching bare-metal model check before being called an invariant of a specific CPU.

### Confirmed implementation defects and explicit deviations

<a id="a1"></a>

#### A1. Physical NMI in the host takes the fatal exception branch

- Evidence: [crates/hv-core/src/main.rs:889-903](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:889) first tests `interrupt.vector().is_exception()` and calls `halt()`, then tries to forward `Vector::NON_MASKABLE` to `vlapic::raise_nmi()`. [crates/descriptors/src/vector.rs:95-96](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/descriptors/src/vector.rs:95) defines an exception as any vector below 32, including vector 2. No separate NMI registration was found. [crates/vlapic/src/hardware/sources.rs:73](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/sources.rs:73) also explicitly says no handler claims NMI.
- Expected/actual: a guest-owned physical NMI arriving during the host window should be retained for the guest. It instead stops the core. A physical NMI while the guest is running can use the SVM NMI interception path; that does not protect the host window.
- Probe/precondition: a physical NMI-capable source (for example a permitted LVT performance source in NMI mode) with the event arriving during host execution. Observe continuation versus a stopped machine; no timing measurement is needed. This is a lab-only destructive conformance test, not something executed by this audit.
- Mitigation: handle the NMI case before the generic exception case, or install a dedicated `descriptors` NMI handler that records the pending guest event. Keep the host-NMI path nonallocating and lock-free. Audit early bring-up behavior separately from runtime forwarding.
- Verification: classification test establishes vector 2 takes the NMI path; injected host-IDT NMI preserves pending state and returns; actual source-generated NMIs survive forced VMEXIT traffic. High confidence, high impact.

<a id="a2"></a>

#### A2. TPR's low four bits disappear at every software-mode exit

- Evidence: [crates/exits/src/lib.rs:273-276](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:273) calls `observe_task_priority()` for every exit. [crates/vlapic/src/machine/exits.rs:120-129](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/machine/exits.rs:120) selects the VMCB path when AVIC was not active; [crates/vlapic/src/registers/task_priority.rs:63-65](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/task_priority.rs:63) replaces the whole TPR byte with `Priority::of_class(class)`, zeroing its subclass. By contrast, guest APIC writes preserve all eight bits at [crates/vlapic/src/registers/task_priority.rs:28-30](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/task_priority.rs:28).
- Expected/actual: TPR bits 3:0 are R/W APIC state (APM 16.6.4). A guest that writes TPR=0x35 and performs no CR8 write should read back 0x35; the next intercepted read first overwrites it with 0x30. APR/PPR readback can also change. The hardware-backed path uses the complete backing-page byte and has different behavior.
- Probe: on the software path, write any nonzero TPR subclass using MMIO, then read it back; repeat after CPUID and RDMSR exits. No waiting is required.
- Mitigation: retain the software APIC subclass across ordinary VMCB class synchronization. If MOV CR8 has special low-nibble semantics on the implemented AMD model, intercept and implement that operation explicitly; merely noticing a changed class cannot detect a same-value CR8 write. Reuse the existing TPR model and control-register interception machinery.
- Verification: 256-value APIC TPR read/write round trips across unrelated exits; CR8/APIC alias tests; AVIC on/off handover preserves the complete byte. High confidence.

<a id="a3"></a>

#### A3. APIC_BASE relocation is accepted but ignored

- Evidence: [crates/vlapic/src/registers/base/transition.rs:252-265](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/base/transition.rs:252) validates the requested address but constructs the new value with `ApicBase::DEFAULT_PAGE`. The code documents the deviation at lines 233-243. [crates/vlapic/src/face/mmio.rs:122-128](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/face/mmio.rs:122) registers only the default page. [crates/vlapic/src/registers/base/mod.rs:57-92](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/base/mod.rs:57) similarly normalizes inherited state.
- Expected/actual: APM 16.3.1 defines the APIC base address field as writable. A legal new base should read back and the register aperture should follow it. Pulzar reads back 0xFEE00000 regardless of the written base.
- Probe: privileged guest preserves flags, writes a legal aligned UC address in APIC_BASE, then reads the MSR. Readback alone detects the deviation; a full test verifies both old/new apertures.
- Mitigation: virtualize per-vCPU APIC-base relocation in the existing NPT/emulation registry, update AVIC BAR state where relevant, and invalidate translations coherently before exposing the new value. A single shared NPT requires accounting for different bases on different CPUs and overlapping aliases. A static single-page trap cannot supply this feature.
- Verification: same-mode relocations; disabled/reenabled relocations; multiple CPUs with distinct bases; xAPIC/x2APIC transitions; legal address-width boundary and reserved-bit checks. High confidence.

<a id="a4"></a>

#### A4. Legal LVT vectors are rejected because the host owns the same vector namespace

- Evidence: [crates/vlapic/src/hardware/sources.rs:296-305,436-437](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/sources.rs:296) refuses `vector.is_exception()` and `descriptors::is_claimed(vector)`, then programs a masked physical LVT entry (`241-248`). [crates/apic/src/lib.rs:158-159](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/apic/src/lib.rs:158) independently rejects vectors below 32. APM 16.4 explicitly permits fixed LVT vectors 16 through 255. The virtual LVT stores the requested unmasked value ([crates/vlapic/src/registers/lvt/table.rs:83-92](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/lvt/table.rs:83)); readback normally reports it, with a special mask reflection only for Performance (`57-69`). Host vectors include 0xFE/0xFF ([crates/apic/src/lib.rs:136-139](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/apic/src/lib.rs:136)) and dynamically claimed 0xF0..0xFD ([crates/ipi/src/lib.rs:85-90,315](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/ipi/src/lib.rs:85)).
- Expected/actual: fixed LVT interrupts on 0x10..0x1F and on otherwise legal host-owned vector numbers should still reach the guest. Pulzar silently masks their physical source. The error LVT is software-generated and follows a different vector policy, making cross-source behavior another observable inconsistency.
- Probe: program a controllable non-timer LVT source with a legal refused vector, trigger one known event, and compare LVT readback, IRR and guest handler state. Use a source/event handshake rather than elapsed time. Model tests can directly compare guest requested state to the chosen physical programming.
- Mitigation: decouple guest and physical vectors. Reserve safe host arrival vectors for each physical source, retain the guest vector in the existing Vlapic entry, and translate on arrival. Do not simply unmask vectors 16..31 on the host's existing exception gates.
- Verification: every architecturally legal vector, all implemented LVT sources, source-mode readback, delivery, and EOI translation; no physical host-vector collision. High confidence.

<a id="a5"></a>

#### A5. Passed-through interrupt controllers can inject into host exception gates

- Evidence: I/O controllers and device MSI programming are passed through (explicitly described in [crates/vlapic/src/hardware/mirror.rs:4-8,156-175](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/mirror.rs:4)). Host IDT gate shape is selected solely by vector ([crates/descriptors/src/idt.rs:258-279](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/descriptors/src/idt.rs:258)); [crates/hv-core/src/main.rs:889-893](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:889) halts for unclaimed vectors below 32. Vector 0x12 is a fail-stop machine-check gate; vectors such as 0x11 use an exception handler signature expecting an error code although an external interrupt does not push one ([crates/descriptors/src/vector.rs:11-18,35-48,107-109](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/descriptors/src/vector.rs:11)). The LVT refusal in A4 does not validate a guest-programmed IOAPIC/MSI.
- Expected/actual: an APIC-legal device vector 0x10..0x1F should invoke the guest's interrupt gate with external-interrupt stack semantics. It can instead halt the host or be interpreted with the wrong host stack shape. PIC vector remapping below 32 has the same namespace hazard.
- Probe: isolated lab or an architectural simulator with a device interrupt explicitly programmed on 0x10, not an exception-producing instruction. The predicted result follows directly from the static host-IDT path; no destructive run was made.
- Mitigation: interpose IOAPIC redirection and MSI/MSI-X/interrupt-remapping programming and translate guest vectors to protected host vectors, or arrange real hardware interrupt remapping/direct guest injection that never enters the host's exception slots. Blocking those vectors without an architectural guest model is itself observable.
- Verification: external delivery to exception-numbered guest vectors has no error code; host descriptors and guest descriptors are never confused. High confidence, potentially fatal.

<a id="a6"></a>

#### A6. Guest LVT error interrupts in NMI mode are stored but never delivered

- Evidence: the AMD error LVT is explicitly modeled as having an MT field ([crates/vlapic/src/registers/lvt/mod.rs:135-175](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/lvt/mod.rs:135)); `Entry::allows` allows NMI for every non-timer entry. [crates/vlapic/src/delivery/error.rs:122-143](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/delivery/error.rs:122), however, returns `Raised::Delivery` for every mode except Fixed. `deliver()` logs and returns (`80-95`).
- Expected/actual: the general AMD LVT format permits NMI delivery for this error entry (APM 16.4, especially the error entry figure). ESR can record an error without the NMI the guest configured.
- Probe: configure Error LVT unmasked in NMI mode and provoke a defined APIC error, such as an unimplemented xAPIC register access. ESR is set but the NMI counter does not advance. Fixed delivery of the same error is a useful control.
- Mitigation: dispatch the Error LVT through its actual delivery type; reuse `raise_nmi()`/doorbell handling for NMI, retain fixed-vector handling, and integrate SMI with A7 rather than pretending all non-fixed modes are invalid.
- Verification: masked/unmasked, Fixed/NMI, legal/illegal fixed vectors, ESR write/read protocol and no recursive error delivery. High confidence.

<a id="a7"></a>

#### A7. Architecturally valid SMI delivery is intentionally discarded

- Evidence: [crates/vlapic/src/delivery/mod.rs:189-197](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/delivery/mod.rs:189) logs and discards ICR SMI. [crates/vlapic/src/registers/lvt/mod.rs:169-175](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/lvt/mod.rs:169) refuses SMI for every LVT entry; [crates/vlapic/src/hardware/sources.rs:296-324](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/sources.rs:296) masks it. The requested bits are nevertheless retained. APM 16.4 and 16.5 describe SMI delivery.
- Expected/actual: a privileged guest with an SMM-capable platform contract can request system-management entry; Pulzar records a request but never performs it. It is not enough to pass the request to the host's physical SMM handler, since the saved context and memory ownership differ.
- Probe/precondition: requires an SMM-aware test guest with a known SMI handler/observable status channel. A guest without control of or visibility into SMM cannot infer this reliably from the missing handler alone.
- Mitigation: implement virtual SMM/SMI delivery and save-state/SMRAM semantics, or define a platform profile without usable guest SMM and make firmware/platform exposure consistent. This is a larger architectural feature, not a register readback patch. High confidence about the drop; guest detectability depends on platform SMM visibility.

<a id="a8"></a>

#### A8. A legal x2APIC-to-xAPIC round trip breaks logical device routing

- Evidence: [crates/vlapic/src/hardware/mirror.rs:177-205](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/mirror.rs:177) only promotes the physical LAPIC to x2APIC. Virtual x2APIC → Disabled → xAPIC is accepted ([crates/vlapic/src/registers/base/transition.rs:335-341](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/base/transition.rs:335)). `mirror_logical_destination()` cannot write xAPIC logical routing while the real controller is still x2APIC and only warns ([crates/vlapic/src/hardware/mirror.rs:121-153](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/mirror.rs:121)). The source documents the resulting wrong or missing device delivery at lines 16-31.
- Expected/actual: after returning to xAPIC and writing LDR/DFR, logically routed device IRQs should match the new guest identity. They match the real x2APIC-derived identity instead. This can also exist at initial startup if firmware/host is x2APIC while the guest is seeded into xAPIC.
- Probe: do the legal mode sequence, set an xAPIC logical destination, program a controllable IOAPIC/device interrupt to that destination, trigger once and inspect target CPU event state. A virtual ICR delivery can work while the otherwise identical device route fails.
- Mitigation: provide a safe `apic` mode transition that saves/restores host source state across the required physical disable/re-enable, or virtualize device destinations through interrupt remapping rather than tying their format to the physical LAPIC mode. Reuse per-operation mode lookup in `LocalApic` rather than inventing another raw APIC interface.
- Verification: mode round trips on every CPU, mixed guest modes, flat and cluster destinations, physical-routing control. High confidence.

<a id="a9"></a>

#### A9. High-priority level IRQs are reported as edges and acknowledged before guest EOI

- Evidence: [crates/vlapic/src/lifecycle/arrival.rs:243-244](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/lifecycle/arrival.rs:243) withholds a level IRQ only below `ipi::FIRST`'s priority class (0xF). The other path calls `vlapic.accept(vector, Trigger::Edge)` and immediately issues physical EOI (`255-257`). The AVIC path does the same ([crates/vlapic/src/delivery/avic.rs:550-567](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/delivery/avic.rs:550)).
- Expected/actual: valid level-triggered device vectors 0xF0..0xFF should retain level TMR state and the source's remote-IRR/EOI relationship. The guest sees TMR=0, and physical IOAPIC remote-IRR can clear/reassert before guest EOI. This affects event ordering and may produce duplicate requests; it is not merely a timing deviation.
- Probe: configure a controllable level device on a high vector, enter its guest handler without EOI, and inspect TMR and IOAPIC remote-IRR/source status. Compare an otherwise identical lower vector.
- Mitigation: separate host service priority from guest priority using vector translation, and preserve level acknowledgement ownership for all guest vectors. Keeping host work above all possible guest priorities is impossible when both use the same 8-bit physical namespace.
- Verification: all priority classes; persistent asserted line; no early remote EOI, no spurious duplicate IRR after the device is quieted, correct level TMR in software and AVIC paths. High confidence.

<a id="a10"></a>

#### A10. Pending physical IRQs can be absent from the guest IRR

- Evidence: a delivered level IRQ is left in real ISR until guest EOI ([crates/vlapic/src/lifecycle/arrival.rs:293-307](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/lifecycle/arrival.rs:293)). Another lower/equal-priority physical IRQ can therefore remain in real IRR without a host handler invocation. The virtual request bank is populated only at host delivery ([crates/vlapic/src/lifecycle/arrival.rs:62-104](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/lifecycle/arrival.rs:62)) and [crates/vlapic/src/registers/interrupts.rs:23-24](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/interrupts.rs:23) returns only that virtual bank; AVIC reads its backing-page copy. No runtime merge of the real LAPIC IRR is present. The real APIC's IRR is captured only for initial seeding/bring-up.
- Expected/actual: an accepted lower-priority interrupt should be visible as pending even while higher-priority ISR blocks CPU delivery. Pulzar's guest IRR remains clear until real PPR allows the host to receive it. This is a stable state discrepancy while the guest intentionally withholds the higher EOI.
- Probe: hold a level IRQ A in the guest handler, generate lower-priority IRQ B, and compare B's IOAPIC remote-IRR (accepted message) with guest LAPIC IRR. Then EOI A; B becomes visible only afterwards. A device handshake makes the check independent of a timing threshold.
- Mitigation: redesign physical IRQ ownership so accepted requests are observable independently of host PPR; vector remapping and source masking/EOI management are the robust route. Simply OR-ing real IRR into the virtual readback risks duplicate/misclassified arrivals and needs a coherent acceptance-transfer protocol.
- Verification: same and lower priority, different vectors, edge and level sources, guest IF clear, guest TPR raised, AVIC and software paths. High confidence from the forwarding design; hardware probe still required.

<a id="a11"></a>

#### A11. Reset/disable/refusal can permanently strand a physical priority class

- Evidence: on controllers lacking both usable AMD specific-EOI and interrupt-enable registers, the `Deferred` ledger is used (`crates/vlapic/src/lifecycle/ledger/mod.rs`). [crates/vlapic/src/lifecycle/ledger/deferred.rs:200-229](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/lifecycle/ledger/deferred.rs:200) turns owed IRQs into abandoned entries without physical EOI. `pay()` only processes released entries (`281-298`). The source explicitly describes the permanent real-ISR and priority-class blockage (`78-107`). [crates/vlapic/src/lifecycle/settle.rs:115-120](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/lifecycle/settle.rs:115) invokes this at INIT; global APIC disable calls it at [crates/vlapic/src/registers/base/transition.rs:154-160](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/base/transition.rs:154).
- Expected/actual: guest INIT or disable/re-enable should not permanently prevent lower-priority device delivery after the guest reinstalls its controller state. On the deferred backend an abandoned real ISR entry can block its whole priority class and lower priorities. Software disable can sometimes recover when the preserved guest ISR later issues an EOI; INIT/global disable clear the guest state that would have caused it.
- Probe: on the deferred backend, hold a level IRQ and perform a defined controller reset/disable cycle, reinitialize, then generate another IRQ at or below that class. The device can show it pending while no guest IRQ is delivered.
- Mitigation: implement source masking/interrupt-controller interposition so physical EOI can be retired safely after guest lifecycle changes, followed by re-evaluation/reinjection when the source is eligible. The existing immediate ledger shows useful SEOI/IER machinery where supported; it is not available on every machine.
- Verification: reset, INIT, hardware/software disable, refused arrival, still-asserted versus quiet source, both ledger backends. High confidence; backend-dependent.

<a id="a12"></a>

#### A12. ExtINT is incorrectly filtered through the normal local-APIC request path

- Evidence: arrivals with no real ISR bit are recognized as external ([crates/vlapic/src/lifecycle/arrival.rs:153-156,192-194](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/lifecycle/arrival.rs:153)) but then sent through `Vlapic::accept()`, which requires APIC global and software enable and a vector ≥16 ([crates/vlapic/src/registers/interrupts.rs:78-88](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/interrupts.rs:78)). Nomination uses the ordinary TPR/PPR comparison (`144-150,416-435`). `external` only suppresses setting guest ISR at commit (`254-260`).
- Expected/actual: ExtINT uses the CPU's external-interrupt path and does not undergo fixed-interrupt local-APIC PPR arbitration (APM 16.6.3 and 16.6.4 explicitly limit the TPR suppression to fixed delivery). A valid PIC/ExtINT vector can be held behind unrelated guest TPR/ISR or rejected. The global-disabled legacy INTR case additionally depends on the platform routing, and should be tested separately; APM 16.3.1 does say software-disabled APIC stops new ExtINT reception, so software-disabled rejection alone is not the defect.
- Probe: enabled LAPIC, LINT0 in ExtINT mode, guest IF=1, TPR above the PIC vector, then trigger one PIC IRQ. Expected CPU delivery bypasses TPR; Pulzar's nomination suppresses it. PIC acknowledgement/source state confirms the event independently of a delay measurement.
- Mitigation: keep a separate external CPU-interrupt pending path, with IF/interrupt-shadow masking and correct acknowledgement lifecycle, bypassing virtual LAPIC PPR/IRR/ISR. Reuse `inject`'s event machinery and the existing recognition of ISR-less arrivals.
- Verification: IF and interrupt shadow, TPR/PPR, PIC vectors and EOI behavior, coexistence of ExtINT and fixed delivery on the same vector, APIC global-disabled legacy mode where the platform supports it. High confidence on priority filtering; routing-dependent cases explicitly conditional.

<a id="a13"></a>

#### A13. Host-vector sharing can lose or misattribute device events

- Evidence: [crates/ipi/src/lib.rs:426-436](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/ipi/src/lib.rs:426) consumes an arrival whenever a host mailbox is pending and does not retain a separately coalesced guest IRQ of the same vector. If no mailbox is pending it correctly returns Passed. [crates/apic/src/lib.rs:1354-1368](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/apic/src/lib.rs:1354) similarly consumes vector 0xFE when real ESR is nonzero; comments at 1348-1353 acknowledge the coincidence. The 0xFF handler distinguishes ordinary accepted IRQs with ISR, but has a documented coincidence ambiguity (`1312-1315`). Passed-through IOAPIC/MSI programming can select these vectors even though LVT programming refuses them.
- Expected/actual: each guest-owned device request should retain its ownership. Physical coalescing with host traffic can make it disappear or become an extra guest request. This is an interleaving/correctness issue, not a clock measurement and not a claim that every use of 0xFE/0xFF is discarded.
- Mitigation: the same interrupt-vector/destination remapping boundary needed by A4/A5/A9. A mailbox/ESR heuristic cannot recover an origin bit not supplied by hardware.
- Verification: deterministic controller/device simulation that combines a host request and guest device request on one physical vector; assert each owner receives its event exactly as the hardware's coalescing semantics allow. High confidence about the ambiguity; reproduction depends on a coincident event.

### AMD-APM contract discrepancies that need exact-model baseline validation

The following are clear mismatches between the generic AMD chapter implemented by this crate and the source. Some facilities are legacy/model-specific on modern processors. The fix should be derived from the actual AMD PPR/APM and a bare-metal trace for the advertised CPU, rather than assuming Intel xAPIC rules or treating an undocumented result as a universal detector.

<a id="a14"></a>

#### A14. Lowest-priority selection ignores AMD APR and focus rules

[crates/vlapic/src/delivery/arbitration.rs:73-79](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/delivery/arbitration.rs:73) selects candidates by `vector % count`; it never reads APR, pending/service focus, or APIC ID tie-break. Its comments claim neither vendor specifies the choice. APM 16.6.2 pp669-670 instead specifies lowest APR, focus-CPU preference when enabled, and highest APIC ID on a priority tie. The implementation already computes AMD APR at [crates/vlapic/src/priority.rs:191-203](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/priority.rs:191) but never uses it here. A quiescent two-CPU guest can set clearly different TPRs, force a synchronization exit on each, send a logical lowest-priority IPI, and inspect which IRR gained the vector. Pick a vector whose hash chooses the higher-APR CPU; no timing measurement or fairness threshold is necessary. Repair needs authoritative remote TPR/APR state: the existing local software TPR copy is stale while another guest runs, as the source itself explains. Intercept CR8 in software mode or arrange a synchronization/authoritative shared state mechanism; use backing-page priority while AVIC owns it. Add focus and tie-break tests once confirmed for the actual CPU model.

<a id="a15"></a>

#### A15. SVR focus-checking bit 9 is always cleared and faults through x2APIC

[crates/vlapic/src/registers/spurious.rs:99](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/spurious.rs:99) defines `SPURIOUS_WRITABLE=0x1FF`; `set_spurious()` masks with it at 35-38 and [crates/vlapic/src/face/msr.rs:480](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/face/msr.rs:480) treats everything else as reserved. APM 16.4.7/Figure16-17 pp664-665 lists FCC[9] as R/W; 16.6.2 explains its effect. A write/read round trip of SVR[9], with other flags preserved, detects the static mismatch on models implementing it. Restore the bit and its delivery effect together if implemented; do not merely preserve a nonfunctional readback bit. The manual contains an apparent wording typo saying clearing FCC also disables checking, while 16.6.2 gives the meaningful 0=enabled/1=disabled behavior; use the actual model definition/baseline.

<a id="a16"></a>

#### A16. AMD's x2APIC APR MSR is classified as absent

[crates/vlapic/src/face/table.rs:389-393](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/face/table.rs:389) classifies both APR and Remote Read as absent in x2APIC. [crates/vlapic/src/face/msr.rs:513-523](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/face/msr.rs:513) converts this to #GP. APM Table16-6 p681 lists MSR0x809 (APR) as read-only, while explicitly eliminating Remote Read and DFR. Probe RDMSR0x809 after legal x2APIC entry. If the target implements the AMD table, serve the existing AMD `arbitration_priority()` value instead of #GP, including AVIC synchronization so it reflects hardware-owned IRR/ISR/TPR. Keep writes faulting. Validate the exact processor before assuming a generic modern x2APIC behaves identically.

<a id="a17"></a>

#### A17. xAPIC Remote Read and ICR ExtINT commands are treated as reserved

[crates/vlapic/src/registers/icr/decode.rs:206-215](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/icr/decode.rs:206) has no decoding for MT=011 (Remote Read) or MT=111 (ExtINT), so [crates/vlapic/src/delivery/mod.rs:75-92](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/delivery/mod.rs:75) silently drops them. [crates/vlapic/src/face/dispatch.rs:96](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/face/dispatch.rs:96) returns zero for the Remote Read register; ICR masks omit its status field ([crates/vlapic/src/registers/icr/command.rs:31-36](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/icr/command.rs:31)). APM 16.5 pp666-667 describes both xAPIC command types and a completed remote read returning the target register plus RRS=10. A remote read of a nonzero target APIC ID or TPR is a non-timing probe (use a bare-metal-defined legal request and completion protocol). Where implemented, complete it through the existing target-resolution and register-dispatch code, retaining separate RRS/result state. ExtINT requires the CPU external-interrupt path from A12 and platform acknowledgement semantics. They are correctly absent in x2APIC per APM 16.12; absence in x2APIC is not the issue.

<a id="a18"></a>

#### A18. The trigger-mode bit of a fixed IPI is always ignored

[crates/vlapic/src/registers/icr/decode.rs:153-158](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/icr/decode.rs:153) returns Edge for every IPI except INIT-deassert, which is separately discarded. The module comments assert no modern controller delivers level IPIs. APM Table16-4 p667 nevertheless lists Fixed/Level/Assert as valid, and 16.6.3 gives TMR state per interrupt. Send a legal fixed level-assert IPI and inspect the receiving TMR while it is pending/in service; compare against a same-model native run. If level state is retained by the target processor, decode and propagate it instead of hardcoding Edge, taking care that IPIs do not invent physical device EOI debts. If a target explicitly treats this bit as ignored, document that model-specific behavior and do not call it a detector there.

<a id="a19"></a>

#### A19. A fixed IPI with no accepting target does not latch send-accept error

[crates/vlapic/src/delivery/mod.rs:145-151](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/delivery/mod.rs:145) simply iterates resolved fixed targets and ignores every result; an empty target set produces no error. The lowest-priority path does call `refused_by_all()` and records SEND_ACCEPT (`322-324`). APM 16.4.6 describes ESR[2] as a message not accepted by any other APIC. On a model that latches this condition, clear ESR, send to a known unpopulated physical APIC ID, then snapshot/read ESR; Pulzar leaves the bit clear. Aggregate fixed-delivery acceptance and feed the existing error latch when the actual AMD model calls for it; verify disabled-target and no-target cases separately rather than assuming every failure has identical hardware ESR behavior.

<a id="a20"></a>

#### A20. xAPIC ID mutability and legacy extended-ID behavior are flattened

[crates/vlapic/src/face/table.rs:382-385](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/face/table.rs:382) treats ID as read-only in every mode; [crates/vlapic/src/registers/identity.rs:59-60](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/registers/identity.rs:59) always takes the low eight bits of the real ID. APM 16.3.3 expressly says xAPIC ID writability is model dependent, and 16.3.6 describes 4-bit versus 8-bit ID under extended-ID enable on legacy implementations. These are not unconditional bugs on modern immutable-ID AMD processors. If Pulzar is to support an advertised model with writable ID or legacy extended-ID mode, compare write/read and routing behavior and implement the corresponding identity and CPUID/device-routing consistency, or narrow the supported CPU profiles.

### Cross-feature consistency and tests still needed

- Extended APIC features are deliberately hidden: CPUID.80000001:ECX[3] is cleared ([crates/exits/src/cpuid.rs:143-145](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/cpuid.rs:143)), APIC version high capability bits are stripped ([crates/vlapic/src/hardware/model.rs:149-150](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/hardware/model.rs:149)), and extended registers are absent (`face/table.rs`). This is internally intentional, but instruction-based sampling and machine-check thresholding depend on extended LVT sources; [crates/apic/src/extended.rs:27-30](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/apic/src/extended.rs:27) says those sources are left untouched and not modeled. If their CPUID/MSR capabilities remain exposed, check the cross-feature contradiction and lost/rerouted interrupt effects with the MSR audit. The capability bit's absence alone does not prove a defect on every model; the contradictory dependent capability does.
- Physical LAPIC/host interrupt-controller state is inferred, not atomically synchronized with the guest's virtual state. Trace source acceptance, guest IRR/ISR/TMR, source remote-IRR, and EOI ownership across AVIC activation/demotion and lifecycle transitions. A unit test that mirrors the current vector hash or mask constants cannot establish architectural correctness.
- Test legal register accesses separately from reserved/undefined widths. xAPIC naturally aligned DWORD accesses are the specified interface; deterministic behavior for byte/word/vector accesses or reserved bits is generally not enough to call an architectural violation. The software MMIO layer's zero/all-ones responses for such undefined accesses need model-baseline qualification.
- Do not report writable xAPIC ID, absence of Intel EOI-broadcast-suppression, Intel error-LVT rules, Intel fixed APR conventions, timer-rate clamping, or raw elapsed-time differences as confirmed universal AMD defects. The source is SVM/AMD-oriented and these need the actual supported CPU/platform contract.
- Existing positives: xAPIC/x2APIC access faces and invalid base-mode transitions are checked; x2APIC read-only/write-only/high-half/reserved-bit checks exist; ESR snapshotting exists; software-disabled state holds virtual IRR/ISR and masks LVT entries; guest EOI normally retires highest virtual ISR and the debt machinery follows its ownership; physical foreign host-IPI vectors with no pending mailbox are passed through. These do not erase the specific counterexamples above.

No production changes or cargo commands were performed by this audit. The pending-NMI loss at SIPI ([crates/vlapic/src/lifecycle/settle.rs:65-71](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vlapic/src/lifecycle/settle.rs:65)) is covered separately by the CPU/event-state audit and is not duplicated here.

## Device and identity audit: non-timing observations

Static audit of the NVMe, Ethernet, spoof, and PCI paths. No production code was changed and no Cargo commands or live hardware probes were run. Findings below distinguish architectural mismatches from identity-coverage failures. A mismatch strongly identifies an interposition layer; it does not, by itself, prove that the layer is a hypervisor rather than another privileged component. Native PCI identities are not evidence of virtualization on bare metal. The QEMU fixture is already a virtual machine independently of Pulzar.

### Device behavior, identity coverage and conditional risks

<a id="dev-01"></a>

#### DEV-01: Current MAC register writes do not read back

- **Evidence:** [crates/drivers/ethernet/src/intel.rs:164-186](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/intel.rs:164) overlays the immutable `Filters.mac` on every RAL0/RAH0 read, while every write returns `Commit::Hardware`. [crates/drivers/ethernet/src/realtek.rs:250-286](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/realtek.rs:250) does the same for MAC0..MAC5. Their state contains only a boot-time replacement ([crates/drivers/ethernet/src/intel.rs:147-150](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/intel.rs:147), [crates/drivers/ethernet/src/realtek.rs:229-235](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/realtek.rs:229)).
- **Probe/precondition:** On an adopted controller, stop receive activity as its specification requires, unlock configuration where needed, program a valid alternate locally administered unicast address, and read the documented address registers back. Use ordinary supported dword accesses. Compare with another programmable receive-address slot where the device has one.
- **Actual/expected:** The physical device receives the new address, but the guest always reads Pulzar's boot-time replacement. Native programmable registers return the newly programmed value. This is a strong, timer-free fingerprint and can break ordinary MAC-change workflows. The mismatch is also an effect-emulation failure: receive filtering can use a value different from the value the guest reads.
- **Reset variant:** A device reset reloads the real factory address into hardware; Pulzar keeps reporting the replacement. Until a guest explicitly programs the replacement, the receive filter and reported address disagree. A packet addressed to the reported address can fail filtering while a packet addressed to the original succeeds; no latency measurement is involved.
- **Confidence/severity:** High / high. Realtek reachability currently depends on DEV-12; Intel is directly reachable in the fixture.
- **Mitigation:** Model permanent and current addresses separately. Seed a virtual permanent address, expose it through every factory-address path, and mirror accepted current-address writes in the virtual register state. Make reset semantics match the device and synchronize the physical receive filter with the virtual current address before reception resumes. Preserve RAH valid and other non-address bits. A fixed immutable MAC overlay is not a faithful register model.
- **Tests:** Write/read/restore each address byte and dword, use two different valid addresses, toggle valid bits, reset and read again, and test actual frame acceptance against the advertised address. Cover Intel and each explicitly supported Realtek revision.

<a id="dev-02"></a>

#### DEV-02: NVMe publishes completion before identity rewriting

- **Evidence:** [crates/drivers/nvme/src/controller.rs:276-277](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:276) rings hardware before waiting. [crates/drivers/nvme/src/controller.rs:361-392](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:361) reads an already DMA-published CQE, checks its phase, and only then modifies the response. [crates/drivers/nvme/src/lib.rs:68-77](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/lib.rs:68) explicitly acknowledges the visibility window. The response buffer and CQ remain the guest's actual DMA buffers; no completion staging exists.
- **Probe/precondition:** One vCPU submits Identify while another polls the admin CQ, or receives the completion interrupt and reads the completed response. The observer checks CQ phase before reading, as an ordinary driver does. Save two copies of a response after its completion is visible.
- **Actual/expected:** The first valid completed response can contain the real identity and the later copy the replacement, with the same completed command and buffer. A native Identify response is not supposed to mutate after completion until software or a later DMA operation reuses that buffer. The replacement itself is a multi-byte copy, so a mixed identity can also be observed.
- **Confidence/severity:** High / high. This is an ordering/atomic-visibility bug, not a timing detector: the observable is inconsistent completed data, not elapsed cycles.
- **Mitigation:** Own the publication boundary. Shadow admin queues and use private DMA buffers for identity-bearing commands, rewrite the private response, copy the final data into the guest buffer, then publish the CQE with correct DMA/release ordering and inject the interrupt. Ownership must include CID/buffer lifetime, guest CQ-head consumption, and cancellation on reset/abort: a guest can currently acknowledge the visible CQE and reuse its buffer before the later patch, so stale rewriting can modify a new owner of that memory. Merely holding back an interrupt does **not** close polling access to CQEs or access by another device; it also does not prevent the guest from observing the original response in guest RAM. Merely pausing the submitting vCPU is the existing insufficient solution.
- **Tests:** Route completions to another vCPU; poll and interrupt separately; instrument a controller test model to pause immediately after CQ publication; assert that every response observed after the valid phase is the final stable identity. Include overlapping controller completions and reused buffers after acknowledgement.

<a id="dev-03"></a>

#### DEV-03: Alternate Identify forms expose contradictory namespace identities

- **Evidence:** [crates/drivers/nvme/src/command.rs:115-121](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/command.rs:115) only recognizes CNS 0x00 and 0x01 and passes all others through. [crates/drivers/nvme/src/identify.rs:104-114](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/identify.rs:104) changes the NGUID and EUI64 of CNS 0x00. The comment that descriptor responses contain nothing replaced is incorrect.
- **Probe/precondition:** On a controller supporting Namespace Identification Descriptor List (CNS 0x03), query both CNS 0x00 and CNS 0x03 for the same namespace with a populated NGUID/EUI64. Also compare CNS 0x11, Identify Namespace for an allocated namespace, where supported.
- **Actual/expected:** CNS 0x00 carries replacements, while descriptors (and CNS 0x11 where it returns the same standard namespace structure) carry original identifiers. These are two representations of the same namespace and should agree. UUID descriptors remain native as well.
- **Confidence/severity:** High / high on controllers providing matching identifiers in those forms. If the controller only supplies UUID or zero NGUID/EUI64, that particular comparison has no contradictory field, but the unmodified UUID remains an identity-coverage gap.
- **Mitigation:** Centralize an identity object per controller/namespace and serialize it into every supported representation. Cover CNS 0x03, CNS 0x11 and command-set-specific Identify forms only where their defined content carries an identity. Do not blindly patch fixed offsets in unrelated forms. Preserve descriptor types, lengths and terminators.
- **Tests:** Cross-query every advertised Identify form; confirm equality of the same identifier in each supported representation; test zero/absent NGUID/EUI64, UUID-only namespaces, multiple namespaces, controller resets and namespace lifecycle operations.
- **Additional coverage:** [crates/drivers/nvme/src/identify.rs:6-11](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/identify.rs:6) deliberately changes only serial, NGUID and EUI64. Subsystem NQN is unchanged, including NQNs derived from a native serial. Identity-bearing logs such as Persistent Event Log and vendor-specific identity queries all pass because `command.rs:112-113` ignores other opcodes. Treat log-specific comparisons as conditional on the device exposing those records; SMART alone is not asserted to contain a serial. PCI DSN/VPD are covered separately below.

<a id="dev-04"></a>

#### DEV-04: The 17th Identify in one legal batch leaks the original

- **Evidence:** [crates/drivers/nvme/src/controller.rs:51](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:51) sets `PENDING=16`. `gathered` scans and records every command before ringing (`282-307`), and `Admin::hold` leaves new commands unwatched when all 16 slots are occupied (`571-578`). `submitted` then rings the whole guest batch (`276`).
- **Probe/precondition:** Configure supported admin queue depths large enough for at least 17 outstanding commands, submit 17 valid Identify commands with distinct CIDs and buffers in one doorbell update, then collect all successful responses. Queue depth 32 gives space without a full-ring ambiguity.
- **Actual/expected:** At most the first 16 responses are rewritten; later responses carry the native identity. Identical successful queries to one unchanged device return different serials/namespace identifiers depending on batching. This is independent of the spin timeout and does not require measuring or forcing a delay.
- **Confidence/severity:** High / high.
- **Mitigation:** Allocate tracking according to the advertised/admin queue capacity during initialization, or use controlled shadow submission/backpressure so no identity command reaches hardware without tracked response storage. Returning native data as an overflow policy defeats both consistency and privacy. An arbitrary larger fixed limit merely moves the probe threshold.
- **Tests:** Batches of 1, 16, 17, and the maximum legal outstanding count; non-Identify entries interleaved; queue wrap and out-of-order completions; no mixture of identities.

<a id="dev-05"></a>

#### DEV-05: PRP splitting ignores the configured NVMe memory page size

- **Evidence:** [crates/drivers/nvme/src/regs.rs:31-38](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/regs.rs:31) only extracts CC.EN; [crates/drivers/nvme/src/regs.rs:101](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/regs.rs:101) fixes PAGE at 4096. [crates/drivers/nvme/src/identify.rs:238-253](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/identify.rs:238) splits the response at that fixed boundary, without CC.MPS. [crates/drivers/nvme/src/controller.rs:183](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:183) records only EN.
- **Probe/precondition:** A controller whose CAP.MPS range permits 8 KiB pages; set CC.MPS=1 and use correctly 8 KiB-aligned queue bases. Place an Identify response at an 8 KiB page base plus 0xff0. The 4096-byte response ends at +0x1ff0 and fits entirely in that actual 8 KiB page, so PRP2 is unused.
- **Actual/expected:** Hardware writes the response contiguously through PRP1. Pulzar thinks the response crosses a 4 KiB page, reads/writes part of the serial and all later namespace IDs through PRP2 instead. It can leak the real identity, assemble a mixed serial and corrupt unrelated guest memory at the unused second pointer if that address is reachable through NPT and the host access window. This is a valid native transfer geometry, not an invalid PRP attack. When PRP2 is zero, attempted writes target low physical memory rather than the real response tail; an absent NPT mapping can instead return `Undescribed` and prevent the write. Corruption is conditional, not the inevitable result of every unused PRP2.
- **Confidence/severity:** High / high, conditional on advertised MPS support.
- **Mitigation:** Track the accepted CC.MPS setting and use the negotiated page size for PRP interpretation and queue alignment. Validate against CAP.MPSMIN/MAX. Only interpret PRP2 when the transfer actually reaches it. Use a typed DMA-buffer traversal routine shared by every identity representation.
- **Tests:** Every supported MPS; page-aligned buffers; fields before, across and after a true page boundary; a 4 KiB boundary strictly inside a larger page; unused PRP2; verify sentinels outside the actual transfer are untouched.

<a id="dev-06"></a>

#### DEV-06: Ordinary controller disable/re-enable loses queue configuration in the shadow

- **Evidence:** [crates/drivers/nvme/src/controller.rs:501-505](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:501) calls `reset` on EN 1->0. `reset:658-664` clears AQA, ASQ, ACQ and queue state. Hardware controller reset preserves the AQA/ASQ/ACQ configuration registers; a host can reuse their values after the disable. [crates/drivers/nvme/src/controller.rs:268-273](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:268) then passes commands unwatched when no queue is tracked.
- **Probe/precondition:** On a disposable NVMe controller, save queue parameters, disable with CC.EN=0, wait for the architecturally specified disabled state, initialize the queue memory appropriately, and enable again using the retained AQA/ASQ/ACQ values without rewriting those registers. Submit Identify.
- **Actual/expected:** Hardware can process the queue, but Pulzar forgot its bases/depths and passes the response unchanged. A before/after serial comparison exposes the change. Waiting for RDY as required by the device is protocol correctness, not a timing measurement.
- **Confidence/severity:** High / high. The current QEMU NVMe reference implementation also preserves AQA/ASQ/ACQ in `nvme_ctrl_reset`, independently corroborating the register behavior.
- **Mitigation:** Separate persistent register shadow state from transient queue positions, phases and outstanding commands. A controller reset should reset the latter and reconstruct queues from retained configuration on enable. Implement subsystem reset and function reset separately according to their distinct reset domains.
- **Additional reset defect:** [crates/drivers/nvme/src/controller.rs:658-667](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:658) clears the straggler set and completion state before calling `abandoned()`. That helper at 624-640 then repopulates stragglers from outstanding old-generation commands, with position zero because completion state is already absent. A fresh post-reset Identify reusing one of those CIDs at the first CQ position can be discarded as a straggler by 378-385 and 606-616, even if queue registers were fully rewritten. Reset must cancel old-generation tracking rather than carry its CID filter into the new queue.
- **Tests:** Disable/enable with no queue-register rewrites, partial register rewrites, above-4-GiB queue bases and controller versus subsystem versus PCI function reset. Reset with outstanding commands, fully reprogram the queues, reuse an old CID at the first completion position, and verify the fresh Identify is processed normally.

<a id="dev-07"></a>

#### DEV-07: Every NSSR write resets the shadow, including defined no-ops

- **Evidence:** [crates/drivers/nvme/src/controller.rs:185-190](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:185) unconditionally clears admin state for any write at NSSR, without comparing its value or testing CAP.NSSRS. Native NSSR only requests reset for the specified 0x4e564d65 magic; other values have no effect. QEMU's `NVME_REG_NSSR` case explicitly implements and documents the no-op requirement.
- **Probe/precondition:** On an adopted controller advertising `CAP.NSSRS=1`, read a successful Identify, perform a documented full-dword write of zero to NSSR, and repeat Identify using the same live queues. When NSSRS is zero, the register range is reserved; the architecture does not promise this is a valid no-op probe on every unsupported physical controller. QEMU's observed implementation ignores nonmagic writes, so that separate implementation comparison remains possible.
- **Actual/expected:** Hardware ignores the zero, but Pulzar destroys tracking and returns native identity for later commands. No controller reset or malformed access is needed.
- **Confidence/severity:** High / high for an NSSRS-capable controller; a deterministic state-based probe with that capability precondition. See the Microsoft [NVME_CONTROLLER_REGISTERS](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_controller_registers) and [NVME_NVM_SUBSYSTEM_RESET](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_nvm_subsystem_reset) register definitions for the reserved-range and reset-value distinction.
- **Mitigation:** Apply shadow transitions only when the width/value/capability constitute a real accepted reset. Keep no-op writes as no-ops. Model subsystem-wide effects for all associated controllers if NSSR is actually supported and executed.
- **Tests:** Zero and other nonmagic values leave identity and queue state unchanged; magic with and without advertised NSSRS; all affected controllers in a subsystem.

<a id="dev-08"></a>

#### DEV-08: CQ-head doorbells do not keep the completion observer synchronized

- **Evidence:** [crates/drivers/nvme/src/controller.rs:225-227](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:225) forwards every nonzero doorbell offset, including the admin CQ head, without updating the observer. `answered:333-338` stops polling immediately if no Identify is pending. `harvested:375-376` stops at the first unexpected phase.
- **Probe/precondition:** Legal asynchronous non-Identify admin traffic whose ASQ is deeper than its ACQ. Example controlled test: ASQ depth 8, ACQ depth 4, submit six non-Identify commands in one batch; let the handler's one opportunistic harvest occur before completions. Consume all six completions using CQ-head doorbells, then submit Identify. No ASQ doorbell is needed while draining the six-command batch.
- **Actual/expected:** The observer can remain at position 0/phase 1 while the real CQ has advanced to position 2/phase 0. The new Identify completes at position 2 with phase 0, but Pulzar repeatedly stops at position 0's phase 0 instead of reaching it and eventually abandons rewriting. A native controller still completed a valid Identify; its identity should not depend on prior unrelated admin batches. The existence of the path is clear; which real device scheduling naturally hits it needs a controlled integration test.
- **Confidence/severity:** High static control-flow confidence; medium real-device reproducibility / high identity impact.
- **Mitigation:** Track guest CQ consumption and controller production robustly, or own the CQ through shadow queues. The observation cursor must not be overtaken by an unobserved lap. Polling once at each SQ doorbell is not sufficient. Do not assume admin drivers serialize one command at a time.
- **Tests:** Unequal SQ/CQ depths, batches larger than the CQ, deferred completions, CQ consumption on another CPU, wrapped and out-of-order completions, followed by Identify. Verify each CQE is processed exactly once.

<a id="dev-09"></a>

#### DEV-09: Completion acquisition lacks a DMA publication protocol

- **Evidence:** [crates/drivers/nvme/src/controller.rs:361-375](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:361) copies all 16 bytes before testing the phase. [crates/memory/src/physical.rs:70-80](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/physical.rs:70) calls `DirectMap::read`; [crates/paging/src/direct.rs:199-208](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/paging/src/direct.rs:199) uses ordinary `ptr::copy_nonoverlapping`, without a volatile/READ_ONCE status acquisition or DMA acquire barrier. Only after that copy are CID and status interpreted together.
- **Actual/expected:** A hardware DMA producer may publish CQ content followed by its validity/phase word. A consumer must first establish that the status/phase is valid and only then consume dependent fields with the appropriate ordering. An unconstrained bulk copy can combine an old CID or other entry content with a newly observed phase; compiler behavior and DMA write granularity matter. The Rust mutex coordinates guest handler threads, not the controller's DMA producer. This is a correctness risk underlying inconsistent rewriting, not a demonstrated deterministic detector on all x86 builds.
- **Confidence/severity:** High that required sequencing is absent; medium that a given generated build/controller manifests a torn CQE / medium-high.
- **Mitigation:** Add a dedicated DMA accessor with volatile/atomic-width status reads, correct compiler/hardware acquire ordering for the platform, then read stable CQ contents and data. Use corresponding release ordering when publishing a shadow completion. Keep this low-level contract distinct from generic guest-memory copying.
- **Tests:** Controller model publishing fields separately with status last; stress CQ reuse; inspect optimized generated reads; ensure old/new CIDs cannot be mixed. This should be tested by controlled publication order, not wall-clock benchmarks.

<a id="dev-10"></a>

#### DEV-10: NVMe DMA addresses are interpreted as GPA RAM addresses

- **Evidence:** [crates/drivers/nvme/src/controller.rs:286-294](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:286) reads ASQ entries by treating the programmed base as guest physical; `356-363` does the same for ACQ. `command.rs:126-128` interprets PRP values as `PhysAddr`, and [crates/drivers/nvme/src/identify.rs:153-160,181-188](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/identify.rs:153) uses the generic guest Physical view. That view performs an NPT translation, not an IOMMU translation. [crates/paging/src/direct.rs:11-17,193-208](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/paging/src/direct.rs:11) explicitly supports RAM only and cannot safely map device apertures.
- **Probe/precondition:** A guest enables the real IOMMU with nonidentity IOVA mappings for its NVMe queue/data buffers. Hardware receives the intended DMA mappings while the same numerical IOVA is unrelated or unmapped in the GPA map. Independently, a controller supporting the relevant CMB/PMR usage can place supported queues or data buffers in controller memory rather than ordinary RAM.
- **Actual/expected:** Hardware can complete correctly while Pulzar reads unrelated RAM, fails to find/patch the response, or reaches an address not safely covered by its RAM-only direct map. CMB/PMR addresses inside a numerical RAM span can be holes in the actual direct map, so an unchecked raw access can host-fault instead of returning a clean `MemoryError`. Exact CMB queue/data combinations must follow the device's advertised support.
- **Confidence/severity:** High code-level assumption / high, conditional on guest IOMMU configuration or supported controller memory use. A complete IOMMU audit must determine whether Pulzar currently prevents such guest configuration elsewhere.
- **Mitigation:** Treat command pointers as device DMA addresses. Use the device's effective DMA translation context, map controller-memory buffers with appropriate MMIO attributes, and validate range membership before raw access. Shadow DMA into owned buffers is also the natural boundary for DEV-02. NPT alone does not describe DMA address translation.
- **Tests:** Identity and nonidentity IOVA maps, separate IOVA for SQ/CQ/data, remaps and invalidation, supported CMB/PMR layouts and out-of-RAM BAR addresses. Assert clean error handling and no writes outside the actual DMA destination.

<a id="dev-11"></a>

#### DEV-11: PCI relocation, alternative access mechanisms and new functions bypass static traps

- **Evidence:** [crates/drivers/nvme/src/lib.rs:62-66](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/lib.rs:62) explicitly omits BAR relocation handling. Controller addresses/mappings are frozen in [crates/drivers/nvme/src/controller.rs:132-138,149-161](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:132). Ethernet region addresses are similarly frozen ([crates/drivers/ethernet/src/intel.rs:100-104](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/intel.rs:100), [crates/drivers/ethernet/src/realtek.rs:107-138](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/realtek.rs:107)). [crates/pci/src/lib.rs:7-8,44-49](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/pci/src/lib.rs:7) surveys once and does not track later functions; [crates/drivers/ethernet/src/lib.rs:134-145](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/lib.rs:134) and [crates/drivers/nvme/src/lib.rs:147-152](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/lib.rs:147) only adopt that snapshot. PCI aperture descriptions exist ([crates/pci/src/lib.rs:148-155](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/pci/src/lib.rs:148)) but these drivers do not install config-space observers. [crates/vcpu/src/vcpu.rs:275-276](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:275) initializes intercepts to MSR protection and VMRUN, not IOIO protection; no port interception implementation was found by the driver-path search.
- **Probe/precondition:** A privileged guest uses the documented PCI disable-decode/program-BAR/re-enable sequence to relocate a controller to a free, valid aperture, respecting bridge windows and alignment. Compare identity before and after at the new location. Similar gaps occur for functions created through supported SR-IOV or hotplug after the survey. PCI function reset and power-state transitions can also invalidate the captured state.
- **Actual/expected:** Native hardware decodes at the new BAR; Pulzar's trap remains at the old address, so the same device returns its original identity. Hot-added/new VFs remain unadopted. Access to the stale trap can forward to stale physical MMIO instead of the current device.
- **Confidence/severity:** High / high for a cooperative hardware/fixture that supports the relocation. This is not a claim that ordinary OSes commonly relocate the boot controller; a detection probe is allowed to perform legal reconfiguration.
- **Mitigation:** Interpose both ECAM and legacy CF8/CFC accesses; track BAR and bridge window changes, memory/IO decode enables, function resets and power state. Update traps and host mappings transactionally with global TLB synchronization. Track new functions or explicitly constrain supported topology. Reuse the existing PCI inventory/capability parsing, but it is currently a snapshot rather than a runtime state model.
- **Tests:** Relocation below/above 4 GiB, 64-bit BAR programming in both dword orders, bridge window changes, decode disable/enable, FLR and SR-IOV enable/disable on applicable hardware. Restore test devices after each sequence.

<a id="dev-12"></a>

#### DEV-12: Realtek adoption chooses BAR0, which is the IO BAR on the fixture

- **Evidence:** [crates/drivers/ethernet/src/realtek.rs:91-99](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/realtek.rs:91) asks only BAR0 for a memory base and sizes BAR0. [crates/pci/src/bar.rs:84-88](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/pci/src/bar.rs:84) returns `None` for a port BAR. The fixture launches `rtl8139` ([crates/xtask/src/vm.rs:239-243](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/xtask/src/vm.rs:239)). QEMU's RTL8139 implementation registers BAR0 as IO and BAR1 as MMIO. Realtek's Linux r8169 driver deliberately finds the first memory BAR rather than assuming slot 0.
- **Actual/expected:** The default RTL8139 is rejected as `Unaddressed` before any MAC or EEPROM overlay is installed. The fixture therefore cannot exercise the implemented Realtek spoof path as claimed. Conventional real controllers with this BAR layout are likewise left native.
- **Confidence/severity:** High / high coverage failure, not by itself an architectural virtualization fingerprint. A native Realtek MAC does not prove virtualization; it defeats the stated identity replacement and leaves the fixture's `52:54:00` QEMU prefix visible.
- **Mitigation:** Match supported device IDs/revisions and select the documented memory BAR for that model, checking the actual BAR type and range. Use the existing `Function::bars` types. Interpose the IO BAR too where it aliases the same identity registers (DEV-13), otherwise selecting MMIO alone still leaves a bypass.
- **Tests:** The actual QEMU RTL8139 PCI BAR inventory must result in a registered region at BAR1. Test representative RTL8168/8169 memory BAR layouts and an unsupported revision; verify the guest's real MMIO and IO paths.

<a id="dev-13"></a>

#### DEV-13: Factory identities remain readable through alternate hardware paths

- **Evidence:** [crates/drivers/ethernet/src/intel.rs:23-32](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/intel.rs:23) and [crates/drivers/ethernet/src/lib.rs:61-74](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/lib.rs:61) explicitly leave Intel NVM and Realtek port IO native. Only the Intel filter page at BAR0+0x5000 is trapped ([crates/drivers/ethernet/src/intel.rs:48-53,100-104](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/intel.rs:48)). PCI DSN is parsed and kept but not rewritten ([crates/pci/src/capability.rs:115-118](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/pci/src/capability.rs:115), [crates/pci/src/extended.rs:552-554](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/pci/src/extended.rs:552), [crates/pci/src/scan.rs:264-267](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/pci/src/scan.rs:264)). There is no VPD/DSN interposition in these drivers.
- **Probe/precondition:** Intel EEPROM/NVM read through its documented control interface versus the reported permanent MAC; for Realtek after DEV-12 is fixed, use the valid IO BAR and compare with the MMIO MAC/EEPROM path. Read DSN and VPD where advertised, or model-specific flash/mailbox identity paths.
- **Actual/expected:** Two factory-identity paths can report different addresses; alternatively the original identity remains exposed in an unmodified path. Comparing a current MAC with a factory MAC can legitimately differ on native hardware after a MAC change, so that comparison alone must not be called definitive; compare factory/permanent semantics, reset state, and DEV-01 write/read behavior.
- **Confidence/severity:** High / high identity gap; strength as a virtualization fingerprint depends on the semantics of the paired fields.
- **Mitigation:** Enumerate all supported identity interfaces for each exact controller and derive every factory representation from one canonical identity. Interpose IO when supported and implement the relevant NVM read formats/checksums. Leave unrelated read-only hardware IDs intact unless identity concealment explicitly requires changing them; native vendor/device IDs are not a Pulzar leak on bare metal.
- **Tests:** Factory MAC via MMIO reset registers, EEPROM APIs, flash/mailbox where supported and driver permanent-address query; port/MMIO equivalence; DSN/VPD consistency only where the device documents a relationship.

<a id="dev-14"></a>

#### DEV-14: Vendor-only Ethernet matching applies one register layout to many unrelated devices

- **Evidence:** [crates/drivers/ethernet/src/lib.rs:137-145](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/lib.rs:137) selects Intel versus Realtek by PCI class and vendor only. Intel always assumes RAL0/RAH0 at BAR0+0x5400 ([crates/drivers/ethernet/src/intel.rs:48-53,114-139](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/intel.rs:48)) and overlays there. Realtek always assumes the 256-byte classic layout and 93C46-style control byte ([crates/drivers/ethernet/src/realtek.rs:51-65](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/realtek.rs:51)).
- **Actual/expected:** The supported vendor includes devices that obtain/program MACs via other mechanisms. For example Intel i40e uses an admin-queue MAC-address-read operation (Linux `i40e_aq_mac_address_read` / `i40e_get_mac_addr`), not this universal identity overlay. An unsupported controller can remain native while arbitrary unrelated register bytes at the assumed offset are replaced if it is adopted. This is a hardware-compatibility defect and potential strong register-semantics fingerprint on affected models.
- **Confidence/severity:** High matching omission / high impact conditional on device model. Do not claim all ixgbe layouts are wrong: checked ixgbe RAL0 is also 0x5400, so vendor-wide failure must be illustrated by an actually different family such as i40e or a VF using mailbox identity.
- **Mitigation:** Explicit PCI device/revision/family support table and per-family capability/layout model. Only adopt when the necessary identity and write/reset semantics are implemented. Add mailbox/admin-queue protocols for additional families as separate deliberate support, rather than interpreting every Intel Ethernet function as e1000-style.
- **Tests:** Supported device IDs, older Intel devices, i40e/ice where considered, Intel VFs and multiple Realtek generations. Check that no unrelated register changes and that unsupported devices are clearly reported as unsupported coverage.

<a id="dev-15"></a>

#### DEV-15: Realtek EEPROM parsing accepts one driver's padding, not the serial protocol

- **Evidence:** [crates/drivers/ethernet/src/eeprom.rs:52-60](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/eeprom.rs:52) fixes a command at `5 + address_bits` clocks; `139-170` counts every rising edge from chip selection without waiting for the start bit. `201-205` decodes only after that fixed count. The included tests all use the same padding (`268-285`), so they do not check the protocol's synchronization rule.
- **Probe/precondition:** An actually adopted controller with a supported serial EEPROM. Read a nonidentity word using the valid minimum start+opcode+address sequence, then read the same word with extra leading zeros before the start bit. Native Microwire EEPROMs synchronize on the start bit and ignore preceding zeros. QEMU RTL8139 likewise explicitly waits for the first one bit before reading its two opcode and address bits.
- **Actual/expected:** Pulzar's fixed clock counter decodes at a different point, can include response clocks in the command, and returns shifted or wrong data. Even unchanged configuration words can disagree across equivalent legal read forms. This is a strong protocol fingerprint once the Realtek adoption issue is fixed.
- **Confidence/severity:** High / medium-high, currently latent behind DEV-12 for the fixture.
- **Mitigation:** Implement a start-bit-synchronized state machine based on the actual supported chip protocol, not the sequence emitted by one driver. Account for device mode selection and reset/deselect rules. Use a tested existing implementation/library if suitable, rather than copying vendor/QEMU source into the project.
- **Tests:** Zero, one, two and many leading zero clocks; every address; sequential reads and wrap per actual chip support; deselect during command/data; model-specific mode and reset transitions. Separate native chip semantics from QEMU's known deviations (its RTL8139 read-stream behavior is not a universal hardware specification).

<a id="dev-16"></a>

#### DEV-16: Realtek EEPROM writes affect hardware but never the shadow

- **Evidence:** [crates/drivers/ethernet/src/eeprom.rs:69-78](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/eeprom.rs:69) stores an immutable `Box<[u16]>`; `139-185,199-205` only implements reads; nonread commands never update words. [crates/drivers/ethernet/src/realtek.rs:276-286](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/realtek.rs:276) forwards every serial-wire write to hardware. `harvest:221-224` replaces only three identity words and preserves every other EEPROM word verbatim.
- **Probe/precondition:** A supported adopted physical EEPROM whose documented write-enable and write/erase operations are permitted. A controlled laboratory test can change a nonidentity scratch word, wait for documented ready state, then read it and reset/reload the device. Do not use factory EEPROM destructive writes as the first live probe.
- **Actual/expected:** Hardware can contain the new value while the guest keeps reading the captured old value; reload effects and readback disagree. Busy/ready output is also absent from the serial model. Where that EEPROM format includes an integrity checksum covering the address words, replacing three words without repairing the checksum leaves an invalid image; checksum applicability is device-specific and is not asserted for all RTL8139 EEPROMs.
- **Confidence/severity:** High state-model omission / medium-high, conditional on writable EEPROM and actual adoption. No physical writes were attempted.
- **Mitigation:** Either emulate the full supported NVM write/erase/enable/ready semantics in a private persistent virtual NVM image or proxy accepted operations while maintaining consistent shadows. Protect actual factory data as required by the intended product. Recompute only documented checksums for the exact image format. A read-only virtual NVM should expose the device's real documented write-protection behavior, not silently accept hardware writes behind stale reads.
- **Tests:** Use a fake/sacrificial EEPROM model for writes, protection, ready transitions, reset/reload and checksum verification; compare all nonidentity words before and after supported changes.

### Additional identity and lifecycle observations

<a id="dev-17"></a>

#### DEV-17: Stable public seed and unstructured transforms are recognizable

- **Evidence:** [crates/config/src/lib.rs:30-34](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/config/src/lib.rs:30) embeds one public seed shared by the build. [crates/spoof/src/lib.rs:116-127,133-143,163-167](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/spoof/src/lib.rs:116) uses a deterministic noncryptographic transform. [crates/drivers/ethernet/src/mac.rs:80-85](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/mac.rs:80) only transforms the last three MAC bytes; it leaves the OUI and flags intact. [crates/xtask/src/vm.rs:58-61](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/xtask/src/vm.rs:58) uses `52:54:00` prefixes. [crates/drivers/nvme/src/identify.rs:105-114](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/identify.rs:105) hashes all bytes of NGUID/EUI64 without modeling their structured allocation fields.
- **Impact:** When an original identity is available from an alternate path, the guest can compute the exact expected Pulzar replacement and recognize this build, beyond merely detecting inconsistency. A short 24-bit MAC suffix is amenable to candidate enumeration under a known seed; this transform is not a guarantee of unlinkability. Keeping `52:54:00` preserves a conventional QEMU clue in the fixture. On bare metal preserving a native vendor prefix is expected and is not a virtualization detector. Character-class preservation does not preserve a manufacturer's actual serial grammar, prefix/check digit, or relationships to other identities. Hashing every NGUID/EUI64 byte can produce implausible organization identifiers, but without a documented device relationship that is a heuristic, not a conclusive spec violation.
- **Further edge cases:** [crates/drivers/ethernet/src/mac.rs:82](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/mac.rs:82) feeds just the suffix to `spoof::bytes`; a valid address whose suffix is all zero is left wholly unchanged, although a zero suffix does not mean an absent MAC. The transform is not a proven bijection, so collision-free MAC/namespace allocation is not guaranteed.
- **Confidence/severity:** High algorithm facts; medium/low for generic plausibility probes. Primarily an identity-design issue.
- **Mitigation:** Define intended privacy versus architectural transparency goals explicitly. If pseudonyms are required, use a persistent per-machine secret and an established keyed PRF, with format-aware serialization and collision checks where identity uniqueness is mandatory. Maintain one identity mapping across protocols. Do not claim that a realistic serial or a secret transform makes the hypervisor undetectable. Preserve only genuinely required format fields rather than every original zero position.
- **Tests:** Known-input recognition tests, repeated boot stability under the same machine key, independent machine keys, zero-suffix MACs, collisions in a large generated population, actual model-specific serial grammars and required namespace descriptor relationships.

<a id="dev-18"></a>

#### DEV-18: Adoption assumes fresh guest controller configuration and fails open

- **Evidence:** [crates/drivers/nvme/src/controller.rs:138,482-493](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:138) always starts with empty disabled admin state and reads only CAP at adoption. It does not capture CC/AQA/ASQ/ACQ or current queue positions. [crates/drivers/nvme/src/lib.rs:121-126](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/lib.rs:121) adopts at guest ExitBootServices; [crates/drivers/nvme/src/controller.rs:268-273](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:268) passes existing queues unwatched. Adoption failures and registration failures are logged and continued ([crates/drivers/nvme/src/lib.rs:153-177](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/lib.rs:153), [crates/drivers/ethernet/src/lib.rs:147-168](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/ethernet/src/lib.rs:147)).
- **Impact:** A guest that retains an already initialized controller across its firmware handoff and reuses the queues can query native identities until it happens to program the fields the shadow expects. This is permitted by what hardware supports even if most OS drivers reset. Before handoff the same hardware identity is necessarily available to guest firmware/boot code; a later mismatch is detectable without clocks. If a registration fails partway, static NPT protection can remain while no corresponding device is registered ([crates/partition/src/lib.rs:134-155](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/partition/src/lib.rs:134)), so the outcome is not guaranteed to be a clean all-or-nothing fail-open.
- **Confidence/severity:** High missing-state/partial-transaction facts / medium-high. Exact reachability depends on boot handoff and allocation failures. Firmware exposure and registration-error semantics should be integrated with the broader memory/boot audit.
- **Mitigation:** Adopt at an owned, known controller boundary or capture the full relevant live state and queue lifecycle coherently. Ensure interposition registration is transactional with rollback or a safe completed state; do not report a partially installed trap as a wholly native device. Expose unsupported coverage explicitly. A guest-visible data-identity policy must have a defined behavior when support cannot be installed.
- **Tests:** Existing initialized queues at adoption, no controller reset after handoff, delayed queue reprogramming, allocation/registration fault injection at every step, and multiple controllers where one adoption fails.

### Items deliberately not reported as confirmed valid detectors

- **SGL for NVMe PCIe Admin Identify:** The code ignores PSDT and assumes PRPs, but NVMe-over-PCIe Admin commands are required to use PRPs. QEMU explicitly rejects non-PRP Admin commands before dispatch. A claim that merely using an SGL in a PCIe Identify is a valid architectural bypass would be wrong. A different future transport/command policy would require re-auditing this.
- **Full SQ ring with tail equal to previous tail:** This implementation does not distinguish it ([crates/drivers/nvme/src/controller.rs:425-436](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:425)), but native ring protocols also reserve space/require legal head-tail management. Do not call an invalid full-ring submission a valid detector. The >16-command test above uses a larger queue and avoids this issue.
- **One-entry admin queues, out-of-range doorbells and arbitrary partial-width register writes:** Several comments/tests assume native behavior for these values. Whether the hardware accepts them is model/spec-dependent; these are not used to substantiate the main findings.
- **All unhandled NVMe commands leak identity:** Most non-Identify commands do not contain identity. Only specific supported identity-bearing forms/logs provide a meaningful comparison. Non-identity opcodes being passed through is the intended efficient behavior.
- **Doorbell Buffer Config:** This feature is not modeled, but a broad assertion that Admin Identify can legally avoid all Admin MMIO doorbell updates needs precise spec confirmation. QEMU has explicit Admin-doorbell synchronization treatment. It remains a capability audit item, not a confirmed independent finding here.
- **Every Intel layout differs from e1000:** False; checked ixgbe RAL0 also uses 0x5400. The proven defect is matching by vendor without establishing the specific layout/identity protocol.
- **Unchanged native hardware inventory proves Pulzar:** False on bare metal. Native PCI IDs, capabilities, MAC OUI and actual hardware model are expected there. They only reveal underlying virtualization in the QEMU/nested fixture or defeat a separate identity-concealment objective.
- **Ordinary unaligned/vector/locked MMIO is always architecturally valid for every device:** Not asserted. The common emulator audit should distinguish CPU-valid instructions from device-supported access widths, and use documented device access patterns for conclusive probes.

### External implementation references checked

These are corroborating implementations, not replacements for the AMD/NVMe/device specifications. Source was inspected read-only on 2026-09-26. A later request for Linux's NVMe header was rate-limited; no claim of checking that header is made.

- [QEMU NVMe controller](https://github.com/qemu/qemu/blob/master/hw/nvme/ctrl.c): `nvme_map_prp` derives its first span from configured `n->page_size`; `nvme_start_ctrl` derives that from CC.MPS and validates CAP range; `nvme_ctrl_reset` preserves AQA/ASQ/ACQ; `NVME_REG_NSSR` explicitly says nonmagic writes have no effect; `nvme_admin_cmd` rejects SGLs for PCIe Admin commands; Identify dispatch distinguishes CNS namespace descriptors and allocated namespaces.
- [QEMU RTL8139](https://github.com/qemu/qemu/blob/master/hw/net/rtl8139.c): BAR0 IO/BAR1 MMIO at `pci_register_bar`; serial parser `prom9346_shift_clock` waits for a start bit before collecting opcode/address. Its read-stream implementation has QEMU-specific behavior and should not be copied as a hardware contract.
- [Linux r8169 main](https://github.com/torvalds/linux/blob/master/drivers/net/ethernet/realtek/r8169_main.c): selects `ffs(pci_select_bars(pdev, IORESOURCE_MEM)) - 1`, the first memory BAR, rather than assuming BAR0.
- [Linux i40e common](https://github.com/torvalds/linux/blob/master/drivers/net/ethernet/intel/i40e/i40e_common.c): MAC read via `i40e_aq_mac_address_read`, consumed by `i40e_get_mac_addr`.
- [Linux ixgbe types](https://github.com/torvalds/linux/blob/master/drivers/net/ethernet/intel/ixgbe/ixgbe_type.h): RAL0 is 0x5400, so ixgbe must not be used as the example of a wrong first address-register offset.

### Finding index

The 92 entries below include confirmed issues, conditional risks,
policy/coverage gaps and explicit validation targets. They are not 92
unconditional detectors. N07 and N08 are latent API defects; A14-A20 and
I11-I15 require the qualifications in their entries.

| ID | Finding or validation target |
|---|---|
| [I1](#i1) | The main exit handlers use inconsistent RIP advancement |
| [I2](#i2) | Software-completed instructions have no common architectural retirement |
| [I3](#i3) | Valid unsupported instructions silently become no-ops |
| [I4](#i4) | An ordinary RAM operand is incorrectly required to be physically contiguous |
| [I5](#i5) | Guest access permissions and page-table reserved bits are not enforced in software |
| [I6](#i6) | Software memory accesses do not update guest Accessed/Dirty bits |
| [I7](#i7) | Segmentation checks are missing for additional software-executed accesses |
| [I8](#i8) | Cached REP addresses ignore index wrapping inside a linear page |
| [I9](#i9) | Software faults lose required error-code bits or disappear entirely |
| [I10](#i10) | Unregistered MMIO is mistaken for ordinary RAM on software memory paths |
| [I11](#i11) | Access shape restrictions create additional device fingerprints |
| [I12](#i12) | Ordinary-memory emulation does not guarantee native element atomicity |
| [I13](#i13) | Fallback instruction fetching is not equivalent to a hardware decode |
| [I14](#i14) | Five-level paging is recognized but cannot be walked |
| [I15](#i15) | Other mode/prefix cases need a native oracle before being called defects |
| [M01](#m01) | Guest directly reaches the host's VM_HSAVE_PA |
| [M02](#m02) | The default MSR ownership policy also leaves machine-wide controls exposed |
| [M03](#m03) | EFER writes silently discard two values which should fault |
| [M04](#m04) | EFER legality is neither feature-sensitive nor complete for current architectures |
| [M05](#m05) | MTRR writes omit their mandatory implicit TLB invalidation |
| [M06](#m06) | Guest MTRR and routing changes do not alter effective memory semantics |
| [M07](#m07) | VM_CR.R_INIT and other virtual controls only remember writes |
| [M08](#m08) | STGI and SKINIT fault despite independent advertised availability |
| [M09](#m09) | CPUID ignores HWCR's user-mode disable effect |
| [M10](#m10) | CPUID's APIC aliases and mode-dependent identifiers disagree |
| [M11](#m11) | The diagnostic hypercall is an explicit ring-three presence oracle and host-address disclosure |
| [M12](#m12) | Unrecognized VMMCALL stops a virtual CPU instead of faulting |
| [M13](#m13) | SPEC_CTRL is seeded/reset as zero despite automatic hardware virtualization |
| [M14](#m14) | Hidden-SVM and outer-hypervisor discovery policy remains inconsistent/incomplete |
| [CE-01](#ce-01) | Software NMI delivery can disappear after a nested fault during delivery |
| [CE-02](#ce-02) | IRET completion is inferred from changed RIP, which is not architectural completion |
| [CE-03](#ce-03) | An NMI pending while an AP waits for SIPI is thrown away |
| [CE-04](#ce-04) | Event-collision logic drops a newly raised exception when the prior event is an interrupt |
| [CE-05](#ce-05) | Software interrupt replay uses EVENTINJ even on hosts without NRIPS |
| [CE-06](#ce-06) | INIT is implemented as a blanket reset, destroying state that INIT preserves |
| [CE-07](#ce-07) | INIT fails to clear the four live debug address registers |
| [CE-08](#ce-08) | LBR/branch stack state is shared with hypervisor execution |
| [CE-09](#ce-09) | IBS and PMU remain active across host execution |
| [CE-10](#ce-10) | Inherited supervisor shadow-stack state is not captured |
| [A1](#a1) | Physical NMI in the host takes the fatal exception branch |
| [A2](#a2) | TPR's low four bits disappear at every software-mode exit |
| [A3](#a3) | APIC_BASE relocation is accepted but ignored |
| [A4](#a4) | Legal LVT vectors are rejected because the host owns the same vector namespace |
| [A5](#a5) | Passed-through interrupt controllers can inject into host exception gates |
| [A6](#a6) | Guest LVT error interrupts in NMI mode are stored but never delivered |
| [A7](#a7) | Architecturally valid SMI delivery is intentionally discarded |
| [A8](#a8) | A legal x2APIC-to-xAPIC round trip breaks logical device routing |
| [A9](#a9) | High-priority level IRQs are reported as edges and acknowledged before guest EOI |
| [A10](#a10) | Pending physical IRQs can be absent from the guest IRR |
| [A11](#a11) | Reset/disable/refusal can permanently strand a physical priority class |
| [A12](#a12) | ExtINT is incorrectly filtered through the normal local-APIC request path |
| [A13](#a13) | Host-vector sharing can lose or misattribute device events |
| [A14](#a14) | Lowest-priority selection ignores AMD APR and focus rules |
| [A15](#a15) | SVR focus-checking bit 9 is always cleared and faults through x2APIC |
| [A16](#a16) | AMD's x2APIC APR MSR is classified as absent |
| [A17](#a17) | xAPIC Remote Read and ICR ExtINT commands are treated as reserved |
| [A18](#a18) | The trigger-mode bit of a fixed IPI is always ignored |
| [A19](#a19) | A fixed IPI with no accepting target does not latch send-accept error |
| [A20](#a20) | xAPIC ID mutability and legacy extended-ID behavior are flattened |
| [DEV-01](#dev-01) | Current MAC register writes do not read back |
| [DEV-02](#dev-02) | NVMe publishes completion before identity rewriting |
| [DEV-03](#dev-03) | Alternate Identify forms expose contradictory namespace identities |
| [DEV-04](#dev-04) | The 17th Identify in one legal batch leaks the original |
| [DEV-05](#dev-05) | PRP splitting ignores the configured NVMe memory page size |
| [DEV-06](#dev-06) | Ordinary controller disable/re-enable loses queue configuration in the shadow |
| [DEV-07](#dev-07) | Every NSSR write resets the shadow, including defined no-ops |
| [DEV-08](#dev-08) | CQ-head doorbells do not keep the completion observer synchronized |
| [DEV-09](#dev-09) | Completion acquisition lacks a DMA publication protocol |
| [DEV-10](#dev-10) | NVMe DMA addresses are interpreted as GPA RAM addresses |
| [DEV-11](#dev-11) | PCI relocation, alternative access mechanisms and new functions bypass static traps |
| [DEV-12](#dev-12) | Realtek adoption chooses BAR0, which is the IO BAR on the fixture |
| [DEV-13](#dev-13) | Factory identities remain readable through alternate hardware paths |
| [DEV-14](#dev-14) | Vendor-only Ethernet matching applies one register layout to many unrelated devices |
| [DEV-15](#dev-15) | Realtek EEPROM parsing accepts one driver's padding, not the serial protocol |
| [DEV-16](#dev-16) | Realtek EEPROM writes affect hardware but never the shadow |
| [DEV-17](#dev-17) | Stable public seed and unstructured transforms are recognizable |
| [DEV-18](#dev-18) | Adoption assumes fresh guest controller configuration and fails open |
| [N01](#n01) | Writes to the hidden chunk skip the entire instruction |
| [N02](#n02) | A refused nested page-table walk becomes an architecturally false #PF |
| [N03](#n03) | NPT protection does not protect the hidden chunk from device DMA |
| [N04](#n04) | A missing lazy NPT entry is treated as failure on software memory paths |
| [N05](#n05) | Software NPT lookup silently aliases GPA bits above bit 47 |
| [N06](#n06) | Executing the read-only portal parameter page can livelock in NPF |
| [N07](#n07) | Reclaimed NPT frames are reused without clearing old contents |
| [N08](#n08) | A barrier drains detached frames that may belong to a later mutation |
| [P01](#p01) | The boot chain remains inspectable from the guest |
| [P02](#p02) | Guest firmware can observe and retain the boot-services portal |
| [P03](#p03) | A distinctive reservation survives in firmware's memory map |
| [P04](#p04) | Logging shares guest-visible UART/framebuffer hardware |
| [P05](#p05) | Measured boot and attestation are outside a transparent guest illusion |
| [P06](#p06) | Outer VMM artifacts survive in the QEMU test environment |
| [P07](#p07) | Platform lifecycle support needs an explicit boundary |

## Recommended implementation order

1. Correct the small deterministic semantic failures: MAC write/read state, NSSR no-op handling, controller reset state, negotiated MPS, Realtek BAR selection and explicit supported-device matching.
2. Introduce a real admin-command mediation boundary: coherent DMA addressing, capacity tracking, shadow queues and private identity buffers with a correct CQ publication protocol. This addresses the central data-race and many fail-open paths together.
3. Build a canonical per-device/namespace identity model and cover every documented identity representation, including factory MAC/NVM paths.
4. Add runtime PCI configuration/topology/reset ownership so the mediated device cannot silently move away from its registered identity model.
5. Validate with non-timing protocol differential tests on scratch devices and controlled models, then real hardware. Do not claim complete invisibility: inconsistent emulation can be fixed, but normal hardware inventory and persistent host/firmware history are separate surfaces.

## Memory virtualization and isolation audit

This review covers non-timing observations in nested paging, software physical
access, host-memory isolation, and NPT coherence. Findings are based on the
current source, with AMD64 APM Volume 2 revision 3.45, sections 15.25.3–15.25.8,
used for architectural cross-checks. No guest probes, production modifications,
or cargo commands were run for this part of the review. Proposed tests below
have not been executed.

<a id="n01"></a>

### N01 — Writes to the hidden chunk skip the entire instruction

**Status:** confirmed current behavior. **Impact:** strong behavioral evidence
of software intervention; incorrect guest state, including possible lost
ordinary-memory effects. A read-only or reserved physical aperture alone is
only a platform fingerprint, not proof of virtualization.

The 64 MiB chunk is classified as `Kind::Shadow`
([crates/paging/src/chunk.rs:48](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/paging/src/chunk.rs:48), [crates/npt/src/map/mod.rs:167–168](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/map/mod.rs:167)). Every
shadow page maps to one shared zero frame ([crates/npt/src/tree/mod.rs:432–441](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/tree/mod.rs:432)),
readable/executable and non-writable ([crates/npt/src/tree/entry.rs:146–150](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/tree/entry.rs:146)).
The reserved/zero-filled extent can therefore be located by a privileged
physical-memory inspector. Its exact size and uniform contents are suggestive
but ordinary firmware reservations must not be mislabeled conclusive evidence.

A write returns `Outcome::Refused` ([crates/npt/src/lib.rs:423–427](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:423),
`1087–1091`); the exit handler decodes only enough to find next RIP and writes
that RIP ([crates/exits/src/nested.rs:33](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/nested.rs:33), `210–215`). It does not execute the
instruction's non-store effects. For example, a REP STOS/MOVS that touches this
range can resume after the REP with the count and indices unchanged. An
arithmetic memory instruction loses its flags/result, and a stack operation
can lose its stack-pointer update. This is stronger evidence than merely
observing a store disappear at a reserved address. It also overlaps the common
software-retirement issue: debug and interrupt-shadow effects are absent.

**Proposed mitigation:** decide an explicit physical-memory contract for this
reserved range. If it is intended to behave as ordinary RAM to a probing guest,
use separate guest-owned backing, allocated on demand if appropriate, so
hardware completes the instruction and normal page-table A/D updates. If it is
intended as an unwritable device-like aperture, model that aperture and emulate
all other instruction effects correctly. Returning an invented guest #PF is
not faithful either when the guest's own page tables permit the access. Never
make the shared zero frame writable. Reuse the existing NPT map/tree and common
emulation machinery; extend their policy rather than creating another page
table implementation. Account for DMA in the same contract (N03).

**Validation:** on a disposable test guest, use a deliberately reserved test
aperture to compare ordinary stores, REP STOS/MOVS, stack destinations and
read-modify-write instructions. Record registers, flags, byte results, and
exception frames. Check effects on the ordinary-memory end of an instruction
as well as the protected destination. No timing measurement is needed.

<a id="n02"></a>

### N02 — A refused nested page-table walk becomes an architecturally false #PF

**Status:** confirmed current behavior. **Impact:** directly observable
exception-vector/code/CR2 discrepancy.

`walk_refused` injects `Fault::page(gpa, 3)` for all such faults
([crates/exits/src/nested.rs:96–106](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/nested.rs:96)), and `raise` copies that GPA into guest
CR2 (`190–198`). That GPA is the guest-physical address of a guest page-table
entry. Guest CR2 must describe the faulting *linear* address; the guest #PF
error code describes the original guest access and actual guest page-walk
failure. A nested write performed by the hardware walker is not a guest
supervisor data write.

The particularly clear case is a guest data mapping whose final guest page
table lives in a shadow page. CPU reads of that page show zero entries. A
native guest page walk of those contents should find a not-present guest PTE.
With read-only guest-page-table optimization not enabled, AMD treats a guest
page-table walk as a user write at the nested level, so the shadow page's
read-only NPT mapping faults before that zero entry can be consumed. Pulzar
reports a *present supervisor write* fault at the table GPA instead. Choose a
test linear address different from that GPA, with the guest kernel and fault
handler mapped through unaffected tables, to observe the difference safely.

AMD APM2 15.25.5 explicitly describes the nested walk's user-write treatment;
15.25.6 separates nested faults from guest faults and says EXITINFO2 carries a
GPA. Those rules do not authorize copying EXITINFO2 into CR2.

**Proposed mitigation:** provide coherent backing for the guest physical-memory
contract, allowing hardware to complete the guest walk where possible. If a
software walk is necessary, it must reconstruct the original guest linear
access and mode and derive the actual guest fault, using the typed guest-fault
machinery proposed for the general software walker. Do not manufacture code 3
when information is missing. A shared zero page cannot support ordinary guest
page-table writes or A/D updates, so changing only CR2 is insufficient.

**Validation:** point a leaf-table branch, rather than the entire CR3, at the
controlled shadow test page; access a distinct linear address at CPL0 and
CPL3, with read/write/fetch variants where practical. Compare CR2, error-code
bits, RIP and partial state with the same all-zero guest page table on native
RAM. Test the processor's read-only-guest-page-table capability separately if
it is later enabled.

<a id="n03"></a>

### N03 — NPT protection does not protect the hidden chunk from device DMA

**Status:** confirmed absence of a Pulzar IOMMU ownership/protection path;
actual device reachability depends on the machine's firmware and IOMMU state.
**Impact:** potentially critical isolation failure and a strong CPU/DMA view
discrepancy; do not claim an observed exploit.

NPT describes CPU translations. The map passes all physical addresses outside
special regions through identically ([crates/npt/src/map/mod.rs:155–177](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/map/mod.rs:155)).
Physical devices remain guest controlled: NVMe register writes return
`Commit::Hardware` ([crates/drivers/nvme/src/controller.rs:779–782](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/drivers/nvme/src/controller.rs:779)), ordinary
I/O doorbells are forwarded (`219–227`), and the actual volatile hardware write
is at `247–258`. Pulzar does not validate every device DMA descriptor; the NVMe
interposer mainly tracks admin Identify responses. No IOMMU/IVRS/DMAR ownership
or setup implementation was found in `crates`.

Consequently, on a platform with DMA unremapped, or with a permissive identity
domain controllable by the guest, a guest-programmed device addresses the real
host chunk while CPU accesses to the same nominal physical address see shared
zeroes. A device read can reveal host contents; a device write can corrupt
hypervisor memory despite NPT write denial. Existing firmware DMA restrictions
could limit this on a particular machine, but are not established or preserved
as a Pulzar security boundary by the reviewed code. A guest-controlled IOMMU
would likewise not protect Pulzar from that guest.

**Proposed mitigation:** own the AMD IOMMU before permitting guest DMA; maintain
domains that exclude all host-owned memory, pin their tables, invalidate IOTLB
and device translation caches correctly, and control guest access to IOMMU
configuration. Account for every bus master, requester-ID alias, peer-to-peer
path, ATS/PASID capability, and devices already active during handoff. The
guest-visible CPU and DMA physical-memory contract must agree, or DMA must
produce the platform's deliberate fault behavior. If guests manage an IOMMU,
virtualize that interface over host-owned protection. Evaluate existing
maintained IOMMU support before adding low-level register code; no equivalent
workspace abstraction was found. NPT changes or hiding an ACPI table alone do
not solve this.

**Validation:** use a controlled bus-master test device and a sacrificial
host-owned page with a known marker. Attempt DMA reads/writes to that page and
to allowed guest RAM, recording transferred data and IOMMU fault records.
Verify denied operations do not alter the host marker. Repeat across enabled
devices, reset/handoff, and IOTLB/ATS invalidation transitions. Avoid probing
live host code or unrelated device registers.

<a id="n04"></a>

### N04 — A missing lazy NPT entry is treated as failure on software memory paths

**Status:** confirmed current source behavior. **Impact:** otherwise equivalent
guest accesses depend on whether a hidden NPT mapping has already been filled.
The exact first-fault order of a two-memory-operand instruction requires a
hardware test.

`Physical::translate` returns `MemoryError::Undescribed` when the NPT tree lacks
an entry ([crates/memory/src/physical.rs:44–47](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/physical.rs:44)); it does not ask the NPT policy
to fill a valid address. `Partition::dispatch` directly passes this view into
the emulator ([crates/partition/src/lib.rs:202–217](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/partition/src/lib.rs:202)). Neither the ordinary RAM
read/write path nor `Linear::writable` resolves that condition
([crates/memory/src/linear.rs:69–78](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/linear.rs:69), `92–105`, `120–132`). The normal CPU NPF
path *does* fill it and resume ([crates/exits/src/nested.rs:31–35](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/nested.rs:31)).

Use a present guest mapping to valid RAM in an NPT region that has not been
touched since Pulzar began guest execution. A diagnostic hypercall using it as
an output buffer reports a bad buffer until a native touch populates its NPT
entry ([crates/exits/src/hypercall.rs:188–207](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/hypercall.rs:188)). That is an observable service
quirk, although the explicit hypercall already reveals virtualization. More
seriously, if an MMIO-source MOVS exits before hardware walks its ordinary RAM
destination, software preflight can fail solely for this absent hidden mapping;
the generic fallback skips the instruction ([crates/emulate/src/string.rs:316–319](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/emulate/src/string.rs:316),
`272–281`; [crates/exits/src/nested.rs:64–70](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/nested.rs:64), `153–167`). Guest page tables can
be entirely valid. Large NPT mappings may hide the bug unless the test chooses
a previously untouched region beyond their span.

**Proposed mitigation:** give authorized software guest-memory accesses the
same lazy-fill capability as native accesses, using existing NPT policy and
allocation machinery before irrevocable device side effects. Distinguish
absent NPT backing, an actual guest #PF, interposed MMIO, and forbidden/hole
addresses. Combine this with explicit RAM/MMIO classification; the current
map's catch-all `Kind::Ram` is not proof that a direct-map RAM pointer exists.
Resource failures must not silently retire an unexecuted instruction.

**Validation:** in a controlled guest, build a present mapping to a RAM region
that has not been touched by the guest. Compare a software-only service access
before and after one native touch. Use an instrumented harmless MMIO source
for MOVS and record whether the destination's native walk precedes the exit;
when software owns the destination access, require identical bytes, indices,
count, and exception behavior regardless of NPT population.

<a id="n05"></a>

### N05 — Software NPT lookup silently aliases GPA bits above bit 47

**Status:** confirmed software lookup defect. **Impact:** software guest-memory
access can succeed or target different RAM where native translation rejects
an invalid physical address. This is also a concrete consequence of missing
guest page-table reserved-bit validation. Hardware NPT handling of legal
greater-than-48-bit GPAs is a separate, unverified question.

`Npt::translate` locks the map but never consults its addressability policy
([crates/npt/src/lib.rs:453–455](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:453)). The tree is always four levels, whose nine-bit
indices cover bits 47:12 only ([crates/npt/src/tree/walk.rs:65](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/tree/walk.rs:65), `75`,
`89–120`). `Tree::translate` then combines the existing leaf frame with the low
page offset ([crates/npt/src/tree/mod.rs:183–195](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/tree/mod.rs:183)). Therefore an already
populated GPA and `GPA | (1 << 48)` resolve to the same SPA through this software
API. `PhysAddr` accepts both because its type permits 52-bit physical values.

The software guest walker preserves bits 51:12 from PTEs without checking the
CPU's actual width ([crates/memory/src/walk/mod.rs:79](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/memory/src/walk/mod.rs:79), `91–102`, `134–135`).
A privileged guest on a processor with physical width at most 48 can place bit
48 in a present PTE to a scratch buffer. A native access must fail the reserved
address-bit check, but the diagnostic hypercall's software walk can reach and
write the low alias if that NPT entry already exists. This claim does not
depend on how hardware would walk an above-48-bit NPT input: hardware does not
execute the service's buffer store at all.

`Map::new` independently permits physical widths up to 52
([crates/npt/src/map/mod.rs:91–99](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/map/mod.rs:91)). Its lack of an explicit four-level *guest*
physical limit also needs correction or a documented supported-machine limit,
but a direct hardware alias or escape on a >48-bit machine is not established
by this audit. APM2 15.25.3 confirms that nested walks use the host paging mode;
the exact processor behavior for a GPA wider than that mode needs its own
architectural check and hardware oracle.

**Proposed mitigation:** check every software GPA and span against both the
exposed guest-physical width and the actual NPT input width before indexing.
Validate reserved address bits in guest page tables. Keep SPA output width
separate from GPA input width: a four-level tree may map a valid low GPA to a
higher SPA but cannot index arbitrary high GPA bits. Expose only a CPU/address
model the translation implementation can actually support.

**Validation:** populate one low NPT mapping, then ask the software API for that
address and each variant with bits 48–51 set. Require rejection, never a low
alias, where unsupported. On an actual <=48-bit host, compare native access to
an intentionally invalid test PTE with the software access result. For wider
hosts, test the documented native/NPT restrictions separately.

<a id="n06"></a>

### N06 — Executing the read-only portal parameter page can livelock in NPF

**Status:** confirmed source path, confined to the portal's exposed lifetime.
**Impact:** early-boot guest denial of service; behavioral evidence if a guest
can record progress from another processor. This does not apply to ordinary
shadow pages, which are executable.

The parameter page is exposed as `Exposure::ReadOnly`
([crates/hv-core/src/main.rs:284–288](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:284)). Its lack of `Access::EXECUTE` becomes an
NPT NX bit ([crates/npt/src/tree/entry.rs:156](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/tree/entry.rs:156), `182–186`). But the NPF resolver
handles `Kind::Exposed` with `hypervisors`, which classifies every non-write as
`Outcome::Filled`, ignoring execute/protection qualification
([crates/npt/src/lib.rs:423–425](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:423), `1087–1091`). A guest instruction fetch into
that page simply retries the unchanged NX mapping indefinitely. The guest's
own page tables may allow execution, so this is not an ordinary guest NX #PF.
The page is eventually concealed after ExitBootServices and after execution
has left the portal ([crates/exits/src/firmware.rs:159–169](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/firmware.rs:159)), but firmware/guest
code can attempt the access before that transition.

**Proposed mitigation:** resolve NPF according to access kind and actual NPT
permissions, and never report Filled unless the retry can make progress. For
guest-visible boot data, either use backing whose executable behavior matches
the exposed platform contract or explicitly design the boot interface around
the restriction. Merely injecting a generic guest #PF still exposes an extra
permission layer when guest page tables allow access. This belongs with the
portal lifetime policy and the generic nested-fault progress checks.

**Validation:** in a controlled pre-ExitBootServices guest, make a valid
executable guest mapping of the parameter page and attempt a fetch while
observing exit count/progress from the host or a second vCPU. Require a
deliberate finite outcome rather than endless retries. The outcome must agree
with the chosen guest physical-memory contract.

<a id="n07"></a>

### N07 — Reclaimed NPT frames are reused without clearing old contents

**Status:** confirmed latent API defect. No current production caller of
`Npt::release` or `Partition::unsink` was found; the reviewed normal runtime
uses give/withhold, which do not reclaim frames. Do not present this as a
currently reproduced guest detector.

Compaction and unsink put detached table/sink frames into a shared quarantine
([crates/npt/src/lib.rs:974–976](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:974), `803–815`). After a barrier,
`FrameCache::restore` places them directly into the caller's available list
([crates/npt/src/frames.rs:174–178](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/frames.rs:174)). Neither `List::give`, `List::take`, nor
`FrameCache::take` clears memory (`82–83`, `276–294`). `Tree::link` publishes
the reused frame as a new table while assuming allocator-provided zeroes
([crates/npt/src/tree/mod.rs:625–637](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/tree/mod.rs:625)). An old page table can therefore install
unrelated stale mappings; a previously guest-writable sink can supply arbitrary
bit patterns where NPT entries are expected. This can become an isolation issue
if runtime reclamation is enabled.

**Proposed mitigation:** after a covering barrier, clear a reclaimed frame
before it can enter the pool of zeroed table frames, using the existing
physical window/zeroing primitive. Make the frame-pool invariant explicit and
apply it to sink frames as well as old tables. Clearing before the barrier is
unsafe because a hardware walker may still use the old table.

**Validation:** construct and populate a table with conspicuous mappings,
compact/release it, complete the barrier, force reuse at a different subtree,
and verify all not-explicitly-filled entries are absent. Repeat with a sink
filled with a nonzero pattern. Existing count-only reclaim tests are not enough.

<a id="n08"></a>

### N08 — A barrier drains detached frames that may belong to a later mutation

**Status:** confirmed latent concurrency/design defect in the reclamation API,
with the same current-caller limitation as N07. **Impact:** future runtime
reclamation could reuse a frame while another processor still walks it.

The quarantine is one unversioned `detached: List`
([crates/npt/src/frames.rs:49–57](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/frames.rs:49)). A barrier advances an epoch, fences, collects
processors that are currently inside, and waits for their kicks
([crates/npt/src/coherence.rs:286–311](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/coherence.rs:286)). It then returns, and `Npt::barrier`
drains *every* detached frame ([crates/npt/src/lib.rs:484–493](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:484)). The map's write
lock does not cover that barrier/drain, and no retirement epoch is stored per
frame.

An interleaving is possible: barrier A publishes its epoch; another processor
enters the guest after observing A and caches a mapping; mutation B later
detaches that mapping's table while this processor is running; A finishes and
drains B's newly detached frame before B has published/completed its own
barrier. A's epoch/kick proof covers A, not the later mutation. Serializing the
kick target vector does not serialize mutations or tag detached frames.
There is an earlier publication hazard too: `Npt::unsink` places the sink
frame into quarantine at [crates/npt/src/lib.rs:815](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/lib.rs:815) before clearing its NPT
leaf at line 816. A concurrent barrier can drain that frame before unlinking
is complete, unless retirement collection is synchronized with the mutation.

**Proposed mitigation:** associate retired frames with a generation whose
covering barrier has actually completed, or atomically detach the exact
quarantine batch that a barrier is about to cover before advancing its epoch.
Publish retirement only after unlinking, or capture the batch while briefly
holding the same map write lock, then release that lock before the barrier.
Generation assignment must cover the actual unlink, not merely insertion into
the detached list. Release only that covered batch afterward. Coordinate concurrent barrier
callers explicitly. Do not hold the map write lock across a blocking kick:
that can deadlock an exiting processor that needs the map. Reuse the existing
epoch machinery rather than introducing unrelated synchronization.

**Validation:** deterministic concurrency test hooks should pause A after epoch
publication, allow a vCPU entry and B's detach, then finish A. Assert B's frames
cannot be allocated until B's covering barrier has completed. Follow with a
multivCPU hardware stress test that records mapping/marker violations rather
than timing.

### Positive results and limits

- Ordinary RAM NPT mappings are identity mappings, with page granularity
  chosen from the policy's span. The code does not generically intercept guest
  CR3 updates or ordinary guest page faults; hardware retains their normal
  execution path.
- Nested entries use aligned `AtomicU64` operations, and table publication uses
  release/acquire ordering ([crates/npt/src/tree/walk.rs:124–180](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/tree/walk.rs:124)). The map
  read/write lock prevents software policy mutation during a software tree
  walk. The basic current give/withhold path has an explicit CPU epoch and IPI
  acknowledgement mechanism, not a missing shootdown implementation
  ([crates/npt/src/coherence.rs:286–341](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/coherence.rs:286), `445–473`;
  [crates/ipi/src/coherence.rs:55–96](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/ipi/src/coherence.rs:55)). The main exit/entry path actually invokes
  it ([crates/exits/src/lib.rs:267](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/lib.rs:267), `512`).
- VCPU flushing chooses ASID-wide flushing when supported, with all-TLB fallback
  otherwise ([crates/vcpu/src/vcpu.rs:924–929](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/vcpu/src/vcpu.rs:924)), and ASID zero is excluded.
  Current ASIDs are not recycled ([crates/partition/src/asid.rs:50–55](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/partition/src/asid.rs:50), `82–95`).
  No present cross-guest ASID reuse defect was established.
- A blanket NPT write-back type is not itself evidence that guest MMIO is
  always write-back. AMD combines guest PAT, nested PAT, host MTRRs and CR0.CD
  (APM2 15.25.8). The actual omission is that virtual guest MTRR changes must
  affect this combined memory-type model; shadow readback alone does not do so.
  That MSR issue is covered by M05 and M06. WC/WC+ differences must
  not be converted into an unsupported claim that arbitrary conflicting
  cache-type aliases provide a reliable native comparison.
- The fallback for a CPU absent from the coherence roster flushes on entry
  ([crates/npt/src/coherence.rs:327–333](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/npt/src/coherence.rs:327)), but cannot protect it from a later
  mutation while it runs unregistered. The current boot constructs NPT after
  roster creation and has no reviewed hot-add path, so this is a future
  lifecycle requirement, not a confirmed current guest probe.
- High-address CPU NPF termination ([crates/exits/src/nested.rs:28–36](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/nested.rs:28),
  `115–120`) is not independently classified as a native-detectable bug here:
  guest reserved-bit checking may prevent those exits. N05 is deliberately
  limited to the software path that can be proven from source.

The instruction chapter covers guest permissions, reserved
PTE flags, Accessed/Dirty updates, segmentation, noncanonical-address faults,
software MMIO classification, and multi-page operands. A20/VM_CR behavior and
MTRR/PAT effects are covered by the MSR and platform chapters. Firmware reservation,
boot-service hooks, and persistent boot artifacts are separate from this
memory chapter.

## Platform artifacts and firmware boundaries

<a id="p01"></a>

### P01 — The boot chain remains inspectable from the guest

**Confirmed artifacts; evidence of installation/interposition, not alone proof
that a hypervisor is currently running.** Guest kernel or guest UEFI access
to the boot volume is sufficient.

The loader opens `\\pulzar.efi` and preloads the Microsoft boot manager
([crates/hv-loader/src/firmware.rs:55](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-loader/src/firmware.rs:55),
[crates/hv-loader/src/firmware.rs:58](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-loader/src/firmware.rs:58)). Boot-media staging retains EFI images
on the guest-visible volume ([crates/xtask/src/esp.rs:16](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/xtask/src/esp.rs:16)). Physical storage
is otherwise passed through. Wiping the loaded loader image in memory does
not remove files, boot entries, hashes or firmware-maintained load evidence.
A known EFI image hash and its PE contents are much stronger installation
evidence than a suggestive filename.

**Mitigation:** define which boot media and firmware services the guest is
intended to own. If an administrative boot volume is excluded from a guest,
enforce that as a real storage-access boundary. Renaming a file does not
establish transparency, and deleting or rewriting boot evidence is not a
substitute for CPU/device correctness. Retained guest-visible boot artifacts
must be part of the deployment's stated exposure.

**Validation:** enumerate guest-visible storage and boot entries, read the
staged EFI images, and compare their hashes with the build outputs. Test
before and after ExitBootServices and distinguish current execution evidence
from remnants of an earlier installation.

<a id="p02"></a>

### P02 — Guest firmware can observe and retain the boot-services portal

**Confirmed, guest UEFI phase.** The portal replaces ExitBootServices in the
live table and recomputes the CRC ([crates/portal/src/portal.s:24](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/portal/src/portal.s:24),
[crates/portal/src/portal.s:60](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/portal/src/portal.s:60)). The guest can inspect its replacement code,
VMMCALL instructions and parameter page while those pages are intentionally
exposed ([crates/hv-core/src/main.rs:278](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:278),
[crates/hv-core/src/main.rs:284](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:284)). The original table is restored after EBS
([crates/exits/src/firmware.rs:216](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/firmware.rs:216)), and the portal is hidden only on a later
exit outside its address range ([crates/exits/src/firmware.rs:159](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/exits/src/firmware.rs:159)). A guest
can retain bytes it already read; later concealment cannot revoke that
knowledge. Unload/wipe/conceal failures also deliberately retain artifacts.

**Mitigation:** either exclude adversarial pre-OS guest code from the
transparency claim or redesign the firmware transition around an explicitly
supported firmware integration. Minimize and authenticate the portal's
lifetime and calls. Restoring the table and retiring pages are useful
hygiene, but cannot make an observed hook historically unobservable.

**Validation:** a controlled guest EFI application inspects the table target
and loaded-image chain before EBS, copies the portal bytes, and compares them
after EBS. Exercise the successful unload path and explicit failure paths.

<a id="p03"></a>

### P03 — A distinctive reservation survives in firmware's memory map

**Confirmed allocation; heuristic fingerprint.**
[crates/hv-loader/src/firmware.rs:287](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-loader/src/firmware.rs:287) reserves the 64 MiB chunk plus 2 MiB
alignment slack below 4 GiB, using Reserved memory or falling back to Runtime
Services Data. The slack remains reserved. Geometry is defined in
[crates/paging/src/chunk.rs:54](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/paging/src/chunk.rs:54) and [crates/paging/src/chunk.rs:61](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/paging/src/chunk.rs:61).
Guest UEFI or a kernel retaining the firmware map can observe this 66 MiB
allocation and correlate it with the unusual memory behavior described in the
physical-memory chapter. A reserved hole alone is not proof: native firmware
and devices also reserve memory.

**Mitigation:** publish a coherent memory ownership/map contract and protect
the reservation against CPU and DMA access. Do not reclassify live hypervisor
memory as free RAM to hide the hole. A faithful virtual RAM layout requires
real backing/remapping and consistent firmware tables, not simply removal
of a descriptor.

**Validation:** compare native and Pulzar UEFI maps on the same firmware;
correlate the reserved geometry with CPU-visible and DMA-visible backing in
an isolated fixture. Treat unexplained reservations as evidence to investigate,
not a universal classifier.

<a id="p04"></a>

### P04 — Logging shares guest-visible UART/framebuffer hardware

**Confirmed shared ownership; conditional on enabled backend and activity.**
UART discovery programs interrupts, divisor, FIFO and modem controls
([crates/serial/src/uart.rs:144](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/serial/src/uart.rs:144), [crates/serial/src/uart.rs:168](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/serial/src/uart.rs:168)), and the
logger continues to use that physical port. Guest I/O is not generally
intercepted. A guest can observe UART configuration changes or use device
loopback/state to observe output caused by a host diagnostic path. The
`quiet` feature removes log macros, but `serial::init` still probes/configures
the device ([crates/serial/src/lib.rs:262](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/serial/src/lib.rs:262)), and the separate emergency path
still writes ([crates/serial/src/lib.rs:292](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/serial/src/lib.rs:292)). The optional framebuffer backend
can leave recognizable pixels; retiring it before the guest prevents later
contention but does not erase prior observations
([crates/hv-core/src/main.rs:437](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/hv-core/src/main.rs:437)).

**Mitigation:** use an explicitly host-owned, inaccessible diagnostic channel,
or fully disable backend probing, output and emergency writes in the profile
whose contract requires no guest-visible logging. If a device is shared,
virtualize its ownership and state deliberately. Merely suppressing ordinary
log formatting does not remove device side effects.

**Validation:** compare UART state across takeover and exercise ordinary and
emergency logging in a fixture with harmless loopback capture. Inspect the
framebuffer before guest graphics initialization. Record bytes/state, not
transmission time.

<a id="p05"></a>

### P05 — Measured boot and attestation are outside a transparent guest illusion

**Platform-dependent observation and trust boundary, not a demonstrated code
defect.** No TPM/event-log virtualization or alternate measured-boot contract
was found in the platform initialization. The test runner creates a software
TPM ([crates/xtask/src/vm.rs:366](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/xtask/src/vm.rs:366)), while the real boot chain includes additional
EFI images and firmware operations. Where firmware measures those operations,
the event log and PCRs can legitimately differ from a direct OS boot.

**Mitigation:** define and attest the actual supported boot chain. A properly
signed/approved hypervisor can be part of a valid measured system, but that
does not make its measurements identical to a boot without it. Do not promise
to preserve a trusted bare-metal attestation while silently changing what was
executed. A virtual TPM is a different trust endpoint, not a transparent
replacement for a verifier's independently trusted physical TPM.

**Validation:** compare event logs and PCR policy outcomes on the same
platform's native and Pulzar boot chains, noting firmware measurement policy
and Secure Boot configuration. File presence by itself does not imply any
particular PCR was extended; observe the platform's actual log.

<a id="p06"></a>

### P06 — Outer VMM artifacts survive in the QEMU test environment

**Confirmed test configuration; not a bare-metal Pulzar fingerprint.**
The runner uses Q35/KVM, emulated NVMe/network devices, OVMF and a software TPM
([crates/xtask/src/vm.rs:177](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/xtask/src/vm.rs:177), [crates/xtask/src/vm.rs:222](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/xtask/src/vm.rs:222),
[crates/xtask/src/vm.rs:236](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/xtask/src/vm.rs:236), [crates/xtask/src/vm.rs:366](C:/Users/qwnd/Documents/pulzar-hypervisor/crates/xtask/src/vm.rs:366)). Guest-visible PCI
IDs, firmware/ACPI/SMBIOS data, device capabilities and optional paravirtual
interfaces can identify that outer environment even after selected identities
are replaced. M14 covers the related outer CPUID/MSR interfaces.

**Mitigation:** use paired native/Pulzar runs on the same physical machine to
attribute findings to Pulzar. For QEMU functional tests, compare against the
same QEMU configuration booting the guest directly. Do not treat QEMU's own
hardware signature as evidence of a defect in Pulzar's bare-metal deployment.

**Validation:** collect full CPUID, firmware-table and PCI/device inventories
with and without Pulzar under otherwise identical QEMU options, then repeat
the relevant probes on actual supported AMD hardware.

<a id="p07"></a>

### P07 — Platform lifecycle support needs an explicit boundary

**Validation gap.** No complete guest SMM model, virtual A20 platform, or
suspend/resume reentry path was found. Dropped ICR SMIs and ignored VM_CR
effects are concrete findings elsewhere; they should not be expanded into a
claim that every chipset SMI fails. Chipset-originated SMM can still execute
through physical firmware. Likewise, a guest may consume unchanged ACPI
sleep-state descriptions even though preserving/reestablishing SVM, NPT,
per-core state and device ownership across a platform sleep transition has
not been established here.

**Mitigation:** specify supported firmware and lifecycle states. Implement
and test each advertised sleep/resume, SMM-dependent service and A20 path, or
constrain the guest platform coherently. Feature omissions need matching
firmware/control behavior; merely documenting an unsupported transition does
not stop an unmodified guest from attempting one.

**Validation:** use platform-specific firmware tests for software/chipset
SMI services, real-mode A20 aliases, sleep/resume and warm restart. On resume,
verify all CPUs remain virtualized and that architectural state and device
ownership match the intended lifecycle. Do not infer lifecycle support from
a successful cold boot.
