# vTPM phases

Every task ends at the definition of done in AGENTS.md §10 (both images,
with and without `nested`, and now with and without `vtpm`; clippy; fmt;
host tests of touched crates). One logical change per commit. Guest-boot
checks need QEMU, which this host does not have — such steps are marked
**[boot]** and are owed to phase 10, never claimed earlier.

---

## Phase 0 — Groundwork

Goal: the tree can carry the work; nothing behaves differently.

| # | Task | Files |
|---|---|---|
| 0.1 | Add submodules `third_party/ms-tpm-20-ref`, `third_party/cryptography-primitives` at pinned revisions; record the pins (the ref revision must match the `MathLibraryInterface.h`/TpmBigNum layout of `.tmp/vtpm/ref`) | `.gitmodules` |
| 0.2 | `vtpm` feature on `hv-core` → `config/vtpm`; `config::VTPM` | `crates/config`, `crates/hv-core/Cargo.toml` |
| 0.3 | Crate skeletons with module docs: `tpm-guest`, `vtpm`, `drivers/tpm`; workspace members and dependencies (`object` as build-dependency of `tpm-guest`) | `Cargo.toml`, new crates |
| 0.4 | AGENTS.md: `vtpm` in the image-feature table, NASM (`C:\NASM`, `NASM` env) under host quirks, the extra build line | `AGENTS.md` |

Verify: all gates; `cargo build -p hv-core --features hv-core/vtpm` builds the empty crates.

---

## Phase 1 — TPM core on the host

Goal: ms-tpm-20-ref with our IPP backend and platform layer runs natively on
the Windows host, both IPP variants, under `cargo test`.

| # | Task |
|---|---|
| 1.1 | `build.rs`: IPP source lists and defines per variant (`k1`, `l9`) from IPP's CMake files, NASM `-f win64` for the kernels, merged-build prefixing; produce one archive with both |
| 1.2 | `build.rs`: TPM reference sources (tpm/src, TpmBigNum), `TpmConfiguration` (build switches + PC Client profile, §8.1), include paths |
| 1.3 | Platform layer C (§8.2) with host-test hooks for entropy/clock injection |
| 1.4 | `TpmToIppHash.h` + hash glue (Pack/Unpack/Duplicate for copy/export/import) |
| 1.5 | `TpmToIppSym.h` + AES glue |
| 1.6 | `BnToIppMath.c/.h`: integer functions, `BnModExp` with the constant-time path for secret exponents |
| 1.7 | ECC functions over `GFpEC` |
| 1.8 | Dispatch table + `BnSupportLibInit` (CPUID choice, runtime size checks) |
| 1.9 | Host FFI + tests: manufacture/`_TPM_Init`/`Startup`; `SelfTest(full)`; the reference's own algorithm self-tests; hash/HMAC/AES/KDF vectors; RSA 2048/3072 `CreatePrimary` + sign/verify/encrypt/decrypt; ECC P-256/P-384 sign/verify/ECDH; `PCR_Extend`/`PCR_Read`; `GetPcrPointer` import seam; failure path via `_plat__Fail` — each run with the dispatch table forced to `k1` and to `l9` (skipping `k1` on a host without it) |
| 1.10 | Host micro-benchmarks (ignored tests): RSA-2048 keygen distribution, RSA sign, ECC sign, per variant — the numbers that size `S_FORCED` |

Verify: `cargo test --release -p tpm-guest`; benchmark numbers recorded.
Exit: every test green for both variants on this host.

---

## Phase 2 — Enclave image

Goal: a freestanding image of the same code, embedded in `hv-core`.

| # | Task |
|---|---|
| 2.1 | Freestanding compile of the phase 1 sources for `x86_64-unknown-windows-coff` (§8.4 flags), our `mem*` C file |
| 2.2 | Entry stub (set RSP, zero nothing — `.bss` is zeroed by the loader — call `enclave_main`) and the mailbox loop (§2.7): `Init`, `AllocatePcrs`, `ImportPcrs`, `Lockdown`, `Execute`, `LOG` ring, `HLT` when idle |
| 2.3 | `lld-link /FIXED /BASE /ALIGN:4096 /OPT:REF`; `build.rs` reads sections and emits the segment table + mailbox layout constants shared by both sides (one header generated for C, one `const` module for Rust) |
| 2.4 | Size report against the chunk budget; decide whether `CHUNK_SIZE` must grow for `vtpm` (then `hv-loader` gets the feature too) |

