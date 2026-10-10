# Codebase notes for the nested-SVM design

Working notes behind `current-state.md`. Each item cites `path:line (item)` from
the repo root. Source: branch `main` at `63fafe4` plus the uncommitted
working-tree edits from `git status` (emulate `retire.rs`, the `Completion`/
`debug_trap` plumbing across `exits`, two new `processor` feature bits). The
release image measured in `hot-path-baseline.md` matches this working tree
(`cargo build --release -p hv-core` reported `Finished` with no recompile).

Tags: [fact] read in code, [inf] inference, [anchor X] item in
`../hardware-anchor/15-implications-for-nested.md`.

## 0. AGENTS.md constraints

- Prime directives: ask on ambiguity (§1.1); touch only what the task needs
  (§1.2); reuse workspace/ecosystem code before writing, incl. hand-rolled asm
  or bit helpers (§1.3); no `todo!`/`unimplemented!`/TODO/stubs (§1.4); no lint
  suppression (§1.5).
- Style (§4): no banner comments; `// SAFETY:` on every unsafe block, `# Safety`
  on every unsafe fn; `//!` per module, `///` per public item; no process-artifact
  citations in comments/commits; newtypes/enums/bitflags, no magic numbers;
  unsafe confined to low-level modules behind safe wrappers; **no panics on the
  VMEXIT/runtime path — return `Result`**; performance is a requirement, avoid
  allocation/copies on hot paths.
- Lints (§5, root `Cargo.toml [workspace.lints]`): rustc `warnings`,
  `missing_docs`, `unsafe_op_in_unsafe_fn` deny; clippy `all`+`pedantic` deny,
  `undocumented_unsafe_blocks`, `missing_safety_doc`, `allow_attributes_without_reason`
  deny. Only narrow `#[expect(..., reason=...)]`, disclosed.
- Toolchain (§3): pinned nightly `nightly-2026-07-23`, edition 2024, deps only in
  `[workspace.dependencies]`, `[lints] workspace = true`.
- Commits (§8) `<area>: <imperative>` ≤72 chars, one logical change, only when
  asked. DoD (§9): build/clippy/fmt clean, SAFETY+docs complete, no dead code.
- Stale note: AGENTS.md §2 still calls `hv-core` a "UEFI PE stub"; it is the full
  hypervisor image now (`crates/hv-core/src/main.rs`).

## 1. vcpu — world switch and vCPU (`crates/vcpu`)

### switch.rs (the world switch)
- `Block` `switch.rs:112-124`: `#[repr(C, align(64))]`; `registers: Registers`
  (14 GPRs) then `snapshot: u64` (PA of the host VMSAVE snapshot). Asserts:
  align == 64, size <= 128, snapshot offset >= size_of Registers (`:316-327`).
- `enter(block, guest)` `:173-289`, `#[inline(always)]`. RAX = guest VMCB PA,
  RCX = &Block. Sequence: `push rbp/rbx/rcx`; load 13 GPRs then RCX from the
  block; `vmload rax; vmrun rax; vmsave rax`; `pop rax`; store 14 GPRs into the
  block; `mov rax,[rax+SNAPSHOT]; vmload rax; stgi; pop rbx; pop rbp`. The
  pre-VMRUN VMLOAD and post-exit VMSAVE both use RAX = the guest VMCB PA
  (`:210-217`). Host FS/GS/TR/LDTR/KernelGsBase/STAR/LSTAR/CSTAR/SFMASK/SYSENTER
  come from the once-per-CPU snapshot restored by the final `vmload`+`stgi`.
  No per-exit host VMSAVE (doc `:22-35`); no FP/SSE save (target soft-float,
  doc `:37-45`). Requires GIF already clear and IF set on entry (`:159-160`).
- `disable_global_interrupts` = `clgi` (`:298-302`); `enable_global_interrupts`
  = `stgi` (`:310-314`) for an aborted entry.

### vcpu.rs
- `INTERCEPTED_MSRS` `vcpu.rs:87-96`: VM_CR, SVM_KEY, EFER, IA32_TSC,
  IA32_TSC_ADJUST, TSC_RATIO, IA32_PAT, AVIC_DOORBELL. VM_HSAVE_PA, IGNNE,
  SMM_CTL are NOT intercepted [fact] (matches audit finding M01).
- `AvicTables`/`AvicProvision`/`Guest` `:113-168`; `Guest { nested_cr3, asid,
  avic }`. One ASID per guest across all CPUs (doc `:157-162`).
- `Vcpu` `:185-194`: `block, vmcb: NonNull<Vmcb>, vmcb_phys, msrpm_phys,
  host: &'static Host, tsc_adjust, entry: Entry, flush_command: TlbControl`.
- `create` `:222-305`: allocates 1 VMCB frame + 1 MSRPM frame (order-1) from
  `Frames`; `intercept(msrpm, INTERCEPTED_MSRS)`; sets `intercept_1 =
  MSR_PROT`, `intercept_2 = VMRUN` (the mandatory ones), `msr_permissions`,
  `nested_paging = enabled + invlpgb_enable(FLUSH by INVLPGB feature)`,
  `nested_cr3`, `asid`, and AVIC table pointers if provided. Writes NO guest
  state. `entry = Entry::UNSEEN` (clean = nothing_cached, tlb = DoNothing).
