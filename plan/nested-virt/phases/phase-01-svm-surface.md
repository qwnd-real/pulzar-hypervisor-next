# Phase 1 — The SVM surface L1 sees

**Goal.** With `NESTED = true` (test builds), L1 sees an SVM-capable machine
and every SVM instruction and register behaves architecturally, except that
`VMRUN` — after performing *all* of its fault checks and VMCB12 validation —
always completes with `VMEXIT_INVALID`. An L1 hypervisor therefore loads,
enables SVM, and fails cleanly when it starts a guest. With `NESTED = false`
nothing changes.

**Prerequisites.** Phase 0.

## Tasks

| # | Task | Files |
|---|---|---|
| 1.1 | Reserve the L2 ASID block at bring-up (`Asids::take_block`, `AsidBlock`), `Partition` holds it | `partition/src/asid.rs`, `lib.rs`, `hv-core/src/main.rs` |
| 1.2 | `Nested::new` per CPU (no slots yet), `Exits.nested` when `NESTED` | `nested/src/lib.rs`, `exits/src/lib.rs` |
| 1.3 | CPUID: Fn8000_000A rewritten from `Advertised`; Fn8000_0001_ECX[SKINIT] cleared; Fn8000_001F SEV-family bits cleared (`architecture.md` §3.1, DEC-14) | `exits/src/cpuid.rs`, `nested/src/advertise.rs` |
| 1.4 | Virtual EFER.SVME, VM_CR (SVMDIS/LOCK semantics, R_INIT/DPD/DIS_A20M stored), VM_HSAVE_PA (from 0.1), SVM_KEY; reset on INIT/startup. EFER write faults the code does not enforce today (`current-state.md` S3): `#GP` for setting SVME while virtual VM_CR.SVMDIS = 1, for an LMA change, and for EnhancedTlbi unless advertised | `exits/src/msr.rs`, `nested/src/virtual_svm.rs` |
| 1.5 | L1 `VMLOAD`/`VMSAVE` emulation against VMCB01's VMLOAD set; then enable hardware VMSAVE-virt in VMCB01 when present, toggling the intercepts with virtual SVME; `exits::npf` recognizes a VMSAVE-virt operand outside ordinary RAM (VMLOAD/VMSAVE at L1's RIP) and applies the §10 rule instead of the device path (`architecture.md` §4.1) | `nested/src/svm_insn.rs`, `hv-core/src/main.rs` (`virtualize`) |
| 1.6 | L1 `STGI`/`CLGI`: VGIF (clear intercepts while SVME = 1) or software GIF | `nested/src/svm_insn.rs`, `nested/src/virtual_svm.rs` |
| 1.7 | `inject`: GIF term in `window_open`, `interrupts_unmasked`, NMI injection; STGI intercept for an NMI owed at GIF = 0 without vNMI; `Exits::wakeable` GIF term | `inject/src/lib.rs`, `exits/src/lib.rs` |
| 1.8 | L1 `INVLPGA` through the affine map; `SKINIT` → `#UD`; non-pulzar `VMMCALL` → `#UD`, and a stale or out-of-place portal notification → `#UD` instead of stopping the vCPU (pulzar selectors and live portal notifications unchanged) | `nested/src/svm_insn.rs`, `nested/src/asid.rs`, `exits/src/lib.rs` |
| 1.9 | `VMRUN`: steps 1–5 of `architecture.md` §5 (faults, the DEC-31 guard against a `VMRUN` before the portal has handed over, capture, VMCB12 resolution, full validation NE-1…NE-26 through `validate.rs`), then emulated `VMEXIT_INVALID` (§6.4) in every case | `nested/src/vmrun.rs`, `validate.rs`, `reflect.rs` (invalid path only) |
| 1.10 | `tools/nested-probe`: UEFI test application skeleton (serial reporting, test registry, per-CPU runner) + `cargo xtask run --probe` staging (hv-loader feature `probe-guest`, `testing-and-benchmarks.md` §2.1, §7.1) | `tools/nested-probe/`, `crates/xtask/` |
| 1.11 | Probe suite "surface": every row of `architecture.md` §4.1 and §3.2, all NE checks as negative tests (each must yield `VMEXIT_INVALID`, `#UD` or `#GP` exactly as specified), GIF gating of interrupts to L1 (CLGI; send self-IPI; no delivery until STGI) | `tools/nested-probe/src/surface/*` |

## Verification

- Probe suite "surface" passes on QEMU (nested KVM host) and on the reference
  machine.
- Linux with `kvm_amd`: module loads, `/dev/kvm` exists, starting a VM fails
  with a VMRUN error (expected in this phase), host remains healthy.
- `NESTED = false` build: phase-0 regression checks pass unchanged.
- Hardware probes P-1 (VM_HSAVE_PA = 0) and P-2 (VMCB after VMEXIT_INVALID)
  are run on the reference machine at L0 level and the emulation adjusted to
  match (`testing-and-benchmarks.md` §2.7).

## Exit criteria

Probe "surface" green; `VMRUN` never enters anything; no regression with
nested off.
