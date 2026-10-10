# Instruction emulation, RIP, and execution-mode audit

Audited checkout: `97faccae85a4481beb1d1ec7952d50cea177ef37`, 2026-10-10. Scope: `emulate` and its callers in `exits`, selected `nested` CR8 handling, and the memory interfaces used by the emulator. Timing observations and the unfinished vTPM are excluded. This is a read-only source audit; the only files created are local audit documents and probes in `.tmp/guest-correctness`.

The central result is **not** that all RIP or 32-bit handling is broken. Current code already has mode-aware decoding, authoritative hardware nRIP including zero, common retirement for normal successful emulation, segment checks, page-permission checks, data breakpoints, and REP partial progress. The largest remaining gap is the caller's blanket policy of silently skipping every unserviceable MMIO instruction. There are also two concrete AMD/32-bit CR8 cases and a demonstrated AMD F2 string-prefix discrepancy.

Severity here combines correctness impact and observability. A reliable register/flags discrepancy is easier to establish than a processor-generation-dependent fault ordering or a concurrent-code-modification race. “High, conditional” means severe when the named feature/path exists, not that an ordinary unprivileged process can trigger it on every installation.

## Ranked findings

| ID | Severity | Observation | Requirements / ease | Confidence |
|---|---|---|---|---|
| EM-01 | High | Valid instructions against trapped MMIO are silently converted into no-ops | Access to a trapped device mapping; usually guest kernel, or user mapping furnished by it; straightforward | Confirmed source path |
| EM-02 | High | Partial or already-consumed MMIO operations are also treated as skippable errors | A REP/device transfer plus later failure; more specialized | Confirmed error propagation; particular failure trigger needs integration test |
| EM-03 | Medium–high | Skipped accesses bypass retirement: missing/late `#DB`, RF/shadow retention | TF or data breakpoint plus a skipped access; straightforward once EM-01 is reachable | Confirmed source path |
| EM-04 | Medium–high, nested | 32-bit L2 MOV-to-CR8 validates the whole 64-bit source and raises a spurious `#GP` | `nested`, L1 does not virtualize interrupt masking, compatibility/legacy r32 source with nonzero high half | High; native mode-transition premise verified |
| EM-05 | Medium–high, older hosts | Intel-default decoding rejects AMD's legal LOCK-MOV-CR8 encoding; fallback can stop the vCPU | `nested` CR8 route and missing hardware decode assist or missing NRIPS | Confirmed decoder experiment and source route |
| EM-06 | Medium | F2-prefixed MOVS/STOS/LODS are refused; Ryzen executes F2 MOVSB as REP | Trapped device operand; kernel or supplied user mapping; easy controlled comparison | Native MOVSB behavior verified on audit machine; not claimed universal architectural guarantee |
| EM-07 | Medium, conditional | Watched-page emulation has no ordinary `#AC` check | `nested`, watched guest RAM mapped to CPL3, CR0.AM/RFLAGS.AC; NPF wins before guest `#AC` | Missing check confirmed; target CPU exception ordering unverified |

The following remain explicit validation candidates, rather than established bugs: illegal-prefix exceptions on intercepted CPUID, legacy RIP boundaries, 32-bit linear spans crossing 4 GiB, precise shadowed-REP debug scheduling, fault priority for aligned SSE forms, and concurrent instruction/translation changes. Their details follow the confirmed findings.

## EM-01 — Valid MMIO instructions become no-ops

**Evidence.** `crates/emulate/src/mov.rs:156` is a whitelist of MOV/MOVZX/MOVSX, selected SSE and non-temporal moves. `mov.rs:304` returns `EmulateError::Unsupported` for every other encoding. `crates/emulate/src/mmio/mod.rs:824` chooses string moves or this whitelist. `crates/exits/src/npf.rs:210` dispatches, and `npf.rs:217` sends all errors to `unserviceable`. That function only distinguishes architectural faults (`npf.rs:308`); every other error reaches `step_over` at `npf.rs:319`. `step_over`, at `npf.rs:359`, decodes the length and writes RIP at `npf.rs:369` without performing the instruction. AVIC's software MMIO path shares this handling (`crates/exits/src/avic.rs:224`).