- `run` `:359-421`: `validate()` once; `interrupts::enable()` once (IF set for
  V_INTR_MASKING host-IF capture); loop = { `disable_global_interrupts` (clgi);
  callback(Enter) → Leave restores GIF & returns; publish `entry.clean` and
  `entry.tlb`, reset `self.entry = Entry::CACHED`; `switch::enter`; if exit_code
  == INVALID re-run `validate` and return `Invalid`; callback(Exit) }.
- `soil(groups)` `:465-467` clears clean bits; `flush()` `:480-482` sets
  `entry.tlb = flush_command`. `flush_command` = FlushGuest if FLUSH_BY_ASID
  else FlushAll (`:936-942`).
- Clean-bit maintenance not published by hand: each entry publishes
  `entry.clean`/`entry.tlb` then resets to ALL_CACHED/DoNothing (doc `:18-38`).
  First entry publishes nothing_cached (`Entry::UNSEEN`).
- `set_guest_pat` `:528-538` validates PAT then soils NESTED_PAGING;
  `set_tsc_offset` `:544-550` soils INTERCEPTS; `guest_pat` reads save.g_pat;
  `guest_timestamp` = physical TSC + tsc_offset.
- `reborn` `:760-773` (start_at/restart): replaces whole SaveArea with reset/
  startup state, forces `EFER.SVME` and `g_pat = PAT_POLICY`, RDX = CPU
  signature, soils ALL_CACHED and flushes.
- `intercept_msrs`/`passthrough_msrs` `:662-702` edit the MSRPM and soil
  PERMISSION_MAPS. `Vcpu` is `!Send`+`!Sync` (doc `:179-183`): the "one vCPU per
  physical CPU" assumption — VMCB cached by PA on the CPU that entered it, block
  must not move or be entered elsewhere (safety `:348-355`).
- `RunPhase::{Enter, Exit}` `:809-816`. Enter callback runs with GIF clear (must
  not wait for an interrupt); Exit callback runs with GIF+IF set.

### host.rs
- `Host { hsave, snapshot, svm }` `host.rs:71-75`. `install` `:109-155`:
  `processor::svm()` or NoSvm; require asids>=2; `permitted()` checks VM_CR
  SVMDIS (SvmLocked vs SvmDisabled); set `EFER.SVME`; if TSC_RATE_MSR write
  TSC_RATIO = ONE; allocate hsave frame → `Msr(VM_HSAVE_PA).write`; allocate
  snapshot frame → `vmsave rax` into it; leak `Host` as `&'static`. **Two
  separate pages: VM_HSAVE_PA page (impl-defined format) and the VMSAVE snapshot
  page (architectural SaveArea)** (doc `:9-20`). Snapshot-once invariant
  (`:22-41`): nothing may change host FS/GS/TR/LDTR/syscall MSRs afterward.

### registers.rs / invalid.rs / protection.rs
- `Registers` `registers.rs:37-67`: 14 GPRs in architectural encoding order
  minus RAX(0)/RSP(4). `by_number`/`set_by_number` map 4-bit numbers; RAX/RSP
  live in the SaveArea (`vcpu.rs:598-623`).
- `invalid::check` `invalid.rs:317-401` implements a subset of the VMRUN
  consistency checks that hold in every mode: SVME clear, CD/NW combo, CR0/CR4/
  DR6/DR7 upper-32 reserved, EFER reserved, long+paging⇒PAE & PE & !(CS.L &
  default_size), CR4.CET⇒CR0.WP, CR3 width, VMRUN-not-intercepted, ASID==0, IOPM/
  MSRPM last-byte width (`maps`), EVENTINJ reserved-type / non-exception vector
  (`injection`), nested-CR3 width + g_pat validity, AVIC (`avic`). Deliberately
  under-reports mode-dependent bits (doc `:13-36`). `Invalid::Unexplained` when
  the processor refused a block that passes all these.
- `arming` `:418-435` and `avic` `:459-532`: AVIC entry rules (x2avic⇒avic,
  avic⇒NP, CR8-write-not-intercepted, table max_index vs mode limit, four AVIC
  pointer alignments/widths, backing+table nonzero). `AvicLimits::of` from
  SvmFeatures.
- `protection::read` `protection.rs:17-56`: reads guest PKRU via `rdpkru`,
  temporarily setting CR4.PKE with interrupts masked — only when PROTECTION_KEYS
  + LMA + guest CR4.PKE.

## 2. exits — exit handling (`crates/exits`)

### lib.rs — Exits::run / exit / enter
- `Exits` `lib.rs:102-111`: `partition: &'static Partition, firmware:
  Option<Firmware>, interrupts: Pending, virtualization: Virtualization, mtrrs:
  Mtrrs, left: Left, census: Census`. `new` (boot CPU, has portal) vs `joining`
  (AP, no portal).
