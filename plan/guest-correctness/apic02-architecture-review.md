# Independent APIC-02 plan review

Reviewed the implementation plan against current source and AMD APM Volume 2,
revision 3.45, on 10 October 2026. Read-only production review; no source edits
or privileged experiments. The patch author and parent were sent both concerns
below before implementation finished.

## Required correction: primary V_TPR remains meaningful with AVIC

The plan repeats an existing source claim that V_TPR is unused under AVIC. This
is too broad. APM section 15.29.4.1, printed page 592, states:

> Enabling AVIC implicitly disables the V_IRQ, V_INTR_PRIO, V_IGN_TPR, and
> V_INTR_VECTOR fields in the VMCB Control Word. Enabling AVIC also affects CR8
> behavior independent of V_INTR_MASKING enable (bit 24): writes to CR8 affect
> the V_TPR and update the backing page and reads from CR8 return V_TPR.

Section 15.21.2, printed page 554, says V_TPR is loaded from the VMCB by VMRUN
and written back by VMEXIT. Section 15.29.3.1, pages 590-591, describes the
backing TPR/V_TPR synchronization for hardware TPR and CR8 accesses. It does not
justify assuming a software backing-page write also updates an inactive primary
VMCB's V_TPR field.

Concrete sequence: L1 is accelerated with class 3 in its VMCB. L2 runs with
L1's V_INTR_MASKING=0 and writes CR8=7. The planned shared handler updates L1's
backing/model TPR and the selected L2 V_TPR. Primary V_TPR still says 3. Returning
to accelerated L1 without reconciling that field can restore the wrong class
for CR8 reads. First promotion and reset also deserve the same explicit check.

**Recommendation:** Mirror the primary V_TPR from
`held_task_priority(actual_primary_accelerated).class()` on **every primary
entry**, after AVIC reconciliation and before nomination. Read backing for
actual AVIC, model otherwise. Do not use desired policy or a possibly stale
model as the source on the accelerated path. A failed authoritative read must
not silently substitute stale state.

Keep CR8 write interception as a **separate software-only predicate**. Changing
`Driving::mirrors_task_priority()` to always true and then using it to select
interception would create the invalid AVIC-plus-CR8-write-intercept combination.

Linux's current `arch/x86/kvm/svm/svm.c` also invokes `sync_lapic_to_cr8` before
entry except when the nested guest owns a separately virtualized TPR. That is
corroborating implementation evidence, not a substitute for AMD's contract.
The fetched read-only reference is `linux-svm-review.c` in this directory.

## Required ownership decision: face accesses still follow desired AVIC

The new model/CR8 policy uses actual primary AVIC state. Existing face accesses
do not consistently do so:

- `crates/vlapic/src/face/mmio.rs:244` directs TPR writes into backing through
  `activation::active_for(vlapic)`; `register_value` uses it for TPR/PPR/banks.
- `crates/vlapic/src/face/msr.rs:359` and `:375` use `activation::driving`, which
  currently resolves `active_face`, the desired policy/guest-mode state.
- `activation::reconcile` can leave desired and actual states different.
  `AvicRefused` deliberately leaves the desired policy available; other
  failures may leave AVIC enabled while inhibiting desired activation.

On failed promotion, desired-on/actual-off can therefore send MMIO writes to
backing while the new intercepted CR8 writes update the software model. The
two interfaces then disagree. Conversely, after machine-wide inhibition but
before this vCPU's demotion, desired-off/actual-on can send an emulated TPR
write only to the model; `disable()->sync_into_model` may then overwrite it with
the old backing value. Interposition of the shared APIC page provides a path
to software MMIO handling while this primary VMCB remains accelerated.

This is an existing discrepancy but directly conflicts with the plan's claim
that the software model owns the byte for every actual-software entry and with
its failed-transition test matrix. The parent must either make the TPR face
paths follow the same actual authority or choose an explicit failure policy
that prevents executing in a split state. A recorded committed AVIC state can
serve deep face paths that cannot receive a `Vcpu`, but the existing
`Activation::authorities` array is **not** that state: it records whether an
xAPIC register-page claim requires software interposition and is false for
other modes too.

## Plan elements independently validated

- Software CR8 writes need explicit observation, including same-class writes:
  comparing classes cannot distinguish a write that clears the subpriority
  from an unrelated exit. APM page 591 explicitly says CR8 writes clear TPR
  bits 3:0.
- Actual AVIC must never run with the ordinary CR8-write intercept set.
  `vcpu::invalid::avic` checks this before the remaining pointer/limit checks.
- Prospective promotion can validate a local copy with the L0-owned software
  intercept removed, provided actual enable commits that removal before AVIC
  becomes enabled. It must not suppress the first validation error and skip
  the remaining validation.
- `enable` performs its fallible preparation and publication before setting
  actual AVIC bits. Clearing the owned software intercept at that final commit
  point is appropriate. No live clear/rollback cycle is needed on steady
  software entries.
