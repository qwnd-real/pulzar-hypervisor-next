# Instruction and software-memory resolution record

This record accompanies the instruction chapter of
`virtualization-observability-audit.md`. It separates implemented corrections
from architectural questions and hardware validation that remain open.

## Verification environment

The pinned `nightly-2026-07-23` toolchain builds both firmware applications.
Native Windows code generation for the existing interrupt handlers encounters
the upstream LLVM Windows-unwind failure described by
<https://github.com/rust-lang/rust/issues/139679>. Those handlers and the pinned
toolchain remain unchanged.

Required gates run with process-local `PATH` and `LIBCLANG_PATH` including
`C:\Program Files\LLVM\bin`, and `CC=clang`:

```text
cargo build -p hv-core -p hv-loader
cargo clippy --all-targets
cargo fmt --all -- --check
```

Native tests use `--target x86_64-pc-windows-msvc`, linker-plugin LTO, the pinned
toolchain's `rust-lld.exe`, `AR=llvm-ar`, and `CFLAGS=-fno-lto`. LTO discards
unused interrupt bodies before their faulty native unwind generation. No
tests or functionality are disabled. Logs and the verification script are
local, ignored files under `tmp/`.

The Windows host runs Hyper-V on a Ryzen 7 7800X3D. Its probe results are
Hyper-V-host observations, not bare-metal AMD or Pulzar differential evidence.
QEMU, WSL, and Docker were unavailable. No privileged Pulzar boot validation
has been performed.

## Changes and evidence

| Finding | Confirmed issue and disposition | Commit | Verification and limits |
|---|---|---|---|
| I1 | Unify CPUID/MSR/HLT/VMMCALL completion through capability/exit-class nRIP validation and full fallback decoding before effects. Accept supplied zero. Legacy sequential rollover remains open; its existing arithmetic was not replaced with an unverified rule. | `c075813` | Redundant prefixes and failed decoding tested in real, protected, compatibility and 64-bit modes. AMD APM2 15.7.1 defines supported nRIP exits and supplies no zero sentinel. Exact legacy boundary behavior still requires stronger AMD evidence or a privileged probe. |
| I2 | Capture debug controls before effects; clear RF and consume interrupt shadow only on completion; preserve TF, report DR6, queue data/single-step traps and stop unshadowed REP at debug boundaries. Pending injected events wake HLT. | `0496ced` | 596 relevant native tests pass, including exact REP register/memory/device counts and debug status. AMD APM2 3.1.6, 13.1.1, 13.1.4, 15.20 and 15.21.5 support the modeled rules. Actual SVM event-entry effects, shadowed partial-REP scheduling and deferred breakpoint state remain hardware-unverified. Upper Address Ignore tagged addresses are not covered by the existing translation or debug matcher. |
| I4 | Ordinary operands incorrectly required adjacent physical backing. Translate split RAM pages independently while retaining device-span restrictions. | `ac931f9` | Scattered backing, missing second pages, memory values and device transaction counts tested. Concurrent guest remapping between planning and execution remains a limitation. |
| I5 | Enforce guest permissions and reserved paging bits; separate introspection from data/fetch accesses and service buffers; capture guest PKRU when enabled. | `edadb11`, `f32ada4` | Tests cover every paging level and leaf, CPL/WP/NX/SMEP/SMAP/PKRU and reserved bits. SMEP fetch-error encoding is corroborated by KVM, QEMU and kvm-unit-tests; the reviewed AMD error-code paragraph omits that case. Live privileged PKRU capture and full CPL3 hypercall execution remain hardware-unverified. No new third-party dependency: memory adds direct edges to existing processor/vcpu crates. |
| I6 | Update A/D bits atomically, retry after PTE replacement, and record admitted device accesses for every REP element. Raw table loads accept read-only backing; locked replacements preserve mixed-width guest concurrency. Preflight/introspection do not fabricate accesses. | `82b03cc`, `a2e34c2`, `8e86281` | All paging modes/leaf sizes, denied writes, replacement/revocation races, device touch direction/count, fault-before-callback, CAS success/failure and range tests. Exact native first-access MMIO ordering remains hardware-unverified. Table and ordinary-memory access share the raw boundary because retaining Rust atomic references on either path would still forbid valid overlapping guest widths. |
| I7 | Segment limits/types and later REP elements were unchecked. Validate complete spans and every cached REP element; preserve #SS versus #GP. | `1d82382` | Real, protected 16/32-bit, compatibility, 64-bit, expand-down, partial REP and transaction-count tests. AMD APM2 4.1, 4.10, 4.12 and 4.13 distinguish cached access checks from descriptor-load checks. Intra-operand linear rollover across 4 GiB remains unverified; initial address-width rules alone do not establish it. |
| I8 | Cached REP linear addresses ignored wrapped indices. Recompute architectural addresses before reusing the cache. | `8565b05` | Both directions and non-page-aligned bases tested across decoded address widths. No native segmented differential run. |
| I9 | Preserve typed #PF metadata and #SS/#GP/#AC through scalar, REP, decode and exit paths; retain RIP on faults. Recheck backing write permission and propagate discarded/partial writes truthfully. | `c8f81ab`, `f32ada4` | Access-width/alignment controls, fault codes/addresses, flags, partial REP state and device counts tested. AMD APM2 Table 8-9 permits implementation-specific ordering within the data-fault priority group. Real concurrent NPT remapping and partial backing writes were reviewed but not directly exercised on hardware. |
| I10 | Prove actual host RAM mapping before direct-map access and clip at each page. Unknown non-RAM returns a policy error. | `dba6fae` | Missing, mismatched and out-of-window host mappings tested without dereferencing them. Generic passthrough-MMIO transaction policy remains unresolved; this correction establishes safe rejection, not complete device semantics. |
| I11 | Device access-shape rejection is confirmed; native support depends on the actual device. Existing `Capability::split_vectors` already permits an explicit ordered pair of quadword transactions. | Evidence only | Existing capability and recorder tests verify admitted shapes and counts. No hardware/specification basis establishes all unaligned or vector shapes for the attached NVMe/Ethernet devices. No blanket capability expansion is justified. |
| I12 | Replace shared-RAM byte copies and Rust atomic references with exact-width MOV, opaque span copies and locked table replacements. Preserve aligned scalar and contained misaligned word/doubleword atomicity without widening accesses. | `8e86281` | Eight paging regressions cover immutable reads, exact ranges/neighbors, CAS, aligned/misaligned concurrency and narrower loads overlapping wider stores. Concurrent tests use foreign OS mappings rather than Rust allocations. Production UEFI emitted code contains the expected MOV widths, REP MOVSB and LOCK CMPXCHG. AMD APM2 7.3.2 supplies the hardware guarantee; finite Hyper-V-host stress tests do not prove every interleaving or Pulzar multi-vCPU behavior. |
| I13 | Normalize ignored CS.base, fetch only decoder-requested bytes with execute permissions and code-segment checks, and preserve required-byte faults. Correct overstated instruction-identity claims. | `ea0ab14`, `8a01ae1` | Mode transitions, execute-only CS, page/segment/canonical boundaries, typed required-byte faults, unchanged registers/flags/RIP and zero device transactions tested. AMD APM2 4.5.3, 4.12.1 and 15.8.4 support the corrections. Fallback requires stable bytes; hardware assist format does not promise an atomic original snapshot. iced can request extra bytes for malformed encodings, so concurrent modification and invalid-byte fault priority remain limitations. |
| I14 | Five-level paging was recognized but rejected by the walker. Add fifth-level traversal and 57-bit canonical checks. | `d8748be` | Four/five-level hierarchy, leaf sizes and missing-entry tests. No LA57-capable AMD guest boot. |
| I15 | Require EFER.LMA and CS.L together for 64-bit decoding and segmentation. No confirmed non-64-bit GPR zero-extension defect; retain F2 prefix question. | `63fafe4` | Truth-table, legacy CS.L with nonzero CS.base, INC decoding and segment-limit regressions pass. AMD APM2 3.1.7, 4.8.1 and 15.5.1 establish the mode predicate. AMD APM3 Appendix B.1 makes upper halves undefined/inaccessible outside 64-bit code. F2 MOVS/STOS/LODS executed in the Hyper-V-host probe; that does not establish a universal AMD guarantee. Legacy RIP rollover remains under I1. |

