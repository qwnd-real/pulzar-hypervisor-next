# Phase 4 — Events and interrupts at full fidelity

**Goal.** Every event-delivery case of `architecture.md` §7 is implemented:
dynamic L1-level gating, V_IRQ multiplexing, VGIF and vNMI for L2, NMI
windows, INIT/`#SX`, HLT in L2, CR8 with V_INTR_MASKING = 0, debug traps
around VMRUN. Windows with Hyper-V boots for the first time.

**Prerequisites.** Phase 3. Task 4.0 comes first: task 4.10 (Windows with Hyper-V) cannot pass without it.

## Tasks

| # | Task | Files |
|---|---|---|
| 4.0 | Interposed MMIO from L2 (DEC-18): `Mmio::dispatch` generic over `GuestPhysical` (the `Composed` view and generic `Linear` exist since phase 3, task 3.4b); the L0-serve arm of `nested::npf` (and the NP = 0 arm of `exits::npf` in L2 context) performs `Partition::dispatch` for L2; chunk-write step-over for L2; probe tests with an interposed region mapped into L2 by L1 (read, write, `REP MOVS`, faulting operand) | `emulate`, `partition`, `nested/src/npf.rs`, `exits/src/npf.rs` |
| 4.1 | `IntrGate::Dynamic` (VMCB12.V_INTR_MASKING = 0): L2 IF/shadow gating; L0-owned V_IRQ window with L1's request parked and restored (DEC-11); CR8 intercepts and TPR emulation against L1's controller (§7.8); remove the phase-2 limitation | `nested/src/events.rs`, `merge.rs`, `handle.rs` |
| 4.2 | L1-level interrupts not intercepted by L1 → injected into L2's IDT (`Static`/`Dynamic`, INTR intercept = 0) and committed in L1's controller | `nested/src/events.rs` |
| 4.3 | NMIs: L1 NMI → `#VMEXIT(NMI)` or injection into L2 with L2 NMI blocking tracked (vNMI in VMCB02 when L1 uses it, IRET intercept otherwise); L1's own blocking across VMRUN | `nested/src/events.rs` |
| 4.4 | Advertise VGIF and vNMI (host permitting): VMCB12 fields mapped both ways; NE-20 | `nested/src/advertise.rs`, `merge.rs`, `reflect.rs` |
| 4.5 | INIT for L1 while at L2 (intercepted → `#VMEXIT(INIT)` with INIT kept pending; not intercepted → reset); R_INIT → `#SX` | `nested/src/events.rs`, `exits/src/lib.rs` |
| 4.6 | HLT in L2 not intercepted by L1: park with the union wake predicate (DEC-20) | `nested/src/handle.rs`, `exits/src/lib.rs` (`halted`/`wakeable`) |
| 4.7 | Debug: L1 TF at VMRUN → `#DB` after the emulated exit; L1 RF; L2 RF on first instruction (hardware, via VMCB02 RFLAGS); breakpoint `#DB` discarded while L1 GIF = 0 (only relevant without VGIF, where L0 injects) | `nested/src/reflect.rs`, `inject/src/lib.rs` |
| 4.8 | Shutdown: reflected 7Fh; non-intercepted → L1 vCPU shutdown via `Pending` | `nested/src/handle.rs` |
| 4.9 | Probe suite "events": every row of the §7.3 table; V_IRQ priorities vs V_TPR, V_IGN_TPR; VINTR reflected vs L0-owned; interrupt shadow across transitions; NMI while L1 NMI-blocked; NMI into L2 with/without vNMI and the IRET window; INIT with/without intercept and with R_INIT; HLT-in-L2 woken by L1-level interrupt and by L1's V_IRQ; TF/RF around VMRUN; CR8 both ways; storms of self-IPIs and cross-CPU IPIs while L2 runs | `tools/nested-probe/src/events/*` |
| 4.10 | Windows 11 with Hyper-V enabled: boot to desktop with VBS + HVCI; WSL2 starts | `testing-and-benchmarks.md` §3 |

## Verification

Probe suites 1–4 pass; KVM L2 SMP with timer- and IPI-heavy load (e.g.
`hackbench`, `stress-ng --timer`) for 1 h without lost interrupts
(census: no `unarmed()` warnings for L1 entries and `l2_unarmed = 0` for L2 entries — an L2 entry with an L1-level event owed and no window or exit arranged —, no stalls); Windows/Hyper-V boots.

## Exit criteria

No known event-delivery gap; Windows with VBS boots on the reference machine.

## Carried over from phase 2 (decided 2026-10-02)

Phase 2 refuses, with an emulated `VMEXIT_INVALID`, every VMCB12 that leaves
the INTR intercept (`Intercepts1::INTR`) or the NMI intercept clear
(`nested::validate::supported` → `Refusal::InterruptsUnintercepted` /
`Refusal::NmisUnintercepted`). This is a fourth temporary limitation besides
NP = 1 (phase 3) and V_INTR_MASKING = 0 (task 4.1). Because of it, phase-2 code
*assumes* both intercepts are set: `Nested::owed_to_guest` /
`Nested::exit_for_guest` (`nested/src/events.rs`) always end the guest's run
with a synthesized `#VMEXIT(INTR/NMI)` when L1 is owed something, and never
inject anything into L2. Lifting it needs, specifically:

1. **Record the two intercepts per slot.** INTR and NMI are `L0_OWNED`, so
   `Route::reflects` cannot answer "does VMCB12 intercept INTR/NMI". Capture
   both bits from VMCB12's `intercept_1` in `Slot::begin` (called from
   `vmrun.rs` `run`) as slot flags.