**Expected versus actual.** A device can constrain bus access size and alignment. That does not make every non-MOV instruction accessing that bus transaction architecturally undefined. For example, a valid aligned `TEST dword ptr [device_register], 0` performs a read and must set ZF=1 and CF=OF=0 regardless of the register's returned value. Pulzar's fallback leaves those flags unchanged. `CMP`, ordinary ALU reads with memory source, and `MOVBE` can similarly produce visible CPU-side discrepancies. Writes such as an allowed aligned `XCHG`, arithmetic update, or an available AVX store are not performed. A read into an unsupported register family leaves the old destination value. `CMPS` and `SCAS` are not among the supported string forms.

This is not a claim that every device accepts every read-modify-write, vector, unaligned or locked access. In particular, APIC access rules and individual device BAR rules matter. The strongest test uses a real device's documented harmless 32-bit read register and an instruction that generates that supported read. The `TEST ...,0` flags do not depend on undefined returned data. Use a device whose full BAR is trapped; a write-only trap will not intercept an ordinary read.

**Conceptual detection test.** Map a trapped, readable device register. Seed CF=1, OF=1, ZF=0; issue aligned `TEST dword ptr [reg],0`; capture flags immediately. The architecture requires CF=OF=0, ZF=1. Repeat using `MOV eax,[reg]; TEST eax,0` as a reference that should be equivalent in register effects. No elapsed time is needed. Extend the test to a documented device write with a benign readback, avoiding registers that initiate I/O.

**Proposed mitigation.** Remove the assumption in `npf.rs:273-290` that a trapped region makes all unsupported instruction forms undefined. Separate instruction semantics from admissible device transactions. Extend emulation to the actually reachable read/ALU/atomic/string families, preserving flags and register effects, or provide a synchronized native-execution fallback where device identity and isolation requirements permit it. The watched-RAM emulator already implements some ALU calculations, but its CAS-based memory update cannot simply be reused against arbitrary MMIO: a device read may consume data, and a bus transaction needs the device's explicit semantics. A deliberate unsupported-device access policy must still implement required CPU-side retirement and must not silently suppress a valid instruction.

**Validation.** Differential instruction matrices over a benign test peripheral: operand widths, read/write direction, prefixes, register destinations, flags, access counts, side effects and exception frames. Validate actual transaction counts, not merely final memory values. Passing MOV-only unit tests does not cover this policy.

## EM-02 — The caller discards partial/committed outcome distinctions

**Evidence.** The emulator explicitly differentiates a retryable error from irreversible effects. `crates/emulate/src/string.rs:233-248` wraps later failures in `EmulateError::Partial` after successful REP elements. `string.rs:282-291` returns `EmulateError::Committed` when the source is a device whose read has occurred and the destination write fails. Preflight (`string.rs:297`) does not reserve or pin the later translations; `crates/memory/src/linear.rs:145-174` checks and then rewalks mappings during copying. The caller at `crates/exits/src/npf.rs:300-319` makes no distinction among these variants and skips the entire instruction.

**Expected versus actual.** A partial REP must retain RIP at the instruction, with RSI/RDI/RCX describing completed elements, until the remainder completes or an appropriate fault is delivered. The emulator does preserve the registers, but the caller's generic fallback advances RIP despite the remaining count. An already-consumed device read cannot be turned into a successful no-op: discarding its value can leave a FIFO/clear-on-read source and destination describing different execution histories.

**Conceptual test.** Use a controlled MMIO source whose reads increment a counter, and a two-page destination whose second access fails or changes ownership after preflight. Record read count, bytes copied, RSI/RDI/RCX and saved RIP. A mock device/fault-injection harness can reproduce this deterministically before a guest integration test. A natural trigger based on racing guest page-table changes requires care because native x86 permits some translation-cache choices; do not classify an arbitrary race outcome alone as proof.

