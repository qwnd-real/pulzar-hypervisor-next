# Pulzar current state, for the nested-SVM design

Prepared for the lead architect designing nested SVM (guest L1 — the
firmware-booted OS — running its own L2 guests via VMRUN) on top of Pulzar.
Every claim is checked against the source and cites `path:line (item)` from the
repo root. Source: branch `main` at `63fafe4` **plus the uncommitted
working-tree changes** in `git status` (emulate `retire.rs`, the
`Completion`/`debug_trap` plumbing across `exits`, two new `processor` feature
bits). Terminology follows the hardware anchor: **L0** = Pulzar, **L1** = guest
hypervisor, **L2** = L1's guest; **VMCB01** = the block L0 runs L1 with,
**VMCB12** = L1's block describing L2 (in L1 memory), **VMCB02** = the block
hardware actually runs L2 with. Tags: **[fact]** read in code, **[inf]**
inference, **[anchor X]** = item in
`.tmp/nested-virt/hardware-anchor/15-implications-for-nested.md`.

Companion files: `analysis/codebase-notes.md` (exhaustive per-module notes),
`analysis/hot-path-baseline.md` (compiled-code measurements of the exit/enter
round trip). The AMD-architecture requirements this is compared against are in
`.tmp/nested-virt/hardware-anchor/`.

## Executive summary

Pulzar is a single-guest, pass-through type-1 SVM hypervisor. It runs exactly
one guest (the firmware it booted), one virtual processor per physical
processor, with nested paging, an emulated LAPIC (optionally hardware-driven via
AVIC), device interposition for NVMe/Ethernet identity, and a diagnostic
hypercall. Its intended guest-visible personality is "a machine whose firmware
disabled and locked SVM": every SVM instruction is intercepted and turned into
#UD (`crates/exits/src/hidden_svm.rs:14-16`), EFER.SVME reads back 0
(`crates/exits/src/msr.rs:188`), and VM_CR reads back locked+disabled
(`crates/exits/src/msr.rs:384`).

That personality is **not currently coherent**, which matters for nested work:
CPUID still advertises SVM (bit `0x8000_0001` ECX[2]) and passes leaf
`0x8000_000A` through unchanged (`crates/exits/src/cpuid.rs:140-142`, and no code
anywhere touches `0x8000_000A`), and the guest can reach the real
`VM_HSAVE_PA` MSR because it is intercepted nowhere (security finding S1 below).
So the machinery to make nested SVM *either* invisible *or* supported is
partly present and partly contradictory. A nested design starts by choosing the
personality and making CPUID, the SVM MSRs, and the SVM-instruction handlers
agree — then builds VMCB12 emulation, VMCB02 construction, and merged NPT on top.

The core structural facts a nested design must live with:
- The world switch (`crates/vcpu/src/switch.rs:173-289`) is hard-wired to one
  VMLOAD/VMRUN/VMSAVE target and one host snapshot; it does not take separate
  L1 and L2 targets.
- `crates/svm` models the full VMCB (control + save), intercepts, events, clean
  bits, MSRPM/IOPM positions, and AVIC tables with compile-time offset checks —
  a complete toolbox for *reading and writing* a VMCB, but nothing that parses a
  guest-supplied VMCB12 or composes two NPTs.
- The exit loop (`crates/exits/src/lib.rs`) routes every SVM instruction to
  `hidden_svm::refuse`; there is no reflect-to-L1 path and no per-L1 virtual SVM
  state.
- One ASID per partition (`crates/partition/src/asid.rs`), one NPT per partition
  (`crates/npt`), identity guest-physical→system-physical mapping.

## 1. World switch and vCPU (`crates/vcpu`)

**Instruction sequence around VMRUN** `crates/vcpu/src/switch.rs:173-289`
(`enter`, `#[inline(always)]`): RAX = guest VMCB PA, RCX = `&Block`;
`push rbp/rbx/rcx`; load 13 GPRs then RCX from the block; **`vmload rax; vmrun
rax; vmsave rax`**; `pop rax`; store the 14 GPRs back into the block; `mov rax,
[rax+SNAPSHOT]; vmload rax; stgi; pop rbx; pop rbp`. The pre-VMRUN VMLOAD and the
post-exit VMSAVE both use RAX = the same guest VMCB (`switch.rs:210-217`); the
final VMLOAD restores the host's FS/GS/TR/LDTR/KernelGsBase/syscall MSRs from a
**once-per-CPU snapshot page**, not a per-exit VMSAVE (doc `switch.rs:22-35`;
snapshot taken in `Host::install` `host.rs:143-148`). No FP/SSE saved
(soft-float target, `switch.rs:37-45`). GIF must be clear and IF set on entry
(`switch.rs:159-160`). [fact]

**Block layout** `switch.rs:112-124`: `#[repr(C, align(64))]`, 14 GPRs then the
snapshot PA; asserted align 64, size ≤ 128, snapshot past the registers
(`switch.rs:316-327`). [fact]

