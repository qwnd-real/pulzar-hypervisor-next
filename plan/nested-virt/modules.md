# Modules

Every new and modified crate/module, its data structures, its interface, and
its dependencies. Signatures are Rust sketches: names and shapes are binding,
exact generic plumbing is left to the implementer as long as the hot-path
properties of `hot-path.md` hold. Every new module follows AGENTS.md: a `//!`
doc, `///` on public items, `// SAFETY:` on every `unsafe` block, no panics on
the runtime path (`Result` everywhere), newtypes instead of bare integers.

## 0. Dependency graph (new edges in **bold**)

```
svm ◄── vcpu ◄──────────────┐
 ▲                          │
 │   npt ◄── memory ◄── partition ◄── **nested** ◄── exits ◄── hv-core
 │    ▲        ▲                        │ │ │ │
 │    └────────┴────────────────────────┘ │ │ └── **inject**, **vlapic**
 │                                        │ └──── **emulate**
 └── processor                            └────── config
```
(`memory` already depends on `npt` — `Physical::new(&npt, …)`,
`partition/src/lib.rs:394`. So the composed-table *mechanism* lives in `npt`
and the composition *policy*, which needs `memory`'s walker, lives in
`nested`; nothing in `npt` calls `memory`.)

`nested` sits exactly where L1-level policy and L2 mechanism meet: above
`vcpu`/`partition`/`npt` (mechanism) and `inject`/`vlapic` (L1's events),
below `exits` (the loop). Nothing below `nested` learns that nested
virtualization exists except through the generic additions listed below
(auxiliary control blocks in `vcpu`, a second tree instance and a new
protection kind in `npt`, a nested walk policy in `memory`).

---

## 1. `config` (modified)

```rust
/// Whether the guest may use AMD's virtualization extension itself.
pub const NESTED: bool = cfg!(feature = "nested");
```
Still a compile-time constant (DEC-23), switched by a cargo feature so test
builds need no source edit; the feature is off by default until phase 7. Everything nested-specific is gated on it
at bring-up; the runtime never tests it on a hot path (the per-CPU
`Nested::enabled()` bit is what the loop reads).

---

## 2. `vcpu` (modified)

### 2.1 Auxiliary control blocks (`vcpu.rs`)

```rust
/// Which control block the next entry runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BlockId { Primary, Auxiliary(u8) }

impl Vcpu {
    /// Allocates a control block this vCPU may enter instead of its own,
    /// zeroed, with nothing cached (clean = 0) — the VMCB02 of a slot.
    pub fn create_auxiliary(&mut self, frames: &mut Frames, window: DirectMap)
        -> Result<BlockId, VcpuError>;
    /// Chooses the block the next entry runs. The VMLOAD/VMSAVE target stays
    /// the primary block (architectural pass-through, DEC-04).
    pub fn select(&mut self, block: BlockId);
    pub fn selected(&self) -> BlockId;
    /// The selected block (what `control()`/`save()` already return).
    pub fn control(&self) -> &ControlArea;           // semantics change: selected
    pub fn save(&self) -> &SaveArea;                 // semantics change: selected
    /// Always the primary block (VMCB01).
    pub fn primary_control(&self) -> &ControlArea;
    pub fn primary_control_mut(&mut self) -> &mut ControlArea;
    pub fn primary_save(&self) -> &SaveArea;
    pub fn primary_save_mut(&mut self) -> &mut SaveArea;
    /// Clean bits of a specific block (the primary's are soiled while an
    /// auxiliary is selected, e.g. by the reflect path).
    pub fn soil_block(&mut self, block: BlockId, groups: CleanBits);
    /// The VMLOAD set (FS/GS/TR/LDTR, KernelGsBase, STAR, LSTAR, CSTAR,
    /// SFMASK, SYSENTER_*): always VMCB01's fields, whichever block is
    /// selected (DEC-04). Never the physical registers during exit handling.
    pub fn vmload_set(&self) -> VmloadSet<'_>;
    pub fn vmload_set_mut(&mut self) -> VmloadSetMut<'_>;
    /// L1's timestamp domain (VMCB01's offset), whichever block is selected.
    pub fn tsc_offset(&self) -> u64;                 // semantics pinned: primary
    pub fn guest_timestamp(&self) -> u64;            // semantics pinned: primary
    /// A partition-wide flush: once any auxiliary block exists, the next entry
    /// of whichever block publishes TLB_CONTROL=01h (DEC-08).
    pub const fn flush(&mut self);
    /// This block's own ASID flush on its next entry (L1 TLB_CONTROL/INVLPGA).
    pub fn flush_block(&mut self, block: BlockId, command: TlbControl);
}
```

- `Vcpu` gains `aux: [Option<Aux>; 4]` with `Aux { vmcb: NonNull<Vmcb>, phys,
  entry: Entry }`, `selected: BlockId`, `any_aux: bool`.
- `run` publishes the *selected* block's `Entry` and passes its physical
  address as `vmrun_target`.
- Every existing caller of `control()/save()` runs only while the primary is
  selected (routing guarantees it, I-6); the audit list of callers is in
  `current-state.md` and is a phase-0 task.
- `release` releases auxiliary frames too.

### 2.2 World switch (`switch.rs`)

`Block` gains `vmrun_target: u64` placed after `snapshot` (still inside the
second cache line; the const asserts at `switch.rs:316-327` get a fourth:
`offset_of!(Block, vmrun_target) < 2 * CACHE_LINE`). `enter(block, vmcb01)`
keeps its signature; the asm changes exactly as in `hot-path.md` §2 (+4
instructions). The `# Safety` contract adds: `vmrun_target` must be the
primary block or an auxiliary block of this vCPU, each satisfying today's
conditions.

### 2.3 Entry checks (`invalid.rs`)

```rust
/// What the rules are judged against: the host's limits, or L1's view.
pub struct Limits { pub physical_bits: u8, pub features: SvmFeatures, pub cpuid: CpuFeatures, pub avic: AvicLimits }
pub fn check(control: &ControlArea, save: &SaveArea, limits: &Limits) -> Option<Invalid>;
```
Today's `check(control, save, bits, AvicLimits)` (`invalid.rs:317`) becomes
this with `Limits::host()`; the nested validator passes `Limits` from
`Advertised`. New `Invalid` variants for the mode-dependent checks it does not
yet make (CR3/CR4/EFER bits by mode and CPUID, CET/SSP rules, PAE PDPEs,
EVENTINJ mode rules, vNMI-without-NMI-intercept, ASID ≥ limit): these are
added here, not in `nested`, because they are the architecture's rules and
`Vcpu::validate` benefits from them as well.

---

## 3. `svm` (modified, pure data)

| Addition | Where | Purpose |
|---|---|---|
| `InterceptBitmap([u64; 3])` + `ControlArea::intercept_bitmap()` | `intercept.rs` | the six intercept words concatenated (DEC-05) |
| const assertions `ExitCode::X.0 == bit position of X's intercept` for every named code < 0xC0 | `exit.rs` | the property routing relies on, proven at compile time |
| `ExitCode::index() -> Option<(usize, u64)>` | `exit.rs` | word/bit for codes < 0xC0 |
| `SaveArea::VMLOAD_SET` description + `copy_vmload_set(from, to)` | `save.rs` | VMLOAD/VMSAVE emulation (DEC-04/15) |
| `TlbControl::from_raw(u8) -> TlbControl` mapping reserved → `FlushAll` | `intercept.rs` | A-26 |
| `CleanBits` group documentation of every field it covers (Fig. 15-4) | `clean.rs` | merge per group (DEC-09) |
| `NestedPageFault` builder for synthesized EXITINFO1 | `exit.rs` | reflect NPF (`nested-npt.md` §7.1) |
| `VmcbView<'a>` read-only accessor over a `&'a Vmcb` that reads each field with `read_volatile` | `vmcb.rs` | reading VMCB12, which L1 may write concurrently (A-23): each field read once, no torn assumptions |

No behavior; unit tests for every addition (the crate already has
compile-time layout assertions).

---

## 4. `memory` (modified)

```rust
/// How an access is judged at the nested level: all accesses are user
/// accesses, walks of the level-below's page tables are writes, NX honored
/// only when the outer hypervisor enabled it.
pub struct NestedPolicy { pub nxe: bool, pub physical_bits: u8 }
pub fn walk_nested(physical: &Physical<'_>, format: NptFormat, root: PhysAddr,
                   address: u64, access: NestedAccess, policy: NestedPolicy,
                   visit: impl FnMut(TablePage)) -> Result<NestedLeaf, NestedFault>;

/// L2's physical memory as L2 sees it: L1's NPT walked in software, then L1
/// memory through the partition's view. What emulation of an L2 instruction
/// reads and writes through (DEC-18).
pub struct Composed<'a> { physical: Physical<'a>, root: PhysAddr, format: NptFormat, policy: NestedPolicy }
impl GuestPhysical for Composed<'_> { … }   // same trait `Linear` is built on
```
`walk_nested` reuses the existing per-mode walkers (`walk/long.rs`,
`pae.rs`, `legacy.rs`, five-level in `mod.rs`) with the nested policy instead
of `Addressing`'s CPL/WP/SMEP/SMAP/PKRU checks, and sets A/D through the
existing atomic `replace32/64` accessors. `visit` reports each table page
walked (for tracking). If `Linear` is currently hard-wired to `Physical`, it
is made generic over a small `GuestPhysical` trait with `Physical` and
`Composed` as its two implementations (monomorphized; no dynamic dispatch on
the L1 path).

---

## 5. `npt` (modified)

### 5.1 Additions to the partition tree

- `Entry::Leaf` memory-type field (PAT/PCD/PWT), default WB → encodes as today.
- `Protection::WriteTracked` for `Npt::protect`-style splitting; `Outcome::Tracked
  { page }` from `Npt::fault` for a write to such a page (reads are mapped).
- `Npt::track(page) -> Result<(), NptError>` / `untrack(page) -> Change` (the
  first returns no `Change`: it is discharged by the composer's batch barrier,
  `nested-npt.md` §6.3; `untrack` is a loosening).
- A barrier hook: `Npt::on_tightened(fn())` so the composer zaps its roots
  inside every partition barrier (`nested-npt.md` §6.6).

### 5.2 `npt::nested` (new module)

```rust
pub struct Composer { pool: Pool, roots: Mutex<Roots>, tracker: Mutex<Tracker>,
                      pending: AtomicU32, epoch: AtomicU64, reserves: PerCpu<Reserve> }
pub struct RootKey { pub l1_ncr3: PhysAddr, pub format: NptFormat, pub nxe: bool, pub l1_pat: u64 }
pub struct RootRef(u16);                       // index into `roots`, refcounted

impl Composer {
    pub fn create(frames: &mut Frames, window: DirectMap, pool_frames: u32) -> Result<Self, NptError>;
    /// Finds or creates the root for `key` and takes a reference.
    pub fn root(&self, key: RootKey) -> Result<RootRef, NptError>;
    pub fn release(&self, root: RootRef);
    pub fn root_address(&self, root: RootRef) -> PhysAddr;
    /// Whether the composed entry for `l2_gpa` already permits `access` (spurious-fault check).
    pub fn satisfies(&self, root: RootRef, l2_gpa: PhysAddr, access: NestedAccess) -> bool;
    /// Installs a leaf computed by the caller (the composition policy lives in
    /// `nested`), creating intermediate tables that shadow the L1 table pages in
    /// `chain`, registering and write-protecting new ones (Pending tier), and
    /// running the generation protocol of nested-npt.md §6.4. `Raced` = retry.
    pub fn install(&self, npt: &Npt, root: RootRef, leaf: ComposedLeaf, chain: &Chain)
        -> Result<Installed, NptError>;
    /// A trapped L1 write to a tracked page has been performed: bump its
    /// generation and zap every derived entry at the written indices.
    pub fn written(&self, page: PhysFrame, indices: Range<u16>);
    /// Visits every present composed entry derived from `page`; the caller
    /// decides Keep or Zap (resync, nested-npt.md §6.3).
    pub fn resync(&self, page: PhysFrame, judge: impl FnMut(ShadowEntry) -> Verdict);
    /// Pages waiting for protection to become globally effective, and the
    /// batch barrier that makes it so (the caller resyncs them afterwards).
    pub fn pending(&self) -> u32;
    pub fn settle_pending(&self, npt: &Npt, resync: impl FnMut(PhysFrame)) -> Result<(), NptError>;
    /// Root in flush-on-flush mode (tracking budget exhausted): zap it at a flush point.
    pub fn zap_root(&self, root: RootRef);
    /// Generation of a tracked page (MSRPM consumers compare it).
    pub fn generation(&self, page: PhysFrame) -> Option<u32>;
    pub fn track_page(&self, npt: &Npt, page: PhysFrame) -> Result<(), NptError>; // MSRPM pages
    pub fn epoch(&self) -> u64;
    pub fn reclaim(&self, npt: &Npt) -> Result<(), NptError>;
}
```
Uses the existing `tree` primitives with frames from its own `Pool`
(contiguous run carved at bring-up; shadow metadata indexed by frame). The
composition rule itself (`nested-npt.md` §4) — walking L1's NPT through
`memory::walk_nested`, asking `Npt` for L0's answer, choosing size,
permissions and memory type — is `nested::npf`, which hands the result to
`install`.

---

## 6. `partition` (modified)

- `Partition { …, composer: Option<Composer>, l2_asids: Option<AsidBlock> }`.
- `establish` takes `nested: Option<NestedProvision { pool_frames, l2_asids }>`.
- `AsidBlock { base: u32, count: u32 }` reserved from `Asids` in one piece
  (`asid.rs` gains `take_block(count)`).
- `pub fn composer(&self) -> Option<&Composer>`; `pub fn l2_asids(&self) -> Option<AsidBlock>`.
- `with_composed_memory(root, format, policy, addressing, f)` — the L2 analogue
  of `with_memory` (`partition/src/lib.rs:389`) for L2 emulation.
- `region(gpa)` (existing, `:184`) is what VMCB12/IOPM/MSRPM/VMLOAD operands are
  resolved with.

---

## 7. `inject` (modified)

- `window_open`, `interrupts_unmasked` take the GIF into account:
  `fn gif(vcpu: &Vcpu, software: Option<bool>) -> bool` (VMCB01 V_GIF when
  VGIF_EN, else the software GIF passed from `nested`'s `VirtualSvm`).
- `Pending::commit` gates NMI injection on GIF; without vNMI and with GIF = 0
  it sets the STGI intercept until the NMI is delivered.
- `Pending::raise_debug_trap(vcpu)` (A19 `#DB` after an emulated `#VMEXIT`).
- `combine_exceptions`, `Combined`, `ExceptionClass` become `pub` for
  `nested::events::raise_in_l2`.
- All of it reads `primary_*()` explicitly: `inject` is L1's.

---

## 8. `vlapic` (modified, small)

- `pub fn pending_hint() -> bool`: one relaxed load answering "might anything
  be deliverable?" (IRR/NMI/INIT summary, and — while the controller is
  hardware-driven — a summary of the backing page's IRR that the AVIC
  incomplete-IPI and doorbell paths set), so a `Static` L2 entry can skip
  `nominate`/`avic_deliverable` when the answer is no (`hot-path.md` §4).
  Must never report false when either would find something, ordered after
  `set_away(true)` exactly like `nominate` today.
- No change to AVIC activation; the L2 entry path simply never calls
  `avic_publish_running`/`avic_hand_over` (DEC-11, `architecture.md` §5.1).

---

## 9. `emulate` (modified, small)

- `next_rip` and `Mmio::dispatch` take `Linear<P: GuestPhysical>` (generic
  over the physical view, §4) so they run for L2 through `Composed`.
- `Mmio` gains a device kind "tracked page" whose accesses are performed on
  the real L1 page with atomic RMW for `LOCK`/`XCHG`/`CMPXCHG*`
  (`nested-npt.md` §6.4); if `Mmio` cannot express RMW, the tracked-page
  writer lives in `nested` on top of `emulate`'s decoder.
- Prefix query `address_size(vcpu, bytes) -> AddressSize` for rAX width of
  VMRUN/VMLOAD/VMSAVE/INVLPGA.

---

## 10. `nested` (new crate, `crates/nested`)

`Cargo.toml`: deps `config, svm, vcpu, partition, npt, memory, emulate, inject,
vlapic, processor, descriptors, paging, log, x86_64, bitflags, spin,
thiserror` (all workspace deps). No new external dependency.

| Module | Contents |
|---|---|
| `lib.rs` | `Nested` (per CPU), `Level`, `NestedError`; the four entry points below |
| `advertise.rs` | `Advertised` (L1's CPUID/feature view, `Limits` for L1), `ADVERTISABLE` mask, `answer_cpuid(leaf, subleaf, regs)` |
| `virtual_svm.rs` | `VirtualSvm { efer_svme, vm_cr, vm_hsave_pa, gif }`, MSR read/write with the architectural `#GP` rules |
| `slot.rs` | `Slot`, `Slots` (LRU of 4), `ComposedMsrpm`, `IoMap`, `Vmcb12Ref` |
| `route.rs` | `Route`, `L0_OWNED`, `CONDITIONAL`, `Routed { Reflect, Handle(ExitCode), Decide(ExitCode) }`, `fn route(&Route, ExitCode) -> Routed` (`#[inline(always)]`) |
| `vmrun.rs` | emulated VMRUN (`architecture.md` §5), VMEXIT_INVALID |
| `validate.rs` | NE-1…NE-24 on top of `vcpu::invalid::check` with L1's `Limits` |
| `merge.rs` | VMCB12 → VMCB02 per clean group (`state-mapping.md`), `MergedGroups` |
| `reflect.rs` | emulated `#VMEXIT` (writeback, VMCB01 fix-up) |
| `events.rs` | `L2Pending`, `IntrGate`, L1-level gate evaluation, V_IRQ multiplexing, `raise_in_l2` |
| `svm_insn.rs` | L1's VMLOAD/VMSAVE/STGI/CLGI/INVLPGA/SKINIT; L2's unintercepted ones (DEC-15) |
| `handle.rs` | L0 actions for conditional / L0-owned L2 exits (`exit-routing.md`) |
| `npf.rs` | L2 NPF: `Composer::fault` → fill / reflect / L0-serve (DEC-18) |
| `track.rs` | trapped L1 writes to tracked pages (emulate + `Composer::written`) |
| `asid.rs` | affine map, `invlpga` |
| `census.rs` | `NestedCensus` (counts per route outcome, per exit code; cycles per path when enabled; `l2_unarmed` — an L2 entry with an L1-level event owed and neither a synthesized exit nor a window arranged, the L2 counterpart of `inject::unarmed()`, `inject/src/lib.rs:624`) |

### 10.1 Interface used by `exits`

```rust
impl Nested {
    pub fn new(partition: &'static Partition, vcpu: &mut Vcpu, frames: &mut Frames,
               window: DirectMap) -> Result<Self, NestedError>;   // allocates slots
    #[inline(always)] pub fn level(&self) -> Level;
    /// L2 exit: route and act. `None` = the exit was reflected and the vCPU is
    /// back at L1 (no L1 prologue for this exit); `Some(flow)` = handled at L2.
    pub fn exit(&mut self, vcpu: &mut Vcpu, l1: &mut L1Context<'_>) -> Flow;
    /// L2 entry: L1-level events, L2 re-injection, coherence. May reflect and
    /// return `Entered::L1` so `Exits::enter` continues with the L1 path.
    pub fn enter(&mut self, vcpu: &mut Vcpu, l1: &mut L1Context<'_>) -> Entered;
    /// L1 executed an SVM instruction (exit codes 0x7A, 0x80–0x86).
    pub fn l1_instruction(&mut self, vcpu: &mut Vcpu, code: ExitCode, l1: &mut L1Context<'_>) -> Flow;
    /// L1 accessed one of the virtual SVM MSRs.
    pub fn l1_msr(&mut self, vcpu: &mut Vcpu, msr: u32, write: Option<u64>) -> Result<u64, Fault>;
    /// L1 CPUID of an SVM leaf.
    pub fn l1_cpuid(&self, leaf: u32, answer: &mut CpuidAnswer);
    /// L1's vCPU was reset (INIT/startup): drop every VMCB12 identity, level = L1.
    pub fn reset(&mut self, vcpu: &mut Vcpu);
    /// L1's GIF as `inject` must see it.
    pub fn l1_gif(&self, vcpu: &Vcpu) -> bool;
}

/// What `exits` lends `nested` for one call: L1's event record, the
/// partition, and whether the portal has handed over (DEC-31). Borrowed,
/// never stored.
pub struct L1Context<'a> { pub pending: &'a mut Pending, pub partition: &'static Partition, pub handed: bool }
```

---

## 11. `exits` (modified)

| File | Change |
|---|---|
| `lib.rs` | `Exits { …, nested: Option<Nested> }` built in `new`/`joining` when `config::NESTED`; the `run` closure sends `RunPhase::Exit` at L2 to `nested.exit(vcpu, …)` **instead of** `self.exit` (which it never reaches for an L2 exit; `hot-path.md` §3.1, DEC-05/06); dispatch arms 0x7A, 0x80–0x86 → `nested.l1_instruction` when present, else `hidden_svm::refuse`; `enter`: `if level == L2 { match n.enter(..) { Entered::L2 => return Flow::Resume, Entered::L1 => {} } }` then today's L1 path; `startable` calls `nested.reset` on `StartAt`/`Restart`; `wakeable` adds the GIF term |
| `hidden_svm.rs` | unchanged; used only when nested is disabled |
| `cpuid.rs` | leaf Fn8000_000A and Fn8000_0001_ECX[SKINIT] answered by `nested.l1_cpuid` when enabled; with nested disabled the leaf stays as today (see OQ-6 about SKINIT) |
| `msr.rs` | `Hidden::{VmCr, Key, Efer}` and new `HostSave` delegate to `nested.l1_msr` when enabled; VM_HSAVE_PA intercepted in all configurations (phase 0) |
| `nested.rs` → **renamed `npf.rs`** | the name collides with the new crate; `Outcome::Tracked` → `nested::track::write` |
| `census.rs` | unchanged (L1 only); nested counts live in `NestedCensus` |

---

## 12. `hv-core` (modified)

- Bring-up: when `config::NESTED`, build `L0_MSRS` (the canonical MSR
  intercept map, DEC-10) from the same three static sets `virtualize` installs
  and hand it to every `Nested` as `&'static`; carve the nested pool, reserve the L2 ASID
  block (`N = min(host NASID − 2, 32 767)`, `BASE = partition ASID + 1`), pass
  both to `Partition::establish`.
- `virtualize` (`main.rs:623-652`): when nested, enable VMSAVE-virt in VMCB01
  if present (clearing the VMLOAD/VMSAVE intercepts only while L1's virtual
  SVME = 1 — `nested` toggles them) and keep VMRUN/INVLPGA/SKINIT/VMMCALL
  intercepted; add VM_HSAVE_PA to the intercepted MSRs (phase 0, all
  configurations).
- `run_guest`/`join_guest`: `Exits` builds `Nested` per CPU.

---

## 13. `xtask` and tools (modified / new)

- `tools/nested-probe` (new workspace member, UEFI application): the synthetic
  L1 test suite (`testing-and-benchmarks.md` §2); built for
  `x86_64-unknown-uefi` like `hv-loader`.
- `xtask`: `cargo xtask run --probe` (alias `cargo xtask probe`) stages
  `nested-probe.efi` as the guest image; QEMU options for nested testing
  (`-cpu host` with `kvm_amd nested=1` on a Linux build host — today's
  invocation has no nested SVM, `xtask/src/vm.rs`); `report` and `disasm`
  subcommands for result archives and the hot-path disassembly checks
  (`testing-and-benchmarks.md` §7).
- `hv-loader`: feature `probe-guest` pointing the guest image path at
  `\EFI\pulzar\nested-probe.efi` instead of the Windows boot manager
  (`hv-loader/src/firmware.rs:58`), so a probe never competes with an installed
  Windows for the guest path (`GuestImageAmbiguous`).
- `config` build features (all compile-time, DEC-23): `nested` (→
  `NESTED = cfg!(feature = "nested")`), `measure-exits` (→ `MEASURE_EXITS`),
  `nested-test` (test-only `PULZ` hypercall commands H1–H7 of
  `testing-and-benchmarks.md` §2.1, a SEC audit after every merge, the L0
  canary map), `tiny-pool` (forces reclamation), `fallbacks` (pretends VGIF,
  vNMI, VMSAVE-virt and FlushByAsid are absent, to exercise the software
  paths on modern hosts), `software-apic` (forces `avic::decide` to the
  software controller, for R-8's AVIC-off runs).
- `hypercall`: the H1–H7 command numbers, compiled only with `nested-test`.
- `tools/nested-census`: host tool that decodes `NestedCensus` dumps.

---

## 13b. `paging` (modified)

`chunk.rs`: `CHUNK_SIZE` = 128 MiB when the `nested` feature is compiled in,
64 MiB otherwise (DEC-25); the const assertions and the loader's reservation
(`hv-loader/src/firmware.rs:288`) follow it. Phase 3 task 3.0.

---

## 14. Unchanged crates

`apic`, `acpi`, `clock`, `cpu`, `descriptors`, `ipi`, `portal`,
`probe`, `processor` (already parses every Fn8000_000A bit), `serial`,
`snapshot`, `spoof`, `drivers/*`, `uacpi-sys`, `handoff` (`hypercall` and `hv-loader` change only behind test features, §13).