Verify: host test that parses the emitted table (no overlap, page alignment,
no W+X segment, entry inside text). Exit: image builds for the UEFI target
and its size is known.

---

## Phase 3 — Extended state

| # | Task | Files |
|---|---|---|
| 3.1 | Set `CR4.OSFXSR|OSXMMEXCPT|OSXSAVE` on the BSP and every AP before its first `VMRUN` when `config::VTPM` and `XSAVE` are present | `hv-core/src/main.rs`, `paging::cpu` or `vcpu::host` |
| 3.2 | `vcpu::xstate`: `xgetbv`, `xsetbv`, `xsavec`, `xrstor` safe wrappers; `Mask` (k1/l9); area sizing from `CPUID.0DH`; 64-byte aligned per-CPU guest area | `crates/vcpu` |
| 3.3 | `Switch { in, out }` sequence of §3 as one type whose `Drop` cannot be skipped between in and out | `crates/vcpu` |

Verify: host tests for mask/size arithmetic and the in/out decision table
(guest XCR0 lacking bits of M, containing them). Exit: gates.

---

## Phase 4 — Service guest runtime

| # | Task | Files |
|---|---|---|
| 4.1 | Reserve the enclave ASID outside the guest's and the nested block | `partition/src/asid.rs` |
| 4.2 | Fixed NPT builder (eager 4 KiB leaves, per-page permissions) from `npt` entry types | `crates/npt` |
| 4.3 | Loader: frames, copy segments, zero `.bss`, stack + guards, mailbox, enclave paging (§2.3) | `crates/vtpm` |
| 4.4 | VMCB setup (§2.4), shared all-ones MSRPM/IOPM | `crates/vtpm` |
| 4.5 | `vcpu`: entering a block that is not one of the vCPU's own — a `Block` owned by the caller, snapshot set per CPU, `VMLOAD`/`VMSAVE` on that block, clean-field reset on CPU change | `crates/vcpu` |
| 4.6 | `Enclave::run_slice` (§2.5) with owner CAS and exit classification (§2.6) | `crates/vtpm` |
| 4.7 | Failure mode (§2.8): poisoned enclave, canned `TPM_RC_FAILURE` response | `crates/vtpm` |
| 4.8 | Bring-up: load the image when the CPU qualifies (§8.3), run `Init` synchronously on the BSP before the guest is entered, log the result | `hv-core/src/main.rs` |

Verify: host tests for the NPT builder (permissions, guards, nothing else
mapped) and the VMCB checker (`vcpu::check` accepts the enclave block).
**[boot]** serial shows the enclave's `Init` completing. Exit: gates.

---

## Phase 5 — Timer multiplexing

| # | Task |
|---|---|
| 5.1 | Pure model: guest timer snapshot (mode/divide/count/LVT/deadline) ↔ next expiry in TSC; min selection; hand-back decision per mode (§5) — host tests |
| 5.2 | Claimed host-timer vector + handler (marks due, `Consumed`) |
| 5.3 | `set_host_deadline`: take ownership / re-arm / release on the calling CPU |
| 5.4 | Guest reads (`TMCCT`, `TSC_DEADLINE`) and writes (LVT, divide, count, deadline, mode) while host-owned, through the existing face dispatch |
| 5.5 | Expiry: request the guest vector when its expiry passed; hand back per mode; periodic phase kept |
| 5.6 | Counter of host-deadline arms/expiries in the vlapic diagnostics |

Verify: `cargo test --release -p vlapic` covering every mode × masked ×
ownership transition. **[boot]** guest timers unaffected with a 1 ms host
deadline armed permanently on one CPU. Exit: gates.

---

## Phase 6 — Scheduler

| # | Task |
|---|---|
| 6.1 | Work state and epoch (§4.1), per-CPU flags byte, tunables |
| 6.2 | Safe point in `Exits::run` for L1 and L2 exits |
| 6.3 | HLT idle window: `park` runs `run_slice(until = !wakeable())` while work is pending |
| 6.4 | MWAIT/MWAITX intercept toggling at safe points; MWAIT exit arm with `Q_MWAIT` quantum and step-over |
| 6.5 | Nested: L0's dynamic MWAIT intercept merged into VMCB02; routing (reflect if L1 intercepts, else L0) |
| 6.6 | `vtpm` IPI; victim selection with cursor and guard; forced slice with `S_FORCED` host deadline; hand-off at slice end |
| 6.7 | `vlapic` guest-IPI counter; urgent end of a forced slice on guest IPI / NMI (U8) |
| 6.8 | Duty tick (host deadline `POLL`) driving the starvation check |