**Entry / clean-bit / TLB publication** `crates/vcpu/src/vcpu.rs:390-407`
(`run`): each entry reads the accumulated `entry.clean`/`entry.tlb`, writes them
into the VMCB (`control.clean`, `control.tlb_control`), then resets `self.entry`
to `Entry::CACHED` (ALL_CACHED / DoNothing). First entry publishes
`Entry::UNSEEN` (nothing_cached). Callers accumulate via `soil(CleanBits)`
(`vcpu.rs:465-467`) and `flush()` (`vcpu.rs:480-482`); `flush_command` =
`FlushGuest` if `FLUSH_BY_ASID` else `FlushAll` (`vcpu.rs:936-942`). [fact]

**validate / INVALID handling** `vcpu.rs:359-421`: `validate()` runs the
software consistency checks once before the first entry; if `exit_code ==
INVALID` after a switch it re-runs `validate()` and returns
`VcpuError::Invalid` (`vcpu.rs:409-416`). `invalid::check`
(`crates/vcpu/src/invalid.rs:317-401`) implements the mode-independent subset of
the VMRUN checks (SVME, CR0/CR4/DR upper bits, EFER reserved, long+PAE+PE,
CR4.CET⇒WP, CR3/NPT/IOPM/MSRPM widths, VMRUN-intercept, ASID≠0, EVENTINJ
type/vector, g_pat) and deliberately under-reports mode-dependent bits
(`invalid.rs:13-36`); `avic`/`arming` (`invalid.rs:418-532`) cover the AVIC
entry rules. [fact]

**VMCB and MSRPM allocation** `vcpu.rs:222-305` (`create`): one VMCB frame + one
MSRPM frame (order-1) from `Frames`; MSRPM seeded with `INTERCEPTED_MSRS`; sets
the mandatory `intercept_1 = MSR_PROT`, `intercept_2 = VMRUN`, NP enabled +
INVLPGB-enable, nested_cr3, asid, AVIC pointers. Writes no guest state. [fact]

**VM_HSAVE_PA setup and host VMSAVE snapshot** `crates/vcpu/src/host.rs:109-155`
(`Host::install`, once per CPU): enable `EFER.SVME`; if `TSC_RATE_MSR`, set
`TSC_RATIO = ONE`; allocate an hsave page and `Msr(VM_HSAVE_PA).write` it;
allocate a **second** page and `vmsave` the host state into it. Two separate
pages by design — the hsave page's format is the processor's, the snapshot page
is an architectural SaveArea reloaded on every exit (`host.rs:9-41`). [fact]

**One vCPU per physical CPU** `vcpu.rs:179-183` (`Vcpu` is `!Send`+`!Sync`):
the processor caches a VMCB by physical address on the CPU that entered it; the
block must not move or be entered on another CPU without clearing clean bits
(safety `vcpu.rs:348-355`). A pass-through hypervisor satisfies this by
construction. [fact]

**RunPhase callbacks and GIF/IF** `vcpu.rs:359-421`, `809-816`: `run` enables IF
once (so V_INTR_MASKING captures host IF=1 at VMRUN), then per iteration:
`clgi`; call `RunPhase::Enter` (GIF clear — must not wait for an interrupt);
publish clean/tlb; `switch::enter` (VMRUN sets GIF, #VMEXIT clears it, the
switch's `stgi` restores it); on return call `RunPhase::Exit` (GIF+IF set, an
interrupt taken while the guest ran has already been delivered to the host
handler). [fact] Nothing models a guest with GIF=0 (see §3). [inf]

## 2. Exit handling (`crates/exits`)

**`Exits::exit`** `crates/exits/src/lib.rs:263-361`. Order before the dispatch
match, and why (`lib.rs:241-262`), each measured in `hot-path-baseline.md`:
(1) read `exit_code`; (2) `partition.after_exit()` (`lib.rs:269`) — relaxed
"I left the guest" store; (3) `census.record` (`lib.rs:270`); (4)
`vlapic::observe_task_priority` (`lib.rs:275`) — take guest TPR out of the AVIC
backing page or the control block; (5) `vlapic::set_away(false)` (`lib.rs:282`);
(6) `vlapic::avic_unpublish_running` (`lib.rs:290`); (7)
`interrupts.complete_iret` (`lib.rs:291`); (8) if `Pending::needs_next_rip`,
compute `next_rip` via `emulate::next_rip` under `with_memory` (`lib.rs:292-307`);
(9) `interrupts.harvest` (`lib.rs:308`) — recover an interrupted event from
EXITINTINFO before EVENTINJ is overwritten; (10) `firmware.retire` if a portal
exists (`lib.rs:312`). [fact]

**Dispatch** `lib.rs:315-354`: a jump table over exit codes `0x60–0x86` plus a
compare chain for `0x400–0x402` (decoded in `hot-path-baseline.md` §c). CPUID/
MSR/VMMCALL/HLT → `instruction`; NPF → `nested::exit`; AVIC_INCOMPLETE_IPI /
AVIC_NOACCEL → `avic`; **VMRUN/VMLOAD/VMSAVE/STGI/CLGI/SKINIT/INVLPGA →
`hidden_svm::refuse`**; VINTR/INTR/NMI → Resume; IRET → `intercepted_iret` +
Resume; default → Leave. [fact]

**`Exits::enter`** `lib.rs:416-536`: `shutdown()`→Leave; `set_away(true)`;
`avic_reconcile`; `Driving::of(avic_accelerated)`; if Hardware `avic_hand_over`,
if Software `mirror_task_priority`; drain `take_nmi`; `!running()`→Held+Leave;
`nominate`; `commit`; `partition.before_entry`; if Hardware `avic_publish_running`.
[fact]

