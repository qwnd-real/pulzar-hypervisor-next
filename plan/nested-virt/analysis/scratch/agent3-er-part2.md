---

## §A — The routing masks

Derived from the Mask column above. Word `w` covers exit codes `64·w …
64·w + 63`; bit `b` = code − 64·w. These are the constants of DEC-05 /
`hot-path.md` §3 (`nested::route`, phase-0 task 0.9).

```rust
//                         word 0 (00h–3Fh)       word 1 (40h–7Fh)       word 2 (80h–BFh)
const L0_OWNED:       [u64; 3] = [0x0000_0000_0000_0000, 0x0000_000F_0000_0000, 0x0000_0000_0000_0000];
const CONDITIONAL:    [u64; 3] = [0x0000_0000_0000_0000, 0x1510_0010_0000_0000, 0x0000_0000_0000_007E];
// VMCB12-dependent conditional bits: CR8 read (08h) and write (18h), set in `decide`
// (and in VMCB02's intercepts) iff VMCB12.V_INTR_MASKING = 0.
const CR8_ACCESS:     [u64; 3] = [0x0000_0000_0100_0100, 0x0000_0000_0000_0000, 0x0000_0000_0000_0000];
// Bits of VMCB12's six intercept words L0 honours at all; everything else is masked.
const ACCEPTED:       [u64; 3] = [0xFFFF_FFFF_FFFF_FFFF, 0xFFFF_FFFF_FFFF_FDFB, 0x0000_000F_0000_7FFF];
const TLBSYNC_BIT:    [u64; 3] = [0, 0, 0x0000_0010_0000_0000];   // added to ACCEPTED iff TlbiCtl is advertised
// Accepted VMCB12 bits that are *not* copied into VMCB02 (SMI, INIT: parity with VMCB01, §7.6).
const STRIP_02:       [u64; 3] = [0x0000_0000_0000_0000, 0x0000_000C_0000_0000, 0x0000_0000_0000_0000];
// §B.
const L0_REQUIRED_02: [u64; 3] = [0x0000_0000_0000_0000, 0x9504_0003_0000_0000, 0x0000_0000_0000_007F];
const VMSAVE_VIRT_OFF:[u64; 3] = [0, 0, 0x0000_0000_0000_000C];   // removed from L0_REQUIRED_02 iff flags.vmsave_virt_l2
const VGIF_OFF:       [u64; 3] = [0, 0, 0x0000_0000_0000_0030];   // removed iff flags.vgif_l2
// Dynamic L0 bits of VMCB02 (maintained during the L2 run, never in `route`).
const DYN_VINTR:      [u64; 3] = [0, 0x0000_0010_0000_0000, 0];   // while slot.v_irq = L0Window
const DYN_IRET:       [u64; 3] = [0, 0x0010_0000_0000_0000, 0];   // while l2_nmi_window ∧ no IRET awaiting
```

Derivation (row → bit):

| Constant | Bits |
|---|---|
| `L0_OWNED[1]` | 60h INTR b32, 61h NMI b33, 62h SMI b34, 63h INIT b35 |
| `CONDITIONAL[1]` | 64h VINTR b36, 74h IRET b52, 78h HLT b56, 7Ah INVLPGA b58, 7Ch MSR b60 |
| `CONDITIONAL[2]` | 81h VMMCALL b1, 82h VMLOAD b2, 83h VMSAVE b3, 84h STGI b4, 85h CLGI b5, 86h SKINIT b6 |
| `CR8_ACCESS[0]` | 08h b8, 18h b24 |
| `ACCEPTED` | word 0: all; word 1: all except 42h (b2) and 49h (b9); word 2: 80h–8Eh (b0–b14), A0h–A3h (b32–b35), + A4h (b36) with TlbiCtl — not 8Fh–9Fh (b15–b31), A5h–BFh (b37–b63) |
| `STRIP_02[1]` | 62h b34, 63h b35 |
| `L0_REQUIRED_02[1]` | 60h b32, 61h b33, 72h b50, 78h b56, 7Ah b58, 7Ch b60, 7Fh b63 |
| `L0_REQUIRED_02[2]` | 80h–86h b0–b6 |

