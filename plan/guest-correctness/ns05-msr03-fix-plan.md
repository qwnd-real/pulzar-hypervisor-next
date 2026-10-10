# NS-05 and MSR-03: surgical implementation recommendations

Read-only investigation of production files. No source edit, build, test, or
commit was performed by this reviewer. The parent is implementing the requested
fixes and commits sequentially.

## NS-05: restore shared L2 state while L2 remains selected

The smallest correct repair is to call the existing
`Nested::resume_guest(vcpu, paged)` **before** selecting Primary, rather than
introducing another snapshot/state framework. At the end of `reflect` in
`crates/nested/src/reflect.rs`, the effective ordering should be:

```rust
let paged = self.slots.slot(slot).paging().is_some();
self.slots.slot_mut(slot).left();
self.resume_guest(vcpu, paged);
vcpu.select(BlockId::Primary)?;
self.level = Level::Guest;
```

This is safe for the current helper, because:

- Its first statement reads `*vcpu.save()`, which then belongs to the L2.
- Every subsequent save/control write uses `primary_save_mut` or
  `primary_control_mut` explicitly.
- Every dirty-state operation uses `soil_block(BlockId::Primary, ...)`.
- `Nested::set_gif`, in `crates/nested/src/svm_insn.rs:315`, reads/writes only
  primary controls, and updates the primary virtual-SVM copy; it does not consult
  the selected VMCB or `Nested::level`.
- Selecting Primary is infallible in the current implementation of
  `Vcpu::select` (`crates/vcpu/src/vcpu.rs:470`); only a missing auxiliary block
  can return `NoSuchBlock`.
- Leaving the slot only changes slot bookkeeping. It does not overwrite the
  selected hardware VMCB save area.

Add a brief self-contained comment at the ordering point, explaining that the
shared fields must be read while the exited guest remains selected. Strengthen
`resume_guest`'s documentation to state this selected-source requirement. This
makes the ownership invariant explicit without a new public API.

The current helper copies a complete `SaveArea`; that copy predates this repair.
A four-field snapshot would be smaller, but is not required for correctness and
should not expand this commit merely for unrelated optimization. If the parent
prefers an explicit capture, a private four-field value is technically sound,
but do not add both approaches or a generic state-transfer abstraction.

### Exact fields and effects to preserve

| Item | Required behavior |
|---|---|
| CR2 | L1 receives the selected L2's latest CR2. Dirty `FAULT_ADDRESS`. |
| DR6 | L1 receives L2's latest DR6, with `Dr6Flags::STEP` additionally set when L1 was stepping VMRUN. Dirty `DEBUG_REGISTERS`. |
| SPEC_CTRL | L1 receives L2's latest value under the currently exposed shared-register profile. This field is uncached; no new clean group is needed. |
| PAT without L1 NPT | L1 receives L2's PAT; dirty `NESTED_PAGING` if the value changes. |
| PAT with L1 NPT | Preserve L1 PAT; L2 PAT is already written back to VMCB12 by `write_back`. |
| L1 RIP/RAX | Continue applying the existing stored host next-RIP and VMCB operand. The separate address-size/RAX problem is NS-09 and is not part of this change. |
| DR7/RF/shadow/GIF | Retain existing breakpoint disable, RF clearing, shadow clearing, predictor handling and GIF clearing. |
| Other L1 state | Preserve the independent L1 host state; do not copy the whole L2 SaveArea into Primary. |

`vmrun::run` takes the original shared SPEC_CTRL from the primary guest when
building L2 (`vmrun.rs:272`), and `merge::uncached` installs it (`merge.rs:372`).
The current nested CPUID profile does not advertise independent SPEC_CTRL
virtualization. Therefore carrying L2's last value back follows the profile
already modeled by these entry helpers. Do not add new SPEC_CTRL virtualization
or VMCB12 writeback semantics in this commit.

### Existing test facilities and honest validation

There is no existing host-constructible `Vcpu` or `Nested` integration fixture.
`Vcpu::create`/`Nested::new` require real host/physical-memory state, while the
existing unit tests use plain `Vmcb`, `SaveArea`, and pure decision/merge helpers.
Do not fabricate a zeroed `Vcpu`, dangling Host reference, or privileged fixture
merely to make this two-line ordering change appear exercised.

Run `cargo test --release -p nested` and required project gates. Those existing
tests verify surrounding state/merge behavior, **not this exact selected-source
ordering**. A real differential guest test remains the decisive regression:
distinct L1/L2 CR2/DR6/SPEC_CTRL values, NPT on/off, PAT changed/unchanged, and L1
TF clear/set, followed by an L1-requested L2 exit. Check returned L1 state and
VMCB12 contents.