**`hidden_svm.rs`** `crates/exits/src/hidden_svm.rs:14-16`: injects
`Event::exception(INVALID_OPCODE)` and resumes. The one place SVM instructions
become #UD. [fact]

**`cpuid.rs`** `crates/exits/src/cpuid.rs:94-159`: masks OSXSAVE/X2APIC/APIC/
OSPKE/HYPERVISOR_PRESENT/EXTENDED_APIC_SPACE and zeroes the hypervisor leaf
range. **It does NOT clear the SVM bit** (`0x8000_0001` ECX[2]) — removed in
commit `8e40080` — and **leaf `0x8000_000A` is passed through unchanged**; no
code masks it (`cpuid.rs:140-145`). SKINIT is not cleared either. [fact] So a
guest is told SVM exists and sees the real SVM feature leaf while every SVM
instruction #UDs — the "hidden extension" premise the rest of the code rests on
(`cpuid.rs:70-93`, `hidden_svm.rs:11-14`) is contradicted here.

**`msr.rs`** `crates/exits/src/msr.rs`: `Virtualization` holds only a virtual
`VmCr` (`:88-90`). `VM_CR` reads back `DISABLED` = lock+svm_disabled
(`:182,384`); writes discard the lock/disable bits, store the other three
(`:229-235`). `SVM_KEY` reads 0, writes dropped (`:187,206-209`). `EFER` read
masks SVME off (`:188`); `write_efer` (`:429-446`) rejects reserved bits and
LME-change-while-paging, forces SVME on, keeps LMA — but does **not** fault on
setting SVME while virtually disabled, nor on an LMA change (audit M03), and
rejects EnhancedTlbi bit 24 even where advertisable (audit M04). `TSC_RATIO`
reads/writes fault (`:292`). `IA32_PAT` is the guest's g_pat (`:193,467-478`).
[fact]

**`instruction.rs`** `crates/exits/src/instruction.rs` (working-tree state):
`Completion { next_rip, retirement }` (`:12-15`); `new` captures
`Retirement::prepare` before effects; `apply` sets RIP via `retirement.complete`
and raises #DB if owed (`:26-31`). `next_rip` is computed by
`emulate::next_rip` (§5). [fact]

**`census.rs`** per-CPU exit-code counters (dense `[0x100]` + sparse `[8]` +
incomplete-IPI/noaccel buckets); summary every 2000 exits (`census.rs:60-70`).
[fact] **`firmware.rs`** `Firmware` stages Portal→LoaderHandled→Handed→Gone;
`handed` (`:219-291`) restores BootServices, masks legacy PICs, `nvme::adopt`,
`ethernet::adopt`, `apic::start`, `vlapic::bring_up_finished`. **`hypercall.rs`**
decodes VMMCALL with the `PULZ` selector (`hypercall/src/lib.rs:71`), version
gated, any privilege level; APIC_DUMP fills a guest buffer. [fact]

## 3. Event injection (`crates/inject`)

`Pending` (`crates/inject/src/lib.rs:100-107`) is per-CPU, non-atomic:
`interrupted`, `nmi`, `nmi_blocked`, `awaiting_iret`, `shutdown`, `blocking`.
`harvest` (`:131-149`) reads EXITINTINFO; `raise_exception` (`:168-190`) combines
into #DF/shutdown; `commit` (`:286-315`) chooses interrupted→NMI→candidate and
arms a window; `window_open` = shadow clear && IF (`:579-588`). [fact]

**Which intercepts / interrupt-control bits VMCB01 carries** `arm(vcpu)`
(`:671-686`): `intercept_1 |= INTR | NMI | HLT`; `interrupt_control.
intercept_interrupt_masking = true` (**V_INTR_MASKING**); if `VNMI && VGIF`
(`Blocking::supports_virtual`), also `virtual_gif`, `virtual_gif_enable`,
`virtual_nmi_enable`. Dynamically: **VINTR** while an interrupt window is armed
(`arm_window` `:456-471`) and **IRET** while NMI-blocked without vNMI
(`:390,437`). So VMCB01 carries INTR/NMI/HLT/V_INTR_MASKING/VGIF/V_GIF/
V_NMI_ENABLE plus dynamic VINTR/IRET. [fact]