- Post-reconcile primary policy must use actual AVIC even after an error.
  Auxiliary L2 blocks must not inherit the new primary-only interception bit.
- Existing nested routing correctly reflects L1-requested CR8 accesses before
  applying shared effects. For L1 V_INTR_MASKING=0, both L1's controller and
  selected VMCB02 V_TPR must change; for V_INTR_MASKING=1, L2's own virtual TPR
  must not modify L1's byte.
- `avic_accelerated(vcpu)` deliberately reads the primary VMCB. Preserve that
  ownership for shared L2 CR8 effects, while selected GPR and selected V_TPR
  accesses continue to refer to L2.
- `Addressing::long_mode()` checks LMA **and CS.L**. It is appropriate for
  choosing the 64-bit CR8 source versus the low 32 bits in other code modes.
- APM section 15.21.3, page 554, explicitly allows the LOCK MOV CR0 alternate
  CR8 encoding in 32-bit and 64-bit modes even with EFER.SVME clear. Using
  iced-x86's AMD profile for both operand fallback and no-nRIP completion is
  appropriate. Do not disable invalid-instruction checks or parse prefixes by
  hand.
- A shared private exit handler reuses the existing nested operand/effect path
  and common completion/fault machinery. It avoids a second primary CR8
  implementation with divergent width/retirement semantics.

The unapplied patch still needs review after integrating the two ownership
corrections. Host tests must cover actual/desired disagreement and a full
primary/auxiliary TPR/V_TPR sequence; passing only enum/predicate tests cannot
show that the byte follows the correct owner.

## Applied version 2 and narrow face-coherence decision

The applied version 2 was reviewed after the parent reported 707 passing host
tests across `emulate`, `exits`, `nested`, `vcpu` and `vlapic`. The reviewer did
not rerun those gates. The all-primary-entry V_TPR mirror and distinct
software-only CR8 intercept predicate are present. The shared handler retains
selected GPR/V_TPR effects, actual primary controller ownership, instruction
completion/fault delivery, AMD fallback decoding and source-width narrowing.

The proposed narrow face adjustment is sufficient for TPR byte ownership:
intercepted TPR reads use the model; explicit emulated TPR writes update the
model and mirror its masked byte to any provisioned backing page without using
desired AVIC policy. Do not add mirroring to the raw model setter used by
reset, backing import and carry-back.

Every primary exit imports the full byte before emulation if actual primary
AVIC is enabled. L2 starts after L1's VMRUN exit performed that import; L2 has
no hardware AVIC, and its shared CR8 and emulated TPR writes maintain the two
copies. Inactive backing need not follow software CR8 writes because reads
use the model and promotion rebuilds the page. Masked L2 CR8 remains private.

`backing_write_task_priority` performs all fallible resolution before its one
store. Its activation object, per-CPU reserved page and direct-map geometry
are immutable after provisioning; a successful activation has already reached
that same slot. Demotion or policy inhibition cannot cause a new lookup
failure. An absent backing page while running software is harmless because no
hardware uses it and promotion must first construct a usable one. No generic
handoff recovery should be added after the model write: `hand_back` and later
`disable` can import an older byte and undo that write.

No additional blocker was found for this scoped TPR-byte/CR8 fix. Actual guest
execution is still required to establish hardware intercept and clean-bit
behavior; host tests alone do not do so.

## Separate retained finding: emulated backing TPR does not refresh PPR

`activation::backing_write_task_priority` and the existing accelerated MSR TPR
branch store TPR only. `activation::msr_read` and the accelerated MMIO PPR path
return the backing PPR slot directly. No software helper currently updates that
slot after the emulated TPR write.

This can be observed without relying on whether VMRUN recomputes PPR: L1 runs
with AVIC, enters L2 with auxiliary AVIC off, and L2 writes the shared APIC TPR
through an emulated MMIO or x2APIC access and then reads shared APIC PPR before
L1 resumes. The model and backing TPR have changed, but backing PPR retains the
previous answer. A TPR decrease or increase with no in-service vector makes
the discrepancy direct. The retained desired-versus-actual issue can also
make PPR select an inappropriate bank authority during failed transitions.

The TPR-byte fix neither creates nor resolves this existing PPR side-effect
gap. A follow-up can reuse `priority::processor_priority` with the full new TPR
and `Activation::highest` on the authoritative in-service bank, resolve all
required slots before publication, and update backing PPR beside TPR. Related
software ISR mutations also require checking before claiming full PPR
coherence. Avoid computing PPR from the model's ISR while backing owns it.

Architecture basis: AMD APM volume 2 revision 3.45, section 15.29.3.1, printed
page 591: AVIC maintains backing PPR and updates it when TPR or highest ISR
changes. The description concerns hardware guest register handling and does
not establish that arbitrary host stores to backing TPR refresh PPR while a
different non-AVIC guest runs. No privileged probe was executed here.