**Proposed mitigation.** Preserve `Partial`/`Committed` distinctions through the exit handler. Establish an explicit transaction contract: pin/reserve the destination where possible before consuming the device source; otherwise carry the consumed value and pending completion as state. Preserve the restart point for recoverable partial REP. Internal consistency failures need diagnostic handling distinct from the guest's architectural exception or device-defined refused transaction. Unconditional RIP advancement is not a valid recovery rule.

**Validation.** Inject failure before the first effect, between REP elements, and between a consuming device read and destination commit. Assert that no byte is consumed twice, no remaining repetition is silently lost, and a reported completed instruction has completed all of its architectural effects.

## EM-03 — Skipping an access bypasses debug/interruptibility retirement

**Evidence.** `crates/exits/src/npf.rs:359-373` only assigns the decoded RIP. It never invokes `emulate::Retirement`, unlike `crates/exits/src/instruction.rs:27-29`. Normal retirement clears RF at `crates/emulate/src/retire.rs:143-145`, updates DR6 at `retire.rs:148-155`, produces `Outcome::DebugTrap`, and clears the saved interrupt shadow at `retire.rs:216-220`. The skipped path is used for all EM-01/02 failures and `Outcome::Refused` writes to hidden memory (`npf.rs:47`).

**Expected versus actual.** A successfully executed/skipped instruction still has an architectural completion boundary. With TF set and BTF clear, the guest must receive its single-step event at that boundary; instead, Pulzar resumes at the next instruction, so a later hardware step may report a different RIP. Data watchpoints associated with the skipped memory operation are absent. RF and an existing STI/MOV-SS interrupt shadow can remain live for an extra guest instruction.

**Conceptual test.** Arrange a controlled trapped access that reaches the fallback, enable TF, and put two distinct marker instructions after it. Capture the exception frame and compare the address to the instruction immediately after the access. For shadow behavior, observe which marker has executed when a pending interrupt handler runs; compare instruction ordering, not time.

**Proposed mitigation.** Every intentionally completed instruction must go through the common retirement API, including a device-defined ignored write. Do not use retirement to hide EM-01: first implement the instruction's effects, then retire exactly once. Faults and retries retain RIP, RF and shadow according to architectural rules. Already-completed AVIC traps continue to avoid a second retirement.

**Validation.** TF, RF, data breakpoints, debug masks and STI/MOV-SS shadow combinations on normal MMIO, ignored-device writes, hidden-memory writes and partial REP. Check DR6, exception-frame flags/RIP and observable instruction order.

## EM-04 — Nested 32-bit MOV-to-CR8 validates irrelevant high GPR bits

**Evidence.** `crates/exits/src/inner.rs:214` routes `Answer::TaskPriority`; `inner.rs:262-298` obtains only the GPR number and calls `nested::handle::task_priority`. `crates/nested/src/handle.rs:284-307` validates `u8::try_from(vcpu.gpr(register))`, then requires the whole value to be at most 15. The operand width is lost. AMD's alternate `F0 0F 22 /r` encoding is a 32-bit source in non-64-bit code. AMD APM Volume 2 revision 3.45, section 15.21.3, explicitly describes the alternate MOV-CR8 encoding in 32-bit code and says it is available in both 32-bit and 64-bit mode even with SVM disabled.

**Expected versus actual.** An L2 in compatibility mode can have nonzero upper RAX bits left by earlier 64-bit code. A MOV-to-CR8 through EAX reads only EAX. If RAX is `0xAABBCCDD_00000001`, the value written is legal priority class 1; the current handler instead attempts to convert the entire 64-bit value and injects `#GP(0)`.

**Reachability.** Requires `nested` and L1's virtual interrupt masking disabled, so CR8 affects L1's task priority and is handled by L0 rather than left entirely to hardware or reflected to L1. Hardware decode assists do not fix this: they give the source number but this handler still reads all 64 bits.