**Assumptions that break if the guest can have GIF=0** [inf]: VGIF is enabled
only to let hardware track NMI-blocking (`:678-684`), not to give L1 a virtual
GIF it can toggle. There is no CLGI/STGI virtualization for a guest (both are
intercepted to #UD, §2), no V_GIF-gated hold of pending L1 events, and
`Blocking::Iret` assumes a single NMI-blocking window per CPU, not L1's own
NMI-blocking state layered under L0's. A nested design giving L1 a virtual GIF
must add all of this (see [anchor F8], [anchor A14]).

## 4. Interrupt controller as used by exits (`crates/vlapic`)

The exit loop drives the emulated LAPIC through `set_away` /
`observe_task_priority` / `nominate` / `committed` / `take_nmi` / `raise_nmi` /
`running` / `hold` / `settle` and, when a CPU drives the controller in hardware,
`avic_reconcile` / `avic_hand_over` / `avic_publish_running` /
`avic_unpublish_running` / `avic_accelerated` / `avic_deliverable` /
`avic_unaccelerated_{trap,refused}` / `avic_incomplete_ipi` (`vlapic/src/lib.rs:105-136`).
`current()` maps `cpu::current().index()` to the per-CPU controller
(`machine/registry.rs:45-62`). [fact]

- `set_away` (`registers/startup.rs:68-70`) is a SeqCst store paired with a
  SeqCst request-bit scan; the lost-wakeup argument is in `delivery/doorbell.rs:1-47`.
- `nominate`/`committed` (`machine/exits.rs:43-74`) select the highest
  deliverable + highest blocked vector without consuming, then move requested→
  in-service once injection is known.
- `avic_publish_running`/`unpublish_running` (`avic/activation.rs:1493-1565`) set/
  clear `IS_RUNNING` in the physical-ID table so a peer's hardware may resolve an
  IPI to this CPU without an exit; `publish_entry`/`unpublish_entry` toggle
  `IS_VALID`. `is_running` is an acquire load (`:1627`).
- **How another CPU forces this one out of guest mode:** `delivery/doorbell.rs`
  `nudge`/`interrupt` send the AVIC doorbell IPI; the physical interrupt (with
  V_INTR_MASKING=1, gated by host IF) forces the target out of the guest and the
  handler is empty — the exit itself is the work (`ipi/src/coherence.rs:10-19`).
- **Physical interrupts after STGI** reach `hv-core unclaimed`
  (`hv-core/src/main.rs:560-591` via `descriptors::adopt`): NMI →
  `vlapic::raise_nmi`; other external → `vlapic::arrived(vector)`
  (`lifecycle/arrival.rs:62`), which injects, publishes to AVIC, or withholds the
  physical EOI.
- **AVIC activation** is decided once at boot in `hv-core/src/avic.rs:177-262`
  (`decide`): software-only unless SVM+AVIC and the max APIC id fits a mode;
  SEV-SNP without HV-in-use writes → software; erratum #1235 (Zen 0x17, Dhyana
  0x18) disables IPI virtualization. [fact]

## 5. Memory (`crates/npt`, `crates/memory`, `crates/paging`, `crates/emulate` entry points)

**NPT tree** `crates/npt/src/tree/entry.rs:74-166`: `Entry::{Absent, Table,
Leaf}`; tables are Present+User+Writable (a guest PT walk is a user write at the
nested level); leaves are write-back (no cache bits), NX from absent EXECUTE,
large-page bit from level. Levels: Page(4K), Directory(2M), Pointer(1G), Root
(`tree/walk.rs:56-83`); 1G leaves only with `Features::GIB_PAGES`. [fact]

**Map / fault path** `crates/npt/src/lib.rs:397-424` (`fault`) →
`map/mod.rs:112-178` (`resolve`, order: ≥limit Unaddressable → Interposed →
Sink(given)/Interposed(withheld) → Exposed → chunk Shadow → identity Ram
spa==gpa). Regions: **identity** RAM; **chunk shadowed by a zero frame**
(Shadow, one shared RX zero page for all hypervisor memory); **interposed/
protected** (device apertures, Trap::Writes|Everything, ≤64); **sunk/give/
withhold** (register page, a private writable frame nothing reads, ≤4); **exposed**
(portal, RX/RO, ≤4). `map.rs:112-178`. [fact]

**Per-CPU frame lists** `crates/npt/src/frames.rs`: DEPTH 16, RESERVE 3;
`replenish` refills from `paging::with` before the map lock is taken, so the
steady fault path allocates nothing and takes no address-space lock
(`lib.rs:48-56`). [fact]

**coherence.rs** `crates/npt/src/coherence.rs`: `epoch`/`inside`/kick handshake
(doc `:28-62`). `before_entry` (`lib.rs:504-511`) publishes `inside`, fences
(`lock or [rsp],0`, `coherence.rs:447`), acquire-loads the epoch, and flushes the
guest's translations if it moved. `after_exit` (`lib.rs:512-514`) clears
`inside`. A barrier (`barrier` `lib.rs:484-502`) advances the epoch and kicks
every CPU inside the guest via the `ipi` hook. [fact]

**crates/memory** `Physical` (`physical.rs:26-260`) reads/writes guest physical
memory through the NPT + direct map, splitting RAM pages independently and
checking `Translation.writable` and real-RAM backing (`ram_span` `:219-232`,
uses `paging::with`); `table32/64`/`replace32/64` are atomic guest-PT
accessors. `walk/` (`walk/mod.rs:34-258`) walks legacy/PAE/long/5-level guest
tables, **sets A/D bits** (`mark32/64`, `update_bits` ACCESSED always, DIRTY on
leaf write, `:178-214`), checks reserved bits and permissions
(`access.rs Permissions` user/write/execute + WP + SMEP/SMAP + PKRU). CPL from
`Addressing.cpl`. [fact]

**crates/paging** 64 MiB chunk, 4K frames, 2 MiB align, 1 GiB mapping window
(`chunk.rs:45-68`); buddy allocator zeroes runs and refuses metadata frames
(`frames.rs:107-165`); `paging::with` locks the single `AddressSpace` with
reentry refusal (`global.rs:108-116`); direct map covers all RAM RW-NX-WB. [fact]