2. **Task 4.2 — INTR not intercepted.** In `owed_to_guest`/`exit_for_guest`,
   when a maskable L1-level interrupt is deliverable (Static gate:
   `host.interruptible`) and the slot flag says INTR is *not* intercepted:
   inject it into L2 instead of synthesizing 60h — `vlapic::nominate()`'s
   vector into VMCB02.EVENTINJ (type INTR), then `vlapic::committed(vector)`;
   only when VMCB02.EVENTINJ is free, L2 has no interrupt shadow and the slot's
   L2 GIF (`Slot::gif`) is set. Otherwise arm an L0-owned V_IRQ window in
   VMCB02 (VINTR intercept, L1's own V_IRQ request parked —
   `state-mapping.md` BK22 `L0Window`) and handle the 64h exit's L0 branch in
   `handle.rs` (today it is `Owed::Nobody` when VMCB12 does not intercept
   VINTR). Under AVIC (`vlapic::avic_accelerated`) the vector comes from the
   backing page, not `nominate()`.
3. **Task 4.3 — NMI not intercepted.** When `Pending::nmi_owed` and the slot
   flag says NMI is not intercepted: inject an NMI into L2 (EVENTINJ type NMI)
   and consume the owed NMI from `inject::Pending` (needs a new `Pending`
   method; today `nmi_owed` only peeks), unless L2 is NMI-blocked; track L2's
   blocking with an IRET intercept in VMCB02 (`DYN_IRET`, `flags.l2_nmi_window`,
   `l2_iret_awaiting`) since vNMI is not advertised, and handle the 74h exit's
   L0 branch in `handle.rs` (today `Owed::Nobody`).
4. **Wake predicate.** `Nested::inner_wakeable` (`handle.rs`, used to park an
   unintercepted L2 `HLT`) must count the cases of 2 and 3 as reasons to wake:
   today it relies on `owed_to_guest` ending the run.
5. **Remove the refusal.** Drop the two `Refusal` variants and their rows in
   the `what_is_not_carried_out_is_refused` test (`validate.rs`), and the
   sentence about them in `vmrun.rs`'s module doc.

Other phase-2 behaviour to revisit in phase 4:

- **Task 4.7:** a VMRUN executed with L1's RFLAGS.TF set raises no `#DB`
  after the emulated `#VMEXIT` yet (the VMRUN completion is not applied; L1's
  RIP is set from `Host::next_rip` at the reflect).
- **L2 STGI/CLGI** (L1 not intercepting them) use parking of L1's V_IRQ request
  for L2 (`Slot::parked`) on every host; the design's internal VGIF use on
  VGIF hosts was not built, the parking alone being equivalent.
- **INVLPGB for L2:** VMCB02's INVLPGB enable copies the host's capability (as
  VMCB01 does), not 0 as `state-mapping.md` CA110 says, because L1 is not told
  of TlbiCtl and so expects its guests to execute INVLPGB on such a host.

## Pulled forward into phase 3 (2026-10-06)

The dispatch half of 4.0 was implemented in phase 3 at the user's request:
`Mmio::dispatch` and `emulate::next_rip`/`extension` are generic over
`GuestPhysical` (e2effa3), the partition dispatches through the running view
(`Partition::dispatch(.., nested: Option<NestedTables>)`, `with_running_memory`,
cc1dafb), and `nested::npf`'s L0-serve arm steps over chunk writes and
dispatches interposed accesses for L2 with NP = 1 through the composed view
(63f9641). With NP = 0, L2's NPF already went through `exits::npf` with the
guest's own view, which is right because L2's addresses are L1-physical then.
4.0 keeps only its probe tests.

## Done (2026-10-07)

Implemented without the probe harness (4.0's probe tests, 4.9) and without
4.10 (Windows/Hyper-V boot test). 4.8 (shutdown) was already complete in
phase 2 (`Answer::Shutdown` → `Pending::shut_down`, 7Fh reflected by route).

| Task | Commits |
|---|---|
| 4.1 | cd60623 (vlapic held TPR), 084095e (emulate CR operand), db5ba54 |
| 4.2 | e4e49a7 (vlapic backing-page take), fcf6f4a |
| 4.3 | cd89ee1 |
| 4.4 | bc4ecbb |
| 4.5 | 46ada6c (vlapic redirect_init), 7041850 (L2 entry and L1 itself) |
| 4.6 | 9bbafc6 |
| 4.7 | 45b8b43 (+ 0e72717 Cargo.lock) |
| l2_unarmed in NESTED_DUMP (v5) | 22fc92d |

Known limitations (accepted 2026-10-07):
- An L1-level interrupt/NMI to be injected into L2 while L2 is in an IF = 0
  interrupt shadow (MOV SS), or — static gate — held off by an L2 event going
  first while L2's IF = 0, waits for L2's next exit or for the window once
  IF = 1 (no hardware window exists for IF = 0).
- With VMCB12 VGIF, this hypervisor's V_IRQ window is also held by L2's
  V_GIF, so a Dynamic-gate #VMEXIT(INTR) waits for L2's STGI.
- L2's NMI blocking (L0-injected NMI, IRET mirror) is per slot and lasts
  while the slot holds the same VMCB12; it is not processor-wide.
- A discarded breakpoint #DB leaves DR6's B0–B3 bits as written.
- R-18 (VGIF hosts deliver L1 breakpoints during GIF = 0) stands.
- Paths needing a Vcpu (window arm/close, IRET mirror, INIT decisions,
  breakpoint discard, AVIC take) have no host unit tests; they belong to 4.9.