Properties to assert at compile time (phase 0): `L0_OWNED ∩ CONDITIONAL = 0`;
`CONDITIONAL ⊆ ACCEPTED`; `L0_REQUIRED_02 ⊆ ACCEPTED`; `STRIP_02 ⊆ L0_OWNED`;
`L0_REQUIRED_02 ∖ (CONDITIONAL ∪ L0_OWNED)` = {72h, 7Fh, 80h} — the only codes
that reach `Handle` through the bitmap besides `L0_OWNED` (80h never does,
because NE-13 guarantees its reflect bit).

**Computed at nested entry** (whenever the I group is dirty or one of
V_INTR_MASKING, VGIF_EN, VMSAVE-virt changed — `state-mapping.md` G-1, B12):

```rust
let raw = [cr | dr << 32, exc | v3 << 32, v4 | v5 << 32];          // VMCB12 000h–017h, volatile reads
let acc = [ACCEPTED[0], ACCEPTED[1],
           ACCEPTED[2] | if adv.tlbi_ctl { TLBSYNC_BIT[2] } else { 0 }];
let dep = if flags.v_intr_masking { [0; 3] } else { CR8_ACCESS };
for w in 0..3 {
    let wants = raw[w] & acc[w];
    route.reflect[w] = wants & !L0_OWNED[w];
    route.decide[w]  = CONDITIONAL[w] | dep[w];
    let req = L0_REQUIRED_02[w]
        & !(if flags.vmsave_virt_l2 { VMSAVE_VIRT_OFF[w] } else { 0 })
        & !(if flags.vgif_l2 { VGIF_OFF[w] } else { 0 });
    vmcb02_word[w] = (wants & !STRIP_02[w]) | req | dep[w];        // + DYN_VINTR / DYN_IRET while armed
}
route.l1_intr = gate(v12.intercepts INTR, flags.v_intr_masking, host.l1_if);   // architecture.md §7.3
```

`DYN_VINTR`/`DYN_IRET` are added and removed on L2 entries and exits while
`route` stays constant, which is why 64h and 74h are in `CONDITIONAL`.

**Dispatch after the bitmap.**
- `Handle(code)` (decide = 0, reflect = 0): 60h, 61h (L0_OWNED actions), 72h,
  7Fh (the "else" actions above); any other code → stop with a diagnostic
  (DEC-17).
- `Decide(code)`: 08h and 18h (present in `decide` only while V_INTR_MASKING12
  = 0), 64h, 74h, 78h, 7Ah, 7Ch, 81h–86h, in the evaluator orders of the main
  table; codes ≥ C0h go to §C.
- Before routing, on every L2 exit: `partition.after_exit()` (`hot-path.md`
  §3.2), then the `l2_iret_awaiting` retirement check of 74h.

Note on DEC-05's `CONDITIONAL`: for 7Ah, 81h, 84h–86h (and 78h while
IdleHltIntercept is unadvertised) the decision is the bitmap bit itself and
only the unreflected branch differs; they could be `plain` with a `Handle`
fallback. The table keeps DEC-05's set — these exits are rare — and the
genuinely conditional ones are 08h/18h (dep), 64h, 74h, 78h (IDLE_HLT), 7Ch,
82h/83h (L1-view virtualization checks).

---

## §B — `L0_REQUIRED_02`, bit by bit