**crates/emulate entry points** `next_rip` (`lib.rs:159-164`): uses NRIPS +
`nrip_valid(reason)` (instruction/MSR/IOIO classes, **not** NPF) to read
`control().next_rip`, else decodes with iced-x86. `Mmio::dispatch` (`lib.rs:228…`)
performs a MOV against a device with a provenance check against the reported
NPF; `install()` warms the decoder at boot. `Retirement` (`retire.rs`, working
tree) captures DR state before effects and reports whether a #DB is owed. [fact]

**Driver interposition** NVMe registers two `Trap::Writes` regions
(`drivers/nvme/src/controller.rs:151-160`), Ethernet `Trap::Everything`
(`drivers/ethernet/src/intel.rs:100`, `realtek.rs:130`), both via
`partition.interpose`, adopted from `firmware.handed`. [fact]

## 6. ASIDs (`crates/partition/src/asid.rs`)

`Asid(u32)` newtype; `Asids { next, count }` hands ascending values from
`FIRST_GUEST = 1`, never reuses, errors `OutOfAsids` at `count` (`asid.rs:82-95`).
**One ASID per partition** (`partition/src/lib.rs:94,250-251`) shared by every
CPU (so INVLPGB broadcasts match). INVLPGB-enable is set in the block's
`NestedPagingControl` when the CPU reports `INVLPGB_TLBSYNC`
(`vcpu.rs:290-292`); INVLPGA is intercepted (`hv-core/src/main.rs:634`). [fact]

## 7. crates/svm — what exists vs what nested needs

Modules and key types (all with compile-time offset asserts,
`crates/svm/src/lib.rs:76-94`): `vmcb` (`Vmcb` = `ControlArea`@0 + `SaveArea`@0x400;
`HostSavePage`), `control` (`ControlArea` full Table B-1; `InterruptControl`,
`NestedPagingControl`, `VirtualizationControl`), `save` (`SaveArea` Table B-2,
`g_pat`@0x268), `intercept` (`Intercepts1/2/3`, `ControlRegisterIntercepts`,
`ExceptionIntercepts`, `TlbControl`, `ErapControl`), `exit` (`ExitCode` all
codes, `Reason`, `IoAccess`, `NestedPageFault` with bit32 final / bit33 walk /
bit37 SSS, `MovCr`, `MovDr`), `event` (`Event` = the shared EVENTINJ/EXITINTINFO
encoding, `EventKind`, `InterruptState`), `clean` (`CleanBits`, 13 groups),
`permissions` (IOPM/MSRPM positions, `MsrAccess`), `avic`
(`AvicPhysicalTable`, `IncompleteIpiExit`, `UnacceleratedAccessExit`,
`IpiFailure`, `Doorbell`), `msr` (all SVM MSRs + `VmCr`, `HostSaveAddress`,
`SvmKey`, `TscRatio`, `Ignne`, `SmmControl`). [fact]

**What nested SVM will need that is absent** [inf]: nothing parses a
guest-supplied VMCB12 or validates it against L1's virtual feature set; nothing
composes two NPTs into a merged VMCB02 NPT; nothing reads or writes a second
(VMCB02) hardware block; `Vcpu`/`switch` name a single VMLOAD/VMRUN/VMSAVE
target; `Virtualization` (`exits/msr.rs`) keeps a fixed `DISABLED` `VmCr` rather
than a per-L1 virtual SVM enable/lock/hsave state; there is no EVENTINJ⇄
EXITINTINFO round-trip for a reflected L2 exit beyond the single-level
`inject::harvest`/`commit`.

## 8. crates/processor — SvmFeatures detection

`processor::svm()` (`crates/processor/src/svm.rs:271-287`) reads Fn8000_000A
(SvmRev EAX[7:0], ASID count EBX, feature bits EDX|ECX<<32) only if Fn8000_0001
EDX advertises SVM, plus MemoryEncryption from Fn8000_001F. `SvmFeatures`
(`svm.rs:52-167`) parses NP(0), LBR_VIRT(1), SVM_LOCK(2), NEXT_RIP(3),
TSC_RATE_MSR(4), VMCB_CLEAN(5), FLUSH_BY_ASID(6), DECODE_ASSISTS(7), PMC_VIRT(8),
PAUSE_FILTER(10), PAUSE_FILTER_THRESHOLD(12), AVIC(13), VMSAVE_VIRT(15),
VGIF(16), GMET(17), X2AVIC(18), SSS(19), SPEC_CTRL(20), ROGPT(21),
HOST_MCE_OVERRIDE(23), INVLPGB_TLBSYNC(24), VNMI(25), IBS_VIRT(26), EXT_LVT(27),
SVME_ADDR_CHECK(28), BUS_LOCK_THRESHOLD(29), IDLE_HLT(30), X2AVIC_EXT(ECX[6]).
`physical_address_bits()` (`lib.rs:229-239`, legacy 36 if the leaf is absent);
`features()` (`lib.rs:214-216`) caches the general feature set including the two
new working-tree bits BREAKPOINT_ADDRESS_MASK(11) / EXTENDED_BREAKPOINT_ADDRESS_MASK(12).
[fact]

## 9. crates/descriptors and crates/ipi