**Local experiment.** A harmless Windows user-mode leaf function entered the compatibility code segment from 64-bit code and returned. With no GPR write in compatibility mode, RAX retained `AABBCCDD11223344`. A compatibility-mode `MOV EAX,12345678h` produced `0000000012345678`. Thus the prerequisite nonzero upper half can survive a mode transition on the audit machine. The privileged CR8 instruction itself was not executed by this local process.

**Conceptual test.** In L2, seed RAX with nonzero high bits and low value 1 in 64-bit mode; enter compatibility mode without modifying EAX; issue the alternate MOV-to-CR8. Compare with the same sequence using zero high bits. Read back the priority after returning to a suitable mode and capture unexpected `#GP`.

**Proposed mitigation.** Use the execution mode/decoded operand width when extracting and validating the CR8 source: low 32 bits outside 64-bit code, the whole register in 64-bit code. Preserve the hardware-equivalent destination-width rule for reads. Keep the architectural CR8 value validation after truncation, not before.

**Validation.** Both directions, both alternate and REX encodings, 16/32-bit non-64-bit code where supported, compatibility and 64-bit code; values 0–15 and invalid low values; nonzero irrelevant upper GPR bits. Include L1 V_INTR_MASKING on/off and reflected versus L0-handled routes.

## EM-05 — The shared decoder does not select AMD semantics

**Evidence.** `crates/emulate/src/mmio/decode.rs:123` creates iced-x86 with `DecoderOptions::NONE`. The dependency's `DecoderOptions::AMD` explicitly includes support for `LOCK MOV CR`. `crates/emulate/src/control.rs:37-45` depends on the shared decoder for MOV-CR operands. `crates/exits/src/inner.rs:270-284` falls back to this routine when the hardware does not report MOV decode assistance. No-NRIPS completion also uses the shared decoder (`crates/emulate/src/lib.rs:168-183`, `crates/exits/src/instruction.rs:38-49`). Decode errors are not an architectural `#UD`: `instruction.rs:54-62` logs and returns `Flow::Leave`.

**Observed decoder experiment.** With the exact iced-x86 library built by this checkout, `F0 0F 20 C0` and `F0 0F 22 C0` are `InvalidInstruction` under `NONE` in both 32-bit and 64-bit mode. `AMD` produces `Mov_r32_cr` / `Mov_cr_r32` with CR8 in 32-bit mode and the corresponding r64 forms in 64-bit mode. The native encoding is explicitly documented by AMD APM2 section 15.21.3.

**Impact and limits.** This is a legal AMD instruction rejected by the software decoder, not an excuse to loosen all invalid-opcode checking. The demonstrated route is nested CR8 on hosts lacking relevant assists or NRIPS. Modern hardware supplies nRIP and operand assist for the ordinary path, so this is not a demonstrated universal CR8 failure. The default decoder also differs from AMD for some 16-bit branch/return forms and UD0, but those have not been traced to an equally concrete current exit path here.

**Proposed mitigation.** Select the AMD decoder option in the shared decode path and its bring-up sample, retaining normal invalid-encoding checks. Audit each other AMD-specific decoder difference against the CPU families the project actually supports. The existing dependency already supplies this functionality; no new emulator or hand-written prefix parser is needed.

**Validation.** Decode and execute the alternate MOV-CR8 forms with and without NRIPS/decode assistance, including redundant prefixes and page-ending encodings. Verify source number, width, completed RIP and the absence of a vCPU stop.

## EM-06 — F2 MOVS behavior differs from the audit Ryzen

**Evidence.** `crates/emulate/src/string.rs:103-111` rejects every `has_repne_prefix()` MOVS/STOS/LODS before reading a count or performing an element. `crates/exits/src/npf.rs:319` then skips the instruction as in EM-01. This is independent of whether the device transfer size itself is supported.

**Observed native behavior.** On the audit machine, reported as AMD Ryzen 7 7800X3D, direct user-mode `F2 A4` copied all four source bytes, advanced RSI/RDI by 4, and left RCX=0, exactly as `F3 A4`. This was normal RAM in a local Windows process, not a boot test of Pulzar. The machine's absence of any outer hypervisor was not independently established. The result is a concrete observed CPU profile; it is not asserted to be a cross-generation architectural guarantee for undocumented prefix combinations.