| Code | Bit | Why VMCB02 must intercept it |
|---|---|---|
| 60h INTR | w1.32 | Physical interrupts are L0's: timer, IPIs, devices, and the kick that makes L2 exit so L1-level events can be evaluated (§8.1, §8.2). With V_INTR_MASKING = 1 (I-8) L2's IF cannot hold them back. Parity with VMCB01 (`inject/src/lib.rs:674`). |
| 61h NMI | w1.33 | Physical NMIs are L0's (DEC-13); mandatory whenever V_NMI_ENABLE is set [APM2 §15.21.10 p.557]. Parity with VMCB01. |
| 72h CPUID | w1.50 | L2 must not see more of the host than L1 (§3.1): L1's view is synthesized (Fn8000_000A, hidden bits), an unintercepted CPUID would return raw host values. Parity with VMCB01 (`hv-core/src/main.rs:634`). |
| 78h HLT | w1.56 | An unintercepted HLT halts the physical CPU inside L2 until a physical interrupt; L1-level events (V_IRQ requests, the L1-level gate) would wait indefinitely — the reason VMCB01 intercepts HLT (`inject/src/lib.rs:650-670`, DEC-20). |
| 7Ah INVLPGA | w1.58 | Names hardware ASIDs, which are L0's (DEC-08); unintercepted guest-mode INVLPGA is undefined (A-14). Parity with VMCB01. |
| 7Ch MSR_PROT | w1.60 | Keeps MSRPM01 in force (SEC-3, DEC-10); without it L2 reaches the registers L0 virtualizes for L1: x2APIC, MTRRs, PAT, TSC, VM_CR, SVM_KEY, VM_HSAVE_PA, the AVIC doorbell. |
| 7Fh SHUTDOWN | w1.63 | An unintercepted L2 triple fault would shut the physical processor down (A-18); L0 must reflect it or turn it into an L1 shutdown (§7.7). |
| 80h VMRUN | w2.0 | Architecturally mandatory in every VMCB hardware runs (C13, A1). |
| 81h VMMCALL | w2.1 | Under DEC-21 alone not strictly needed: an unintercepted VMMCALL is a hardware `#UD` in L2, and VMCB02's exception bits (= VMCB12's) route it exactly as `raise_in_l2(#UD)` would. Needed for the OQ-4 interim (pulzar's selectors and portal notifications from L2, R-2). Kept per SEC-2 (Issue 5). |
| 82h VMLOAD, 83h VMSAVE | w2.2, w2.3 | Unintercepted, unvirtualized guest VMLOAD/VMSAVE is undefined and presumably uses rAX as a host-physical address (A-14): an isolation breach. Dropped only with `flags.vmsave_virt_l2`, when hardware translates rAX through VMCB02's N_CR3 (L2's memory only, DEC-15). |
| 84h STGI, 85h CLGI | w2.4, w2.5 | Unintercepted STGI/CLGI without VGIF would toggle the physical GIF (A-14) and hold off L0's own interrupts. Dropped only with `flags.vgif_l2`, when they act on 02.V_GIF. |
| 86h SKINIT | w2.6 | Platform reinitialization and TPM transactions can never be delegated to a guest (`hardware-anchor/13-misc-features.md` §9). |

Deliberately **not** in `L0_REQUIRED_02`: SMI and INIT (parity with VMCB01,
which intercepts neither; §7.6); IOIO (L0 intercepts no port, DEC-10); RDTSC and
RDTSCP (offset composition, DEC-19); INVD, WBINVD, MONITOR/MWAIT, XSETBV
(parity with VMCB01); every exception (§7.5); CR/DR accesses (CR8 is the
VMCB12-dependent addition); VINTR and IRET (dynamic L0 additions, §A); PAUSE
(L0 has no filter of its own); INVLPGB/TLBSYNC (hardware substitutes VMCB02's
ASID, DEC-08).

---

## §C — Codes ≥ C0h and the negative codes: the compare chain

```
.high:                                        // `cmp rax, 0xBF; ja .high` (hot-path.md §3.2)
    if code == 0x400                → npf::decide(slot)      // first: L2 warm-up and interposed-MMIO faults
    else if code == 0xFFFF_FFFF_FFFF_FFFF   // −1, hardware VMEXIT_INVALID on VMCB02
                                    → vmcb02_invalid(): log invalid::check(VMCB02, Limits::host()); stop  (DEC-17, B10)
    else                            → unexpected(code): log; stop  (DEC-17, architecture.md §10)
          // 401h, 402h (AVIC never enabled in VMCB02), 403h (L2 never SEV-ES), 404h, 406h (SNP #VC codes),
          // 407h (PML masked), F000_0000h, VMEXIT_VC, −2, −3, −4, and any value Appendix C does not define
```

