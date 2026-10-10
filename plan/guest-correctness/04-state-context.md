# CPU state, diagnostics, and lifecycle

Audited revision: `97faccae85a4481beb1d1ec7952d50cea177ef37`, 10 October 2026.
Default and nested configurations; timing and vTPM excluded. These are source findings,
not observations from a booted Pulzar guest. References to APM2 mean AMD publication
24593, revision 3.45, July 2026; the actual manual text was checked.

## CTX-01 — Public diagnostic hypercalls identify Pulzar and disclose host addresses

**High severity; trivial detection from a 64-bit unprivileged process; confirmed.**

`crates/exits/src/hypercall.rs:17-35` explicitly permits every CPL, including L2.
Its `exit` at lines 87-123 dispatches by the command register, returns a recognizable
status, and retires the instruction. `crates/hypercall/src/lib.rs:83` defines the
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
`crates/nested/src/handle.rs:134-151` returns `Answer::Hypercall` before testing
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

## CTX-02 — An ordinary unknown VMMCALL stops a vCPU in the default build

**High severity; one unprivileged instruction can stop execution; confirmed.**

`crates/exits/src/lib.rs:533-550` injects #UD for a stray call only when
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

## CTX-03 — PMU host/guest filters expose actual SVM execution mode

**High severity as a reliable privileged presence oracle; conditional on model
support; confirmed missing mediation, guest experiment outstanding.**

MSRPM begins zero and sets an enumerated intercept list
(`crates/vcpu/src/vcpu.rs:114-123,322-335`); additional intercepts are APIC/MTRR
(`crates/hv-core/src/main.rs:727-729`). Performance controls and RDPMC are not
intercepted. The optional performance-counter virtualization control stays off
(`crates/svm/src/control.rs:255`, `crates/hv-core/src/main.rs:682-714`). The world
switch at `crates/vcpu/src/switch.rs:227-320` does not swap or freeze PMU state.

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

## CTX-04 — Guest branch-recording state is shared with host execution

**High severity where it exposes host instruction addresses; privileged,
model-dependent probe; confirmed missing isolation, returned records need testing.**

`crates/snapshot/src/lib.rs:50-56` leaves branch state resident. The switch has no
branch-record save/restore, MSRPM does not intercept these registers, and no
production path sets `VirtualizationControl.last_branch_record` (declared at
`crates/svm/src/control.rs:556`). `crates/emulate/src/retire.rs:176-184` even reads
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

## CTX-05 — IBS sampling can collect host execution and addresses

**High potential impact; privileged/model-dependent and probabilistic address
probe; confirmed missing separation, hardware validation required.**

The same MSRPM/switch facts as CTX-03/04 apply to IBS controls and sample records;
`crates/svm/src/control.rs:562` defines IBS virtualization but production never
enables it. `crates/snapshot/src/lib.rs:50-56` explicitly assumes sampling state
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

## CTX-06 — INIT/SIPI is treated as a fresh RESET and loses preserved state

**Medium-to-high correctness severity; straightforward CPL0 multicore probe;
confirmed.**

`crates/exits/src/lib.rs:280-300` calls `start_at` or `restart` for virtual startup.
`crates/vcpu/src/vcpu.rs:985-996,1022-1034` constructs a fresh SaveArea, forces PAT
to its reset value, and replaces all old saved state. `crates/svm/src/save.rs:395-435`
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

## CTX-07 — INIT leaves resident DR0-DR3 values behind

**Medium severity; easy CPL0 multicore register test; confirmed source/specification
mismatch, with guest execution still untested.**

DR0-DR3 remain resident across ordinary exits, which is sound while the host does
not use breakpoints and each guest CPU remains on its physical CPU. However,
`crates/vcpu/src/vcpu.rs:1022-1034` only resets the VMCB and software GPRs. No guest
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

## CTX-08 — Initial SPEC_CTRL is lost on CPUs with automatic SVM virtualization

**Medium severity; conditional firmware-state probe; confirmed initial-state gap.**

`crates/snapshot/src/lib.rs:50-56` groups SPEC_CTRL among fields supposedly inert
without optional virtualization controls. Capture does not read it; SaveArea
initializes it to zero (`crates/svm/src/save.rs:362`), and
`crates/hv-core/src/main.rs:745-749` copies that state to the initial guest.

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

## CTX-09 — CET-enabled inherited firmware state has no complete transition

**Medium potential boot correctness issue; uncommon platform prerequisite;
validation gap, not a demonstrated defect on the current machine.**

SaveArea contains S_CET/SSP/ISST_ADDR (`crates/svm/src/save.rs:176-181`) but
initializes them to zero (lines 340-342). Firmware capture leaves them that way,
while retaining CR4. Seeding changes ordinary RIP/RSP for portal entry without a
matching shadow-stack transition (`crates/hv-core/src/main.rs:745-749`).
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

## Correct paths and scope boundaries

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
