# APIC-02: implementation plan and review notes

Read-only implementation investigation, 10 October 2026. No production source or
commit was changed by this investigation. The parent is implementing the fixes
as separate commits; this plan concerns only the logical task-priority fix.

The concrete proposal is `apic02.patch`, generated from unmodified source into
`apic02-proposed/`. Version 2 includes the all-primary-entry V_TPR mirror below.
The proposed files passed rustfmt before delivery to the parent; this agent did
not compile or apply the patch. The parent is applying it and owns subsequent
build, lint and test results. Later coherence adjustments should be read against
the current source, not reapplied from this initial patch.

## Required invariant

Keep one complete guest TPR byte authoritative at a time:

- With primary AVIC disabled, the `Vlapic` model owns all eight bits. MMIO/x2APIC
  writes update that byte. Every primary CR8 write is intercepted and explicitly
  writes `Priority::of_class(new_class)`, including a write of the same class.
  Ordinary exits do not import the four-bit VMCB value back over the model.
- With primary AVIC enabled, the backing page owns the byte and CR8 writes must
  not be intercepted. Hardware clears the low nibble for CR8 writes; existing
  exit synchronization copies the complete backing byte into the model.
- On every primary entry, mirror the authoritative byte's class into V_TPR:
  model when primary AVIC is off, backing when it is on. AVIC disables V_IRQ,
  V_INTR_PRIO, V_IGN_TPR and V_INTR_VECTOR, but **not V_TPR**. Reads of primary
  CR8 remain hardware operations returning V_TPR in either mode. No new read
  intercept is needed for the primary guest. This also reconciles primary
  V_TPR after an unmasked L2 write updated its own selected VMCB and the shared
  controller byte while the primary VMCB was idle.

Comparing old/new V_TPR classes cannot distinguish an unrelated exit from a
same-class CR8 write. Preserving the low nibble only when the class is unchanged
is therefore insufficient.

There is no suitable CR8 post-write trap. APM section 15.35.10 restricts supported
write traps to CR0/CR3/CR4/EFER and to SEV-ES guests. Actual AVIC plus ordinary
CR8-write interception is invalid (`vcpu/src/invalid.rs`, `avic`, current line
611). Keep that validation intact.

## Recommended primary intercept policy

Put the act of changing the primary CR8-write intercept in `vcpu`, and make the
primary entry path select the policy from the **actual primary VMCB AVIC enable
state after reconciliation**.

1. Add a small `Vcpu::intercept_task_priority(intercepted: bool)` method beside
   the existing control/interception methods. It changes only the primary CR8
   write intercept and marks `BlockId::Primary`, `CleanBits::INTERCEPTS` only
   when that bit changes. Use the existing `InterceptBitmap` operations and
   `ControlArea::set_intercept_bitmap`; no new mask utility or dependency is
   needed. A private constant is
   `ExitCode::write_control_register(8)`, with the architectural register number
   given a name. Preserve every other intercept bit.
2. In `Exits::enter`, immediately after `avic_reconcile` and `Driving::of`, call
   this with `driving.intercepts_task_priority()`. Thus the software path sets
   the bit before its first entry, including no-AVIC provisioning,
   reset/startup, successful demotion and
   reconciliation failure. A failed demotion that leaves the actual AVIC bit
   set must leave CR8 un-intercepted.
3. AVIC **promotion** needs one paired change: a software block now arrives with
   CR8 interception enabled, so the existing prospective `avic_refusal` would
   reject it before `enable` could clear the bit. Have `Vcpu::avic_refusal` check
   the complete **planned** control state: take a local `ControlArea` copy,
   remove only the owned CR8-write intercept with the same existing bitmap
   operation, and pass that copy to the existing `invalid::arming`. Document
   that successful arming removes the software-owned CR8 intercept. This is a
   1-KiB temporary only on an activation/face transition, not on every exit.
   Do not skip the `AvicCr8Intercepted` error and continue: that would skip later
   pointer/limit checks hidden behind the first failure.