Nothing ≥ C0h is ever reflected by the router: the only reflect from this
range is the NPF evaluator's synthesized 400h. `route.high` is not consulted
(Issue 1). Masked codes below C0h (42h, 49h, 8Fh–9Fh, A5h–BFh, A4h without
TlbiCtl) arrive — if hardware ever produced one — as `Handle(code)` and stop.

---

## §D — L1 exits (VMCB01) that nested adds or changes

With `config::NESTED` on. "svme" = L1's virtual EFER.SVME (`Nested.svm`,
`state-mapping.md` B2). Everything not listed keeps today's handling
(`exits/src/lib.rs:315-354`).

| Code | VMCB01 intercept | L0 action, in order | Ph |
|---|---|---|---|
| 72h CPUID | always (unchanged, `hv-core/src/main.rs:634`) | Fn8000_000A answered from `Advertised` (EAX host SvmRev, EBX = N, ECX = 0, EDX = host ∩ `ADVERTISABLE`); Fn8000_0001_ECX[SKINIT] ← 0; all else unchanged (§3.1) | 1 |
| 7Ah INVLPGA | always | svme = 0 → `#UD` (A2; hardware already raised `#UD` outside protected mode and `#GP` at CPL > 0). rAX at the effective address size (V-13). ECX = a: a = 0 → `invlpga rax, partition ASID`; 1 ≤ a < N → `invlpga rax, BASE + a − 1`; a ≥ N → no-op (§4.1). It is an L1 flush point (`nested-npt.md` §6.5): pending batch barrier + resync, flush-on-flush roots zapped. Step L1 | 1 (flush point 3) |
| 7Ch MSR — EFER | always (`INTERCEPTED_MSRS`) | read: 01.EFER with SVME ← svme; write: today's rules plus S3 (`#GP` for SVME with virtual VM_CR.SVMDIS = 1, for an LMA change, for EnhancedTlbi unless advertised); SVME stored in svme, hardware SVME stays 1. svme 1 → 0: drop every slot's VMCB12 identity, set VMCB01's VMLOAD/VMSAVE/STGI/CLGI intercepts (so they `#UD` through L0); 0 → 1: clear them where VMSAVE-virt/VGIF exist (§3.3) | 1 |
| 7Ch MSR — VM_CR, VM_HSAVE_PA, SVM_KEY, TSC_RATIO | always (VM_HSAVE_PA added in phase 0) | `architecture.md` §3.2: VM_CR (SVMDIS/LOCK rules, gotcha 42), VM_HSAVE_PA (`#GP` for bits 11:0 or ≥ 2^PA; never reaches hardware, DEC-03), SVM_KEY (reads 0, writes ignored), TSC_RATIO `#GP` | 0 (VM_HSAVE_PA) / 1 |
| 80h VMRUN | always | `architecture.md` §5: faults in order NE-1 (`#UD`), NE-2 (`#UD`), NE-3 (`#GP(0)`), NE-4 (`#GP(0)`); capture `NestedHost`; NE-5 → INV; slot; validate NE-6…NE-24 → INV; A-19 check; merge (`state-mapping.md`); select VMCB02, level ← L2. Phase 1 always ends in the emulated INV (§6.4) | 1 (steps 1–5 + INV) / 2 (6–8) |
| 81h VMMCALL | always | pulzar's selectors and the portal notifications first, as today (`exits/src/lib.rs:378-404`), whatever svme says; any other VMMCALL → `#UD` (what an unintercepted VMMCALL does, [APM2 §15.18 p.552]) instead of today's stop (`lib.rs:400-401`) | 1 |
| 82h VMLOAD, 83h VMSAVE | iff svme = 0 or the host lacks VMSAVE-virt (§3.3) | svme = 0 → `#UD` (gotcha 1); rAX at the effective address size, misaligned or ≥ 2^PA → `#GP(0)` (V-08); resolve through the partition map: RAM → copy the 12 VMLOAD-set items between the page and **VMCB01**'s save area (DEC-04), soiling nothing; chunk → VMLOAD reads zeros, VMSAVE is dropped (§10; Issue 8); step L1 | 1 |
| 84h STGI, 85h CLGI | iff svme = 0, or the host lacks VGIF, or (STGI only) an NMI is owed to L1 while its GIF = 0 without vNMI (DEC-12) | svme = 0 → `#UD` (STGI too: neither SKINIT nor SVM-Lock is advertised, A-08); else `svm.gif` ← 1/0 (VGIF hosts: 01.V_GIF, soil TPR); STGI: an owed NMI is delivered by the next L1 entry and the STGI intercept dropped; step L1 | 1 |
| 86h SKINIT | always | `#UD` (not advertised, OQ-6) | 1 |
| 400h NPF with `Outcome::Tracked` | (L0's NPT write-protects L1's NPT table pages and MSRPM pages) | `nested::track::write`: emulate L1's instruction on the real page, `LOCK` RMW/`XCHG`/`CMPXCHG(16B)` atomically; `Composer::written` (generation + 1, zap derived composed entries); step L1; more than 32 writes without a fill → write-flooded (Unsynced / flush-on-flush). MSRPM pages: generation bump only (DEC-10) (`nested-npt.md` §6.4) | 3 (MSRPM: 6) |
| 64h VINTR | dynamic (unchanged) | no code change: the V_IRQ doorbell now also reports L1's GIF becoming 1 (V_IRQ is taken only with V_GIF = 1, §7.2) | 1 |
| 78h HLT | always (unchanged) | `Exits::wakeable` (`exits/src/lib.rs:607-616`) gains the GIF term (§7.2) | 1 |
| (no exit) INIT/startup of L1's vCPU | — | `Exits::startable` (`exits/src/lib.rs:214-239`) calls `Nested::reset`: every slot drops its VMCB12 identity, level ← L1, `VirtualSvm` reset | 2 |

