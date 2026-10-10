# Phase 0 — Scaffolding and prerequisites

**Goal.** Put every structural piece the fast path needs in place, and fix the
one existing isolation gap nested work depends on, with **no change in guest
behavior**. After this phase the world switch already has its final shape,
`Vcpu` can hold more than one control block, and the routing/advertisement
logic exists as tested pure code.

**Prerequisites.** None. `config::NESTED` stays `false`.

## Tasks

| # | Task | Files | Notes |
|---|---|---|---|
| 0.1 | Intercept `VM_HSAVE_PA` (0xC001_0117) in every configuration and answer it from a per-vCPU virtual value with the architectural `#GP` rules (bits 11:0 ≠ 0, address ≥ 2^PA) | `vcpu/src/vcpu.rs:87-96` (`INTERCEPTED_MSRS`), `exits/src/msr.rs` (`Hidden::HostSave`) | Today the guest reaches the physical register (`current-state.md` security findings). Separate commit, area `vcpu`/`exits`. The same virtual value becomes L1's VM_HSAVE_PA in phase 1 |
| 0.2 | `config::NESTED: bool = false` | `crates/config/src/lib.rs` | |
| 0.3 | Rename `exits/src/nested.rs` → `npf.rs` | `crates/exits/src/{lib.rs,nested.rs}` | pure rename commit; the module handles nested *page faults* and its name collides with the new crate |
| 0.4 | Switch: `Block.vmrun_target`; asm per `hot-path.md` §2 (+4 instructions); const assert it stays in the block's second line; `Vcpu::run` sets `vmrun_target` to the selected block (always VMCB01 in this phase) | `vcpu/src/switch.rs`, `vcpu/src/vcpu.rs` | disassembly diff recorded in `analysis/` |
| 0.5 | Auxiliary control blocks: `BlockId`, `create_auxiliary`, `select`, `selected`, `primary_control/_mut`, `primary_save/_mut`, `soil_block`, `flush_block`; per-block `Entry`; `flush()` → `01h` once any auxiliary exists; `release` frees them | `vcpu/src/vcpu.rs` | nothing creates an auxiliary yet; unit tests on the bookkeeping (Entry per block, flush rules) |
| 0.6 | Caller audit: every use of `Vcpu::control()/save()` classified into three categories — "L1 only" (switch to `primary_*`), "whichever level is running" (keep), and "level-independent state" (the VMLOAD set → `vmload_set()`, L1's TSC domain → `tsc_offset()`/`guest_timestamp()` pinned to VMCB01; `architecture.md` §2); add those accessors; the audit table goes into `analysis/` | `inject`, `vlapic` (AVIC reconcile/hand-over/observe, APIC timer), `exits`, `emulate` (segment bases), `memory::Addressing::from_vcpu`, `partition` | behavior identical because only the primary is ever selected |
| 0.7 | `vcpu::invalid::check` takes `&Limits`; `Limits::host()`; existing `validate()`/`describe()` unchanged in output | `vcpu/src/invalid.rs` | prerequisite for validating VMCB12 against L1's view |
| 0.8 | `svm` additions: `InterceptBitmap`, `ControlArea::intercept_bitmap()`, `ExitCode::index()`, const assertions exit code = intercept bit for every named code < 0xC0, `TlbControl::from_raw` (reserved → FlushAll), `VmcbView` (volatile per-field reads), `copy_vmload_set`, `NestedPageFault` builder | `crates/svm/src/*` | unit tests for each |
| 0.9 | `nested` crate skeleton with the pure parts: `route.rs` (`Route`, `L0_OWNED`, `CONDITIONAL`, `route()`), `advertise.rs` (`Advertised`, `ADVERTISABLE`, CPUID answers), `virtual_svm.rs` (MSR rules), `asid.rs` (affine map arithmetic) | `crates/nested/` (new workspace member), root `Cargo.toml` | host unit tests; not referenced by `exits` yet |
| 0.10 | Measurement: optional cycle probes (RDTSC in Rust right after `switch::enter` returns and right before it is called, accumulated per exit code in the census) behind a compile-time constant in `config` (`MEASURE_EXITS = cfg!(feature = "measure-exits")`); lands first (see Order) | `vcpu/src/vcpu.rs`, `exits/src/census.rs` | off by default; used by every later phase's benchmarks |

**Order.** Task 0.10 (cycle probes) lands first and is measured on the
unchanged hypervisor; that measurement is the `phase-0-pre` baseline every
later regression check compares against (`testing-and-benchmarks.md` §5).
Task 0.1 is independent and may land at any point (it is also offered as a
separate fix).

## Verification

- `cargo build`, `cargo clippy --all-targets`, `cargo fmt --all -- --check`:
  zero warnings (AGENTS.md §9).
- Unit tests: new tests in `svm`, `vcpu` (block bookkeeping, `Entry` per block,
  flush promotion), `nested` (routing table construction and lookup for every
  code in `exit-routing.md`, advertisement masks, virtual MSR rules, ASID map).
- Disassembly of the release switch: exactly the four added instructions of
  `hot-path.md` §2 (checked with the `analysis/` scripts).
- QEMU (`cargo xtask run`): Windows and Linux guests boot and run as before;
  exits/second and the `MEASURE_EXITS` per-code cycle means within noise of the
  `phase-0-pre` baseline (`testing-and-benchmarks.md` §5).
- Guest test for 0.1: `rdmsr 0xC0010117` returns the virtual value;
  `wrmsr` with bits 11:0 set → `#GP`; the physical register is unchanged
  (read by the hypervisor after the guest's write).

## Exit criteria

All of the above pass; `NESTED = false`; no guest-visible change except
VM_HSAVE_PA no longer reaching hardware.