If a new host unit test is required now, a small pure restoration helper over
two `SaveArea` values can verify the field-transfer rules above with sentinel
values and preservation of unrelated fields. However, such a test alone cannot
prove `reflect` supplied the selected L2 state. Do not describe it as an
end-to-end reproduction of the original selection bug. Avoid adding a generic
mock-Vcpu layer for this task.

## MSR-03: use one implemented-bit policy before all mutation

### Policy source

Use `processor::implemented().efer` for the default disabled-SVM personality.
This existing cached policy already handles NX, SCE, LME/LMA, SVME, inverse
LMSLE support, FFXSR, TCE, MCOMMIT, INTWB, UAI, automatic IBRS and EnhancedTlbi.
Do not copy its per-feature CPUID logic into `exits`.

For the nested personality, use the exact `Nested::limits.efer` that VMRUN
validation already uses. It is currently the host policy with EnhancedTlbi
removed, because the exposed SVM CPUID ECX is zero. Add only a narrowly named
read-only accessor, for example:

```rust
/// The extended feature register bits the guest's processor implements.
#[must_use]
pub const fn efer_mask(&self) -> u64 {
    self.limits.efer
}
```

This accessor is needed by `exits`; exposing the complete Limits structure or
duplicating the EnhancedTlbi subtraction there would be broader than necessary.
Use the same nested mask for L1 and L2 writes: L2 runs on L1's exposed processor
profile when L1 leaves this instruction to hardware/L0. The currently narrowed
CPUID and entry-validation policy remain unchanged.

### Validation and side-effect order

At the beginning of `Virtualization::write_efer`, derive the implemented mask
through `nested.as_deref()`. Test `value & !implemented != 0` instead of
`value & EFER_RESERVED != 0`.

Keep the existing checks that LME cannot change while paging and that LMA must
match its current value. They must run **before** `write_inner_efer` or
`Nested::write_efer`, because those update virtual SVME and potentially
intercepts. Preserve the default VM_CR.SVMDIS check. A rejected request must
leave all saved/virtual state unchanged and use the existing #GP path without
retiring the instruction.

On accepted writes, continue forcing the hardware SVME bit independently of
guest-visible SVME, and dirty the existing control-register group. Do not add
MSR-04 TLB-invalidation changes to this separately requested MSR-03 commit.

### Meaningful host tests

`exits/src/msr.rs` currently tests only two timestamp arithmetic helpers and has
no Vcpu fixture. Extract the existing **preflight** checks into a small pure
helper taking written value, current EFER, current paging state, and the
implemented mask. Call that helper from production before any mutation. This
gives meaningful deterministic tests without adding a new dependency or relying
on the build host's CPUID features.

Use synthetic profiles and test:

1. Every feature-gated EFER bit is rejected when absent from the supplied mask
   and accepted when present, with compatible LME/LMA/paging setup.
2. In particular, LMSLE absent is rejected; supported EnhancedTlbi is accepted
   in the default profile and rejected in the nested narrowed profile.
3. Architecturally reserved bits stay rejected; adding support for one bit does
   not make unrelated reserved bits legal.
4. LMA changes still fault in both directions; preserving it is accepted.
5. LME changes fault while paging, are accepted when paging is off, and no-op
   writes remain accepted.

Use named existing `EferFlags` and `processor::registers` constants in these
tests, not another literal EFER feature table. Keep VM_CR/SVME mutation logic in
the existing handler; the pure helper must not independently implement it a
second time. Existing `nested::virtual_svm` tests already cover lock/enable
state transitions, but the production ordering still needs direct review.

### Remove only the obsolete mask infrastructure

`EFER_RESERVED` has one production consumer: this `exits` handler. After it is
replaced, remove the unused static policy in `crates/svm/src/msr.rs`, its four
private feature-bit constants, and its mask-specific compile-time assertions.
Update that module's references/documentation accordingly. Remove the
mask-specific assertion/import in `exits/src/msr.rs` as well.

This is cleanup made necessary by this change: retaining a second, now-unused
policy also retains its incorrect claim that EnhancedTlbi is universally
reserved. The processor policy is the single appropriate implementation. If
removing the `EferFlags` import from `svm::msr`, use its fully qualified rustdoc
link for the remaining EFER-address documentation.

Likely touched crates: `exits`, `nested`, and `svm`. Run host tests for all three,
then the required image build/Clippy/format configurations for the commit. No
new dependencies, lint exceptions, toolchain/config changes, or timing probes
are needed.