Verify: host tests for victim selection, guard, and the "continue the
slice?" predicate across all inputs. **[boot]** with a synthetic workload
(a debug hypercall that queues a long enclave computation): idle machine →
only idle windows; busy machine → forced slices rotate across CPUs, none
above 50 % duty. Exit: gates.

---

## Phase 7 — Physical TPM driver

| # | Task | Files |
|---|---|---|
| 7.1 | TPM2 table parse (control area, start method, start-method parameters, revision) | `crates/acpi` |
| 7.2 | `MSFT0101` lookup and `_DSM` start evaluation through uACPI, safe wrapper | `crates/acpi` / `hv-core/src/uacpi` |
| 7.3 | CRB protocol over `map_physical` UC mappings: locality, cmdReady, start (7 / 8 / 2), timeouts, goIdle | `crates/drivers/tpm` |
| 7.4 | Command marshalling for `GetCapability(PCRS)`, `GetCapability(TPM_PROPERTIES: STARTUP_CLEAR)`, `PCR_Read` loop | `crates/drivers/tpm` |
| 7.5 | Leave-idle with a read-only command last in the buffer | `crates/drivers/tpm` |

Verify: host tests for TPM2 parsing (real table bytes from QEMU and from an
AMD fTPM machine), command marshalling/unmarshalling, the PCR_Read
iteration. **[boot]** QEMU: PCR values logged at EBS match `swtpm`'s.
Exit: gates.

---

## Phase 8 — Takeover and the CRB device

| # | Task | Files |
|---|---|---|
| 8.1 | NPT/partition "backed page" region kind (§6.2) | `crates/npt`, `crates/partition` |
| 8.2 | Geometry mirroring (§6.1): which pages, canonical values, effective sizes | `crates/vtpm` |
| 8.3 | Register model and canonicalization as pure functions over a page image (§6.3), with atomics at the page | `crates/vtpm` |
| 8.4 | Poller: Ready/Idle/locality state machine, START snapshot → mailbox `Execute`, cancel forwarding, inert locality pages | `crates/vtpm` |
| 8.5 | Takeover sequence in `Firmware::handed` after `ethernet::adopt`, before `apic::start`: physical reads (phase 7) → `AllocatePcrs` → `ImportPcrs` → `Lockdown` → back pages (one barrier) → arm duty tick. Fail open at every step | `crates/exits/src/firmware.rs`, `crates/vtpm` |
| 8.6 | Map the CRB frames into the enclave's `CRB_WINDOW` | `crates/vtpm` |

Verify: host tests of the register model against the PTP state diagrams
(every register, every write the guest may make, racing writes via the
atomic paths), geometry for both layouts. **[boot]** QEMU Windows 11: TPM
shows ready in `tpm.msc`; Linux: `tpm2_pcrread` equals the values logged at
EBS; `tpm2_getcap`, `tpm2_createprimary`. Exit: gates.

---

## Phase 9 — Observability and tuning

| # | Task |
|---|---|
| 9.1 | Census: commands, latency (START seen → START cleared), idle-window vs forced time, slices per CPU, urgent ends, MWAIT quanta, tick cost |
| 9.2 | `VTPM_DUMP` hypercall + `tools/debug-dump` view (wire version bump), if the user wants it |
| 9.3 | Measure and set `POLL`, `T_STARVE`, `S_FORCED`, `Q_MWAIT` |
| 9.4 | Optional fast paths, each only with a measurement behind it: bulk AES modes through IPP mode functions; IBPB on guest→enclave switch (OQ6) |

---

## Phase 10 — Validation

QEMU `tpm-crb` with Windows 11 (TPM ready, Hello PIN setup within a boot,
measured-boot log consistent) and Linux (`tpm2-tools` suite, kernel IMA);
an AMD machine with fTPM (start method 2) and one with AVX2 only (`l9`); a
stress run of continuous `CreatePrimary` under CPU-bound load checking guest
latency stays bounded by `S_FORCED`.