- `run` `:174-204`: `inject::arm(vcpu)`; `interrupts::enable()`; loop: while
  `!startable(vcpu)` `vlapic::hold()`; then `vcpu.run(|v,phase| Enter⇒enter,
  Exit⇒exit)`; if `left==Stopped` return `ExitError::Stopped`.
- `startable` `:214-239`: `vlapic::settle()` → Carry / Wait / StartAt(page)
  (→ `vcpu.start_at`, reset interrupts+virtualization) / Restart (→ `restart`).
- `exit` `:263-361` — order before dispatch and why (doc `:241-262`), each
  call, measured on the software path (see hot-path-baseline §Exit):
  1. `code = vcpu.control().exit_code`.
  2. `self.partition.after_exit()` — one relaxed store (`Station::left`), so a
     memory change on another CPU that made this one leave stops waiting on it.
  3. `self.census.record(vcpu)` — increments dense/sparse exit counters; summary
     every 2000 exits.
  4. `vlapic::observe_task_priority(avic_accelerated(vcpu),
     control.interrupt_control.virtual_tpr())` — take guest TPR out of whichever
     authority (AVIC backing page vs control block) owned it.
  5. `vlapic::set_away(false)` — this CPU will consult its controller before
     re-entering.
  6. `vlapic::avic_unpublish_running()` — withdraw the running bit
     (only meaningful with AVIC+ipi_virtual).
  7. `self.interrupts.complete_iret(vcpu)` — clear NMI-block if RIP advanced.
  8. If `Pending::needs_next_rip(vcpu)` (software/INT3/INTO event in EXITINTINFO)
     compute `next_rip` via `emulate::next_rip` under `with_memory`.
  9. `self.interrupts.harvest(vcpu, next_rip)` — take back an interrupted event
     from EXITINTINFO before anything overwrites EVENTINJ.
  10. `firmware.retire(vcpu, partition)` if a portal exists — conceal the portal
      once the guest is past it.
  11. Dispatch `match code`.