4. In `vlapic::avic::activation::enable`, after all fallible preparation and
   publication succeeds, call `vcpu.intercept_task_priority(false)` immediately
   before committing the AVIC enable bits. No fallible preparation may follow
   the removal while the block still intends to run in software. Existing
   publication rollback remains intact. `switch` already starts with AVIC on
   and should already have the bit clear; it uses the same prospective check.
5. The post-reconcile entry method restores the software intercept if disabling
   succeeded even when later carry-back failed. No per-entry clear-then-set
   cycle is necessary. Such a cycle needlessly dirties intercepts on every
   software exit and should be avoided.

`Exits::run` calls `Exits::enter` before the first VMRUN, and the primary
post-reconcile block is not run for an already-selected L2. Thus no blanket
CR8 intercept needs adding to `Vcpu::new`, and primary policy must not alter the
auxiliary VMCB's separate nested route.

The local planned-control copy is preferable to a temporary live-bit removal
with rollback: all existing error returns keep the actual software block
protected. The actual VMCB validator still rejects AVIC plus CR8 interception.

## Preserve the model on ordinary software exits

In `vlapic/src/machine/exits.rs`:

- Remove the `class` argument from public `observe_task_priority`. Its software
  branch does nothing; its backing branch retains
  `activation::sync_task_priority(vlapic)`.
- Rename `TaskPriority::Block` to `TaskPriority::Model` and update its documents
  in `avic/activation.rs`: the software model, not the four-bit control field,
  now owns TPR between entries. `held_task_priority` reads that model as before.
- In `set_held_task_priority`, calculate `Priority::of_class(class)` once, use
  `Vlapic::set_task_priority` to store the complete byte, and write the same
  byte to backing when primary AVIC owns it. Keep `vlapic.heard()`.
- Remove the now-unused low-level `Vlapic::observe_task_priority(class)` method
  in `registers/task_priority.rs`. Its old behavior is exactly the bug; retaining
  an unused duplicate setter would be misleading.

In `exits/src/lib.rs`, update the exit-boundary call and the relevant exit/mirror
comments. Remove the false "subclass is unobservable" paragraphs in
`vlapic/src/priority.rs`; the priority arithmetic itself needs no change.
The entry mirror is unconditional and reads `held_task_priority` with actual
primary AVIC state. The prior public model-only `task_priority` getter and its
export become unused and are removed. `Driving::intercepts_task_priority` is a
separate software-only decision.

Existing `Projection::of`, `Projection::into_model`, and backing TPR
accesses already transfer the complete byte. Do not truncate them or rebuild
them. Tests should ensure the new policy actually preserves their result across
the next ordinary software exit.

## Reuse one CR8 handler for primary and nested guests

The existing implementation is split between
`exits/src/inner.rs::task_priority` (operand resolution and completion) and
`nested/src/handle.rs::task_priority` (register effects). Do not add a parallel
primary copy.

Move those two pieces into one private `exits/src/task_priority.rs` module,
with its required module docs. This is the layer that already owns instruction
completion, guest fault injection, the partition address view, and access to
the existing virtual LAPIC API.

Recommended shared entry signature:

```rust
pub(crate) fn exit(
    vcpu: &mut Vcpu,
    partition: &Partition,
    running: Option<NestedTables>,
    write: bool,
    deliver: &mut impl Deliver,
    completed: Completion,
) -> Flow
```

Keep the existing structure:

1. Resolve the GPR with `svm::exit::MovCr` when `is_mov` is set; otherwise use
   the existing guest-fetch decoder through `with_running_memory`.
2. For a read, obtain `vlapic::held_task_priority(primary_accelerated)?.class()`
   and write its zero-extended value to the **selected** GPR. The existing
   `Vcpu` GPR accessor correctly handles RAX/RSP and the auxiliary block.
3. For a write, read the selected GPR at the architectural width (below),
   validate the class, and call existing `vlapic::set_held_task_priority`.
   Update the selected VMCB V_TPR and soil its interrupt group when required.
4. On an illegal operand, queue `#GP(0)` without changing TPR, V_TPR or RIP.
   On success, call `Completion::apply`, preserving RF/shadow/TF/debug
   retirement. An inability to resolve host state remains a reported failure,
   not a silently completed instruction.

