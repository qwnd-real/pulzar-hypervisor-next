# Independent architecture and reachability review

Reviewed 10 October 2026 against revision `97faccae85a4481beb1d1ec7952d50cea177ef37`.
This is a focused challenge of the CPU/MSR/emulation/nested/memory reports, not a
second complete audit. No tracked source was changed and no privileged machine
probe or Pulzar guest boot was performed.

The primary architectural reference was AMD APM Volume 2, publication 24593,
revision 3.45, July 2026. The original PDF was retrieved from
[the AMD manual mirror](https://kib.kiev.ua/x86docs/AMD/AMD64/24593_APM_v2-r3.45.pdf)
to resolve damaged column alignment in the earlier text extraction. Printed
page 503 is PDF page 566. The locally rendered original table is
[apm-init-table-review.png](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/apm-init-table-review.png).

## Validated strongest claims

| Findings | Independent check | Result |
|---|---|---|
| CTX-01/CTX-02 | APM §15.18 explicitly states that VMMCALL performs no CPL checks and that an unintercepted VMMCALL raises #UD. The primary VMCB intercepts VMMCALL (`crates/hv-core/src/main.rs:685`) and seed forces hardware EFER.SVME (`main.rs:749`). `hypercall::exit` accepts every CPL; `notified` returns `Flow::Leave` for a stray call without nested (`crates/exits/src/lib.rs:548`). `Vcpu::run` returns when the callback leaves (`crates/vcpu/src/vcpu.rs:586`). | **Validated.** The unprivileged detector and default-build vCPU-stop reachability do not rely on an assumed CPL0 bypass. No guest execution was needed to establish the documented intercept route, but an end-to-end guest demonstration is still outstanding. |
| CTX-06 | Original APM Table 14-1 gives CR0.CD/NW as preserved by INIT and other MSRs as not modified. `start_at`/`restart` construct a fresh SaveArea, then `reborn` replaces guest saved state and forces reset PAT (`crates/vcpu/src/vcpu.rs:985`, `1022`). | **Validated.** Blanket reset is the wrong INIT transformation. Individual model-specific exceptions should still be inventoried rather than assuming all possible MSRs share one rule. |
| CTX-07 | Visually inspected original APM Table 14-1, printed p503. The DR0–DR3 row contains `0` in a cell spanning RESET and INIT; there is no INIT-preserve exception. The nearby `Not modified` entries belong to different rows. Current virtual INIT clears VMCB/GPR state but not live DR0–DR3. | **Validated; stronger than the initial extracted-text evidence.** The proposed clear-on-INIT operation has an explicit architectural basis. It does not imply a need to switch these registers on every ordinary exit. |
| NS-01 | APM §15.20 explicitly requires VMEXIT_INVALID for EVENTINJ Type=3 Vector=2. `injection` only asks `is_exception()` (`crates/vcpu/src/invalid.rs:701`), whose numeric vector predicate includes 2. Hardware INVALID is converted to `VcpuError::Invalid` before the nested exit callback (`vcpu.rs:578`). | **Validated.** The malformed L1-owned VMCB can escape the intended nested invalid-entry response. Its appropriate category is guest-triggered availability/correctness, not a demonstrated memory escape. |
| NS-02 | `Nested::handle` substitutes `Answer::Recalled` even after routing has selected L1 reflection (`crates/nested/src/handle.rs:117`). | **Validated.** A cached register response cannot establish that an arbitrary L1 handler has no counting, memory, or other side effects. The proposed unconditional reflection of L1-requested CPUID is correct. |
| NS-03 | Shared SVM-operand dispatch reads `primary_save().rax` (`crates/exits/src/extension.rs:72`), while the handler also services the selected L2. | **Validated.** The address-size mask applies to the wrong level's accumulator. The proposed selected-state read addresses the actual ownership error. |
| NS-05 | `reflect` selects Primary before `resume_guest` (`crates/nested/src/reflect.rs:117`). `resume_guest` then reads `*vcpu.save()` (`reflect.rs:227`) and copies shared fields back into Primary. APM distinguishes fields restored from the host save area from fields remaining from the guest. | **Validated.** The implementation loses the intended L2 CR2/DR6/PAT/SPEC_CTRL source. CR2 is the clearest small probe; retain SPEC_CTRL feature and PAT/NPT qualifications. |
| NS-09 | APM §15.5.1 distinguishes the effective-address-size-selected portion of RAX used as the VMCB address from the saved host RAX register; §15.6 restores host state on VMEXIT. | **Architectural premise validated.** Truncating the VMCB address is not permission to truncate the saved host accumulator. The report still needs its proposed actual prefixed-VMRUN comparison for hardware confirmation. |
| MSR-03 | `write_efer` uses the static mask, then LME/LMA/SVME checks (`crates/exits/src/msr.rs:296`), omitting the existing feature-derived policy. APM §3.1.7 explicitly makes LMSLE unsupported on the stated CPUID profile. | **Validated.** Feature-aware WRMSR acceptance must agree with entry validation. Do not replace AMD's LMA-different-write #GP with Intel-style ignored-write behavior. |
| MSR-04 | `write_efer` only stores and dirties control state (`msr.rs:329`); `Vcpu::soil` only changes cached-state bookkeeping (`vcpu.rs:629`). APM §15.16 explicitly names NXE/LMA/LME among VMCB paging changes requiring the VMM to flush affected guest translations. | **Validated.** Keep the report's qualification that a hardware manifestion and exact legal NXE-transition sequence remain to be tested. |
| MSR-05 | `Mtrrs::write` edits shadows (`crates/exits/src/mtrr.rs:232`); `ranges` applies completion without requesting invalidation (`msr.rs:697`). APM §5.5.3 explicitly lists MTRR WRMSR as an implicit entire-TLB invalidation. | **Validated.** A legal changed write to an inactive range is a useful way to isolate the TLB side effect from memory-type changes. See the scope refinement below. |
| MEM-05 | APM §15.25.10 explicitly documents the nested-PAE difference: PDPEs are read on demand, rather than loaded with CR3, and bad entries fault at use. | **Architectural discriminator validated.** The report appropriately identifies a fundamental SVM difference and the additional state needed for a native facade. Avoid using unsynchronized PDPE edits as the strongest proof when a legal load-time reserved-bit test exists. |

## Corrections and refinements to incorporate

1. **CTX-01 also suppresses an L1-requested VMMCALL exit.** At
   `crates/nested/src/handle.rs:134`, `hypercall::claims(vcpu.save().rax)` is
   handled before L1's requested VMMCALL intercept. A valid L1 may count or
   process every VMMCALL from L2. A PULZ-selectored call bypasses it. This is an
   architectural nested-interception consequence of the same public ABI, in
   addition to a presence oracle. Fold it into CTX-01 and cross-reference NS-02;
   do not inflate the independent-defect count. Removing the production ABI
   removes this special routing. A retained development ABI needs an explicit
   nontransparent contract.

2. **MSR-05's invalidation scope includes retained nested ASIDs.** APM
   §15.16.1 says MTRR modifications flush entries belonging to *all* ASIDs.
   The virtual operation should invalidate all contexts belonging to that
   exposed machine on the executing processor, including retained nested
   contexts, not just its currently selected primary translation. Existing
   `Vcpu::flush` already documents flush-all behavior once auxiliary blocks
   exist (`crates/vcpu/src/vcpu.rs:648`), so the report should explicitly preserve
   this property while reusing the current invalidation infrastructure. No
   independent flush framework is required by this observation.

3. **CTX-07's manual uncertainty can be removed.** The original rendered
   table resolves the specific DR0–DR3 INIT row. Retain “guest/native execution
   not performed,” but the row itself no longer needs an unresolved-spec caveat.

## Qualifications that should remain conspicuous

- **MSR-01 / GHCB:** §15.35.7 says the MSR is accessible only in guest mode and
  host-mode accesses #GP. It appears in the SEV-ES discussion. The report is
  right to distinguish missing interception from proof that every ordinary
  non-SEV SVM processor exposes it. Keep target-feature/hardware validation.
- **MSR-12 / AVIC doorbell:** the unconditional handler #GP is clear, but
  native availability under the exposed SVM-disabled/firmware-lock personality
  needs model confirmation. A legal doorbell write should not be casually
  forwarded to the physical machine as a repair.
- **CTX-03 / PMU:** APM Table 13-4 confirms HG_ONLY's physical host/guest filter.
  Use supported non-cycle events and the stated CPU model constraints. Counter
  skid is not a proof; mode-filter behavior is the intended discriminator.
- **CTX-04 / LBR:** §15.23 explicitly requires save/restore across exits or
  hardware LBR virtualization. Modern stack fields are also listed under its
  virtualization control. The report's missing-isolation claim is well founded,
  but actual returned host records still require a controlled guest test.
- **CTX-05 / IBS:** §15.38 specifies an explicit virtualization enable; it is
  different from SPEC_CTRL's automatic load/save facility. Sampling address
  leakage remains probabilistic and hardware-dependent, as the report says.
- **CTX-08 / SPEC_CTRL:** §15.37.1 describes automatic guest VMCB load/save when
  the capability exists. The source's optional-control assumption is therefore
  insufficient for initial firmware-state preservation. Do not extend this to
  the false claim that all steady-state guest SPEC_CTRL operations are broken.
- **EM-05/EM-06:** the actual iced-x86 decoder result and native F2 MOVSB result
  are stronger evidence than generic prefix assumptions. F2 STOS/LODS and
  cross-model guarantees remain untested; keep that boundary.
- **EM-07, VC-00, legacy RIP and 4-GiB span candidates:** source omission alone
  does not resolve pre-intercept exception priority, legal fetch boundaries, or
  native wrapping. Keep candidates separate from established present-day
  detectors. No new evidence in this review closes those experiments.
- **MEM-01:** absence of an L0 DMA boundary has potentially critical impact but
  requires a usable bus master and DMA domain reaching host frames. It is not
  an unconditional every-machine memory read. NPT alone cannot supply it.
- **MEM-08/09/10:** the first two are latent lifecycle defects without a current
  production caller. The high-GPA lookup issue is an arithmetic/API defect with
  restricted external reachability. None should be counted as an already-proven
  ordinary guest detector.

## Review outcome

No reviewed high-confidence finding was rejected. The most important changes
are a firmer original-manual basis for INIT/debug state, explicit nested-ABI
interception consequences, and preserving architectural all-ASID invalidation
scope. This review does not certify completeness or claim a successful Pulzar
guest reproduction. The remaining conditional findings and hardware tests are
substantive limits, not failures of the host build/test checks.