**Conceptual detection test.** In the guest, compare F2 and F3 string moves on ordinary RAM and on a safely mapped trapped device supporting the chosen transaction. The RAM case runs directly on the processor, whereas the MMIO case uses this prefix rejection. Capture destination contents, index registers and remaining count. An F2 instruction with a device operand currently advances RIP without any of those effects.

**Proposed mitigation.** Establish the intended AMD prefix semantics from the instruction manual and supported processor measurements, then implement F2 repetition where appropriate. At minimum do not conflate an unimplemented prefix combination with an architecturally completed no-op. Keep a documented CPU-profile qualification for genuinely undefined combinations.

**Validation.** F2/F3 MOVS/STOS/LODS for counts 0, 1 and several elements, both directions, 16/32/64-bit address size, ordinary RAM and MMIO, with TF and a cross-page stop. This audit experimentally verified MOVSB only; STOS/LODS need their own measurements.

## EM-07 — Watched-page writes omit alignment checking

**Evidence.** `crates/emulate/src/watched.rs:119-149` checks the decoded form, segment/address and page translations, then immediately stores or updates memory. It never constructs/checks `Plan::alignment_fault`, which is used by normal moves at `crates/emulate/src/mov.rs:334` and strings at `crates/emulate/src/string.rs:178`. The alignment helper is `crates/emulate/src/plan.rs:191-209`. The watched CAS container permits, for example, a word at an odd offset contained within an aligned doubleword (`watched.rs:355-371`). Stores have no alignment restriction beyond the ordinary memory helpers.

**Expected versus actual.** At CPL3, CR0.AM=1 and RFLAGS.AC=1, an unaligned ordinary word/dword access owes `#AC(0)` unless another architectural condition takes precedence. If a write to watched RAM first reaches L0 as an NPF, this emulator can write and retire it without checking that condition. A guest hypervisor can map its watched table page into user space; the page need not contain an important live table entry at the probe offset.

**Confidence limit.** The missing check is definite. NPF versus `#AC` ordering on the target CPU must be established before calling this a universal guest-visible failure. AMD APM2 section 8.5 groups some relevant data-access exceptions at the same priority and section 15.12.17 describes `#AC` interception; neither a unit test nor the source alone establishes the hardware route. It is a medium-priority conditional finding, not a claimed successful guest test.

**Proposed mitigation.** Reuse the existing ordinary alignment check for the watched access before any store or CAS. Where exact exception ordering is unknown, relinquishing the page watch and allowing hardware to execute the instruction is already an available correctness fallback (`crates/exits/src/npf.rs:142-148`). Do not inject an invented exception merely because the emulator cannot perform an otherwise valid operation.

**Validation.** A guest integration test enabling/disabling AM, AC and CPL3 separately, with aligned and unaligned watched stores/RMW operations. Compare vector, error code, memory changes, flags and RIP with the same untracked RAM page. Include a guest page fault competing with the alignment check.

## Important validation candidates and limits

### VC-00 — Intercept-before-exception CPUID may accept an invalid LOCK prefix

This is a **high-priority candidate because a confirming test needs only CPL3**. AMD APM2 revision 3.45 Table 15-7 describes the CPUID intercept as taking priority over exceptions. `crates/exits/src/lib.rs:396` sends CPUID directly to the common completion path, and `crates/exits/src/cpuid.rs:105-173` answers without validating opcode prefixes. If hardware reports a CPUID intercept for `F0 0F A2` before reporting its otherwise required `#UD`, a host with NRIPS accepts nRIP without decoding (`crates/emulate/src/lib.rs:168-173`) and successfully emulates the invalid instruction. A no-NRIPS host instead sends the invalid software decode to `Flow::Leave` (`crates/exits/src/instruction.rs:54-62`) rather than delivering `#UD`.