Prerequisites: `619d49d` repairs the existing Ethernet Clippy failures without
changing behavior or lint levels. `80178d6` ignores local audit documents;
`tmp/` was already ignored. The pre-existing `.empryo` ignore edit remains
outside these commits.

`bd6e035` corrects generated uACPI documentation: indented C examples and
prose are explicitly marked as non-Rust text. The upstream header content is
preserved and Rust doc tests remain enabled.

Final verification on 2026-09-30, including the final committed memory change:

```text
cargo build -p hv-core -p hv-loader
cargo build -p hv-core -p hv-loader --features hv-core/quiet,hv-loader/quiet
cargo clippy --all-targets
cargo fmt --all -- --check
cargo test --workspace --exclude hv-core --exclude hv-loader --target x86_64-pc-windows-msvc
```

All commands pass with zero warnings. Native tests use the linker-LTO
environment described above: 847 tests pass, none fail or are ignored, and all
doc-test runs pass. Logs are `tmp/audit-final-pass-*.log`. The Windows-only
paging test dependency uses the already-locked windows-sys 0.61.2 to allocate
foreign memory; no new third-party runtime dependency or lint exception was
introduced. No source, pin, or configuration change works around the existing
Windows interrupt-handler compiler defect.

## Explicit exclusions and remaining validation

I3 remains excluded and unresolved. Unsupported ADD/TEST/CMP, atomic and vector
instruction families have not been added. Existing unsupported-instruction
fallback behavior must not be mistaken for an architectural exception model.

Unit tests verify the implemented model, register/flag changes, faults,
memory effects and mock device transaction counts. They do not establish
undocumented hardware behavior, exact native MMIO fault ordering, or
cross-vCPU hardware atomicity. Those require paired native/Pulzar probes.

Origin fetch and push destinations are
`https://github.com/qwnd-real/pulzar-hypervisor-next`. This is local Git
configuration, separate from tracked commits. Nothing has been pushed or
tagged, and existing history has not been rewritten.

There are 19 local commits after the original `3f25ab7` baseline. The only
remaining tracked worktree differences are the pre-existing `.empryo` ignore
entry and the intentional README removal. Neither is included in these
commits. No docs or tmp path was staged; this resolution record remains local
and ignored.