Add the primary CR8-write code to the existing `Exits::instruction` path so
completion is prepared before effects, then call the shared module with
`running=None`, `write=true` and primary pending events. Change the nested
`Answer::TaskPriority` arm to call the same module. Remove the old nested
effect function and imports/constants made unused by the move; retain the
nested route's CR8 read/write constants and `Answer` variant.

An actual intercepted CR8 instruction has already passed hardware privilege
and encoding checks at this exit boundary. Do not broaden this work into a
general CR0/CR3/CR4 emulator or a new instruction dispatch abstraction.

## Required 32-bit and AMD fallback handling

New primary interception must not spread the existing nested CR8 operand-width
bug or AMD-decode omission into an otherwise native primary path.

- Determine executing code width with existing
  `Addressing::from_vcpu(vcpu).long_mode()`, not EFER.LMA alone. It already
  handles compatibility code correctly. MOV CRn uses r64 in 64-bit code and
  r32 outside it, even in a 16-bit code segment; operand-size prefixes do not
  make it an r16 operation.
- On a write, ignore the GPR's high 32 bits outside 64-bit code **before**
  checking reserved CR8 bits. Then accept only classes 0 through 15. A source
  `0xDEAD_BEEF_0000_0003` is valid in 32-bit/compatibility code and invalid in
  64-bit code. Source GPR contents themselves remain unchanged. Reads return
  the zero-extended class; the existing whole-GPR write already achieves the
  required 32-bit zero extension.
- Use iced-x86's existing `DecoderOptions::AMD` for the shared decoder's
  `decoded` and `warm` construction in `emulate/src/mmio/decode.rs`. Pulzar is
  AMD-only; this supplies the legal LOCK MOV CR8 decoding without hand-parsing
  prefixes. **Both operand fallback and no-nRIP completion fallback must use
  this profile.** Changing only `control_register_operand` leaves the earlier
  completion decode failing on old CPUs.
- Iced's AMD option also correctly changes its documented AMD branch/far-form
  decode behavior; do not disable invalid-instruction checks. Run the existing
  emulator suite to catch assumptions about Intel decoding rather than silently
  rewriting unrelated emulator semantics.
- If updating the narrow operand API while extracting the handler, have it
  confirm the requested direction and CR8 rather than accepting an arbitrary
  MOV CRn after fallback re-fetch. A minimal explicit API is
  `emulate::task_priority_operand(vcpu, guest, write) -> Result<Option<u8>, _>`,
  replacing the sole-used general `control_register_operand` export. It matches
  the appropriate `Mov_cr_r32/r64` or `Mov_r32/r64_cr` code and the CR8 operand.
  Keep `None` as the existing retry-without-completion path if the instruction
  bytes no longer name that operation. This avoids building a general decoder
  result object solely for one control register.

The legal alternate encodings are `F0 0F 22 /0` and `F0 0F 20 /0` and work with
SVM disabled too (APM section 15.21.3). Examples include `F0 0F 22 C3` for a
write through EBX in 32-bit code, and normal REX CR8 forms in 64-bit code.

## Nested ownership and routes

No nested routing-policy change is required:

| L1 request | Required result |
|---|---|
| V_INTR_MASKING=0, CR8 access not intercepted by L1 | Existing `CR8_ACCESS` route enters the shared handler and accesses L1's actual virtual LAPIC; writes clear its subclass, update VMCB02 V_TPR and selected state |
| V_INTR_MASKING=0, L1 requests CR8 access intercept | Existing `Nested::answer` reflects before the handler; no L0 TPR effect |
| V_INTR_MASKING=1, no L1 intercept | L2 CR8 runs natively against VMCB02 V_TPR; L1 TPR byte is unchanged |
| V_INTR_MASKING=1, L1 requests intercept | Reflect as today; no L0 TPR effect |

`vlapic::avic_accelerated(vcpu)` intentionally reads the **primary** VMCB through
`face_of`, even when an auxiliary block is selected. Preserve that choice in
the shared handler: L2 without masking is accessing L1's controller, whose
authoritative byte can still be in L1's AVIC backing page. The selected
`vcpu.control_mut()` is separately the VMCB02 V_TPR copy that AMD updates when
masking is disabled. Do not confuse these two ownership decisions.