- Dispatch `:315-354` compiles to a **jump table over exit codes 0x60–0x86**
  plus compare-chain for 0x400–0x402 and a default (see hot-path-baseline for
  the decoded table). Handlers: CPUID/MSR/VMMCALL/HLT → `instruction`; NPF →
  `nested::exit`; AVIC_INCOMPLETE_IPI → `avic::incomplete_ipi`; AVIC_NOACCEL →
  `avic::unaccelerated_access`; **VMRUN/VMLOAD/VMSAVE/STGI/CLGI/SKINIT/INVLPGA →
  `hidden_svm::refuse`** (inject #UD); VINTR/INTR/NMI → Resume; IRET →
  `intercepted_iret` + Resume; `_` → error + Leave.
- `instruction` `:364-387`: `Addressing::from_vcpu`; `emulate::next_rip` →
  `Completion::new(vcpu, next_rip)` (captures `Retirement`); then CPUID/MSR/
  VMMCALL/HLT sub-handlers.
- `enter` `:416-536`: `if interrupts.shutdown()` → Leave; `set_away(true)`;
  `vlapic::avic_reconcile(vcpu, partition)` (bring the block's AVIC state to what
  the controller wants); `driving = Driving::of(avic_accelerated(vcpu))`;
  if `driving.hands_over()` `avic_hand_over()`; if `mirrors_task_priority()`
  `mirror_task_priority`; drain `take_nmi` → `raise_nmi`; if `!running()` →
  `left=Held`, Leave; `nomination = vlapic::nominate()`; if `!arms_a_window()`
  drop blocked; `injected = interrupts.commit(vcpu, candidate, blocked)`; if
  `Injected::Interrupt(v)` `committed(v)`; `partition.before_entry(vcpu)`; if
  `publishes_running()` `avic_publish_running()`.
- `Driving` `:686-735`: Hardware vs Software; `hands_over/publishes_running` =
  Hardware, `mirrors_task_priority/arms_a_window` = Software.
- `wakeable` `:607-616` (halt wait condition): EVENTINJ valid, or `owed()`, or
  `!running()`, or (interrupts_unmasked && (nominate deliverable ||
  (avic_accelerated && avic_deliverable))).
- `mirror_task_priority` `:650-661`: write emulated TPR class into
  `interrupt_control.virtual_tpr`, soil INTERRUPT.

### hidden_svm.rs `crates/exits/src/hidden_svm.rs:14-16`
- `refuse` injects `Event::exception(INVALID_OPCODE)` and resumes. The single
  place every guest SVM instruction is turned into #UD, on the premise the
  guest was told the extension does not exist.

### cpuid.rs `crates/exits/src/cpuid.rs`
- `exit` `:94-159` masks: leaf 1 ECX drops OSXSAVE unless CR4.OSXSAVE+XSAVE,
  drops X2APIC unless `vlapic::x2apic_offered()`, drops HYPERVISOR_PRESENT
  (bit 31); EDX APIC bit tracks `vlapic::apic_enabled()`. Leaf 7/0 drops OSPKE
  unless CR4.PKE+PKU. Leaf 0xD/0,1 re-read raw (XCR0 is still the guest's). Leaf
  0x8000_0001 ECX drops EXTENDED_APIC_SPACE (bit 3) only. Hypervisor leaf range
  0x4000_0000–0x4000_00FF zeroed.
- **Crucial gap for nested [fact]:** SVM bit (0x8000_0001 ECX[2]) is NOT masked
  (commit `8e40080` "exits: no longer hide svm flag" removed it), and leaf
  **0x8000_000A is passed through unchanged** — no code touches it anywhere
  (`grep` finds only `processor/src/svm.rs:37 SVM_LEAF`). So the current guest
  is told SVM exists and sees the real SVM feature leaf, while every SVM
  instruction #UDs and EFER.SVME reads back 0. The intended personality is
  "firmware-disabled SVM" (msr.rs doc `:45-60`), but CPUID contradicts it. Also
  SKINIT (0x8000_0001 ECX[12]) not cleared (audit M08).

### instruction.rs `crates/exits/src/instruction.rs` (working-tree change)
- `Completion { next_rip, retirement: emulate::Retirement }` `:12-15`. `new`
  captures `Retirement::prepare(vcpu)` before effects. `apply(vcpu, interrupts)`
  sets RIP via `retirement.complete(vcpu, next_rip)` and, if it returns true,
  `debug_trap`. `failed` maps `EmulateError::guest_fault()` to `nested::raise`
  else Leave. `debug_trap` raises #DB (vector 1). This is the I2 fix in flight.

### msr.rs `crates/exits/src/msr.rs`
- `Virtualization { vm_cr: VmCr }` `:88-90`. `exit` routing `:118-172`:
  Timestamp (TSC/TSC_ADJUST/TSC_RATIO), `vlapic::claims` → controller,
  `mtrr::claims` → ranges, AVIC_DOORBELL → refuse, `Hidden::of` (VmCr/Key/Efer/
  Pat) answered here, else `passthrough` via `probe::read/write`.
- `Hidden::VmCr` read = emulated `DISABLED` (lock+svm_disabled set), write
  discards lock/disable, stores the other 3 switches. `Key` reads 0, writes
  dropped. `Efer` read masks SVME off; `write_efer` `:429-446` rejects reserved
  bits and LME-change-while-paging, forces SVME on, keeps LMA, soils
  CONTROL_REGISTERS. `Pat` read = save.g_pat; write via `set_guest_pat`.
  Audit M03/M04: LMA-change and SVMDIS EFER faults are not enforced;
  EnhancedTlbi bit 24 rejected though feature could be advertised.
- `refuse` `:572-576` injects #GP(0) without advancing RIP.

### firmware.rs, hypercall.rs, census.rs, nested.rs, avic.rs, mtrr.rs
- `Firmware` `firmware.rs:62-292`: stages Portal→LoaderHandled→Handed→Gone.
  `handed` `:219-291`: restore BootServices, `apic::mask_legacy`, `nvme::adopt`,
  `ethernet::adopt`, `apic::start(trampoline, ap_main)`, `vlapic::bring_up_finished`.
  `retire` `:167-192`: `partition.conceal(portal)` + barrier once RIP left the
  portal.
- `hypercall.rs`: `exit` `:65-85` decodes VMMCALL; selector `PULZ` (`hypercall/
  src/lib.rs:71`), version-gated; APIC_DUMP fills a guest buffer through
  `with_memory`. Foreign command → `None` (portal notification path). Any
  privilege level.
- `census.rs`: per-CPU dense[0x100]+sparse[8] exit-code counters, incomplete_ipi
  buckets, noaccel[256], wakes; summary every INTERVAL=2000 exits (`:60-70`),
  6 hottest reasons.
- `nested.rs`: `exit` `:21-42` decodes `NestedPageFault` from exit_info_1, GPA
  from exit_info_2; `partition.resolve` → Filled/Refused(step_over)/WalkRefused/
  Interposed(dispatch)/Unaddressable. `interposed` `:56-73` dispatches to the
  device; `raise` `:195-205` sets CR2 + soils FAULT_ADDRESS + injects; DebugTrap
  arm added (working tree).
- `avic.rs`: `incomplete_ipi` `:47-63` and `unaccelerated_access` `:78-118`.
  `Answer::of(accelerated, wider_face, trap)` `:159-170` decides Bookkeeping /
  Registers / Memory.
- `mtrr.rs`: seeded per-CPU copy of host MTRRs; `intercepted()` `:138-144` =
  MTRR_CAP, MTRR_DEF_TYPE, variable, fixed, SYSCFG.

## 3. inject — event injection (`crates/inject/src/lib.rs`)

- `Pending { interrupted: Option<Interrupted>, nmi: u8, nmi_blocked, awaiting_iret:
  Option<u64>, shutdown, blocking: Blocking }` `:100-107`. `!`-atomic, per-CPU.
- `harvest` `:131-149`: reads `control().exit_interrupt_info` (EXITINTINFO); NMI
  kind → `raise_nmi`; else stores `Interrupted{event, next_rip}`. `needs_next_rip`
  `:153-159`: EXITINTINFO valid && (Software || Exception vector 3|4).
- `raise_exception` `:168-190`: combines with a prior interrupted/EVENTINJ event
  (`combine_exceptions` → #DF or shutdown), else injects.
- `commit` `:286-315`: `choose` (interrupted → requeue; NMI if deliverable; else
  candidate if window_open) then `arm_window(blocked filtered)`; asserts the
  window is armed if something waits (`unarmed()`).
- `arm_window` `:435-478`: reads back V_IRQ from the block (`armed_for`), writes
  `virtual_irq_pending/vector/priority` and VINTR intercept; also keeps IRET
  intercept while NMI-blocked; soils INTERRUPT+INTERCEPTS.
- `window_open` `:579-588`: interrupt_shadow clear && RFLAGS.IF. `interrupts_unmasked`
  `:598-600`: RFLAGS.IF only.
- `arm(vcpu)` `:671-686`: sets `intercept_1 |= INTR|NMI|HLT`;
  `interrupt_control.intercept_interrupt_masking = true` (V_INTR_MASKING); if
  `Blocking::supports_virtual` (VNMI && VGIF) also sets virtual_gif + virtual_gif_enable
  + virtual_nmi_enable. **So vmcb01 carries: INTR/NMI/HLT intercepts, V_INTR_MASKING,
  VGIF+V_GIF, V_NMI_ENABLE, and dynamically VINTR (window) and IRET (NMI window).**
- `Blocking::{Virtual, Iret}` `:691-717`: Virtual needs VNMI+VGIF; else Iret
  (IRET-intercept fallback).
- Assumption that breaks with L2/GIF=0 [inf]: nothing models a guest GIF=0. VGIF
  is enabled purely for hardware NMI tracking, not to give L1 a virtual GIF it
  can clear. There is no CLGI/STGI virtualization for a guest and no
  V_GIF-gated hold of pending events (see [anchor F8]).

## 4. vlapic — interrupt controller as used by exits (`crates/vlapic`)

- Public API used by exits `lib.rs:105-136`: `hold, running, settle, arrived,
  set_away, avic_publish_running/unpublish_running/reconcile/accelerated/
  wider_face/hand_over/deliverable/incomplete_ipi/unaccelerated_*/publish_*,
  observe_task_priority, take_nmi, raise_nmi, nominate, committed, task_priority`.
- `current()` `machine/registry.rs:45-62`: `cpu::current().index()` → `lapics[i]`.
- `set_away` `registers/startup.rs:68-70` SeqCst store; `away` SeqCst load;
  doorbell ordering argued in `delivery/doorbell.rs:1-47`.
- `nominate` `machine/exits.rs:43-45` → `Vlapic::nominate`: highest deliverable
  and highest blocked vector, nothing consumed. `committed(v)` moves requested→
  in-service. `take_nmi/raise_nmi` drain/queue guest NMI. `observe_task_priority`
  `:120-130` picks backing-page vs block authority via `TaskPriority::owner`.
- AVIC: `reconcile` `avic/activation.rs:727-800`: `settle` computes want/have,
  `move_for` = Idle/Enable/Disable/Switch/Steady; on Steady with carried life,
  nothing rebuilt; `degraded` inhibits the machine on a real failure.
  `publish_running` `:1493-1511` sets IS_RUNNING in the physical-ID table entry
  (only if ipi_virtual and the face can address the ID); `unpublish_running`
  `:1551-1565` clears it unconditionally. `publish_entry`/`unpublish_entry`
  set/clear IS_VALID (a peer's hardware may resolve to this CPU). `is_running`
  `:1627` acquire-load. `hand_over` `:1715-1730` copies the model's pending
  vectors into the backing page. `active_for` `:472` decides model authority.
  `inhibit_machine`/`permit_machine` `:2212-2245` the machine-wide AVIC inhibit.
- Kicking another CPU out of guest: `delivery/doorbell.rs` `nudge/interrupt`
  send the AVIC doorbell IPI; the physical interrupt forces the target out of
  guest mode (V_INTR_MASKING=1 means host IF governs). Handler is empty; the
  exit itself is the work (`ipi/coherence.rs`).
- AVIC activation decided at boot: `hv-core/src/avic.rs decide` `:177-262`:
  software-only unless SVM+AVIC feature+max_apic_id fits; SEV-SNP without
  HV_IN_USE_WRITES_ALLOWED → software; erratum #1235 (Zen fam 0x17, Dhyana 0x18)
  → ipi_virtual=false; x2AVIC if limit fits, else xAVIC if <=0xFE and firmware
  not already x2APIC.
- Physical interrupts after STGI: taken in the host handler
  (`hv-core/src/main.rs:unclaimed` `:560-591` via `descriptors::adopt`), NMI →
  `vlapic::raise_nmi`, other external → `vlapic::arrived(vector)`
  (`lifecycle/arrival.rs:62`) which either injects, publishes to AVIC, or
  withholds the physical EOI.

## 5. Memory (`crates/npt`, `crates/memory`, `crates/paging`, `crates/emulate` entry points)

### npt
- `Npt { map: RwLock<Map>, tree: Tree, frames: FrameCache, coherence, refusals }`
  `lib.rs:234-245`. `create` `:315-343` checks chunk 2 MiB-aligned+multiple,
  allocates root+zero frames, stocks per-CPU frame lists.
- `fault(gpa, cause)` `:397-424`: `frames.replenish()`; read-lock map;
  `map.resolve(gpa)` → Interposed / Unaddressable / Ram|Sink (fill, Filled) /
  Shadow|Exposed (fill, then `hypervisors(cause)` = Filled(read)/Refused(write)/
  WalkRefused(walk write)).
- `Map::resolve` order `map/mod.rs:112-178`: >=limit Unaddressable; regions
  (interposed); sinks (given→Sink, else Interposed Everything); exposures; else
  run over chunk → Shadow (identity zero frame) or Ram (identity spa=gpa,
  Access::all). limit = 1<<physical_bits.
- Tree entry `tree/entry.rs`: `Entry::{Absent, Table, Leaf}`. `encode` `:74-85`:
  Absent=0; Table = PRESENT|USER|WRITABLE (guest PT walk is a user write at
  nested level); Leaf = permissions(access)|large(level). Present+User on every
  entry; write-back (no cache bits); NX from absence of EXECUTE; large-page bit
  from level. `permitted(kind)` `:139-166`: Ram→access, Sink→all, Shadow→EXECUTE
  (RX, never W), Exposed→access\W, Interposed Writes→all\W, Interposed Everything
  |Unaddressable→None (encodes 0). Levels `tree/walk.rs:56-83`: Page=1(4K),
  Directory=2(2M), Pointer=3(1G), Root=4; TABLES=[Root,Pointer,Directory],
  LEAVES=[Pointer,Directory,Page]. GIB leaves only if Features::GIB_PAGES.
- Map regions: identity RAM (spa=gpa); Shadow (chunk → one shared zero frame RX);
  Exposed (portal pages, RX or RO, up to 4); Sink (register page given a private
  writable frame nothing reads, up to 4, or Interposed when withheld); Interposed
  (device apertures, Trap::Writes|Everything, up to 64). `protect`/`sink`/`give`/
  `withhold`/`expose`/`conceal`/`release`/`unsink` all return `Change`.
- Per-CPU frame lists `frames.rs`: DEPTH=16, RESERVE=Level::TABLES.len()=3;
  `replenish` refills from `paging::with` before the map is read.
- `coherence.rs`: `Coherence { epoch: AtomicU64, posts: [Post], kicked: Mutex<Vec>,
  barriers }`. Handshake (doc `:28-62`): barrier does epoch.fetch_add(Release);
  fence(SeqCst); gather CPUs whose `inside` is set; kick and wait. `entering`
  `:326-335`/`Station::entering` `:445-460`: store inside(Relaxed); fence(SeqCst);
  load epoch(Acquire); if != flushed, record and return true (flush). `left`
  `:338-342` relaxed store inside=false. `before_entry`/`after_exit` on the world
  switch. `Kick`/`OnlineCount` installed by `ipi` (inverted dependency).

### memory
- `Physical` `physical.rs:26-260`: `translate` (npt.translate→Undescribed),
  `read`/`write` split RAM pages independently and check `Translation.writable`
  (I4/I10 fixes); `table32/64`/`replace32/64` are atomic accessors for guest PT
  walks; `ram_span` `:219-232` proves the SPA is real RAM via `paging::with →
  space.translate`, clipped to a page.
- `walk/` `mod.rs:34-258`: `walk(physical, addressing, linear, access, update)`;
  modes Unpaged/Legacy/Pae/Long/FiveLevel. Sets A/D bits (`mark32/64` via
  `update_bits`: ACCESSED always, DIRTY on leaf write) when `update && access`.
  Checks reserved bits (`check64`, address-width, NX-if-disabled, PAE high bits,
  large-page reserved) and permissions (`access.rs Permissions`: user/write/
  execute + WP + SMEP/SMAP + protection keys via PKRU). CPL from `addressing.cpl`.
- `Addressing::from_vcpu` `addressing.rs:92-96`: from SaveArea + live PKRU.

### paging
- chunk `chunk.rs`: FRAME_SIZE 4096, CHUNK_SIZE 64 MiB, CHUNK_ALIGN 2 MiB,
  MAPPING_WINDOW 1 GiB; metadata front (handoff, firmware ctx, frame state 4,
  window state 33, memory map 16, portal 2).
- `Frames::allocate/release` `frames.rs:107-165` buddy allocator, zeroes runs
  (`wipe` `:212-224`), refuses to hand out metadata frames. `paging::with`
  `global.rs:108-116` locks the single `AddressSpace` with reentry refusal;
  DirectMap covers all RAM RW-NX-WB.

### emulate (entry points used by exits)
- `next_rip(vcpu, guest)` `lib.rs:159-164`: `supplied(vcpu)` uses NRIPS feature +
  `nrip_valid(reason)` (an allow-list of instruction/MSR/IOIO/etc. exit classes,
  NOT NPF) to read `control().next_rip`; else `decoded_next` decodes with iced.
- `Mmio::dispatch` `lib.rs:228-...`: performs a MOV against a device; `Outcome::{
  Stepped, Repeating, Faulted, DebugTrap }`. Provenance-checks the decoded move
  against the reported NPF (direction, address, final vs walk). `install()`
  `:128-141` warms the decoder at boot (avoids allocation on the exit path).
- `Retirement` `retire.rs` (working tree): captures DR7/DR6/TF/masks before
  effects; `complete` sets RIP and returns whether a #DB is owed.
- Drivers interpose via `partition.interpose`: nvme two Trap::Writes regions
  (`nvme/src/controller.rs:151-160`), ethernet Trap::Everything
  (`ethernet/src/intel.rs:100`, `realtek.rs:130`). `adopt` called from
  `firmware.handed`.

## 6. ASIDs (`crates/partition/src/asid.rs`)

- `Asid(u32)` newtype; `Asids { next: AtomicU32, count }`. `take` `:82-91`
  hands ascending values from FIRST_GUEST=1, never reuses, errors OutOfAsids at
  count. One ASID per partition (`partition/src/lib.rs:94, 250-251`). INVLPGB
  enable set in the block's NestedPagingControl if the CPU has INVLPGB_TLBSYNC
  (`vcpu.rs:290-292`); INVLPGA is intercepted (`hv-core/src/main.rs:634`).

## 7. svm crate — what exists vs what nested needs (`crates/svm`)

Modules: `vmcb` (`Vmcb`=ControlArea@0 + SaveArea@0x400; `HostSavePage`), `control`
(`ControlArea` full Table B-1 layout with compile-time offset asserts;
`InterruptControl`, `NestedPagingControl`, `VirtualizationControl`), `save`
(`SaveArea` Table B-2), `intercept` (`Intercepts1/2/3`, `ControlRegisterIntercepts`,
`ExceptionIntercepts`, `TlbControl`, `ErapControl`), `exit` (`ExitCode` all codes,
`Reason`, `IoAccess`, `NestedPageFault`, `MovCr`, `MovDr`), `event` (`Event`
EVENTINJ/EXITINTINFO shared encoding, `EventKind`, `InterruptState`), `clean`
(`CleanBits` 13 groups), `permissions` (IOPM/MSRPM positions, `MsrAccess`), `avic`
(`PhysicalApicEntry`, `LogicalApicEntry`, `AvicPhysicalTable`, `IncompleteIpiExit`,
`UnacceleratedAccessExit`, `IpiFailure`, `Doorbell`, `AVIC_DOORBELL`), `msr` (all
SVM MSRs + `VmCr`, `HostSaveAddress`, `SvmKey`, `TscRatio`, `Ignne`, `SmmControl`,
EFER helpers).
- `NestedPageFault` `exit.rs:620`: present/write/user/reserved/instruction_fetch/
  shadow_stack + bit32 final_address + bit33 page_table_walk + bit37 supervisor_shadow_stack.
- `NestedPagingControl` `control.rs:430`: enabled, encrypted_memory/state, GMET,
  SSS, transparent_encryption, ROGPT, invlpgb_enable.
- `VirtualizationControl` `control.rs:490`: LBR, VMSAVE/VMLOAD virt, IBS, PMC.
- `Event` layout: vector, kind(3), error_code_valid, valid(bit31), error_code.
- What nested needs and is missing [inf]: no VMCB12 parser / merge logic; no
  merged NPT composition; nothing reads/writes a second (VMCB02) block; `Vcpu`
  hard-wires one VMLOAD/VMRUN/VMSAVE target; no EFER.SVME/VM_HSAVE_PA/VM_CR
  *emulation* keyed to a per-L1 virtual state (VM_CR is a fixed DISABLED lie).

## 8. processor — SvmFeatures (`crates/processor/src/svm.rs`, `lib.rs`)

- `svm()` `svm.rs:271-287`: reads Fn8000_000A (revision EAX[7:0], asids EBX,
  features from EDX|ECX<<32) only if Fn8000_0001 EDX has_svm; also reads
  MemoryEncryption Fn8000_001F. `SvmFeatures` `:52-167` parses bits NP(0),
  LBR_VIRT(1), SVM_LOCK(2), NEXT_RIP(3), TSC_RATE_MSR(4), VMCB_CLEAN(5),
  FLUSH_BY_ASID(6), DECODE_ASSISTS(7), PMC_VIRT(8), PAUSE_FILTER(10),
  PAUSE_FILTER_THRESHOLD(12), AVIC(13), VMSAVE_VIRT(15), VGIF(16), GMET(17),
  X2AVIC(18), SSS(19), SPEC_CTRL(20), ROGPT(21), HOST_MCE_OVERRIDE(23),
  INVLPGB_TLBSYNC(24), VNMI(25), IBS_VIRT(26), EXT_LVT(27), SVME_ADDR_CHECK(28),
  BUS_LOCK_THRESHOLD(29), IDLE_HLT(30), X2AVIC_EXT(ECX[6]→bit38).
- `physical_address_bits()` `lib.rs:229-239` (legacy 36 if leaf absent);
  `features()` `:214-216` cached Features incl. the two new working-tree bits
  BREAKPOINT_ADDRESS_MASK(11)/EXTENDED_BREAKPOINT_ADDRESS_MASK(12).

## 9. descriptors and ipi

- `descriptors`: `wait_until` `lib.rs:387-394` masks interrupts, tests, then
  `enable_and_hlt`. `dispatch` `dispatch.rs` splits Consumed/Passed/Redirected;
  `Unclaimed` callback = `hv-core unclaimed`. IDT entry points are
  `extern "x86-interrupt"` (`idt.rs:273-298`).
- `ipi`: `Ipi` handle from `register(handler, merge)`; `install` `lib.rs:349`
  sets up the shootdown IPI and the guest-leave IPI. `coherence.rs kick`
  `:71-91` broadcasts LEAVE_THE_GUEST and waits ACKNOWLEDGE_MICROS=100 ms;
  empty handler.

## 10. hv-core main.rs bring-up

- `bring_up` `main.rs:164-365` order: adopt address space; attach screen;
  Heap::establish (8 MiB / 2048 frames, never grows, `heap.rs`); descriptors::adopt
  + Tables::build/activate; emulate::install; probe::install; drop_lower_half;
  survey_machine (uACPI early tables + Acpi); start_clock; cpu::survey;
  paging::shootdown::watch + npt::coherence::watch; Apic::install; cpu::attach;
  ipi::install; avic::establish/policy; vlapic::install + claim_processor(Running);
  provision AVIC tables if enabled; Partition::establish; Portal::place; expose
  portal RX+RO; sink apic_page if AVIC; interpose vlapic region; barrier;
  virtualize (Host::install, Vcpu, add CPUID+INVLPGA intercepts + VMMCALL/VMLOAD/
  VMSAVE/STGI/CLGI/SKINIT, intercept vlapic+mtrr MSRs); seed firmware state +
  portal RIP + SVME; Pci::install; paging::adopt; uacpi::initialize; self_check;
  restore_legacy; `run_guest`. APs: `ap_main`→`join_guest`→`Exits::joining`.
- `virtualize` `:623-652`: sets `intercept_1 |= CPUID|INVLPGA` and
  `intercept_2 = VMRUN | VMMCALL|VMLOAD|VMSAVE|STGI|CLGI|SKINIT`.
- Memory budget: 64 MiB chunk; 8 MiB heap fixed and cannot allocate after
  bring-up (heap.rs doc `:17-32`); the rest backs NPT/VMCB/MSRPM frames.
- `config` crate: one value, `serial_seed()` compiled in (`config/src/lib.rs`).

## 11. Testing (`crates/xtask`, unit tests)

- Unit tests run on the host target `x86_64-pc-windows-msvc` (`cargo test -p
  <crate>`); library crates are target-agnostic no_std. ~900 `#[test]` total,
  concentrated in vlapic(315), emulate(203), drivers(62), npt(58), apic(52),
  memory/exits(26 each), vcpu(25), svm(18). No `tests/` integration dirs.
- Prior local logs: `tmp/baseline-tests.log` shows the descriptors "offset is
  not a multiple of 16" native-unwind failure (LLVM issue 139679);
  `tmp/baseline-lto-tests.log` shows the LTO+llvm workaround passing (emulate 154).
  Native tests need LLVM on PATH (CC=clang, AR=llvm-ar, CFLAGS=-fno-lto,
  linker-plugin LTO) per `docs/instruction-memory-resolution.md`.
- `xtask/src/vm.rs`: QEMU `-machine q35,accel=kvm,kernel-irqchip=on`,
  `-cpu host,invtsc=on,topoext=on`, `-smp 8,sockets=1,cores=4,threads=2`, 8 GiB.
  **Accelerator is KVM, `-cpu host`; there is no `+svm` and no `nested=1`** in
  the invocation. Nested SVM would require `-cpu host` on an SVM host with
  `kvm-amd nested=1`, or adding `+svm` and nested exposure. `Layering::Bare`
  boots the guest disk without pulzar.
- Diagnostics: `Census` per-CPU summaries; `vlapic::describe`; log level
  Info at runtime (`serial/src/lib.rs:116-119`), so `trace!` on the hot path is
  compiled in but discarded — measured in the hot path as branches that fall
  through on a `max_level` load.

## 12. Hot path — see `hot-path-baseline.md`.

## 13. What must change for nested SVM — see `current-state.md` §"Change list".