---

## §E — Exits L0 synthesizes

For every row: VMCB12's save area, 060h and 068h are written from VMCB02 as it
stands (`state-mapping.md` G-4), and VMCB01 receives the §6.1 fix-up. The
columns list the exit-information values, which must **not** be taken from
VMCB02 unless stated: VMCB02's copies belong to the previous hardware exit
(gotcha 20; Issue 10).

| Code | Synthesized where | EXITINFO1 | EXITINFO2 | nRIP | DA count / bytes | EXITINTINFO |
|---|---|---|---|---|---|---|
| 60h INTR | L2 entry path (§5.1 step 4) and the VMRUN boundary (§5 step 6, A-19) | 0 | 0 | 0 | 0 | the not-yet-injected L2 event: `slot.l2_pending`, or 12.EVENTINJ on the first entry (B36); else V = 0 |
| 61h NMI | same | 0 | 0 | 0 | 0 | same |
| 63h INIT | same (§7.6) | 0 | 0 | 0 | 0 | same |
| 40h + v | `raise_in_l2(v)` while handling an L2 exit, 12 intercepts v (the intercept is tested before combining, F12) | error code for vectors that have one, else 0 | `#PF`: fault address; else 0 | 0 (L0 raises no `#BP`/`#OF`/`#BR`) | 0, except a `#PF` derived from a hardware NPF data fault on the same instruction: 02's | the event in delivery at the triggering exit (02.EII) |
| 48h `#DF` | `raise_in_l2` combination produced `#DF`, 12 intercepts `#DF` (not the raised vector) | 0 | 0 | 0 | 0 | V = 0 (the combined events became the `#DF`) |
| 7Fh | the combination reached shutdown, 12 intercepts SHUTDOWN (§7.7) | 0 | 0 | 0 | 0 | 0 (save area undefined, G-5) |
| 400h | NPF classified as L1's (`nested-npt.md` §7.1), incl. a failed translation of L2's emulated VMLOAD/VMSAVE operand | synthesized (P, RW, US = 1, RSV, ID; bits 32/33 from 02.E1, or bit 32 for the VMLOAD/VMSAVE operand) | L2-physical address (02.E2, or the operand) | 0 | 02's (hardware NPF) / 0 (operand) | 02's |
| 82h, 83h | VMSAVE-virt requested but its checks fail from L1's view | 02's (the 82h/83h hardware exit) | 02's | 02's | 02's (count 0) | 02's |
| A6h | IDLE_HLT from the 78h evaluator (only if IdleHltIntercept were advertised) | 02's (the 78h exit) | 02's | 02's | 02's | 02's |
| −1 (to L1) | emulated VMEXIT_INVALID (§6.4) | not written | not written | not written | not written | not written (EXITCODE only, A-03) |