The missing validation and the table's broad priority statement are confirmed, but this audit did not establish whether prefix recognition rejects this exact encoding before it enters the CPUID intercept class on each supported CPU. Keep that predecode question explicit. A protected user-mode test with an invalid-opcode handler should compare `LOCK CPUID` against plain CPUID and verify exception vector, saved RIP, and unchanged result registers. If the intercept is observed, reproduce all exceptions that can be displaced by that intercept before applying CPUID's effects; do not infer successful execution solely from the exit class. Full decoding must use AMD semantics and retain faulting RIP. MSR privilege faults have a different ordering and should not be inferred from this CPUID case.

### VC-01 — Legacy RIP boundaries are not established by the current fallback

`crates/emulate/src/plan.rs:579-609` advances using CS.D-derived 16/32-bit width outside 64-bit code while retaining the old bits above that width. Its own documentation at `plan.rs:571-577` explicitly leaves unusual legacy offsets unvalidated. Hardware nRIP bypasses this for supported instruction intercepts, but NPF/MMIO completion always uses the fallback. A 16-bit code segment can have a limit wider than 64 KiB; CS.D controls default operand/address size and should not be assumed, without validation, to prove every sequential EIP wrap. Likewise, preserving old high bits versus truncating them must match VMRUN's saved-state semantics, not an emulator convenience.

Do not present the ordinary 16/32/64 mode distinction as missing: it is implemented. Use a small ring-0 guest harness to compare sequential execution through offsets around 0xFFFF and 0xFFFFFFFF, including enlarged segments and prefixed intercepted instructions. Compare actual next instruction and exception-frame EIP/RIP. The mitigation is an architecture-validated sequential-pointer helper, preferably based on the relevant AMD guarantees, with hardware nRIP retained as authoritative where defined. No definitive boundary bug is claimed here.

### VC-02 — A multi-byte linear span may miss the non-64-bit 4-GiB wrap

`crates/emulate/src/operand.rs:362-368` masks the starting linear address to 32 bits outside 64-bit code. `operand.rs:335` computes the final byte with u64 addition, `crates/emulate/src/plan.rs:535-564` translates a second page without applying that mode mask, and `crates/memory/src/linear.rs:99`, `174`, `207`, `230` advance using only u64 wrapping. A nonzero segment base can make a valid in-segment operand begin at linear 0xFFFFFFFF without its **offset** exceeding the segment limit. The second byte needs the target CPU's exact legacy/compatibility wrap behavior. Unpaged or compatibility-mode long paging could otherwise address 0x1_0000_0000 rather than zero; two-level paging may mask index bits but still report an incorrectly widened fault address.

This is handed to the memory specialist for architectural validation. A flat segment operand at offset 0xFFFFFFFF is not a clean test because the segment limit can legitimately fault. Use a nonzero segment base and a legal offset span, mapping low, high and 4-GiB pages to distinguish the result. A fix, if confirmed, must make the whole span and its fault-address reporting follow the mode, not only the first byte.

### VC-03 — Shadowed REP debug scheduling remains approximate

`crates/emulate/src/retire.rs:130-137` acknowledges that SVM's saved shadow bit does not distinguish STI from MOV SS, and suppresses synthetic partial-REP debug events whenever that bit is set. Completed instructions still report the event. Normal unshadowed REP TF/data-breakpoint behavior is much better covered. A precise test should observe single-step/data-breakpoint exception frames and number of completed elements after STI or MOV SS, with both directions and page/budget stops. This is an unresolved processor-ordering requirement, not evidence that all retirement is missing.

### VC-04 — Fault priority must be validated beyond individual fault types

`crates/emulate/src/mov.rs:325-335` resolves/translates both operands before checking mandatory alignment for MOVAPS/MOVDQA and related forms. Combined segment, canonicality, alignment and guest-page faults can therefore be reported in software's order. Hardware may have detected some faults before NPF, limiting which combinations can reach this code. AMD APM2 section 8.5 also makes some within-group ordering implementation dependent. Use a two-dimensional fault matrix on the supported processors before changing priorities. No claim is made that all misaligned SSE forms currently report the wrong fault.