On return to L1, removing the old unconditional V_TPR import is essential:
otherwise a correctly updated model/backing byte could again be overwritten by
an old primary V_TPR before its next mirror. Primary policy belongs only to the
primary pre-entry path, after the early L2-entry branch.

## Meaningful host tests and guest validation

Use existing test scaffolding; no new framework is needed. An earlier version
of this plan overstated its reach: a host test cannot directly construct a
`Vlapic` with the current API. `CpuIndex` construction is private to the CPU
roster, and `Model::of_machine` requires real local-APIC state. Existing face
tests explicitly test pure decisions without constructing a controller. Do not
add privileged, unsafe, or test-only constructors just to reach these paths.

1. **Byte preservation and class writes (`vlapic`).** Existing pure priority
   tests check PPR/APR subclass arithmetic. The software exit now contains no
   model write; the explicit CR8 setter always calls `Priority::of_class` and
   the existing model setter, including same-class writes. These global call
   paths are source-reviewed rather than directly host-tested. The required
   guest probe is TPR=0x35, unrelated exit/read=0x35, CR8=3/read=0x30, and
   CR8=7/read=0x70. Repeating CR8=3 is still an explicit write. Do not add a
   test that merely repeats this implementation in a local integer variable.
2. **Interception/planned-state contract (`vcpu`, `exits`).** Start with mixed
   read/write/debug/exception/intercept bits. Toggle only CR8 writes, verify
   every other bit survives, and verify an unchanged selection does not dirty
   intercepts. Check actual AVIC+CR8 interception still fails validation.
   Prospective promotion with the software bit set must check a copy with it
   clear, while still rejecting a deliberately bad AVIC pointer or limit.
   Test all actual/wanted combinations, especially wanted-hardware/actual-
   software on failure and wanted-software/actual-hardware on failed demotion.
3. **Mode-aware class extraction (`exits` or `emulate`).** Exercise 0, 15, 16,
   bit 31, bit 32 and high-only source bits in 64-bit, compatibility32,
   protected32 and non-64-bit16 code. Invalid values must leave state/RIP alone.
   Use an independently expected table, not the same masking expression in
   the expected result.
4. **Real decoding/fetch (`emulate`).** Extend current `control.rs` operand
   tests using `Machine::long_mode`, `protected`, `real`, `save` mutations for
   compatibility, and `Memory`. Cover normal REX encodings, R15/RAX/RSP,
   AMD LOCK forms in both directions and multiple modes, ignored operand-size
   prefixes, and a non-CR8/wrong-direction instruction returning no operand.
   Test actual software page fetch as well as `with_fetched` bytes and verify
   the no-nRIP completion length for the LOCK form.
5. **Backing serialization (`vlapic`).** The proposal tests a projection with
   TPR=0x35 through `overlay`, reset-image `publish`, and `Projection::take`,
   and confirms the whole byte remains both in the returned projection and
   backing slot. It then writes a simulated hardware CR8 result of 0x30 and
   verifies that byte is imported. This tests actual serialization; it does
   not execute AVIC, `Projection::into_model`, software exit observation or a
   complete activation transition. Those require the guest probes below.
6. **Nested route regression (`nested`).** Existing `route.rs` tests already
   enumerate the input/intercept combinations, and `merge.rs` checks actual
   composed bitmaps. Retain them and add explicit CR8 cases from the matrix
   above if they are not clear in failures. Check that requested L1 intercepts
   are reflected before effects. Existing `inner` selected-block semantics
   must remain intact after the shared-handler move.
7. **Retirement.** Reuse existing `Completion`/`Retirement` tests and check the
   handler invokes completion only after a valid write. A guest TF test should
   see one post-instruction #DB; invalid CR8 input should fault at the original
   RIP and retain the complete old TPR byte.

Existing relevant tests include `exits::tests::the_shape_of_an_entry_is_whatever_
the_control_block_carries`, `every_decision_an_entry_makes_follows_the_one_term`,
`vlapic::avic::activation::tests::the_task_priority_has_one_authority_per_exit`,
`vcpu::invalid::tests::an_arming_is_judged_before_it_happens`,
`an_arming_sees_the_fields_the_block_already_carries`, the CR8 validation tests,
the control operand decoder tests, and the processor/arbitration subclass tests
in `vlapic/src/priority.rs`. Update descriptions that encode the removed bug;
keep actual-hardware validity tests strict.

