# State mapping — VMCB12 ↔ VMCB02 ↔ VMCB01

Field-by-field rules for the emulated `VMRUN` (VMCB12 → VMCB02), the emulated
`#VMEXIT` (VMCB02 → VMCB12 and the VMCB01 fix-up), and what stays special while
L2 runs. The design this implements is `architecture.md` §5–§7 and §11,
`decisions.md` (DEC-nn), `hot-path.md` §3.3/§4/§7 and `nested-npt.md`; the
per-exit-code rules are in `exit-routing.md`. Hardware facts cite the anchor
(`hardware-anchor/`, `[APM2 §x p.N]`, item ids A8/B6/…, gotcha n); code facts
cite `path:line`.

**Row counts.**

| Part | Rows |
|---|---|
| Table 1 — control area (Table B-1), offset order | **161** = the 159 rows of the anchor's reconstruction (`hardware-anchor/02-vmcb-control-area.md`, README §3) + 2 byte ranges that reconstruction does not list (119h–11Fh, 122h–127h; the `svm` crate's `reserved_0x119` / `reserved_0x122`). 129 functional rows, 32 reserved/unlisted rows (incl. the host-usage area 3E0h–3FFh). |
| Table 2 — state-save area (Table B-2, non-SEV-ES layout, offsets relative to VMCB+400h) | **121** (= anchor README §3): 107 field rows, 14 reserved/unlisted rows |
| Section A — L1-virtual MSRs as L2 sees them | 21 |
| Section B — L0 bookkeeping (per CPU and per slot) | 38 |
| Section C — NE-/SEC- checklist | 36 (NE-1…NE-26, SEC-1…SEC-10) |
| Issues found in the design documents | 16 |

---

## Legend

**Sources and results**

| Mark | Meaning |
|---|---|
| **12** | the VMCB12 value, read once at nested entry through the slot's host pointer with one volatile read per field (`VmcbView`, DEC-22, A-23) |
| **01**, **02** | the VMCB01 / VMCB02 value |
| **L0** | computed by L0 by the rule given |
| **0** | constant zero: VMCB02 is zeroed by `create_auxiliary` (`modules.md` §2.1) and the field is never written |
| **mask** | VMCB12's value is ignored (treated as 0); no fault. Used for reserved/SBZ fields (A-02, DEC-27) and for enables of features not in `Advertised` (A-22, gotcha 40, NE-21/NE-22, DEC-17) |
| **INV** | emulated `VMEXIT_INVALID` to L1 (`architecture.md` §6.4) |
| **nw** | not written: the processor does not write the field on `#VMEXIT` (B3 / `hardware-anchor/05-vmexit.md` §2 "Not written back"), so the emulated exit leaves VMCB12's bytes as L1 left them |
| **unch** | unchanged |
| **shared (DEC-04)** | a VMLOAD-set field (FS, GS, TR, LDTR incl. hidden state, KernelGsBase, STAR, LSTAR, CSTAR, SFMASK, SYSENTER_CS/ESP/EIP; [APM2 §15.5.2 p.527]). Not copied in either direction: the world switch always VMLOADs from and VMSAVEs to VMCB01, so VMCB01's field *is* the live register of whichever level runs (I-5, A8, B6) |
| **route** | the bit feeds the routing tables built at nested entry (`exit-routing.md` §A) |
| **Row ids** | CA*n* = Table 1 (control area), SA*n* = Table 2 (save area), MS*n* = Section A (MSRs), BK*n* = Section B (bookkeeping). Prefixed so they cannot be confused with the anchor's ids (consistency checks C1–C39, implication items A1–A20, B1–B10, C1–C8, G1–G21); an unprefixed C*n*/A*n*/B*n*/G*n* is always the anchor's |

**Clean-bit column** (Fig. 15-4 [APM2 §15.15.3 p.548]; `svm::CleanBits`,
`crates/svm/src/clean.rs:57-116`): I = `INTERCEPTS` (bit 0), IOPM =
`PERMISSION_MAPS` (1), ASID (2), TPR = `INTERRUPT` (3), NP = `NESTED_PAGING`
(4), CRx = `CONTROL_REGISTERS` (5), DRx = `DEBUG_REGISTERS` (6), DT =
`DESCRIPTOR_TABLES` (7), SEG = `SEGMENTS` (8), CR2 = `FAULT_ADDRESS` (9), LBR =
`LAST_BRANCH` (10), AVIC (11), CET = `CONTROL_FLOW` (12). **unc** = explicitly
never cached [APM2 §15.15.3 p.549]. **—** = covered by no bit (A-13). **TPR\***
= inside the 060h qword but not in Fig. 15-4's list (A-13); the `svm` crate
treats the whole qword as `INTERRUPT` (`clean.rs:66-80`).

## Global rules

| # | Rule |
|---|---|
| G-1 | **Merge units (DEC-09).** The clean column is also the merge unit. A VMCB12 row in a covered group is re-read and re-validated only when VMCB12's bit for that group is 0, or the slot missed (§5 step 4), or the slot was dirtied (VMEXIT_INVALID §6.4; composer/L0 epoch change for the NP and IOPM groups, `nested-npt.md` §6.6). Rows marked **unc** or **—**, and the whole 060h qword, are read on every nested entry (the always-read set of §5 step 5, extended to the uncovered fields — Issue 11). Until phase 6 every group is re-read (phase-06 task 6.1). |
| G-2 | **VMCB02 clean maintenance (DEC-09).** Every group L0 writes is soiled in VMCB02's own `Entry` (`vcpu.rs:390-407` mechanism, per block, `modules.md` §2.1); a change to a **—** field publishes clean = 0 for that entry (the §15.15.3 rule for uncovered fields); a slot switching to a different VMCB12, or first use, publishes 0 (§5 step 4; anchor C7). |
| G-3 | **Emulated VMEXIT_INVALID** (§6.4): VMCB12 receives EXITCODE = −1 only (A-03, DEC-27); every other "VMCB12 on #VMEXIT" cell below applies to reflects only. VMCB01 receives exactly: RIP ← `host.next_rip`, RAX ← `host.vmcb12`, DR7 ← 0x400, V_GIF ← 0 (or `svm.gif` ← 0), RFLAGS.RF ← 0, INTERRUPT_SHADOW ← 0, and the A19 `#DB` if `host.l1_tf`; CR2, DR6 and G_PAT are not touched (no L2 instruction ran). |
| G-4 | **Writeback source.** Save-area writeback to VMCB12 always comes from VMCB02 (hardware already canonicalized bases/SSP/ISST, B1). For exits synthesized at the L2 entry (§5.1 step 4) and at the VMRUN boundary (§5 step 6, A-19), VMCB02 holds L2's current state (for A-19: the freshly merged, never-run state). |
| G-5 | **SHUTDOWN reflect (7Fh).** Control area valid except 060h/061h/068h, save area undefined (B9, [APM2 §15.14.3 p.546]); L0 performs the ordinary writeback anyway — any value there is architecturally correct. |
| G-6 | **Hardware outputs** (070h–08Fh, 0C8h, 0D0h–0DFh) are never written into VMCB02 at nested entry, except nRIP as an injection input (row CA126). For exits L0 *synthesizes* (no hardware exit, or a different code), the VMCB02 copies are stale and the reflect path must write the values stated in `exit-routing.md` §E, not VMCB02's (gotcha 20; Issue 10 of `exit-routing.md`). |
| G-7 | **Masking vs rejecting.** Enables of unadvertised features are masked, never rejected, except SEV/SEV-ES enable (INV, NE-22, DEC-17). Every masked bit is 0 in VMCB02 (SEC-6). |
| G-8 | **SEC-10.** In debug builds `invalid::check(VMCB02, Limits::host())` (`crates/vcpu/src/invalid.rs:317`, `Limits` per `modules.md` §2.3) runs after every merge; a hit is an L0 merge bug (B10, DEC-17). |
| G-9 | **VMCB01 while L2 runs.** Only the rows marked in the "During L2 run" column change VMCB01 before the emulated `#VMEXIT`: the VMLOAD set (the switch's VMSAVE, DEC-04, and the emulated L2 VMLOAD, DEC-15) and TSC_OFFSET (L2's unreflected TSC/TSC_ADJUST writes, Section A). This is narrower than invariant I-4 states (Issue 2). |

---

## Table 1 — Control area (VMCB 000h–3FFh)

"Validation" names the check, its id in `architecture.md` §11 (or the anchor
check id C1–C39 when §11 has none), and the result.