### VC-05 — Instruction bytes are not guaranteed stable on software refetch

`crates/emulate/src/mmio/decode.rs:18-36` accurately describes the limitation: software fallback refetch can observe another processor's changes; matching direction and address is not an instruction-identity proof. Hardware assistance avoids the later software read but AMD APM2 section 15.8.4 does not promise an atomic snapshot against concurrent code modification. The fallback also fetches one required byte at a time.

This is a serious correctness boundary for sophisticated stress tests, but unsynchronized cross-modifying code is not a reliable standalone virtualization proof: native behavior itself has restrictions. Prefer hardware assistance, constrain unsupported host profiles if needed, and validate against the architecture's legal self/cross-modifying-code synchronization protocol. Stopping other vCPUs after the exit cannot recover bytes already overwritten. The same caution applies to preflight-versus-commit translation changes in EM-02.

### VC-06 — Preserve supported atomicity and device access semantics

The current watched path uses aligned CAS for supported RMW and releases watches for unsupported forms. This is a sound strategy; an unsupported watched `CMPXCHG16B`, cross-container access or bit-index extension is **not** by itself a detector because `crates/exits/src/npf.rs:142-148` retries it natively. Conversely, extending that CAS method to MMIO without a device-specific contract would be wrong. Bus-lock-debug behavior, uncacheable aliases, and CPU-model-specific alignment behavior need coverage if those exposed features are meant to be indistinguishable, but no direct bus-lock failure was established in this scope.

## Paths that already look sound

- `emulate::next_rip` accepts hardware nRIP=0, checks the actual feature and exit class, and excludes NPF/asynchronous or already-completed trap classes (`crates/emulate/src/lib.rs:168`, `254-320`). This resolves the old shortcut/prefix concern for normal CPUID/MSR/hypercall completion.
- The fallback decoder selects 64-bit only when EFER.LMA and CS.L are active; otherwise CS.D chooses 32/16-bit (`crates/emulate/src/mmio/decode.rs:163-171`, `crates/memory/src/addressing.rs:266-269`). Compatibility mode is not blindly decoded as 64-bit.
- Software instruction fetch uses CS base only outside 64-bit code, checks each needed byte's segment limit/canonicality/execute permissions, and does not require an unrelated byte past a complete instruction (`crates/emulate/src/mmio/decode.rs:94-116`, `174-204`). Hardware fetched bytes are trusted rather than mixed with refetched bytes. AMD APM2 section 15.8.4 supports their count/meaning and says other intercepts clear the count.
- `operand::effective` delegates effective-address arithmetic, address-size prefixes and RIP-relative calculations to iced-x86; FS/GS bases are read from the Vcpu's live VMLOAD state, and ignored segment bases are omitted in 64-bit code (`crates/emulate/src/operand.rs:349-383`, `crates/emulate/src/machine.rs:201-205`).
- Segment validation covers access type, expanded limits, expand-down bounds, protected versus real/v8086 handling, and the documented LMSLE special case (`crates/emulate/src/segment.rs:14-91`). REP revalidates segmented operands and stops/rebuilds when a narrow index wrap invalidates the cached address (`crates/emulate/src/plan.rs:166-186`, `291-311`).
- AH/CH/DH/BH writes preserve unrelated bits; REX low-byte register distinctions use the decoder; byte/word writes preserve upper bits, and dword writes zero-extend (`crates/emulate/src/gpr.rs:70-123`). The audit's native compatibility MOV-EAX experiment is consistent with the current dword rule on the audit Ryzen. It would be wrong to publish unconditional “compatibility writes must preserve high bits” as a finding.
- `CMPXCHG` failure writes the accumulator and success leaves it unchanged (`crates/emulate/src/watched.rs:497-582`). Native CMPXCHG32 testing confirmed exactly this high-half behavior on the audit machine: success retained high RAX, failure zero-extended the loaded value. The implementation does not have the tempting unconditional-zero-extension-on-success bug.
- Normal supported emulation captures retirement before effects, matches data breakpoints over the full operand span, records relevant DR6 bits, preserves TF for exception entry, clears RF on completion, and consumes the saved shadow. REP keeps RIP at its instruction and count/index progress at a partial completion (`crates/emulate/src/retire.rs:71-159`, `216-224`; `crates/emulate/src/string.rs:176-218`).
- Supported move forms distinguish scalar SSE register merging from memory-load zero fill, sign/zero extension, and alignment requirements (`crates/emulate/src/mov.rs:156-278`). Legacy SSE register writes use legacy MOVDQU and do not inherently zero the YMM upper half (`crates/emulate/src/xmm.rs`).
- AVIC bookkeeping classifies completed traps from the VMCB's actual acceleration state rather than a later global policy flag and does not re-execute/advance them twice (`crates/exits/src/avic.rs:102-178`).