---

## Issues found in the design documents

| # | Document / section | Issue | Resolution in this table |
|---|---|---|---|
| 1 | `architecture.md` §2 (`Route.high`: "bits for 0x400–0x40F that L1 intercepts") | No intercept bit exists for any code ≥ 400h: NPF is not an intercept, the AVIC codes need AVIC (never enabled in VMCB02), VMGEXIT needs SEV-ES, PML_FULL needs PML (masked). The field carries no information. | §C never consults it; drop it from `Route` (the routing line then has room to spare). |
| 2 | `architecture.md` §5 step 7, §4.2; DEC-15 | VMSAVE-virt for L2 is copied from VMCB12, but its execution-time checks (NP enabled, hypervisor 64-bit, SEV off) must be evaluated from L1's point of view and produce `#VMEXIT(VMLOAD/VMSAVE)` when they fail [APM2 §15.33.1 p.610]; VMCB02 always passes them (NP = 1, L0 64-bit). | `state-mapping.md` C120 enables it only when 12.NP = 1 and L1 was in 64-bit mode at VMRUN; otherwise 82h/83h step (2) synthesizes the check-failure exit. |
| 3 | `architecture.md` §7.6 ("R_INIT → `#SX` into L1 when GIF = 1") | Correct only while L1 itself runs. An L1-level INIT that arrives while L2 runs, with VMCB12 not intercepting INIT and L1's VM_CR.R_INIT = 1, becomes `#SX` *in the guest*, i.e. in L2, and the INIT is consumed [Tbl.15-12 p.557; APM2 §15.21.8 p.557: "an INIT that asserts during guest execution will result in `#SX` being asserted within the guest"]. §7.6 would reset or redirect L1 instead. | 63h step (2): `raise_in_l2(#SX, 1)` (5Eh when 12 intercepts `#SX`). |
| 4 | `architecture.md` §7.3 (Static gate), §5.1 step 4, §7.4 | The Static gate ignores L2's interrupt shadow. A physical-level (L1-level) interrupt is not recognized during an interrupt shadow whatever V_INTR_MASKING says [APM2 §15.21.5; §8.1.4 p.245], so neither the `#VMEXIT(INTR)` nor the injection into L2 may happen while 02.INTERRUPT_SHADOW = 1; likewise NMIs "may be blocked for one instruction following an STI" [APM2 §15.13.2 p.543]. A V_IRQ window cannot be used when L2's IF = 0 (VINTR needs IF = 1). | 60h/61h: gate additionally on ¬02.INTERRUPT_SHADOW. To get control right after the shadowed instruction, send a self-IPI before the entry: the pending physical interrupt causes `#VMEXIT(INTR)` (L0_OWNED) as soon as the shadow ends; the gate then re-evaluates. Needs an architect decision. |
| 5 | DEC-21 and `architecture.md` §4.2 vs `risks-and-open-questions.md` OQ-4 (interim) and R-2; SEC-2 | DEC-21 says an unreflected L2 VMMCALL is `#UD` and pulzar's interface is not reachable from L2; OQ-4's interim answer serves pulzar's selectors and portal notifications from L2 when L1 does not intercept VMMCALL. Also, under DEC-21 alone VMMCALL need not be in `L0_REQUIRED_02` (hardware's own `#UD` is equivalent). | 81h implements DEC-21 with OQ-4's branch marked open; VMMCALL stays in `L0_REQUIRED_02` so either answer can be chosen without changing the masks. |
| 6 | DEC-14 table, NE-21/NE-22; DEC-05 (`CONDITIONAL` includes HLT) | IdleHltIntercept (vector-5 bit 6, A6h) is neither advertised nor given a masking rule. If it were ever advertised, VMCB02 could not produce A6h at all: VMCB02 always intercepts HLT and "if HLT and IDLE_HLT intercepts are both set, HLT wins" [Tbl.15-7 p.536] — IDLE_HLT would have to be synthesized from 78h. This is the one reason HLT is genuinely conditional. | A6h masked (`state-mapping.md` C65); 78h step (2) specifies the synthesis for a future advertisement. |
| 7 | `architecture.md` §1 I-2 and §5 step 7 ("minus nothing") vs §7.6 | VMCB12's SMI and INIT bits are not carried into VMCB02, and bits outside `ACCEPTED` are masked, so VMCB02 ⊉ VMCB12. | `STRIP_02`, `ACCEPTED` (§A); `state-mapping.md` Issue 1. |
| 8 | `architecture.md` §4.1 (VMLOAD/VMSAVE: "resolve rAX to ordinary guest RAM (else `#GP(0)`)") vs §10 (operand in the chunk: VMLOAD reads zeros, VMSAVE writes dropped) | The two sections disagree, and §4.1's `#GP(0)` would make the emulated path differ from the VMSAVE-virt hardware path, which simply accesses whatever the address maps to (and whose chunk writes L0's NPF path steps over). Architecturally the only fault is the alignment/PA-width `#GP` (V-08). | §D follows §10 for both paths; 82h/83h (L2) likewise. |
| 9 | `nested-npt.md` §7.3 (L0-owned fault classes), §2.2 (write-tracked: "readable 4 KiB leaf, write denied") | No class covers an L2 *write* to an L1 page L0 write-tracks (an L1 NPT table page or an MSRPM page that L1 maps into L2), with 12.NP = 1 (the composed leaf is read-only because of tracking) or 12.NP = 0 (the partition NPT answers `Outcome::Tracked`). Without it the fault would loop or be misclassified. | 400h: perform L2's write on the real page (decoding through L2's paging, atomics as in §6.4) and call `Composer::written`, then step L2. |
| 10 | `architecture.md` §6.1 step 1 (nRIP "VMCB02's; 0 when hardware wrote 0"; decode bytes "VMCB02's") | For exits L0 synthesizes (§5 step 6, §5.1 step 4, §7.5) there is no hardware exit: VMCB02's nRIP, decode count and EXITINFO fields belong to the previous exit and would leak stale values (gotcha 20). | §E fixes the values per synthesized code. |
| 11 | `architecture.md` §6.2 step 3, §6.3 | Moving a valid EXITINTINFO into `slot.l2_pending` loses the return address of a software event (TYPE 4, TYPE 3 vector 3/4), which the re-injection needs in nRIP (gotcha 21) and which non-instruction exits do not provide (nRIP = 0). The L1 path computes it (`Pending::needs_next_rip` + `emulate::next_rip`, `exits/src/lib.rs:292-307`); the L2 path needs the same, decoding through L2's view. | 60h/61h and every L0-handled exit: record the next RIP with the event (`state-mapping.md` B21, C126). |
| 12 | `hot-path.md` §3.2 (comment "fallthrough: handle(code) — L0-owned codes: INTR, NMI, SMI, INIT") | `Handle` is also reached by 72h CPUID and 7Fh SHUTDOWN whenever VMCB12 does not intercept them (they are in `L0_REQUIRED_02` but not in `CONDITIONAL`). | §A dispatch list. |
| 13 | DEC-10 (cached composed MSRPM) with A-23; `architecture.md` §6.2 step 1 ("existing handlers are reused") | Once the composed map is cached, L1 may clear a bit in its MSRPM while L2 runs, so the 7Ch evaluator can decide "emulate" for an MSR that L0 does not virtualize. Today's fallback for such MSRs (`passthrough`, the physical register) is wrong for the VMLOAD-set MSRs (FS/GS base, KernelGsBase, STAR/LSTAR/CSTAR/SFMASK, SYSENTER_*): while L0 runs, the physical registers hold the host snapshot (`hot-path.md` §2), the guest values live in VMCB01. | 7Ch → `state-mapping.md` A20: VMLOAD-set MSRs are emulated against VMCB01's fields. |