`descriptors::wait_until` (`lib.rs:387-394`) masks, tests, `enable_and_hlt`;
`dispatch` (`dispatch.rs`) splits Consumed/Passed/Redirected, routing unclaimed
interrupts to the `hv-core unclaimed` callback; IDT entry points are
`extern "x86-interrupt"` (`idt.rs:273-298`). `ipi::install`
(`ipi/src/lib.rs:349`) registers the shootdown IPI and the guest-leave IPI;
`coherence::kick` (`ipi/src/coherence.rs:71-91`) broadcasts LEAVE_THE_GUEST and
waits 100 ms with an empty handler — the physical interrupt forcing the target
out of guest mode is the whole mechanism. [fact]

## 10. hv-core bring-up (`crates/hv-core/src/main.rs`)

Per-CPU bring-up order in `bring_up` (`main.rs:164-365`): adopt address space →
attach screen → `Heap::establish` → descriptor tables → `emulate::install` →
`probe::install` → drop firmware half → survey ACPI → clock → `cpu::survey` →
shootdown/NPT coherence watch → `Apic::install` → `cpu::attach` → `ipi::install`
→ `avic::establish`/`policy` → `vlapic::install` + `claim_processor` → provision
AVIC tables → `Partition::establish` → `Portal::place` → expose portal +
sink/interpose + barrier → `virtualize` (Host::install, Vcpu, intercepts) →
`seed` firmware state → `Pci::install` → `paging::adopt` → uACPI → self-check →
restore legacy PICs → `run_guest`. APs run `ap_main`→`join_guest`→
`Exits::joining`. `Exits::run` is called from `run_guest` (`main.rs:427-450`,
boot CPU) and `join_guest` (`main.rs:512-521`, APs). [fact]

**Memory budget:** 64 MiB chunk; **8 MiB heap fixed and unable to allocate after
bring-up** (`hv-core/src/heap.rs:17-32,52-58`); the rest backs NPT/VMCB/MSRPM
frames from the buddy allocator. A nested design's VMCB02/merged-NPT frames must
come from that pool. **crates/config** currently exposes one value,
`serial_seed()`, compiled in (`config/src/lib.rs:30-34`). [fact]

## 11. Testing infrastructure

Unit tests run natively on `x86_64-pc-windows-msvc` (`cargo test -p <crate>`);
library crates are target-agnostic no_std (AGENTS.md §2). ~900 `#[test]`,
concentrated in vlapic (315), emulate (203), drivers (62), npt (58), apic (52),
memory/exits (26 each), vcpu (25), svm (18); no `tests/` integration dirs.
Native builds need LLVM on PATH (CC=clang, AR=llvm-ar, CFLAGS=-fno-lto,
linker-plugin LTO) to work around the LLVM Windows-unwind failure
(`docs/instruction-memory-resolution.md`; `tmp/baseline-lto-tests.log` shows the
workaround passing). `crates/xtask/src/vm.rs` runs QEMU with **`-machine
q35,accel=kvm,kernel-irqchip=on`, `-cpu host,invtsc=on,topoext=on`, `-smp
8,sockets=1,cores=4,threads=2`** — **no `+svm`, no `nested=1`** in the
invocation (`vm.rs:33-44,176-182`). `Layering::Bare` boots the guest disk with
no hypervisor for differential testing. Diagnostics: per-CPU `Census`
summaries, `vlapic::describe`; runtime log level Info
(`serial/src/lib.rs:116-119`), so `trace!` on the hot path is compiled in but
discarded (measured as fall-through branches, `hot-path-baseline.md`). [fact]

Nested testing will require an SVM-capable QEMU/KVM configuration (nested KVM on
an AMD host, or `-cpu` with `+svm` and nested exposure) — none exists in xtask
today. [inf]

## Security findings surfaced in passing

**S1 — the guest can reach the physical `VM_HSAVE_PA` (0xC001_0117).** [fact]
It is in none of the interception sets: not `INTERCEPTED_MSRS`
(`crates/vcpu/src/vcpu.rs:87-96`), not `vlapic::intercepted()`
(`crates/vlapic/src/face/msr.rs:130-132`), not `exits::mtrr::intercepted()`
(`crates/exits/src/mtrr.rs:138-144`). The only references to the constant are its
definition (`crates/svm/src/msr.rs:386`), the host writing the real register
(`crates/vcpu/src/host.rs:141`), and a compile-time assertion that the MSRPM
merely *has room* for its bit (`crates/svm/src/permissions.rs:238-244`, which
does not set it). With `MSR_PROT` on but that bit clear, a guest RDMSR/WRMSR of
`0xC001_0117` reaches the machine's real host-save-area pointer (audit finding
M01). A nested design **must** intercept it (it is `WRMSR`-checkable and is one
of the registers L1 legitimately programs — see change list). This is the single
most load-bearing gap for nested work because VM_HSAVE_PA is exactly the
register L1 must own virtually.

**S2 — inconsistent SVM personality.** [fact] CPUID advertises SVM and passes
`0x8000_000A` through (`cpuid.rs:140-145`), and SKINIT is not cleared, while
every SVM instruction #UDs and EFER.SVME/VM_CR read back disabled. Whichever
personality the nested design chooses (hide vs support), CPUID and the MSR/
instruction handlers have to be made to agree.