## Reproducible local experiments

The source files are [native-emulation-probes.rs](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/native-emulation-probes.rs) and [decoder-probes.rs](C:/Users/qwnd/Documents/pulzar-hypervisor/.tmp/guest-correctness/decoder-probes.rs). These are small audit probes, not project code or a guest test suite. The native executable performs only local user-mode memory/register operations. The compatibility probe allocates a local code page, executes a leaf function through Windows user code selectors, and frees it.

Observed output:

```text
cmpxchg32 memory_before=11223344 rax_after=aabbccdd11223344 memory_after=55667788 ZF=1
cmpxchg32 memory_before=11111111 rax_after=0000000011111111 memory_after=11111111 ZF=0
movsb prefix=f2 result=[1, 2, 3, 4] RSI_advance=4 RDI_advance=4 RCX_after=0
movsb prefix=f3 result=[1, 2, 3, 4] RSI_advance=4 RDI_advance=4 RCX_after=0
compatibility no GPR write RAX_after=Some(aabbccdd11223344)
compatibility EAX write RAX_after=Some(0000000012345678)
bitness=32 option=NONE bytes=[f0, 0f, 20, c0] error=InvalidInstruction code=INVALID
bitness=32 option=NONE bytes=[f0, 0f, 22, c0] error=InvalidInstruction code=INVALID
bitness=32 option=AMD bytes=[f0, 0f, 20, c0] error=None code=Mov_r32_cr operand0=EAX operand1=CR8
bitness=32 option=AMD bytes=[f0, 0f, 22, c0] error=None code=Mov_cr_r32 operand0=CR8 operand1=EAX
bitness=64 option=NONE bytes=[f0, 0f, 20, c0] error=InvalidInstruction code=INVALID
bitness=64 option=NONE bytes=[f0, 0f, 22, c0] error=InvalidInstruction code=INVALID
bitness=64 option=AMD bytes=[f0, 0f, 20, c0] error=None code=Mov_r64_cr operand0=RAX operand1=CR8
bitness=64 option=AMD bytes=[f0, 0f, 22, c0] error=None code=Mov_cr_r64 operand0=CR8 operand1=RAX
```

Commands used from the repository root:

```powershell
rustc .tmp/guest-correctness/native-emulation-probes.rs -o .tmp/guest-correctness/native-emulation-probes.exe
& .tmp/guest-correctness/native-emulation-probes.exe
& .tmp/guest-correctness/native-emulation-probes.exe --compatibility
rustc --edition=2024 -C opt-level=2 -C lto=thin .tmp/guest-correctness/decoder-probes.rs --extern iced_x86=target/release/deps/libiced_x86-69cc5968079cff38.rlib -L dependency=target/release/deps -o .tmp/guest-correctness/decoder-probes.exe
& .tmp/guest-correctness/decoder-probes.exe
```

The first decoder-link attempt without LTO failed because the existing release dependency was built for LTO; rerunning with `-C lto=thin` succeeded. No source was changed to get it through. No Pulzar boot, guest integration run, or privileged instruction comparison was performed by this sub-audit. Build/lint gates are not claimed as passed, and native probe success is not a substitute for the integration validations above.