| # | Off / bits | Field | `svm` name (`control.rs`) | Clean | VMCB02 on nested entry | Validation on nested entry | VMCB12 on emulated #VMEXIT | VMCB01 on emulated #VMEXIT | During L2 run |
|---|---|---|---|---|---|---|---|---|---|
| CA1 | 000h 15:0 | CR0–CR15 read intercepts | `intercept_control_registers` (`intercepts_read(n)`) | I | 12; **+ CR8 read (bit 8) forced 1 while 12.V_INTR_MASKING = 0** (§7.8, F5) | — (all bits defined) | nw (B3) | unch | route w0 b0–15; CR8 bit is a VMCB12-dependent CONDITIONAL bit (`exit-routing.md` 08h) |
| CA2 | 000h 31:16 | CR0–CR15 write intercepts | `intercept_control_registers` (`intercepts_write(n)`) | I | 12; **+ CR8 write (bit 24) forced 1 while 12.V_INTR_MASKING = 0** | — | nw (B3) | unch | route w0 b16–31; unreflected CR8 writes go to L1's TPR and 02.V_TPR (F5) |
| CA3 | 004h 15:0 | DR0–DR15 read intercepts | `intercept_debug_registers` | I | 12 | — | nw | unch | route w0 b32–47 |
| CA4 | 004h 31:16 | DR0–DR15 write intercepts | `intercept_debug_registers` | I | 12 | — | nw | unch | route w0 b48–63 |
| CA5 | 008h 31:0 | Exception intercepts (bit n = vector n) | `intercept_exceptions` | I | 12 with bits 2 and 9 cleared; L0 adds none (§7.5) | bits 2, 9: mask (undefined effect [APM2 §15.12.3, §15.12.10 p.541], anchor G7) | nw | unch | route w1 b0–31; `raise_in_l2` tests the same bits (§7.5) |
| CA6 | 00Ch b0 | INTR | `intercept_1` `Intercepts1::INTR` | I | **forced 1** (`L0_REQUIRED_02`, SEC-2) | — | nw | unch | 12's bit only feeds `route.l1_intr` (§7.3); 60h is L0_OWNED |
| CA7 | 00Ch b1 | NMI | `Intercepts1::NMI` | I | **forced 1** (SEC-2, DEC-13; mandatory with vNMI [APM2 §15.21.10 p.557]) | 12's bit is NE-20's operand | nw | unch | 12's bit decides L1-level NMIs: `#VMEXIT(NMI)` vs injection into L2 (§7.4) |
| CA8 | 00Ch b2 | SMI | `Intercepts1::SMI` | I | **forced 0** (parity with VMCB01; §7.6) | — (recorded, never acted on) | nw | unch | a physical SMI runs SMM in L2's context and returns transparently (§7.6); conflicts with I-2's wording (Issue 1) |
| CA9 | 00Ch b3 | INIT | `Intercepts1::INIT` | I | **forced 0** (parity with VMCB01, which intercepts no physical INIT) | — | nw | unch | 12's bit decides L1-level INIT at the L2 entry (§7.6; `exit-routing.md` 63h) |
| CA10 | 00Ch b4 | VINTR | `Intercepts1::VINTR` | I | 12 ∪ L0 (set while `slot.v_irq = L0Window`, DEC-11 §7.3) | — | nw | unch | dynamic L0 bit; code 64h CONDITIONAL |
| CA11 | 00Ch b5 | CR0 selective write | `SELECTIVE_CR0_WRITE` | I | 12 | — | nw | unch | 02's CR0 bits equal 12's, so the "non-selective wins"/CLTS/LMSW rules act exactly as L1 set them (gotcha 34) |
| CA12 | 00Ch b6 | IDTR read (SIDT) | `READ_IDTR` | I | 12 | — | nw | unch | route w1 b38 |
| CA13 | 00Ch b7 | GDTR read | `READ_GDTR` | I | 12 | — | nw | unch | route w1 b39 |
| CA14 | 00Ch b8 | LDTR read | `READ_LDTR` | I | 12 | — | nw | unch | route w1 b40 |
| CA15 | 00Ch b9 | TR read | `READ_TR` | I | 12 | — | nw | unch | route w1 b41 |
| CA16 | 00Ch b10 | IDTR write | `WRITE_IDTR` | I | 12 | — | nw | unch | route w1 b42 |
| CA17 | 00Ch b11 | GDTR write | `WRITE_GDTR` | I | 12 | — | nw | unch | route w1 b43 |
| CA18 | 00Ch b12 | LDTR write | `WRITE_LDTR` | I | 12 | — | nw | unch | route w1 b44 |
| CA19 | 00Ch b13 | TR write | `WRITE_TR` | I | 12 | — | nw | unch | route w1 b45 |
| CA20 | 00Ch b14 | RDTSC | `RDTSC` | I | 12 (L0 needs none: offset composition, DEC-19) | — | nw | unch | unreflected RDTSC reads host TSC + 02.TSC_OFFSET in hardware |
| CA21 | 00Ch b15 | RDPMC | `RDPMC` | I | 12 | — | nw | unch | route w1 b47 |
| CA22 | 00Ch b16 | PUSHF | `PUSHF` | I | 12 | — | nw | unch | route w1 b48 |
| CA23 | 00Ch b17 | POPF | `POPF` | I | 12 | — | nw | unch | route w1 b49 |
| CA24 | 00Ch b18 | CPUID | `CPUID` | I | **forced 1** (SEC-2, §3.1) | — | nw | unch | unreflected CPUID answered with L1's view |
| CA25 | 00Ch b19 | RSM | `RSM` | I | 12 | — | nw | unch | route w1 b51 |
| CA26 | 00Ch b20 | IRET | `IRET` | I | 12 ∪ L0 (set while `slot.flags.l2_nmi_window` and no IRET is awaiting retirement, §7.4) | — | nw | unch | dynamic L0 bit; code 74h CONDITIONAL |
| CA27 | 00Ch b21 | INTn | `INTN` | I | 12 | — | nw | unch | route w1 b53 |
| CA28 | 00Ch b22 | INVD | `INVD` | I | 12 (parity: VMCB01 does not intercept INVD) | — | nw | unch | route w1 b54 |
| CA29 | 00Ch b23 | PAUSE | `PAUSE` | I | 12 | — | nw | unch | filter fields CA68/CA69 follow this bit |
| CA30 | 00Ch b24 | HLT | `HLT` | I | **forced 1** (SEC-2, DEC-20) | — | nw | unch | code 78h CONDITIONAL |
| CA31 | 00Ch b25 | INVLPG | `INVLPG` | I | 12 | — | nw | unch | route w1 b57 |
| CA32 | 00Ch b26 | INVLPGA | `INVLPGA` | I | **forced 1** (SEC-2; A-14; hardware ASIDs are L0's, DEC-08) | — | nw | unch | code 7Ah CONDITIONAL |
| CA33 | 00Ch b27 | IOIO_PROT | `IOIO_PROT` | I | 12 (L0 intercepts no port, DEC-10) | — | nw | unch | IOPM CA70 |
| CA34 | 00Ch b28 | MSR_PROT | `MSR_PROT` | I | **forced 1** (SEC-2, SEC-3) | — | nw | unch | 12's bit is step 1 of the 7Ch evaluator |
| CA35 | 00Ch b29 | Task switch | `TASK_SWITCH` | I | 12 | — | nw | unch | route w1 b61 |
| CA36 | 00Ch b30 | FERR_FREEZE | `FERR_FREEZE` | I | 12 | — | nw | unch | route w1 b62 |
| CA37 | 00Ch b31 | Shutdown | `SHUTDOWN` | I | **forced 1** (SEC-2, §7.7) | — | nw | unch | unreflected → L1 vCPU shutdown (A-18) |
| CA38 | 010h b0 | VMRUN | `intercept_2` `Intercepts2Flags::VMRUN` | I | **forced 1** (mandatory, A1) | **NE-13**: 12's bit = 0 → INV (C13, gotcha 3) | nw | unch | L2's VMRUN always reflected (L3 by recursion, DEC-01) |
| CA39 | 010h b1 | VMMCALL | `VMMCALL` | I | **forced 1** (SEC-2) | — | nw | unch | code 81h CONDITIONAL |
| CA40 | 010h b2 | VMLOAD | `VMLOAD` | I | **forced 1**, except 0 when `slot.flags.vmsave_virt_l2` (CA120) ∧ 12's bit = 0 | — | nw | unch | code 82h CONDITIONAL |
| CA41 | 010h b3 | VMSAVE | `VMSAVE` | I | as CA40 | — | nw | unch | code 83h CONDITIONAL |
| CA42 | 010h b4 | STGI | `STGI` | I | **forced 1**, except 0 when `slot.flags.vgif_l2` (CA89) ∧ 12's bit = 0 | — | nw | unch | code 84h CONDITIONAL |
| CA43 | 010h b5 | CLGI | `CLGI` | I | as CA42 | — | nw | unch | code 85h CONDITIONAL |
| CA44 | 010h b6 | SKINIT | `SKINIT` | I | **forced 1** (SEC-2) | — | nw | unch | code 86h CONDITIONAL |
| CA45 | 010h b7 | RDTSCP | `RDTSCP` | I | 12 | — | nw | unch | route w2 b7 |
| CA46 | 010h b8 | ICEBP | `ICEBP` | I | 12 | — | nw | unch | route w2 b8 |
| CA47 | 010h b9 | WBINVD/WBNOINVD | `WBINVD` | I | 12 (parity with VMCB01) | — | nw | unch | route w2 b9 |
| CA48 | 010h b10 | MONITOR/MONITORX | `MONITOR` | I | 12 | — | nw | unch | route w2 b10 |
| CA49 | 010h b11 | MWAIT unconditional | `MWAIT` | I | 12 | — | nw | unch | 8Bh/8Ch choice made by hardware on 12's bits (gotcha 35) |
| CA50 | 010h b12 | MWAIT if armed | `MWAIT_ARMED` | I | 12 | — | nw | unch | route w2 b12 |
| CA51 | 010h b13 | XSETBV | `XSETBV` | I | 12 | — | nw | unch | XCR0 is shared live state (B6) |
| CA52 | 010h b14 | RDPRU | `RDPRU` | I | 12 | — | nw | unch | route w2 b14 |
| CA53 | 010h b15 | EFER write trap | `EFER_WRITE_TRAP` | I | 0 | mask (SEV-ES only [APM2 §15.35.10 p.623]; NE-22) | nw | unch | 8Fh never produced |
| CA54 | 010h b16 | CR0 write trap | `with_write_trap(0)` | I | 0 | mask (SEV-ES only) | nw | unch | 90h never produced |
| CA55 | 010h 18:17 | reserved | (`Intercepts2` upper half) | — | 0 | mask (A-02) | nw | unch | — |
| CA56 | 010h b19 | CR3 write trap | `with_write_trap(3)` | I | 0 | mask (SEV-ES only) | nw | unch | 93h never produced |
| CA57 | 010h b20 | CR4 write trap | `with_write_trap(4)` | I | 0 | mask (SEV-ES only) | nw | unch | 94h never produced |
| CA58 | 010h 31:21 | reserved | (`Intercepts2` upper half) | — | 0 | mask (A-02) | nw | unch | — |
| CA59 | 014h b0 | INVLPGB (all) | `intercept_3` `Intercepts3::INVLPGB` | I | 12 | — | nw | unch | route w2 b32 |
| CA60 | 014h b1 | INVLPGB illegal only | `INVLPGB_ILLEGAL` | I | 12 | — | nw | unch | route w2 b33 |
| CA61 | 014h b2 | INVPCID | `INVPCID` | I | 12 | — | nw | unch | route w2 b34 |
| CA62 | 014h b3 | MCOMMIT | `MCOMMIT` | I | 12 | — | nw | unch | route w2 b35 |
| CA63 | 014h b4 | TLBSYNC | `TLBSYNC` | I | 12 if TlbiCtl is advertised, else 0 | NE-21-style mask when not advertised (bit exists only with EDX[24]) | nw | unch | route w2 b36 |
| CA64 | 014h b5 | Bus lock (counter = 0) | `BUS_LOCK` | I | 0 | mask (BusLockThreshold not advertised; NE-22) | nw | unch | A5h never produced |
| CA65 | 014h b6 | IDLE_HLT | `IDLE_HLT` | I | 0 | mask (IdleHltIntercept is not in DEC-14's table → not advertised; Issue 16) | nw | unch | even if accepted, VMCB02 could never report A6h: HLT (CA30) is forced and wins [Tbl.15-7 p.536] |
| CA66 | 014h 31:7 | reserved, SBZ | (`Intercepts3` unused bits) | — | 0 | mask (A-02) | nw | unch | — |
| CA67 | 018h–03Bh | reserved, SBZ | `reserved_0x018` | — | 0 | mask (A-02) | nw | unch | — |
| CA68 | 03Ch 15:0 | PAUSE_FILTER_THRESHOLD | `pause_filter_threshold` | — (A-13; `svm` documents it with I, `clean.rs:58-60`) | 12 if 12 intercepts PAUSE ∧ PauseFilterThreshold advertised; else 0 (§5 step 7) | NE-21: mask when not advertised | nw (only read by hardware) | unch | hardware runs L1's filter on VMCB02; L0 has no PAUSE policy of its own to combine (gotcha 25) |
| CA69 | 03Eh 15:0 | PAUSE_FILTER_COUNT | `pause_filter_count` | I | 12 if 12 intercepts PAUSE ∧ PauseFilter advertised; else 0 | NE-21 | nw (B3; "not written" Tbl.15-7) | unch | internal reloads (anchor G14) happen on VMCB02 exactly as on L1's hardware |
| CA70 | 040h | IOPM_BASE_PA | `io_permissions` | IOPM | L0: 12.IOIO_PROT = 0 → 0 (unused, as in VMCB01); else `slot.iopm`: **Direct**(12 & ~FFFh) when [base, base+12 KiB) is ordinary L1 RAM (`Partition::region`, `partition/src/lib.rs:184`; identity map), else **Copied** (slot frame holding what L1 reads there; zero frame → zeros) (DEC-10) | **NE-14**: (12 & ~FFFh) + 2FFFh ≥ 2^PA(L1) → INV (C14; checked whatever IOIO_PROT says); bits 11:0 ignored; **SEC-1** (direct pointer only after the range is proven RAM) | nw | unch | Direct: L1's edits take effect immediately (A-23); re-resolved when the base changes or the composer/L0 epoch moves (`nested-npt.md` §6.6) |
| CA71 | 048h | MSRPM_BASE_PA | `msr_permissions` | IOPM | L0: `slot.msrpm.phys` = composed map (12.MSR_PROT ? MSRPM12 : 0) ∪ `L0_MSRS` (the canonical bring-up map, never VMCB01's live page, which x2AVIC activation edits — DEC-10) (no L0 extras: SPEC_CTRL is not intercepted, DEC-28); MSRPM12 read through L1's physical view (zero frame → zeros, §10) | **NE-14**: last byte ≥ 2^PA(L1) → INV (C14); bits 11:0 ignored; **SEC-3** | nw | unch | recomposed when the base, the tracked-page generation (phase 6), or 12.MSR_PROT changes (DEC-10; Issue 13) |
| CA72 | 050h | TSC_OFFSET | `tsc_offset` | I | L0: 01.TSC_OFFSET + 12.TSC_OFFSET (wrapping; DEC-19) | **SEC-8** | nw | unch — except that L2's unreflected TSC/TSC_ADJUST writes change 01 (row MS7/MS8) | recomputed whenever 01's offset changes (`Vcpu::set_tsc_offset`, `vcpu.rs:544`) |
| CA73 | 058h 31:0 | Guest ASID | `asid` | ASID | L0: BASE + 12.ASID − 1 (DEC-08) | **NE-15**: 12 = 0 → INV (C16, gotcha 4); 12 ≥ N → INV; **SEC-5** | nw | unch | 12.ASID ≠ `slot.last_asid` is an L1 flush point (`nested-npt.md` §6.5) |
| CA74 | 058h 39:32 | TLB_CONTROL | `tlb_control` | unc | L0: map(12): 00→00, 01→01, 03→03, 07→07 (03h/07h → 01h when FlushByAsid is not advertised), reserved → 01h (A-26, DEC-27); combined (strongest wins: 01 > 03 > 07 > 00) with the vCPU's pending partition flush (01h, DEC-08) and `slot.pending_tlb`; published for the first L2 entry after this VMRUN only | normalize (no fault) | nw (B3; "reads, but does not change") | unch | later L2 entries publish 00h unless a partition barrier (01h) or an unreflected L2 INVLPGA (03h) asks; 12 ≠ 00h is an L1 flush point (batch barrier + resync first, `nested-npt.md` §6.3/§6.5) |
| CA75 | 058h b40 | ALLOW_LARGER_RAP | `erap_control` `ALLOW_LARGER_RAP` | — | 0 | mask (NE-22) | nw | unch | — |
| CA76 | 058h b41 | CLEAR_RAP | `erap_control` `CLEAR_RAP` | — | L0: 12's bit ∨ (host has ERAPS ∧ first L2 entry after L1 ran) | — | nw | CLEAR_RAP set for the first L1 entry after the reflect when the host has ERAPS | keeps L1's and L2's return-address predictor entries apart as host/guest are on hardware (Issue 7) |
| CA77 | 058h 63:42 | reserved, SBZ | `reserved_0x05e` + unused `erap_control` bits | — | 0 | mask (A-02) | nw | unch | — |
| CA78 | 060h 7:0 | V_TPR | `interrupt_control.virtual_tpr` (bits 3:0; 7:4 unnamed) | TPR (always read) | 12 bits 3:0 | bits 7:4: mask | ← 02.V_TPR (B1). The 060h qword is written read-modify-write over VMCB12's *current* qword: only V_TPR, V_IRQ, [V_GIF if `vgif_l2`], [V_NMI, V_NMI_MASK if `vnmi_l2`] change (`hot-path.md` §3.3) | unch (01's V_TPR is L1's) | 12.V_INTR_MASKING = 1: L2's CR8 is V_TPR in hardware; = 0: CR8 intercepted (CA1/CA2), writes update L1's TPR and 02.V_TPR (F5) |
| CA79 | 060h b8 | V_IRQ | `virtual_irq_pending` | TPR (always read) | 12 while `slot.v_irq = L1` (DEC-11); **L0Window**: 1 with L0's V_IGN_TPR = 1 and VINTR, L1's request (V_IRQ, prio, IGN_TPR, vector) parked in the slot; **Parked**: 0 while `slot.l2_gif = 0` and `vgif_l2` is off (L1's request parked; Issue 9) | — | ← 02.V_IRQ if `slot.v_irq = L1`, else ← the parked request's V_IRQ (F3) | unch | L0 takes the slot only for the Dynamic gate (§7.3) or GIF parking |
| CA80 | 060h b9 | VGIF (V_GIF value) | `virtual_gif` | TPR\* | 12 if `vgif_l2`; else 0 (unused while VGIF_EN = 0) | NE-21 (mask with CA89) | ← 02.V_GIF iff `vgif_l2` (B1; [APM2 §15.33.2 p.610]) | **V_GIF ← 0** (L1's GIF = 0 after `#VMEXIT`, B5, DEC-12; `svm.gif ← 0` on hosts without VGIF); soil TPR | with `vgif_l2`, L2's STGI/CLGI toggle it in hardware |
| CA81 | 060h b10 | (not listed in Table B-1) | unnamed `__` | — | 0 | mask (A-02; D-04) | nw | unch | — |
| CA82 | 060h b11 | V_NMI | `virtual_nmi_pending` | TPR\* | 12 if `vnmi_l2`, withheld (parked) while `slot.l2_gif = 0` without `vgif_l2`; else 0 | NE-20/NE-21 | ← 02 iff `vnmi_l2` | unch (01's vNMI state is L1's, `inject/src/lib.rs:678-684`) | physical NMIs still exit to L0 (CA7) |
| CA83 | 060h b12 | V_NMI_MASK | `virtual_nmi_masked` | TPR\* | 12 if `vnmi_l2`; else 0 | — | ← 02 iff `vnmi_l2` (hardware saves 0 if the exit interrupted vNMI delivery, F7) | unch | EVENTINJ of an NMI sets it in hardware with vNMI |
| CA84 | 060h 15:13 | reserved, SBZ | unnamed | — | 0 | mask | nw | unch | — |
| CA85 | 060h 19:16 | V_INTR_PRIO | `virtual_priority` | TPR (always read) | 12 (L0Window: L0's value, L1's parked) | — | nw (hardware does not write it; the RMW keeps VMCB12's bits) | unch | — |
| CA86 | 060h b20 | V_IGN_TPR | `ignore_virtual_tpr` | TPR (always read) | 12 (L0Window: 1, L1's parked) | — | nw | unch | — |
| CA87 | 060h 23:21 | reserved, SBZ | unnamed | — | 0 | mask | nw | unch | — |
| CA88 | 060h b24 | V_INTR_MASKING | `intercept_interrupt_masking` | TPR (always read) | **forced 1** (I-8, SEC-7, anchor C5) | 12 = 0: phases 2–3 → INV (temporary limitation, `phases/phase-02-nested-core.md`); from phase 4 accepted → `slot.flags.v_intr_masking = 0` | nw | unch (01 keeps 1) | 12's value selects `route.l1_intr` (Closed/Static/Dynamic, §7.3) and the CR8 bits of CA1/CA2 |
| CA89 | 060h b25 | VGIF_EN | `virtual_gif_enable` | TPR\* | L0: `vgif_l2` = 12 ∧ VGIF advertised (phase 4, task 4.4) | NE-21: mask when not advertised | nw | unch (01's VGIF_EN is L0's, `inject/src/lib.rs:678-684`) | STGI/CLGI intercepts leave VMCB02 only when `vgif_l2` ∧ 12 does not intercept them (CA42/CA43); without `vgif_l2`, `slot.l2_gif` (reset to 1 here) is the GIF of the emulated STGI/CLGI (DEC-15) |
| CA90 | 060h b26 | V_NMI_ENABLE | `virtual_nmi_enable` | TPR\* | L0: `vnmi_l2` = 12 ∧ vNMI advertised | **NE-20**: `vnmi_l2` ∧ 12 lacks the NMI intercept (CA7's operand) → INV (C28, gotcha 11); not advertised → mask | nw | unch | without `vnmi_l2` L0 tracks L2's NMI blocking with IRET (CA26) |
| CA91 | 060h 29:27 | reserved, SBZ | unnamed | — | 0 | mask | nw | unch | — |
| CA92 | 060h b30 | x2AVIC Enable | `x2avic_enable` | TPR\* | 0 (SEC-6) | mask (NE-22; C29 not evaluated because AVIC is masked) | nw | unch | — |
| CA93 | 060h b31 | AVIC Enable | `avic_enable` | TPR\* | 0 (SEC-6; DEC-14, gotcha 41) | mask (NE-22) | nw | unch (L1's own AVIC keeps its enable; its running bit stays unpublished while L2 runs, §5.1 step 2) | — |
| CA94 | 060h 39:32 | V_INTR_VECTOR | `virtual_vector` | TPR (always read) | 12 (L0Window: L0's vector, L1's parked) | — | nw | unch | — |
| CA95 | 060h 63:40 | reserved, SBZ | unnamed | — | 0 | mask | nw | unch | — |
| CA96 | 068h b0 | INTERRUPT_SHADOW | `interrupt_state.interrupt_shadow` | unc | 12 | — | ← 02 (B1, F6); the 068h qword is written as 02's bit 0 only | **← 0** (L1's VMRUN has retired; Issue 4) | every L1-level injection/synthesis at the L2 entry must honour it (`exit-routing.md` Issue 4) |
| CA97 | 068h b1 | GUEST_INTERRUPT_MASK | `interrupt_state.guest_interrupt_mask` | — | 0 | mask (SEV-ES only) | nw (A-34) | unch | — |
| CA98 | 068h 63:2 | reserved, SBZ | unnamed | — | 0 | mask | nw — only bit 0 (interrupt shadow) is written; bits 63:2 stay as L1 wrote them (`architecture.md` §6.1 step 1) | unch | — |
| CA99 | 070h | EXITCODE | `exit_code` | unc | not written (hardware output, G-6) | — | ← hardware code, or the synthesized code (`exit-routing.md` §E); INVALID: ← −1 (A-03) | unch | — |
| CA100 | 078h | EXITINFO1 | `exit_info_1` | unc | not written | — | ← 02 verbatim; synthesized: NPF per `nested-npt.md` §7.1, `raise_in_l2` error code, 0 for synthesized INTR/NMI/INIT; INVALID: nw | unch | — |
| CA101 | 080h | EXITINFO2 | `exit_info_2` | unc | not written | — | ← 02 verbatim; synthesized: `#PF` fault address, NPF L2-physical address (02's), else 0; INVALID: nw | unch | — |
| CA102 | 088h | EXITINTINFO | `exit_interrupt_info` | unc | not written | — | ← 02 for hardware exits (B7); exits synthesized at the L2 entry: the not-yet-injected L2 event (`slot.l2_pending`, or 12.EVENTINJ on the first entry, A-19) else V = 0; `raise_in_l2` exits: the event in delivery at the triggering exit; INVALID: nw | unch | L0-handled exits move a valid value into `slot.l2_pending` (F1, I-7), with the next RIP for soft events (`exit-routing.md` Issue 11) |
| CA103 | 090h b0 | NP_ENABLE | `nested_paging.enabled` | — (A-13; soil NP, G-2) | **forced 1** (SEC-4); 12's bit → `slot.flags.np` | **NE-18**: 12 = 1 ∧ 01.CR0.PG = 0 → INV (C25); phase 2: 12 = 1 → INV (temporary limitation until phase 3) | nw | unch | selects the N_CR3 (CA118) and G_PAT (SA85) sources |
| CA104 | 090h b1 | SEV enable | `encrypted_memory` | — | 0 (SEC-6) | **NE-22**: 12 = 1 → INV (DEC-17) | nw | unch | — |
| CA105 | 090h b2 | SEV-ES enable | `encrypted_state` | — | 0 | **NE-22**: 12 = 1 → INV | nw | unch | — |
| CA106 | 090h b3 | GMET | `guest_mode_execute_trap` | — | 0 | mask (NE-22; "ignored" without GMET [APM2 §15.25.13 p.576]) | nw | unch | — |
| CA107 | 090h b4 | SSSCheckEn | `supervisor_shadow_stack_check` | — | 0 | mask (NE-22; C32 not evaluated) | nw | unch | — |
| CA108 | 090h b5 | VTE | `transparent_encryption` | — | 0 | mask (only observed with SEV, which is INV) | nw | unch | — |
| CA109 | 090h b6 | ROGPT | `read_only_guest_page_tables` | — | 0 | mask (NE-22) | nw | unch | — |
| CA110 | 090h b7 | INVLPGB/TLBSYNC enable | `invlpgb_enable` | — | 12 if TlbiCtl advertised; else 0 (the bit does not exist on such hosts, which enable the instructions in every guest; the hardware substitutes VMCB02's ASID, DEC-08, `vcpu.rs:280-292`) | **NE-21**: mask when not advertised | nw | unch | L2 INVLPGB broadcasts with BASE + a − 1 (M-5) |
| CA111 | 090h 10:8 | reserved, SBZ | (`nested_paging` unused bits) | — | 0 | mask | nw | unch | — |
| CA112 | 090h b11 | PML enable | — (inside `nested_paging`'s reserved bits) | — | 0 | mask (NE-22) | nw | unch | 407h never produced |
| CA113 | 090h 63:12 | reserved, SBZ | (`nested_paging` unused bits) | — | 0 | mask | nw | unch | — |
| CA114 | 098h 51:0 | AVIC APIC_BAR | `avic_apic_bar` | AVIC | 0 (SEC-6) | mask (NE-22) | nw | unch | — |
| CA115 | 098h 63:52 | reserved, SBZ | (`avic_apic_bar` high bits) | — | 0 | mask | nw | unch | — |
| CA116 | 0A0h | GHCB guest physical address | `ghcb_gpa` | — | 0 (SEC-6) | mask (NE-22) | nw (hardware writes it for SEV-ES only) | unch | — |
| CA117 | 0A8h | EVENTINJ | `event_injection` | unc | first L2 entry after this VMRUN: 12 (validated) unless an A-19 exit happens first; later L2 entries: `slot.l2_pending`, an L1-level event (§7.3/§7.4), a `raise_in_l2` event (§7.5) or none — every L2 entry writes the field (§5.1 step 5) | **NE-16**: TYPE 1/5/6/7 → INV (C22); TYPE 3 with a non-exception vector (incl. 2) → INV (C23); event impossible in L2's mode (e.g. `#BR` with EFER.LMA ∧ CS.L) → INV (C24); EV rules as conservative as hardware (A-05); V = 0 → nothing | V ← 0 once the event left VMCB12's control (delivered, or reported in EXITINTINFO), else unchanged — DEC-27/A-04, final choice by probe P-3 (Issue 14) | unch (L1's own injection is `inject::Pending`'s) | vNMI: an injected NMI sets V_NMI_MASK (hardware) |
| CA118 | 0B0h | N_CR3 | `nested_cr3` | NP | L0: 12.NP = 1 → composed root for `RootKey { 12.N_CR3, L1 NPT format from 01.CR0/CR4/EFER, 01.EFER.NXE, 01.G_PAT }` (`nested-npt.md` §3); 12.NP = 0 → partition root (`Partition::nested_cr3`, `partition/src/lib.rs:413`) | **NE-18**: 12.NP = 1 ∧ MBZ bits of 12.N_CR3 (L1 PA width, format) → INV (C26); **SEC-4**, **SEC-9** | nw (B3; "not saved back") | unch | root re-selected only when the NP group is dirty, the slot is new or the composer epoch moved |
| CA119 | 0B8h b0 | LBR virtualization enable | `virtualization_control.last_branch_record` | — | 0 (DEC-14, SEC-6) | mask (NE-22) | nw | unch | DebugCtl/LBR MSRs are shared live state, as on a CPU without LbrVirt |
| CA120 | 0B8h b1 | VMSAVE/VMLOAD virtualization | `vmsave_vmload` | — | L0: `vmsave_virt_l2` = 12 ∧ VMSAVEvirt advertised ∧ 12.NP = 1 ∧ L1 in 64-bit mode at VMRUN (01.EFER.LMA ∧ 01.CS.L) — the §15.33.1 checks evaluated from L1's point of view | **NE-21**: mask when not advertised | nw | unch | 12 = 1 with a failing L1-view check → intercepts kept and 82h/83h synthesized to L1 (`exit-routing.md` 82h; Issue 3) |
| CA121 | 0B8h b2 | IBS virtualization | `instruction_based_sampling` | — | 0 | mask (NE-22) | nw | unch | — |
| CA122 | 0B8h b3 | PMC virtualization | `performance_counters` | — | 0 | mask (NE-22) | nw | unch | PMC MSRs shared live state (SA46–SA57) |
| CA123 | 0B8h 63:4 | reserved, SBZ | (`virtualization_control` unused bits) | — | 0 | mask | nw | unch | — |
| CA124 | 0C0h 31:0 | VMCB clean bits | `clean` | n/a | L0-maintained per entry (G-2): published from VMCB02's `Entry`; 0 on slot miss, other VMCB12, first use (DEC-09) | 12's bits are merge hints only (G-1); bit 31 ignored | nw | unch; the reflect soils the 01 groups it writes (DRx, CR2, NP if G_PAT changed, TPR for V_GIF) | — |
| CA125 | 0C0h 63:32 | reserved, SBZ | `reserved_0x0c4` | — | 0 | mask | nw | unch | — |
| CA126 | 0C8h | nRIP | `next_rip` | unc | L0: 12.nRIP when the first entry injects 12.EVENTINJ of TYPE 4, or TYPE 3 vector 3/4 (A13, gotcha 21, V-11); when re-injecting from `l2_pending`: the recorded next RIP; otherwise left as is | — | ← 02 for hardware exits (0 where hardware wrote 0); synthesized: 0, except 82h/83h check-failure and A6h, which take 02's value from the triggering instruction exit; INVALID: nw | unch (L0 read 01.nRIP to compute `host.next_rip`) | L0 handlers step L2 with 02.nRIP (`Completion`) |
| CA127 | 0D0h 7:0 | Number of bytes fetched | `fetched_bytes` | unc | not written | — | ← 02 (hardware cleared it on non-`#PF`/NPF exits, gotcha 20); synthesized exits: 0, except an NPF reflected from a hardware NPF (← 02); INVALID: nw | unch | — |
| CA128 | 0D1h–0DFh | Guest instruction bytes | `instruction_bytes` | unc | not written | — | ← 02 (all 15; stale beyond the count is permitted, anchor G4) | unch | — |
| CA129 | 0E0h 51:0 | AVIC backing page pointer | `avic_backing_page` | AVIC | 0 | mask (NE-22) | nw | unch | — |
| CA130 | 0E0h 63:52 | reserved, SBZ | (`avic_backing_page` high bits) | — | 0 | mask | nw | unch | — |
| CA131 | 0E8h–0EFh | reserved, SBZ | `reserved_0x0e8` | — | 0 | mask | nw | unch | — |
| CA132 | 0F0h 11:0 | reserved, SBZ | (`avic_logical_table` low bits) | — | 0 | mask | nw | unch | — |
| CA133 | 0F0h 51:12 | AVIC logical table pointer | `avic_logical_table` | AVIC | 0 | mask (NE-22) | nw | unch | — |
| CA134 | 0F0h 63:52 | reserved, SBZ | (`avic_logical_table` high bits) | — | 0 | mask | nw | unch | — |
| CA135 | 0F8h 11:0 | AVIC_PHYSICAL_MAX_INDEX | `avic_physical_table.max_index` | AVIC | 0 | mask (C31 not evaluated) | nw | unch | — |
| CA136 | 0F8h 51:12 | AVIC physical table pointer | `avic_physical_table.pointer` | AVIC | 0 | mask (C30 not evaluated) | nw | unch | — |
| CA137 | 0F8h 63:52 | reserved, SBZ | (`avic_physical_table` high bits) | — | 0 | mask | nw | unch | — |
| CA138 | 100h–107h | reserved, SBZ | `reserved_0x100` | — | 0 | mask | nw | unch | — |
| CA139 | 108h 11:0 | reserved, SBZ | (`vmsa_pointer` low bits) | — | 0 | mask | nw | unch | — |
| CA140 | 108h 51:12 | VMSA pointer | `vmsa_pointer` | — | 0 (SEC-6) | mask (NE-22) | nw | unch | — |
| CA141 | 108h 63:52 | reserved, SBZ | (`vmsa_pointer` high bits) | — | 0 | mask | nw | unch | — |
| CA142 | 110h | VMGEXIT_RAX | `vmgexit_rax` | — | 0 | mask | nw (written only on SEV-ES VMGEXIT) | unch | — |
| CA143 | 118h 7:0 | VMGEXIT_CPL | `vmgexit_cpl` | — | 0 | mask | nw | unch | — |
| CA144 | 119h–11Fh | (not listed in the reconstruction) | `reserved_0x119` | — | 0 | mask | nw | unch | — |
| CA145 | 120h 15:0 | Bus Lock Threshold Counter | `bus_lock_threshold` | — | 0 (intercept masked, CA64) | mask (NE-22) | nw (feature not offered; B1 applies only when offered) | unch | — |
| CA146 | 122h–127h | (not listed in the reconstruction) | `reserved_0x122` (first 6 bytes) | — | 0 | mask | nw | unch | — |
| CA147 | 128h–133h | reserved, SBZ | `reserved_0x122` (rest) | — | 0 | mask | nw | unch | — |
| CA148 | 134h 31:0 | UPDATE_IRR (bit 0; 31:1 unlisted) | `update_irr` | — | 0 | mask (Secure AVIC) | nw | unch | — |
| CA149 | 138h 61:0 | ALLOWED_SEV_FEATURES_MASK | `allowed_sev_features` | — | 0 | mask | nw | unch | — |
| CA150 | 138h b62 | reserved, SBZ | `allowed_sev_features` bit 62 | — | 0 | mask | nw | unch | — |
| CA151 | 138h b63 | ALLOWED_SEV_FEATURES_EN | `allowed_sev_features` bit 63 | — | 0 | mask | nw | unch | — |
| CA152 | 140h | GUEST_SEV_FEATURES | `guest_sev_features` | — | 0 | mask | nw (SNP only) | unch | — |
| CA153 | 148h | reserved, SBZ | `reserved_0x148` | — | 0 | mask | nw | unch | — |
| CA154 | 150h–16Fh | REQUESTED_IRR | `requested_irr` | — | 0 | mask | nw | unch | — |
| CA155 | 170h | EXITINTDATA | — (inside `reserved_0x170`) | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| CA156 | 178h | EVENTINJDATA | — (inside `reserved_0x170`) | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| CA157 | 180h–1C7h | reserved, SBZ | — (inside `reserved_0x170`) | — | 0 | mask | nw | unch | — |
| CA158 | 1C8h | PML_BASE | — (inside `reserved_0x170`) | — | 0 | mask (NE-22) | nw | unch | — |
| CA159 | 1D0h 15:0 | PML_INDEX | — (inside `reserved_0x170`) | — | 0 | mask | nw (PML not offered) | unch | — |
| CA160 | 1D4h–3DFh | reserved, SBZ | — (inside `reserved_0x170`) | — | 0 | mask | nw | unch | — |
| CA161 | 3E0h–3FFh | Reserved for host usage | `host` | n/a | L0-private (the design keeps nothing there) | VMCB12's bytes never read | never written (L1's private bytes) | unch (L0's) | — |


---

## Table 2 — State-save area (non-SEV-ES; offsets relative to VMCB+400h)

The VMLOAD-set rows (FS, GS, LDTR, TR, STAR, LSTAR, CSTAR, SFMASK,
KernelGsBase, SYSENTER_CS/ESP/EIP) all follow one rule, **shared (DEC-04)**:
VMCB02's copy is never read by hardware (the switch VMLOADs VMCB01 before
`vmrun VMCB02`, `hot-path.md` §2), VMCB12's copy is not read at nested entry
(L1 loaded the values into its live registers with its own VMLOAD, A8), the
emulated `#VMEXIT` writes neither (L1's VMSAVE does that, B6, [APM2 §15.5.2
p.527]), and VMCB01 already holds L2's values after every L2 exit because the
switch VMSAVEs into it.

| # | Off (+400h) | Field | `svm` name (`save.rs`) | Clean | VMCB02 on nested entry | Validation on nested entry | VMCB12 on emulated #VMEXIT | VMCB01 on emulated #VMEXIT | During L2 run |
|---|---|---|---|---|---|---|---|---|---|
| SA1 | 000h | ES.selector | `es.selector` | SEG | 12 | — | ← 02 | unch (L1's host ES, B4) | — |
| SA2 | 002h | ES.attrib | `es.attributes` | SEG | 12 verbatim (unobserved attribute bits are tolerated [APM2 §15.5.1 p.525]) | NE-23: never rejected | ← 02 | unch | — |
| SA3 | 004h | ES.limit | `es.limit` | SEG | 12 | — | ← 02 | unch | — |
| SA4 | 008h | ES.base | `es.base` | SEG | 12 (hardware sign-extends; 31:0 implemented) | NE-23: canonicalized by hardware, not rejected | ← 02 | unch | — |
| SA5 | 010h | CS.selector | `cs.selector` | SEG | 12 | — | ← 02 | unch | — |
| SA6 | 012h | CS.attrib | `cs.attributes` | SEG | 12 verbatim | NE-12: EFER.LME ∧ CR0.PG ∧ CR4.PAE ∧ CS.L ∧ CS.D → INV (C12); NE-23 | ← 02 | unch | L2's CS.L/CS.D give the effective address size of L2's emulated VMLOAD/VMSAVE (DEC-15) |
| SA7 | 014h | CS.limit | `cs.limit` | SEG | 12 | — (RIP beyond the limit is a `#GP` in L2, A18) | ← 02 | unch | — |
| SA8 | 018h | CS.base | `cs.base` | SEG | 12 | NE-23 | ← 02 | unch | — |
| SA9 | 020h | SS.selector | `ss.selector` | SEG | 12 | — | ← 02 | unch | — |
| SA10 | 022h | SS.attrib | `ss.attributes` | SEG | 12 verbatim | NE-23 | ← 02 | unch | — |
| SA11 | 024h | SS.limit | `ss.limit` | SEG | 12 | — | ← 02 | unch | — |
| SA12 | 028h | SS.base | `ss.base` | SEG | 12 | NE-23 | ← 02 | unch | — |
| SA13 | 030h | DS.selector | `ds.selector` | SEG | 12 | — | ← 02 | unch | — |
| SA14 | 032h | DS.attrib | `ds.attributes` | SEG | 12 verbatim | NE-23 | ← 02 | unch | — |
| SA15 | 034h | DS.limit | `ds.limit` | SEG | 12 | — | ← 02 | unch | — |
| SA16 | 038h | DS.base | `ds.base` | SEG | 12 | NE-23 | ← 02 | unch | — |
| SA17 | 040h | FS.selector | `fs.selector` | — | shared (DEC-04): not written | — | nw | already L2's value (switch VMSAVE, I-5) | lives in 01 for both levels; L0 code that needs L2's FS (emulating an L2 instruction with an FS override, DEC-18) must read 01, not 02 (Issue 12) |
| SA18 | 042h | FS.attrib | `fs.attributes` | — | shared (DEC-04) | — | nw | L2's value | as SA17 |
| SA19 | 044h | FS.limit | `fs.limit` | — | shared (DEC-04) | — | nw | L2's value | as SA17 |
| SA20 | 048h | FS.base | `fs.base` | — | shared (DEC-04) | — | nw | L2's value | as SA17 |
| SA21 | 050h | GS.selector | `gs.selector` | — | shared (DEC-04) | — | nw | L2's value | as SA17 |
| SA22 | 052h | GS.attrib | `gs.attributes` | — | shared (DEC-04) | — | nw | L2's value | as SA17 |
| SA23 | 054h | GS.limit | `gs.limit` | — | shared (DEC-04) | — | nw | L2's value | as SA17 |
| SA24 | 058h | GS.base | `gs.base` | — | shared (DEC-04) | — | nw | L2's value | as SA17 |
| SA25 | 060h | GDTR.selector (reserved) | `gdtr.selector` | — | 0 (not copied) | mask | nw | unch | — |
| SA26 | 062h | GDTR.attrib (reserved) | `gdtr.attributes` | — | 0 (not copied) | mask | nw | unch | — |
| SA27 | 064h | GDTR.limit | `gdtr.limit` | DT | 12 (15:0 implemented) | — | ← 02 | unch | — |
| SA28 | 068h | GDTR.base | `gdtr.base` | DT | 12 | — | ← 02 | unch | — |
| SA29 | 070h | LDTR.selector | `ldtr.selector` | — | shared (DEC-04) | — | nw | L2's value ([APM2 §15.6 p.528]: the guest LDTR survives `#VMEXIT`) | as SA17 |
| SA30 | 072h | LDTR.attrib | `ldtr.attributes` | — | shared (DEC-04) | — | nw | L2's value | as SA17 |
| SA31 | 074h | LDTR.limit | `ldtr.limit` | — | shared (DEC-04) | — | nw | L2's value | as SA17 |
| SA32 | 078h | LDTR.base | `ldtr.base` | — | shared (DEC-04) | — | nw | L2's value | as SA17 |
| SA33 | 080h | IDTR.selector (reserved) | `idtr.selector` | — | 0 (not copied) | mask | nw | unch | — |
| SA34 | 082h | IDTR.attrib (reserved) | `idtr.attributes` | — | 0 (not copied) | mask | nw | unch | — |
| SA35 | 084h | IDTR.limit | `idtr.limit` | DT | 12 | — | ← 02 | unch | — |
| SA36 | 088h | IDTR.base | `idtr.base` | DT | 12 | — | ← 02 | unch | — |
| SA37 | 090h | TR.selector | `tr.selector` | — | shared (DEC-04) | — | nw | L2's value | as SA17 |
| SA38 | 092h | TR.attrib | `tr.attributes` | — | shared (DEC-04) | — | nw | L2's value | as SA17 |
| SA39 | 094h | TR.limit | `tr.limit` | — | shared (DEC-04) | — | nw | L2's value | as SA17 |
| SA40 | 098h | TR.base | `tr.base` | — | shared (DEC-04) | — | nw | L2's value | as SA17 |
| SA41 | 0A0h–0CAh | reserved | `reserved_0x0a0` | — | 0 | mask | nw — CPL is written as a byte (SA42), so these bytes stay as L1 wrote them (`hot-path.md` §3.3) | unch | — |
| SA42 | 0CBh | CPL | `cpl` | SEG | 12 & 3, with 12.CR0.PE = 0 → 0 and 12.RFLAGS.VM = 1 → 3 (A18, gotcha 19). Hardware forces the same; L0 applies it so that an A-19 exit, which writes back a never-run VMCB02, reports what hardware would | NE-23: normalize | ← 02 | unch (L1 executed VMRUN at CPL 0; B4 "CPL = 0" holds) | L0 reads L2's CPL from 02.CPL, never from a DPL |
| SA43 | 0CCh | reserved | `reserved_0x0cc` | — | 0 | mask | nw — stays as L1 wrote it | unch | — |
| SA44 | 0D0h | EFER | `efer` | CRx | 12 (SVME = 1 is guaranteed by NE-6) | **NE-6**: SVME = 0 → INV (C1, gotcha 2); **NE-11**: MBZ bits, incl. bits of features absent from L1's view (LMSLE, FFXSR, TCE, MCOMMIT, INTWB, UAIE, AIBRSE, EnhancedTlbi per `Advertised`) → INV (C8); **NE-12**: C9–C11 | ← 02 with SVME replaced by `slot.l2_svme` | unch (L1's EFER, B4) | L2's unreflected EFER writes are emulated (row MS1): 02.SVME stays 1, `slot.l2_svme` holds L2's value |
| SA45 | 0D8h | reserved | `reserved_0x0d8` | — | 0 | mask | nw | unch | — |
| SA46 | 0E0h | PERF_CTL0 | `perf_ctl0` | — | 0 (PMC virtualization off, CA122: hardware neither loads nor saves SA46–SA57, SA67–SA69) | mask | nw | unch | PMC MSRs are shared live state (L0 intercepts none): L2 sees L1's counters, as on a CPU without PmcVirt |
| SA47 | 0E8h | PERF_CTR0 | `perf_ctr0` | — | 0 | mask | nw | unch | as SA46 |
| SA48 | 0F0h | PERF_CTL1 | `perf_ctl1` | — | 0 | mask | nw | unch | as SA46 |
| SA49 | 0F8h | PERF_CTR1 | `perf_ctr1` | — | 0 | mask | nw | unch | as SA46 |
| SA50 | 100h | PERF_CTL2 | `perf_ctl2` | — | 0 | mask | nw | unch | as SA46 |
| SA51 | 108h | PERF_CTR2 | `perf_ctr2` | — | 0 | mask | nw | unch | as SA46 |
| SA52 | 110h | PERF_CTL3 | `perf_ctl3` | — | 0 | mask | nw | unch | as SA46 |
| SA53 | 118h | PERF_CTR3 | `perf_ctr3` | — | 0 | mask | nw | unch | as SA46 |
| SA54 | 120h | PERF_CTL4 | `perf_ctl4` | — | 0 | mask | nw | unch | as SA46 |
| SA55 | 128h | PERF_CTR4 | `perf_ctr4` | — | 0 | mask | nw | unch | as SA46 |
| SA56 | 130h | PERF_CTL5 | `perf_ctl5` | — | 0 | mask | nw | unch | as SA46 |
| SA57 | 138h | PERF_CTR5 | `perf_ctr5` | — | 0 | mask | nw | unch | as SA46 |
| SA58 | 140h–147h | (not listed in Table B-2; XSS in the VMSA) | `reserved_0x140` | — | 0 | mask | nw | unch | — |
| SA59 | 148h | CR4 | `cr4` | CRx | 12 | **NE-9**: MBZ bits incl. features absent from L1's CPUID view → INV (C5); **NE-17**: CR4.CET ∧ ¬CR0.WP → INV (C18) | ← 02 | unch | L2 writes CR4 natively unless 12 intercepts |
| SA60 | 150h | CR3 | `cr3` | CRx | 12 | **NE-8**: MBZ bits by L2's paging mode and L1's PA width → INV (C4); **NE-19**: 12.NP = 0 ∧ L2 in PAE paging → read the four PDPEs at 12.CR3 through L1's physical view; reserved bits → INV (C21, A-06) | ← 02 | unch | 12.NP = 0: CR3 is L1-physical and walked through the partition root |
| SA61 | 158h | CR0 | `cr0` | CRx | 12 | **NE-7**: CD = 0 ∧ NW = 1 → INV (C2); 63:32 ≠ 0 → INV (C3); **NE-24**: PE = 0 ∧ PG = 1 accepted (gotcha 18); NE-17 (C18) | ← 02 | unch | — |
| SA62 | 160h | DR7 | `dr7` | DRx | 12 | **NE-10**: 63:32 ≠ 0 → INV (C7) | ← 02 | **← 0x400** (all breakpoints disabled; B4, A-31); soil DRx | DR0–DR3 are shared live state (not in the VMCB) |
| SA63 | 168h | DR6 | `dr6` | DRx | 12 | **NE-10**: 63:32 ≠ 0 → INV (C6) | ← 02 | **← 02.DR6** (L2's value persists, A-12, DEC-27); soil DRx | — |
| SA64 | 170h | RFLAGS | `rflags` | unc | 12 | — (no listed check) | ← 02 | **RF ← 0** (VMRUN has completed on the host side, A19; Issue 4); other bits unch (L1's IF/TF were captured in `NestedHost.l1_if`/`l1_tf`) | L2's RF/TF act on its first instruction in hardware (A19) |
| SA65 | 178h | RIP | `rip` | unc | 12 | — (out-of-limit or non-canonical → `#GP` inside L2, A18) | ← 02 (undefined after `#DF`/SHUTDOWN, written anyway) | **← `host.next_rip`** (B4) | L0 handlers advance 02.RIP with `Completion` |
| SA66 | 180h–1BFh | reserved | `reserved_0x180` | — | 0 | mask | nw | unch | — |
| SA67 | 1C0h | INSTR_RETIRED_CTR | `instructions_retired` | — | 0 | mask | nw | unch | as SA46 |
| SA68 | 1C8h | PERF_CTR_GLOBAL_STS | `performance_status` | — | 0 | mask | nw | unch | as SA46 |
| SA69 | 1D0h | PERF_CTR_GLOBAL_CTL | `performance_control` (u32) + `reserved_0x1d4` — the anchor gives a qword, the crate a doubleword (`save.rs:160-169`) | — | 0 | mask | nw | unch | as SA46 |
| SA70 | 1D8h | RSP | `rsp` | unc | 12 | — | ← 02 | unch (L1's RSP, B4) | — |
| SA71 | 1E0h | S_CET | `s_cet` | CET | 12 | **NE-17**: reserved S_CET bits (per L1's CET view) → INV (C17) | ← 02 | unch | U_CET and PL0–3_SSP are not in this layout: shared live state |
| SA72 | 1E8h | SSP | `ssp` | CET | 12 (hardware canonicalizes) | NE-17 | ← 02 | unch | — |
| SA73 | 1F0h | ISST_ADDR | `isst_addr` | CET | 12 (hardware canonicalizes) | NE-17 | ← 02 | unch | — |
| SA74 | 1F8h | RAX | `rax` | unc | 12 | — | ← 02 | **← `host.vmcb12`** (the GPA L1 passed in rAX, B4) | L0's emulations return results in 02.RAX and the register block |
| SA75 | 200h | STAR | `star` | — | shared (DEC-04) | — | nw | L2's value | an MSR access L0 has to emulate for L2 (stale composed MSRPM bit, `exit-routing.md` 7Ch) is performed on 01's field, never on the physical register, which holds the host snapshot while L0 runs |
| SA76 | 208h | LSTAR | `lstar` | — | shared (DEC-04) | — | nw | L2's value | as SA75 |
| SA77 | 210h | CSTAR | `cstar` | — | shared (DEC-04) | — | nw | L2's value | as SA75 |
| SA78 | 218h | SFMASK | `sfmask` | — | shared (DEC-04) | — | nw | L2's value | as SA75 |
| SA79 | 220h | KernelGsBase | `kernel_gs_base` | — | shared (DEC-04) | — | nw | L2's value | as SA75 |
| SA80 | 228h | SYSENTER_CS | `sysenter_cs` | — | shared (DEC-04) | — | nw | L2's value | as SA75 |
| SA81 | 230h | SYSENTER_ESP | `sysenter_esp` | — | shared (DEC-04) | — | nw | L2's value | as SA75 |
| SA82 | 238h | SYSENTER_EIP | `sysenter_eip` | — | shared (DEC-04) | — | nw | L2's value | as SA75 |
| SA83 | 240h | CR2 | `cr2` | CR2 | 12 | — | ← 02 | **← 02.CR2** (A-12, DEC-27); soil CR2 | a `raise_in_l2(#PF)` not intercepted by 12 writes 02.CR2; an intercepted one leaves it and reports the address in EXITINFO2 (gotcha 32) |
| SA84 | 248h–267h | reserved | `reserved_0x248` | — | 0 | mask | nw | unch | — |
| SA85 | 268h | G_PAT | `g_pat` | NP | L0: 12.NP = 1 → 12 (`nested-npt.md` §4.4); 12.NP = 0 → 01.G_PAT (L1's PAT, E8) | **NE-18**: 12.NP = 1 ∧ (unsupported type encoding ∨ reserved bits) → INV (C27); 12.NP = 0 → not checked (gotcha 39) | 12.NP = 1: ← 02 (A-11, DEC-27); 12.NP = 0: nw (no gPAT exists for L1 then; Issue 8) | 12.NP = 0: **← 02.G_PAT** (L2's PAT writes were L1's, E8), soil NP; 12.NP = 1: unch | L2's unreflected PAT MSR accesses read/write 02.G_PAT (row MS6); 01.G_PAT is part of the composed `RootKey` |
| SA86 | 270h | DBGCTL | `dbgctl` | LBR | 0 (LBR virtualization off, CA119) | mask | nw | unch | DebugCtl is shared live state. `emulate/src/retire.rs:177` reads the selected block's `dbgctl`, which hardware maintains for neither block (true for VMCB01 today as well) |
| SA87 | 278h | BR_FROM | `br_from` | LBR | 0 | mask | nw | unch | as SA86 |
| SA88 | 280h | BR_TO | `br_to` | LBR | 0 | mask | nw | unch | as SA86 |
| SA89 | 288h | LASTEXCPFROM | `last_excp_from` | LBR | 0 | mask | nw | unch | as SA86 |
| SA90 | 290h | LASTEXCPTO | `last_excp_to` | LBR | 0 | mask | nw | unch | as SA86 |
| SA91 | 298h | DBGEXTNCTL | `dbgextnctl` | — | 0 | mask | nw | unch | as SA86 |
| SA92 | 2A0h–2DFh | reserved | `reserved_0x2a0` | — | 0 | mask | nw | unch | — |
| SA93 | 2E0h | SPEC_CTRL | `spec_ctrl` | — | VMCB01's live value (DEC-28: SpecCtrl not advertised; L1 switches SPEC_CTRL itself and the register passes through VMRUN like the VMLOAD set) | none (L1's value was accepted by hardware as L1's) | not written (VMCB12's field has no meaning for L1 without SpecCtrl) | ← 02.SPEC_CTRL (L2's value persists into L1, as the live register would) | L2's SPEC_CTRL accesses are not intercepted; the fold of the rejected option (b) is only revisited by task 6.6b |
| SA94 | 2E8h–66Fh | reserved | `reserved_0x2e8` | — | 0 | mask | nw | unch | — |
| SA95 | 670h–76Fh | LBR_STACK_FROM/TO | `lbr_stack` | — | 0 | mask | nw | unch | as SA86 |
| SA96 | 770h | LBR_SELECT | `lbr_select` | — | 0 | mask | nw | unch | as SA86 |
| SA97 | 778h | IBS_FETCH_CTL | `ibs_fetch_ctl` | — | 0 (IBS virtualization off, CA121) | mask | nw | unch | IBS MSRs are shared live state |
| SA98 | 780h | IBS_FETCH_LINADDR | `ibs_fetch_linear_address` | — | 0 | mask | nw | unch | as SA97 |
| SA99 | 788h | IBS_OP_CTL | `ibs_op_ctl` | — | 0 | mask | nw | unch | as SA97 |
| SA100 | 790h | IBS_OP_RIP | `ibs_op_rip` | — | 0 | mask | nw | unch | as SA97 |
| SA101 | 798h | IBS_OP_DATA | `ibs_op_data` | — | 0 | mask | nw | unch | as SA97 |
| SA102 | 7A0h | IBS_OP_DATA2 | `ibs_op_data2` | — | 0 | mask | nw | unch | as SA97 |
| SA103 | 7A8h | IBS_OP_DATA3 | `ibs_op_data3` | — | 0 | mask | nw | unch | as SA97 |
| SA104 | 7B0h | IBS_DC_LINADDR | `ibs_dc_linear_address` | — | 0 | mask | nw | unch | as SA97 |
| SA105 | 7B8h | IBS_BRTGT_RIP | `ibs_branch_target_rip` | — | 0 | mask | nw | unch | as SA97 |
| SA106 | 7C0h | IBS_FETCH_EXTD_CTL | `ibs_fetch_extended_ctl` | — | 0 | mask | nw | unch | as SA97 |
| SA107 | 7C8h | IBS_FETCH_CTL2 | — (inside `reserved_0x7c8`) | — | 0 | mask | nw | unch | as SA97 |
| SA108 | 7D0h | IBS_OP_CTL2 | — (inside `reserved_0x7c8`) | — | 0 | mask | nw | unch | as SA97 |
| SA109 | 7D8h | IBS_BUFFER_BASE | — (inside `reserved_0x7c8`) | — | 0 | mask | nw | unch | as SA97 |
| SA110 | 7E0h | IBS_BUFFER_SIZE (dword) | — (inside `reserved_0x7c8`) | — | 0 | mask | nw | unch | as SA97 |
| SA111 | 7E4h | IBS_BUFFER_TAIL (dword) | — (inside `reserved_0x7c8`) | — | 0 | mask | nw | unch | as SA97 |
| SA112 | 7E8h–8BFh | reserved | — (inside `reserved_0x7c8`) | — | 0 | mask | nw | unch | — |
| SA113 | 8C0h | FRED_RSP1 | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| SA114 | 8C8h | FRED_RSP2 | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| SA115 | 8D0h | FRED_RSP3 | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| SA116 | 8D8h | FRED_STKLVLS | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| SA117 | 8E0h | FRED_SSP1 | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| SA118 | 8E8h | FRED_SSP2 | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| SA119 | 8F0h | FRED_SSP3 | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| SA120 | 8F8h | FRED_CONFIG | — | — | 0 | mask (A-15) | nw | unch | Issue 6 |
| SA121 | 900h–BFFh | reserved | — (inside `reserved_0x7c8`) | — | 0 | mask | nw | unch | — |

---

## Section A — L1-virtual MSRs: what L2 sees when L1 does not intercept them

**Principle.** On hardware where L1 is the host, an L2 `RDMSR`/`WRMSR` that
L1's MSRPM does not intercept reaches the processor's register. Two kinds
exist: registers VMRUN/`#VMEXIT` switch per guest (EFER; PAT under nested
paging; SPEC_CTRL with SpecCtrl; the TSC through TSC_OFFSET) — L2 sees its own
copy; and every other register, which is one physical register shared by L1
and its guests — L2 sees and changes *L1's* value. L0 virtualizes the
registers below for L1 (MSRPM01), VMCB02's composed map keeps them intercepted
(DEC-10, SEC-3), and the 7Ch evaluator (`exit-routing.md`) sends an access here
when L1 would not have seen it (VMCB12.MSR_PROT = 0, or L1's MSRPM bit clear).
L0 must then produce exactly what L2 would see on that hardware.

**Mechanics (every row).** MSR number = L2's ECX (vCPU register block); data =
EDX:EAX (register block RDX, 02.RAX); results go to 02.RAX and the block's RDX
(I-5). A fault is `raise_in_l2(#GP(0))` (reflected as 4Dh when 12 intercepts
`#GP`, `architecture.md` §7.5). Success steps L2 with 02.nRIP through
`Completion` (`exits/src/instruction.rs:12-31`), whose owed `#DB` goes through
`raise_in_l2`. "L1's …" state lives in `Nested.svm` (`VirtualSvm`),
`Exits.virtualization`/`Exits.mtrrs` (`exits/src/lib.rs:103-111`), L1's
`vlapic` controller and VMCB01 — never in a slot unless a slot field is named.

| # | MSR | Why L0 intercepts it for L1 | Kind | L2 RDMSR, L1 not intercepting | L2 WRMSR, L1 not intercepting | Phase |
|---|---|---|---|---|---|---|
| MS1 | EFER C000_0080 | `INTERCEPTED_MSRS` (`vcpu.rs:87-96`); SVME virtual (`msr.rs:188`, `:429-446`; §3.2) | per guest | 02.EFER with SVME ← `slot.l2_svme` | the checks `write_efer` applies to L1 (reserved bits by L1's view incl. EnhancedTlbi per `Advertised` → `#GP`; LME change while 02.CR0.PG = 1 → `#GP`; LMA kept; the phase-1 fixes of `current-state.md` S3) applied to 02.EFER; 02.SVME stays 1 (C1), the written SVME goes to `slot.l2_svme` (clearing it in guest mode is undefined [APM2 §3.1.7 p.58]; recorded so L2's own SVM instructions `#UD`, DEC-15); soil CRx on VMCB02 | 2 |
| MS2 | VM_CR C001_0114 | `INTERCEPTED_MSRS`; virtual (§3.2) | shared | L1's `svm.vm_cr` (LOCK = 0, SVMDIS = 0) | L1's write rules on L1's `svm.vm_cr`: reserved bits → `#GP`; SVMDIS = 1 → `#GP` (L1's `efer_svme` is 1 while L2 exists, gotcha 42); DPD/R_INIT/DIS_A20M stored — R_INIT then governs INIT for L1 (`exit-routing.md` 63h) | 1 |
| MS3 | VM_HSAVE_PA C001_0117 | phase-0 task 0.1 (`current-state.md` security finding S1) | shared | L1's `svm.vm_hsave_pa` | bits 11:0 ≠ 0 or ≥ 2^PA(L1) → `#GP`; else L1's `svm.vm_hsave_pa` ← value (L1's register, consulted by L1's next VMRUN, NE-4); never written to hardware (DEC-03) | 1 |
| MS4 | SVM_KEY C001_0118 | `INTERCEPTED_MSRS` | shared | 0 (write-only register) | ignored (SVM-Lock not advertised) | 1 |
| MS5 | TSC_RATIO C000_0104 | `INTERCEPTED_MSRS` | not advertised | `#GP` | `#GP` (as for L1, `msr.rs:292`) | 2 |
| MS6 | IA32_PAT 0277 | `INTERCEPTED_MSRS`; guest PAT is `g_pat` (`msr.rs:193`, `:467-478`) | 12.NP = 1: per guest (gPAT); 12.NP = 0: shared with L1 (E8) | 02.G_PAT in both cases (NP = 1: L2's gPAT; NP = 0: L1's PAT as loaded from 01, plus L2's earlier writes) | invalid encoding (`invalid::pat`, `vcpu/src/invalid.rs:580`) → `#GP`; else 02.G_PAT ← value, soil NP on VMCB02. NP = 1: written back to VMCB12 at the reflect, L1's PAT (01.G_PAT, a `RootKey` input) untouched; NP = 0: copied to 01.G_PAT at the reflect (SA85) | 2 |
| MS7 | IA32_TSC 0010 | `INTERCEPTED_MSRS` (timestamp domain) | per guest via TSC_OFFSET | host TSC + 02.TSC_OFFSET (= L1's TSC + 12.TSC_OFFSET): `Vcpu::guest_timestamp` on the selected block (`vcpu.rs:490`) | the write sets the processor's TSC, which in L1's world is L1's: apply L1's `write_timestamp(Counter)` (`exits/src/msr.rs`) to L1's domain with value − 12.TSC_OFFSET (moves 01.TSC_OFFSET and L1's TSC_ADJUST and rebases L1's deadline), then 02.TSC_OFFSET ← 01 + 12 (DEC-19) | 5 |
| MS8 | IA32_TSC_ADJUST 003B | `INTERCEPTED_MSRS` | shared | L1's TSC_ADJUST (`Vcpu::tsc_adjust`, `vcpu.rs:554`); `#GP` without the feature | L1's `write_timestamp(Adjust)` (moves 01.TSC_OFFSET), then 02.TSC_OFFSET ← 01 + 12 | 5 |
| MS9 | SPEC_CTRL 0048 | not intercepted for L1 or L2 (DEC-28) | the live guest register (02 while L2 runs) | no exit | no exit | 2 |
| MS10 | x2APIC 0800–0BFF | `vlapic::intercepted()` (`vlapic/src/face/msr.rs:130-132`; `hv-core/src/main.rs:645`) | shared: L1's local APIC | `vlapic::read_msr` on L1's controller exactly as for L1 (`exits/src/msr.rs` `controller`), converting time with **01.TSC_OFFSET** — not `Vcpu::tsc_offset`, which reads the selected block (`vcpu.rs:496`) | `vlapic::write_msr` on L1's controller with 01.TSC_OFFSET: a TPR (808h) write changes L1's task priority (only CR8 is virtualized by V_INTR_MASKING [APM2 §15.21.2 p.554]); ICR sends L1-level IPIs from this vCPU; EOI retires L1's in-service vector (which an L1-level interrupt injected into L2, §7.3, relies on) | 2 |
| MS11 | IA32_APIC_BASE 001B | `vlapic::intercepted()` | shared (L1's APIC) | L1's APIC base | L1's controller rules (a mode change applies to L1's APIC) | 2 |
| MS12 | IA32_TSC_DEADLINE 06E0 | `vlapic::intercepted()` | shared (L1's APIC timer) | L1's armed deadline, in L1's TSC domain | armed against L1's TSC (01.TSC_OFFSET): the deadline compares with the processor's TSC, which in L1's world is L1's, not L2's offset view | 2 |
| MS13 | MTRRcap 00FE | `exits::mtrr::intercepted()` (`exits/src/mtrr.rs:138-144`; `main.rs:651`) | shared (L1's virtual MTRRs) | L1's value (`ranges`) | `#GP` (read-only), as for L1 | 2 |
| MS14 | MTRRdefType 02FF | as MS13 | shared | L1's `Mtrrs` | L1's `Mtrrs` with L1's rules | 2 |
| MS15 | MTRRphysBase/Mask 0200–020F | as MS13 | shared | as MS14 | as MS14 | 2 |
| MS16 | MTRR fixed 0250, 0258, 0259, 0268–026F | as MS13 | shared | as MS14 | as MS14 | 2 |
| MS17 | SYSCFG C001_0010 | as MS13 (MTRR fields shadowed) | shared | as for L1 | as for L1 | 2 |
| MS18 | AVIC doorbell C001_011B | `INTERCEPTED_MSRS` (refused) | — | `#GP` (as L1, `msr.rs` `refuse`) | `#GP` | 2 |
| MS19 | MSRs outside the three MSRPM ranges | always intercepted under MSR_PROT [APM2 §15.11 p.539] | — | reaches here only with 12.MSR_PROT = 0 (else reflected, gotcha 23): the answer L1 gets today, `passthrough` (physical register; its `#GP` becomes `raise_in_l2(#GP)`) | same | 2 |
| MS20 | Any other MSR arriving here (a stale L1 bit in a cached composed MSRPM after L1 edited its map while L2 ran, A-23; or a future L0 extra) | — | per register | VMLOAD-set MSRs (FS/GS base C000_0100/0101, KernelGsBase C000_0102, STAR/LSTAR/CSTAR/SFMASK C000_0081–0084, SYSENTER_CS/ESP/EIP 0174–0176): 01's save-area field (the physical register holds the host snapshot while L0 runs, `hot-path.md` §2); anything else: `passthrough` | same targets | 2 |
| MS21 | Registers L0 does not intercept for L1 (IGNNE C001_0115, SMM_CTL C001_0116, DebugCtl, PMC/IBS MSRs, …) | — | shared | no exit unless 12 intercepts it (then reflected): hardware answers, as on bare metal | same | — |

---

## Section B — L0 bookkeeping and its lifetime

Per-CPU fields are those of `Nested`/`NestedHost` (`architecture.md` §2);
per-slot fields those of `Slot`. Rows BK30–BK36 and the Parked owner of BK22 are
not in §2 and are required by the tables above (Issue 10).

| # | Field | Scope | Set | Cleared / reset | Consumed by |
|---|---|---|---|---|---|
| BK1 | `level` (L1 / L2{slot}) | CPU | L2 at §5 step 8 | L1 at the reflect (§6.1 step 4) and at `Nested::reset` (L1 INIT/startup, `exits/src/lib.rs:214-239`); stays L1 through VMEXIT_INVALID | the `Exits::run` closure on every exit and entry (`hot-path.md` §3.1) |
| BK2 | `svm.efer_svme` | CPU | L1 EFER writes (§3.2) | 0 on INIT/startup; 1 → 0 drops every slot's VMCB12 identity and re-arms VMCB01's VMLOAD/VMSAVE/STGI/CLGI intercepts (§3.3) | NE-1; L1 SVM-instruction `#UD` |
| BK3 | `svm.vm_cr` | CPU | L1 writes; L2 unreflected writes (MS2) | INIT/startup (LOCK stays 0, SVMDIS cleared) | R_INIT (§7.6), EFER.SVME rule |
| BK4 | `svm.vm_hsave_pa` | CPU | L1 writes; L2 unreflected writes (MS3) | 0 on INIT/startup (§3.2) | NE-4 |
| BK5 | `svm.gif` (hosts without VGIF) | CPU | 1 at L1's emulated STGI | 0 at every emulated `#VMEXIT` and VMEXIT_INVALID; 1 on reset | `inject` GIF term (§7.2) |
| BK6 | `host.vmcb12` | CPU | §5 step 2, every VMRUN (before validation) | never cleared; meaningful while level = L2 and during the VMEXIT_INVALID completion | 01.RAX at the emulated exit (SA74) |
| BK7 | `host.next_rip` | CPU | §5 step 2 | as BK6 | 01.RIP (SA65) |
| BK8 | `host.l1_if` | CPU | §5 step 2 | as BK6 | `route.l1_intr` (§7.3) |
| BK9 | `host.l1_tf` | CPU | §5 step 2 | as BK6 | A19 `#DB` after the emulated exit (§6.1 step 3) |
| BK10 | `lru` | CPU | slot hit or victim choice (§5 step 4) | — | slot selection |
| BK11 | `view`, `tables`, `census` | CPU | bring-up (`Nested::new`) | — | `Advertised` limits (validation), composer, counters |
| BK12 | `route.reflect[3]`, `route.decide[3]` | slot | nested entry when the I group is dirty or V_INTR_MASKING / VGIF / VMSAVE-virt inputs changed (`exit-routing.md` §A) | with the slot | the router on every L2 exit |
| BK13 | `route.l1_intr` | slot | every nested entry (12.INTR, 12.V_INTR_MASKING, `host.l1_if`) | — | L2 entry path §5.1 step 4 |
| BK14 | `route.high` | slot | — (carries no information; `exit-routing.md` Issue 1) | — | — |
| BK15 | `block` (VMCB02) | slot | `Nested::new` → `create_auxiliary` | freed with the vCPU (`release`) | hardware |
| BK16 | `vmcb12` {gpa, host, l0_epoch} | slot | slot miss; re-resolved when the composer/L0 epoch moved (§5 step 3) | LRU eviction, BK2 clearing, `Nested::reset` | writeback pointer; SEC-1 |
| BK17 | `merged` (MergedGroups) | slot | per group after its merge | "nothing cached" on miss/eviction; all dirty after VMEXIT_INVALID (§6.4); NP and IOPM groups dirty on epoch change | G-1 |
| BK18 | `msrpm` {phys, source_gpa, source_generation} | slot | recomposed on base / generation / MSR_PROT change (CA71) | frames live as long as the slot | CA71 |
| BK19 | `iopm` (Direct / Copied) | slot | IOPM base change or epoch change (CA70) | unused while 12.IOIO_PROT = 0 | CA70 |
| BK20 | `npt` (RootRef) | slot | NP group dirty, slot new, or composer epoch moved (CA118) | released on eviction, 12.NP = 0, `Nested::reset` | CA118 |
| BK21 | `l2_pending` | slot | an L0-handled L2 exit with a valid 02.EXITINTINFO (§6.2 step 3, §6.3), with the next RIP for software events | consumed into 02.EVENTINJ at the next L2 entry (§5.1 step 5); cleared at the reflect (reported in EXITINTINFO, CA102), at every nested entry (a new VMRUN starts from 12.EVENTINJ), at reset | CA102, CA117, CA126 |
| BK22 | `v_irq`: L1 / L0Window{l1_request} / Parked{l1_request, v_nmi} | slot | L1 at nested entry; L0Window when the Dynamic gate needs a window (§7.3); Parked while `l2_gif` = 0 without `vgif_l2` | back to L1 at the VINTR exit or at L2's emulated STGI; at the reflect the parked request is written to VMCB12 (F3) and the owner reset | CA79, CA82, `exit-routing.md` 64h |
| BK23 | `l2_gif` | slot | 1 at every nested entry when `vgif_l2` is off (§5 step 7); L2's emulated STGI/CLGI (DEC-15) | — | CA79, CA82; L1-level injection gating (§4.2) |
| BK24 | `flags.np` | slot | nested entry (CA103) | — | CA118, SA85, `exit-routing.md` 400h |
| BK25 | `flags.v_intr_masking` | slot | nested entry (CA88) | — | CA1/CA2, `route.l1_intr` |
| BK26 | `flags.vgif_l2` | slot | nested entry (CA89) | — | CA42/CA43, CA80 |
| BK27 | `flags.vnmi_l2` | slot | nested entry (CA90) | — | CA82/CA83, `exit-routing.md` 61h/74h |
| BK28 | `flags.decode_assists` | slot | nested entry (`Advertised`) | — | emulation of unreflected CR8/VMLOAD etc. (decoder fallback when absent) |
| BK29 | `flags.l2_nmi_window` | slot | L0 injects an L1-level NMI into L2 without `vnmi_l2` (§7.4) | when an IRET is proven retired (BK31), at eviction, at reset | CA26, `exit-routing.md` 74h |
| BK30 | `flags.vmsave_virt_l2` (+ `vmsave_virt_requested` = 12's bit after masking) | slot | nested entry (CA120) | — | CA40/CA41, `exit-routing.md` 82h/83h |
| BK31 | `l2_iret_awaiting` (RIP) | slot | the 74h exit while `l2_nmi_window` | the next L2 exit whose 02.RIP differs (checked first thing in `Nested::exit`, mirroring `Pending::complete_iret`, `inject/src/lib.rs:216-221`) | BK29 |
| BK32 | `l2_svme` | slot | nested entry ← 12.EFER.SVME (= 1) | L2's unreflected EFER writes (MS1) | SA44 writeback; L2 SVM instructions (`exit-routing.md` 7Ah, 82h–85h) |
| BK33 | `last_asid` | slot | after the flush-point test of each nested entry | slot miss (then any ASID is a flush point) | CA73 (`nested-npt.md` §6.5) |
| BK34 | `pending_tlb` | slot | unreflected L2 INVLPGA (03h, or 01h without FlushByAsid) | when published at the next L2 entry | CA74 |
| BK35 | (removed with DEC-28 option (c)) | — | — | — | — |
| BK36 | `eventinj_undelivered` | slot | when 12.EVENTINJ.V = 1 is merged | the first hardware entry of VMCB02 | A-19 EXITINTINFO (CA102), EVENTINJ.V rule (CA117) |
| BK37 | `Vcpu` selected block (`BlockId`) | vCPU | `select(slot.block)` at §5 step 8 | `select(Primary)` at the reflect | `control()`/`save()` semantics (`modules.md` §2.1) |
| BK38 | VMCB02 `Entry` (clean, TLB command) | slot block | soiled per G-2; TLB per CA74 | reset after each publication | CA74, CA124 |

---

## Section C — Checklist: every nested-entry rule and the rows it touches

`architecture.md` §11. "01." rows refer to VMCB01's fields of the same offset.

| Rule | Check | Rows |
|---|---|---|
| NE-1 | L1 virtual EFER.SVME = 1 (`#UD`) | BK2 (no VMCB12 row) |
| NE-2 | L1 CR0.PE = 1, not v86 (`#UD`) | 01.SA61 (CR0), 01.SA64 (RFLAGS.VM) |
| NE-3 | rAX aligned, < 2^PA (`#GP(0)`) | 01.SA74 (RAX), 01.SA6 (CS.L/D for the address size), BK6 |
| NE-4 | virtual VM_HSAVE_PA ≠ 0 (`#GP(0)`) | BK4 |
| NE-5 | VMCB12 page is ordinary L1 RAM (INV) | BK16 |
| NE-6 | 12.EFER.SVME = 1 | SA44 |
| NE-7 | CR0 CD/NW, CR0[63:32] | SA61 |
| NE-8 | CR3 MBZ | SA60 |
| NE-9 | CR4 MBZ incl. unadvertised features | SA59 |
| NE-10 | DR6/DR7 [63:32] | SA62, SA63 |
| NE-11 | EFER MBZ incl. unadvertised features | SA44 |
| NE-12 | LME ∧ PG ⇒ PAE ∧ PE; ¬(CS.L ∧ CS.D) | SA44, SA59, SA61, SA6 |
| NE-13 | VMRUN intercept set | CA38 |
| NE-14 | MSRPM/IOPM last byte < 2^PA | CA70, CA71 |
| NE-15 | ASID ≠ 0, ASID < N | CA73 |
| NE-16 | EVENTINJ legality | CA117 (+ SA44, SA6, SA61 for "possible in L2's mode"; CA126 for the nRIP it consumes) |
| NE-17 | CET ⇒ WP; S_CET/SSP/ISST rules | SA59, SA61, SA71, SA72, SA73 |
| NE-18 | NP ⇒ L1 CR0.PG; N_CR3 MBZ; G_PAT encodings | CA103, CA118, SA85 (+ 01.SA61) |
| NE-19 | PAE L2 without NP: PDPEs | SA60 (+ CA103, SA59, SA61, SA44) |
| NE-20 | vNMI ⇒ NMI intercept | CA90, CA7 |
| NE-21 | VGIF, VMSAVE-virt, INVLPGB enable, pause filter: masked unless advertised | CA80, CA89, CA120, CA110, CA63, CA68, CA69 |
| NE-22 | AVIC/x2AVIC, SEV/SEV-ES (INV)/SNP, GMET, SSS, ROGPT, PML, LBR/IBS/PMC, bus lock, VMSA, GHCB, ALLOW_LARGER_RAP: masked | CA53, CA54, CA56, CA57, CA64, CA75, CA92, CA93, CA104–CA109, CA112, CA114, CA116, CA119, CA121, CA122, CA129, CA133, CA135, CA136, CA140, CA142, CA143, CA145, CA148, CA149, CA151, CA152, CA154–CA156, CA158, CA159 |
| NE-23 | segments normalized, CPL forcing | SA1–SA16, SA42 |
| NE-24 | paged real mode accepted | SA61 |
| NE-25 | CR4.FRED = 1 → VMEXIT_INVALID (DEC-29) | SA59 |
| NE-26 | VMRUN before the portal has handed over → VMEXIT_INVALID, before VMCB12 is read (DEC-31) | BK (firmware stage, read from `Exits`); no VMCB field |
| SEC-1 | L1 addresses only through L0's view | BK16, CA70, CA71, CA118; VMLOAD/VMSAVE operands (`exit-routing.md` 82h/83h, §D) |
| SEC-2 | VMCB02 intercepts ⊇ `L0_REQUIRED_02` | CA6, CA7, CA24, CA30, CA32, CA34, CA37, CA38, CA39, CA40–CA44 (`exit-routing.md` §B) |
| SEC-3 | MSRPM02 ⊇ `L0_MSRS` (canonical, not VMCB01's live map — DEC-10, R5-01) | CA71 |
| SEC-4 | N_CR3 ∈ {partition root, composed roots}; NP_ENABLE = 1 | CA103, CA118 |
| SEC-5 | ASID ∈ [BASE, BASE + N) | CA73 |
| SEC-6 | unadvertised enables, AVIC, VMSA, GHCB = 0 | every "mask" row with VMCB02 = 0: CA53–CA58, CA64–CA67, CA75, CA81, CA84, CA87, CA91–CA93, CA95, CA97, CA98, CA104–CA109, CA111–CA116, CA119, CA121–CA123, CA125, CA129–CA160 |
| SEC-7 | V_INTR_MASKING = 1 | CA88 |
| SEC-8 | TSC_OFFSET = 01 + 12 | CA72 |
| SEC-9 | composed entries obey I-3 | CA118 (`nested-npt.md` §4) |
| SEC-10 | debug `invalid::check(VMCB02)` after every merge | G-8 (all rows) |

Masks this table applies that no NE-/SEC- id names: exception-intercept bits 2
and 9 (CA5), IDLE_HLT (CA65), 060h bit 10 and every other reserved/SBZ range
(A-02), SPEC_CTRL bits outside L1's view (SA93); and the L0-computed CLEAR_RAP
(CA76).

---

## Issues found in the design documents

| # | Document / section | Issue | How the tables above resolve it |
|---|---|---|---|
| 1 | `architecture.md` §1 I-2; §5 step 7 ("minus nothing") vs §7.6 | I-2 states VMCB02's intercepts ⊇ VMCB12's ∪ `L0_REQUIRED_02`, but §7.6 requires VMCB02 *not* to intercept SMI, and several VMCB12 bits must never reach hardware: exception bits 2 and 9 (undefined effect), the SEV-ES write traps, reserved bits, unadvertised vector-5 bits (IDLE_HLT, BUSLOCK, TLBSYNC without TlbiCtl). INIT has the same status as SMI: VMCB01 intercepts no physical INIT and L1-level INIT is decided at the L2 entry (§7.6). | VMCB02 = (12 ∩ `ACCEPTED`) ∖ `STRIP_02` ∪ `L0_REQUIRED_02` ∪ dynamic bits (CA5, CA8, CA9, CA53–CA66; `exit-routing.md` §A). I-2 should be stated over `wants` = 12 ∩ `ACCEPTED` minus {SMI, INIT}. |
| 2 | `architecture.md` §1 I-4 vs DEC-04, DEC-15, DEC-19 | I-4 says VMCB01 is not modified while level = L2 except by the nested exit path. The design itself modifies it: the switch VMSAVEs the VMLOAD set into VMCB01 on every L2 exit (DEC-04), L2's emulated VMLOAD writes VMCB01's VMLOAD set (DEC-15), and L2's unreflected TSC/TSC_ADJUST writes change VMCB01.TSC_OFFSET (DEC-19 semantics, MS7/MS8). | G-9 lists the exceptions; I-4 should name them. |
| 3 | `architecture.md` §5 step 7 ("VMSAVE-virt = VMCB12's if advertised"), §4.2, DEC-15 | VMSAVE/VMLOAD virtualization performs its checks at execution time (NP enabled, hypervisor in 64-bit mode, SEV off) and reports a failure as `#VMEXIT(VMLOAD/VMSAVE)` [APM2 §15.33.1 p.610]. From L1's point of view these refer to VMCB12.NP and L1's mode. VMCB02 always has NP = 1 and L0 is always 64-bit, so copying the enable would let hardware perform a virtualized VMLOAD/VMSAVE through the partition root for an L1 that must get the check-failure exit (12.NP = 0 or L1 not in 64-bit mode). | CA120 enables it only when the L1-view checks pass; otherwise the intercepts stay and 82h/83h are synthesized (`exit-routing.md` 82h). |
| 4 | `architecture.md` §6.1 step 2, §6.4; `hot-path.md` §7 | The VMCB01 fix-up leaves RFLAGS and the interrupt shadow untouched. The emulated VMRUN retires at the emulated `#VMEXIT`: RF must be cleared ("completion of VMRUN clears host RF", A19) and an interrupt shadow VMCB01 captured at the VMRUN exit (e.g. `sti; vmrun`) must not survive into L1's post-VMRUN instruction. | SA64 (RF ← 0), CA96 (shadow ← 0), G-3. |
| 5 | DEC-14 (SpecCtrl "field carried; see state-mapping.md"), §5 step 7 ("SPEC_CTRL … as mapped") | No mapping is given, and a plain copy is wrong: with SpecCtrl the processor applies the OR of the host and guest registers [APM2 §15.37.1 p.646], but under nesting the "host" register hardware ORs is L0's, so L1's own SPEC_CTRL (e.g. STIBP/SSBD) would silently stop applying while L2 runs; putting the OR into VMCB02 without interception would let L2 read L1's bits back as its own. | The fold (SA93, MS9, BK35, CA71): OR in VMCB02, L2's accesses intercepted only while L1's value is non-zero. Cheaper alternative for the architect: do not advertise SpecCtrl (L1 then switches SPEC_CTRL itself; VMCB02 takes VMCB01's live value and returns it at the exit). |
| 6 | `architecture.md` §5 step 7 / DEC-14 (silent); anchor A-15 | FRED save fields (8C0h–8FFh) and EXITINTDATA/EVENTINJDATA (170h/178h) are not addressed. Not carrying them is correct only if FRED is absent from L1's CPUID view — the same unstated precondition VMCB01 has today. | Mask/not carried (SA113–SA120, CA155, CA156); needs a decision: hide FRED from L1, or map these fields. |
| 7 | NE-22 (masks ALLOW_LARGER_RAP only); design silent on CLEAR_RAP | With ERAPS, host-mode and guest-mode return-address predictions are kept apart [APM2 §3.2.9 p.71]. Under nesting L1 and L2 both run in guest mode, so without a RAP clear at each level change L2 can consume L1's predictions and vice versa — isolation L1 has on bare metal. | CA76: CLEAR_RAP on the first entry of each level after a level change (when the host has ERAPS), plus VMCB12's own request. Cost: one predictor clear per transition; the architect may accept the weaker isolation instead. |
| 8 | `hot-path.md` §7 (G_PAT row), §3.3 (qword copies at 068h and 4C8h) | G_PAT is written back to VMCB12 regardless of NP, but with VMCB12.NP = 0 L1 has no gPAT and its VMCB12.G_PAT is not a register the processor would write. The qword copies at 068h and 4C8h also carry bits that are not architectural outputs (068h bit 1, reserved bytes). | SA85 (write back only when 12.NP = 1); CA96–CA98, SA41–SA43 (only bit 0 / the CPL byte are meaningful; the rest written as 0). |
| 9 | `architecture.md` §4.2 (`slot.l2_gif` "gates L1's V_IRQ/V_NMI requests for L2"), §5 step 7 | No mechanism is given. With VMCB02.VGIF_EN = 0 the hardware delivers VMCB02.V_IRQ/V_NMI whatever `l2_gif` says. | `VIrqOwner::Parked` withholds L1's V_IRQ/V_NMI while `l2_gif` = 0 (CA79, CA82, BK22); L1-level injections are deferred by the gate (`exit-routing.md` 84h/85h). |
| 10 | `architecture.md` §2 (`Slot`, `SlotFlags`) | Fields the mapping needs are missing: `l2_svme`, `last_asid` (used by `nested-npt.md` §6.5), `pending_tlb`, `l1_spec_ctrl`/`l2_spec_ctrl`, `l2_iret_awaiting`, `eventinj_undelivered`, the Parked owner, `flags.vmsave_virt_l2`. | Section B: BK22 (Parked), BK30–BK36. |
| 11 | `architecture.md` §5 step 5 (always-read set), DEC-09 | Fields covered by no clean bit (03Ch, 058h bits 40/41, 090h, 0B8h, 2E0h; the 060h bits outside Fig. 15-4's list) have no VMCB12 bit that could vouch that they are unchanged, so skipping them under another group's bit would run a stale value. | G-1: read on every nested entry (a few quadwords). |
| 12 | `modules.md` §2.1 (`control()`/`save()` return the selected block) and phase-0 task 0.6 (two audit categories) | A third category exists: state that belongs to L1's world or is shared by both levels whatever block is selected — the VMLOAD set (L2 instruction emulation must take FS/GS base from VMCB01), L1's TSC domain (vlapic time conversions for L2's x2APIC/TSC_DEADLINE accesses need VMCB01.TSC_OFFSET, but `Vcpu::tsc_offset` reads the selected block, `vcpu.rs:496`), and VMCB01.G_PAT for the `RootKey`. | SA17–SA24, SA75–SA82, MS10, MS12, CA118; the audit needs the extra category. |
| 13 | DEC-10 ("VMCB02's map must be MSRPM12 ∪ MSRPM01") | When VMCB12.MSR_PROT = 0 the processor does not consult L1's map at all; OR-ing it in anyway creates exits for whatever bits L1's page happens to hold (functionally absorbed by the 7Ch evaluator, but a cost L1 did not ask for). | CA71: MSRPM12 contributes only while 12.MSR_PROT = 1; a change of MSR_PROT recomposes. |
| 14 | DEC-27 (A-04 row), A-19 row | EVENTINJ.V is specified only for "the event was delivered"; the A-19 case, where the event is reported in EXITINTINFO without having been delivered, is not covered. Leaving V = 1 would inject it twice if L1 re-injects from EXITINTINFO without rewriting EVENTINJ. | CA117: V ← 0 whenever the event left VMCB12's control (delivered or reported), subject to probe P-3. |
| 15 | `architecture.md` §7.8 | "Unreflected accesses are emulated against L1's controller TPR" covers only half of the V_INTR_MASKING = 0 semantics: a CR8 write then updates both the APIC TPR *and* V_TPR [APM2 §15.21.2 p.554], and V_TPR is what the emulated exit writes back to VMCB12. | CA2, CA78: 02.V_TPR ← the written value, alongside L1's TPR. |
| 16 | DEC-14 table, NE-21/NE-22 | IdleHltIntercept (vector-5 bit 6) appears in neither the advertised list nor a masking rule; exception-intercept bits 2 and 9 and the SEV-ES write-trap bits have no NE rule either. | CA65, CA5, CA53–CA57 mask them; `exit-routing.md` Issue 6 explains why IDLE_HLT could never be produced by VMCB02 anyway. |

### Resolution in the core documents (2026-09-29)

| # | Resolved in |
|---|---|
| 1 | `architecture.md` I-2, §5 step 7, SEC-2 (`ACCEPTED ∖ STRIP_02`) |
| 2 | `architecture.md` I-4 (VMLOAD set and L1-level emulation named as the two exceptions) |
| 3 | `architecture.md` §4.2, §5 step 7; DEC-15 (conditions from L1's view, reflect on failure) |
| 4 | `architecture.md` §6.1 step 2; `hot-path.md` §3.3, §7 (RF ← 0, shadow cleared) |
| 5 | DEC-28 (SpecCtrl not advertised; pass-through via VMCB01; the fold is phase-6 option 6.6b) — rows SA93, MS9, BK35 and CA71 rewritten to option (c) on 2026-09-30 |
| 6 | DEC-29 (CR4.FRED = 1 → VMEXIT_INVALID; fields masked) |
| 7 | DEC-30 (CLEAR_RAP on the first entry of each level after a level change) — as CA76 |
| 8 | `hot-path.md` §3.3, §7; `architecture.md` §6.1 step 1 (G_PAT only with NP = 1; CPL as a byte; defined bits only) |
| 9 | `architecture.md` §4.2; DEC-15 (internal VGIF where present, else Parked) |
| 10 | `architecture.md` §2 (fields added; section B of this file declared authoritative) |
| 11 | `architecture.md` §5 step 5; DEC-09 (every field no clean bit covers is always read) |
| 12 | `architecture.md` §2 (`vmload_set()`, L1 TSC domain accessors); `modules.md` §2.1; phase-0 task 0.6 (three audit categories) |
| 13 | DEC-10; `architecture.md` §5 step 7 (`MSR_PROT ? MSRPM12 : 0`) |
| 14 | `architecture.md` §5 step 6; DEC-27 A-19 row |
| 15 | `architecture.md` §7.8 (CR8 write also sets VMCB02.V_TPR) |
| 16 | DEC-14 (IdleHltIntercept not advertised, masked); exception bits 2 and 9 as in this file's rows |