**S3 — EFER write legality gaps** (audit M03/M04): `write_efer`
(`exits/msr.rs:429-446`) does not fault on setting SVME while virtually disabled
or on an LMA change, and rejects EnhancedTlbi even when advertisable. These feed
directly into a virtual EFER.SVME model.

## 13. What must change for nested SVM — per crate/file/function

Each item marked **[fact]** (a concrete gap read in the code) or **[inf]**
(design consequence). Cross-references to the hardware anchor in brackets.

### crates/exits/src/cpuid.rs
- Decide and enforce the personality. To **support** nested: stop hiding, and
  instead *rewrite* leaf `0x8000_000A` to advertise only the SVM sub-features L0
  actually emulates for L1 (NP, NRIPS, NEXT_RIP, FLUSH_BY_ASID, VMCB_CLEAN as
  chosen), and report an ASID count L0 can back; today the leaf is passed
  through untouched (`cpuid.rs:140-145`). [fact→inf] [anchor A9, D-of §8, gotcha 40]
- To **keep hiding**: clear ECX[2] (SVM) and ECX[12] (SKINIT) on leaf
  `0x8000_0001` and zero leaf `0x8000_000A`. [fact]

### crates/exits/src/msr.rs (`Virtualization`)
- Replace the fixed `DISABLED` `VmCr` with a per-L1 virtual SVM state:
  virtual `EFER.SVME`, `VM_CR` (LOCK/SVMDIS/R_INIT), `SVM_KEY`, and **a virtual
  `VM_HSAVE_PA`** with the WRMSR width/alignment checks
  (`msr.rs:88-90,182-235,429-446`). [fact] [anchor A2, A4, gotcha 42]
- Intercept and emulate `VM_HSAVE_PA` (S1). [fact]
- Make `write_efer` fault on SVME-while-disabled and LMA changes, and honour
  EnhancedTlbi where advertised (S3). [fact]

### crates/vcpu/src/vcpu.rs (`INTERCEPTED_MSRS`, `create`)
- Add `VM_HSAVE_PA` (and, if L1 SVM is offered, the SVM MSR block) to the
  always-intercepted set (`vcpu.rs:87-96`). [fact]
- `create` will need to build **VMCB02** for L2 in addition to VMCB01 for L1
  (currently one block per vCPU) (`vcpu.rs:222-305`). [inf] [anchor C1, C7]

### crates/exits/src/hidden_svm.rs and crates/exits/src/lib.rs (dispatch)
- The VMRUN/VMLOAD/VMSAVE/STGI/CLGI/INVLPGA arm (`lib.rs:327-333`) must branch
  on L1's virtual `EFER.SVME`: #UD only when SVME=0, otherwise **emulate** the
  instruction rather than refuse it. `hidden_svm::refuse` becomes the SVME=0
  path only. [fact] [anchor A1, A2, gotcha 1]
- Add exit routing that runs L0-specific work first, then decides per L2 exit
  whether L1's VMCB12 intercept applies and reflects if so (a reflect-to-L1 path
  that does not exist today). [inf] [anchor B1–B10, C1]
- VMMCALL from L2 must not be treated as an L0/portal hypercall unless L1 left
  it unintercepted; otherwise #UD or forward (`lib.rs:378-383`,
  `hypercall.rs`). [inf] [anchor gotcha 27, 28]

### crates/vcpu/src/switch.rs (`enter`)
- The switch must take **separate VMLOAD/VMSAVE and VMRUN targets** (VMCB02 for
  the run, L1's live register state for the VMSAVE/VMLOAD of FS/GS/TR/LDTR/
  syscall) rather than the single hard-wired RAX target (`switch.rs:190-247`).
  [fact] [anchor A8, B6]
- The once-per-CPU host snapshot (`host.rs:143-148`) assumes host state never
  changes; running L2 does not violate it, but restoring L1's host context on an
  emulated #VMEXIT to L1 is new work L0 must do from its saved copy. [inf]
  [anchor A5, B4]

### crates/vcpu/src/invalid.rs
- Reuse `check`/`avic` to validate **VMCB12** values against L1's virtual feature
  set (MBZ bits, widths, ASID≠0, VMRUN-intercept, EVENTINJ), producing a
  synthesised `VMEXIT_INVALID` to L1 rather than a host error
  (`invalid.rs:317-532`). [fact→inf] [anchor A9, A10, gotcha 3, 4, 7]

### crates/inject/src/lib.rs
- Honour a **virtual GIF** for L1: hold INTR/NMI/SMI/INIT for L1 during its
  GIF=0 window and deliver on L1's STGI; today `arm` only uses VGIF for hardware
  NMI tracking and nothing models guest GIF=0 (`inject/src/lib.rs:671-717`,
  §3). [fact] [anchor F7, F8, A14]
- Extend the EVENTINJ⇄EXITINTINFO round-trip to a two-level model: an L2 event
  in delivery must be surfaced in VMCB12.EXITINTINFO on a reflected exit, and
  L1's VMCB12.EVENTINJ must be validated and carried into VMCB02
  (`harvest`/`commit` `:131-159,286-315`). [inf] [anchor A13, B7, F1, F11]