After meaningful host tests, run the required image/Clippy/format gates and all
touched-crate release tests. Expected touched crates are `exits`, `nested`,
`vlapic`, `vcpu`, and `emulate`; no manifest change is required. A suggested
single logical subject is `vlapic: preserve task priority across software exits`.

Host tests cannot establish actual MOV-CR8 interception, clean-bit reload or
AVIC transition behavior. The decisive guest sequence is write MMIO TPR=0x35,
CPUID/read it unchanged, MOV CR8=3/read it as0x30, repeat with a different class,
then repeat across software/AVIC transitions and the four nested cases. Include
32-bit/compatibility LOCK encodings and TF/fault ordering. No such privileged
probe was executed during this planning pass.

## Cross-review corrections and remaining transition caveat

The all-entry V_TPR correction is supported by AMD APM volume 2 revision 3.45:
section 15.21.2 (printed p. 554) specifies loading V_TPR on VMRUN and saving it on
VMEXIT; section 15.29.4.1 (printed p. 592) explicitly says AVIC CR8 reads return
V_TPR; section 15.29.3.1 (printed pp. 590–591) specifies backing-byte and V_TPR
synchronization. A native MOV-CR access passes its non-memory exception checks
before the intercept (Table 15-7, printed p. 534), so no new CPL validator is needed.

A separate pre-existing coherence defect prevents claiming the whole failed
transition matrix solved by version2 alone: `active_for`/`driving`, used by
MMIO/x2APIC TPR accesses, derive desired activation from mode and inhibition,
while the exit and shared CR8 paths use actual primary AVIC state. Failed
promotion or machine-wide inhibition while another CPU remains armed can make
them disagree. The page-ownership `authorities` array is not an actual-AVIC
snapshot because software x2APIC need not claim the xAPIC page.

The parent is evaluating a narrow coherence adjustment: intercepted TPR reads
use the model, which primary exit imported before any access, and all emulated
TPR writes update model and provisioned backing independent of desired state.
This covers unmasked L2 writes because they update the same model; masked native
L2 CR8 remains private. Inactive backing is rebuilt on activation. Apply this
only to explicit guest writes, not the raw model setter used by synchronization
and reset/carryback. Preserve byte masking and avoid error recovery that imports
an old backing byte over a new emulated write. Privileged hardware transition
probes remain necessary even after host gates pass.

## Additional existing issue: stale backing processor priority

The AVIC backing PPR can remain stale across host-emulated TPR and ISR changes.
`activation::backing_write_task_priority` only writes the TPR slot;
`take_deliverable` modifies ISR and `end_of_interrupt` clears ISR without
refreshing PPR. Both MMIO `register_value` and x2APIC `msr_read` return the
backing PPR while their hardware-ownership path is selected.

The decisive path does not depend on assumptions about whether VMRUN refreshes
PPR: let L1 use AVIC and run L2 with V_INTR_MASKING=0. An L0-handled L2 CR8 write
changes L1's backing TPR, and a later L0-handled L2 APIC PPR read can still return
the old slot while L1 has never resumed. A nested delivery or EOI changing
backing ISR has the same problem. AMD APM 15.29.3.1, printed p. 591, says AVIC
maintains backing PPR when TPR or the highest ISR changes; host stores do not
execute those intercepted guest operations in hardware.

This is a separate, conditional mismatch: medium severity and moderate probe
effort (nested SVM plus AVIC); high confidence in the stale software-read path.
`highest_deliverable` already computes current processor priority from backing
TPR and highest backing ISR, so delivery selection there avoids the stale slot.
Reuse that arithmetic and `Activation::highest`, rather than adding another
priority formula. A complete mitigation computes intercepted PPR reads from
the authoritative TPR/ISR and refreshes the backing PPR after every host change
to either input before hardware can consume it. A TPR-only refresh would leave
the ISR/EOI cases unresolved. APIC-02's byte fix should not silently claim this
separate issue solved. No privileged probe was run for this finding.
