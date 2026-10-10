# Guest correctness fixes

Completed on 10 October 2026. The original audit in REPORT.md describes revision
97faccae85a4481beb1d1ec7952d50cea177ef37; this file records the subsequent fixes.

| Requested issue | Commit | Result |
|---|---|---|
| Malformed EVENTINJ / NS-01 | `aa9bc58` | Exception-type vector 2 is rejected before nested entry. Tests also cover every reserved TYPE encoding, the valid-bit-clear case, actual NMI injection, and validation with cached saved state. |
| NS-03 | `763a0bc` | Intercepted SVM instructions take their operand from the selected guest's RAX, so L2 no longer uses L1's RAX. |
| NS-05 | `25b0c9d` | Nested return reads the exited L2's shared state before selecting L1. This preserves the state VMRUN does not restore, including the applicable CR2, DR6, SPEC_CTRL and PAT behavior. |
| MSR-03 | `48cfa83` | EFER writes are checked against the existing feature-aware processor/nested mask before virtual SVME state changes. Unsupported bits fault; existing LME/LMA transition checks remain. |
| APIC-02 | `b0ed0c7` | Software exits preserve the full TPR byte. Explicit CR8 writes clear subpriority, with native CR8 handling retained under AVIC. |

## APIC-02 details

The software model now owns the complete TPR byte. Ordinary exits no longer
overwrite it with the four-bit V_TPR field. Software-mode CR8 writes are
intercepted and use the same handler as nested shared-controller accesses.
The handler reads the selected guest's register, uses a 32-bit source outside
64-bit code, and retires only a successful access. AMD alternate LOCK MOV CR8
encodings are decoded through iced-x86's AMD profile, including the fallback
used when hardware supplies no next RIP.

AVIC handles CR8 writes natively. Promotion validates the planned control state
and removes the software CR8 intercept only after fallible preparation succeeds.
The post-reconciliation entry policy uses actual primary AVIC state. Every
primary entry mirrors the authoritative TPR class into V_TPR, including return
from an L2 that changed the shared controller.

Intercepted MMIO and x2APIC TPR reads use the model byte imported at the exit.
Emulated TPR writes update the model and mirror the masked byte into provisioned
backing, so a pending acceleration transition cannot restore an older TPR value.
Reset and raw state-import setters remain separate from guest writes.

The CR8 intercept is necessary for exact software-mode behavior: with TPR=0x35,
an unrelated exit and MOV CR8,3 both leave V_TPR=3. The former must retain 0x35;
the latter must produce 0x30. V_TPR alone cannot distinguish them. The guest can
detect the old bug with a privileged TPR write/read through APIC MMIO or x2APIC
MSR 0x808. Reading CR8 alone does not expose the mismatch. This is a readback
contract failure even when ordinary class-based interrupt admission is unchanged.

## Validation

Each commit passed the required image builds and Clippy checks for default,
nested, vTPM, and nested+vTPM configurations, workspace Clippy, formatting, and
release-mode host tests for the touched crates. No dependencies or lint
exceptions were added. The final tracked working tree was clean.

| Fix | Host tests passed | Final check logs |
|---|---:|---|
| EVENTINJ | 117 | `fix-eventinj/` |
| NS-03 | 28 | `fix-ns03/` |
| NS-05 | 71 | `fix-ns05/` |
| MSR-03 | 129 | `fix-msr03/` |
| APIC-02 | 707 | `fix-apic02/` |

The APIC run covers 223 emulate, 32 exits, 71 nested, 48 vcpu, and 333 vlapic
tests. Relevant additions exercise AMD CR8 decoding and software fetch,
architectural source widths, backing-byte preservation, selective CR8 intercept
changes, and prospective AVIC validation without weakening actual-entry rules.

No privileged guest boot or hardware probe was run. Host tests do not execute
the actual VMRUN/CR8/AVIC transition sequence; the project cannot construct a
live Vcpu in its host test environment. NS-03's selected-register fix and
NS-05's selection order were source-reviewed, with the existing host suites
passing, rather than tested using a fabricated live Vcpu.

## Additional existing issue: stale backing PPR

This was found while reviewing APIC-02 and is not fixed by these commits.
Emulated backing TPR writes and software ISR changes do not consistently
refresh backing PPR. A concrete source-level case is an accelerated L1 running
a non-AVIC L2: L2 can change the shared TPR through emulation and read PPR
before L1 runs again, while the backing PPR still describes the old state.

Relevant paths are `backing_write_task_priority`, `take_deliverable`,
`end_of_interrupt`, and `msr_read` in
`crates/vlapic/src/avic/activation.rs`, plus the MMIO backing-register reader.
The existing `highest_deliverable` path already computes priority from current
TPR and the highest backing ISR vector.

A complete follow-up should either compute intercepted PPR reads from the
authoritative TPR and ISR or refresh backing PPR after every relevant TPR/ISR
mutation, reusing the existing priority calculation. Updating PPR only after
TPR writes would leave the ISR cases unresolved. Hardware validation should
include a sequence of L2 exits before L1 re-entry and both APIC interfaces.