### crates/vlapic (AVIC) and crates/exits/src/lib.rs (`enter`)
- The AVIC running-bit and backing-page machinery
  (`avic/activation.rs:1493-1565`, `lib.rs:532-534`) assume one guest per CPU;
  while L2 runs, IsRunning/host-APIC-ID entries in L1's AVIC tables name L1's
  virtual CPUs and cannot be consumed by hardware — L0 must shadow L1's AVIC
  tables or not advertise AVIC to L1. [inf] [anchor gotcha 41, E12]

### crates/npt and crates/memory
- Compose a **merged NPT** for L2 = L1-NPT (L2-gPA→L1-gPA) ∘ L0-NPT
  (L1-gPA→hPA), parsing L1's NPT format from L1's paging mode captured at its
  VMRUN, setting A/D bits in L1's NPT, and classifying NPFs as L0's vs L1's
  (bit32/bit33) for reflection. The current NPT is a single identity map
  (`npt/src/map/mod.rs:112-178`, `tree/entry.rs`). [inf] [anchor E1–E11, B2]
- `coherence.rs` must extend the epoch/kick barrier to the composed tables: a
  change to L0's NPT for L1 that backs L2 memory must flush every physical ASID
  used for that L1's L2s (`coherence.rs`, §5). [inf] [anchor D5, D6]
- The `memory` walker already sets A/D and checks permissions
  (`walk/mod.rs:178-222`) — reusable for L2 guest-PT walks and for emulating L2
  instructions against interposed MMIO. [fact] [anchor E4]

### crates/partition/src/asid.rs
- Map (L1 VM, L1 vCPU, L1-ASID [, L1's nCR3/CR3 context]) → physical ASID(s);
  emulate L1's TLB_CONTROL and INVLPGA against those. The allocator hands one
  ASID per partition today and never reuses (`asid.rs:57-95`). [fact→inf]
  [anchor D1–D3, D8]

### crates/exits/src/avic.rs, nested.rs (L2 MMIO)
- Emulating an L2 instruction that touches interposed MMIO must decode against
  L2's linear→gPA→(merged NPT)→hPA path; the emulator entry points
  (`emulate::next_rip`, `Mmio::dispatch`, `nested::interposed`) work at one
  level today (`nested.rs:56-73`, `avic.rs`). [inf] [anchor E1, gotcha 43]

### crates/xtask/src/vm.rs
- Add an SVM/nested-capable run configuration (nested KVM on an AMD host, or
  `-cpu` exposing `+svm` with nested enabled); the current invocation exposes
  neither (`vm.rs:33-44,176-182`). [fact]

## What could not be determined

- **No hardware run.** Everything here is static plus the compiled-code
  measurements in `hot-path-baseline.md`; no guest was booted under Pulzar,
  nested or otherwise. The AVIC-driven exit/enter counts were traced with the
  acceleration assumed active; a machine where `avic::decide` returns
  software-only (SEV-SNP, erratum families, or a firmware-x2APIC guest) never
  exercises those paths.
- **Which nested personality is intended** is a product decision the code does
  not settle (S2); the change list covers both directions but a design must pick
  one.
- **Exact family/erratum coverage** for nested delivery beyond #1235
  (`hv-core/src/avic.rs:271-274`) was not researched against silicon.
- The measured `.efi` matched the sources by mtime and a no-op rebuild, and the
  line-table image's per-function instruction streams were byte-verified against
  it; but the line-table image itself was built with `debug=limited` and could
  in principle differ in codegen — the per-function `compare.py` checks
  (100% match on every function used) are the mitigation, not a guarantee for
  functions not spot-checked.

## How this plan resolves the open choices above

| Item in this file | Resolution | Where |
|---|---|---|
| S1 VM_HSAVE_PA reachable | intercepted in every configuration, virtual value with `#GP` rules | phase 0 task 0.1; `architecture.md` §3.2 |
| S2 personality | nested off: keep "SVM disabled by firmware" (CPUID SVM + VM_CR SVMDIS/LOCK + `#UD`); nested on: SVM enabled with leaf Fn8000_000A rewritten to what L0 emulates | DEC-14, DEC-23, DEC-24; OQ-6 for SKINIT |
| S3 EFER write legality | faults for SVME with virtual VM_CR.SVMDIS=1, LMA changes, EnhancedTlbi per advertisement | phase 1 task 1.4 |
| Switch targets | VMLOAD/VMSAVE always VMCB01, VMRUN VMCB01 or VMCB02 (+4 instructions) | DEC-04, `hot-path.md` §2 |
| Exit routing | router in the `Exits::run` closure before `Exits::exit` | DEC-05, `hot-path.md` §3 |
| AVIC | L1 keeps AVIC; L2 never gets AVIC; L1's running bit stays unpublished while L2 runs | DEC-11, DEC-14, `architecture.md` §5.1/§8.2 |
| ASIDs | static affine map, hardware ASID = L1 ASID + BASE | DEC-08 |
| Merged NPT and coherence | composed on demand, shared, write-tracked, batched protection | DEC-07, `nested-npt.md` |
| L2 MMIO | `memory::Composed`, generic `Linear`/`emulate` | DEC-18, phase 5 task 5.1 |
| xtask nested config | `cargo xtask run --probe`, nested KVM host | phase 1 task 1.10, OQ-11 |
