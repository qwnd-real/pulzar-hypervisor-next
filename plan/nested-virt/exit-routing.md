# Exit routing — every exit code an L2 exit can carry

For every exit code of Appendix C: whether VMCB02 can produce it, who owns it
(L0, L1, or "it depends"), the exact decision, what L0 does in each branch, and
what reaches VMCB12 when it is reflected. The router itself (placement,
instruction sequence) is `hot-path.md` §3 and DEC-05; the field-level writeback
is `state-mapping.md`; the event rules are `architecture.md` §7. Hardware facts
cite the anchor (`[APM2 §x p.N]`, item ids, gotcha n); code facts cite
`path:line`.

**Row counts.** Main table: **181** rows in code order —

| Range | Rows |
|---|---|
| 00h–3Fh CR/DR reads and writes, expanded | 64 |
| 40h–5Fh exception vectors 0–31 | 32 |
| 60h–7Fh (intercept vector 3) | 32 |
| 80h–9Fh (intercept vector 4), incl. the CR write traps 90h–9Fh expanded (13 of those positions are reserved in rev 3.45) | 32 |
| A0h–A6h (intercept vector 5) | 7 |
| A7h–BFh reserved bit positions, collapsed | 1 |
| 400h, 401h, 402h, 403h, 404h, 406h, 407h, F000_0000h, VMEXIT_VC (value not given by Vol2) | 9 |
| −4, −3, −2, −1 (as u64, in ascending order) | 4 |

= the 164 distinct codes of Table C-1 (`hardware-anchor/07-exit-codes.md` §5)
+ 13 reserved vector-4 positions (91h, 92h, 95h–9Fh) + the three codes the
anchor lists outside Table C-1 (404h, 406h, VMEXIT_VC) + the collapsed A7h–BFh
row. Sections A–E and the issue list follow the table.

## Legend

| Column / mark | Meaning |
|---|---|
| **VMCB02 bit** | intercept vector offset and bit in the control area, then the routing position `w.b` = word `code >> 6`, bit `code & 63` of the 192-bit bitmap (DEC-05) |
| **Produced** | *iff 12*: VMCB02's bit equals VMCB12's, so the exit only occurs when L1 intercepts; *always*: VMCB02 always intercepts; *never*: VMCB02 cannot produce it under this design (reason given) |
| **Class** | **L0**: always handled by L0, never reflected by the router (L1 may still receive a *synthesized* exit decided elsewhere). **R**: reflect iff VMCB12 intercepts — a pure bitmap decision; where VMCB02 intercepts the code although VMCB12 does not (codes in `L0_REQUIRED_02`), the bitmap yields `Handle(code)` and the "else" action is given; everywhere else `Handle` cannot occur and means stop with a diagnostic (DEC-17, `architecture.md` §10). **C**: conditional — evaluated in the order given |
| **12's bit** | "12's bit" = the code's bit in `route.reflect` (= VMCB12's intercept bit ∧ `ACCEPTED`, §A) |
| **std** (exit info on reflect) | EXITCODE, EXITINFO1 (E1), EXITINFO2 (E2), EXITINTINFO (EII), nRIP, decode-assist (DA) count and bytes all verbatim from VMCB02 (B1, B2, B7; `state-mapping.md` CA99–CA102, CA126–CA128), with the save-area, 060h and 068h writeback and the VMCB01 fix-up of `architecture.md` §6.1. The parenthesis says what the fields mean for the code |
| **Mask** | `L0_OWNED`, `CONDITIONAL`, `CONDITIONAL (dep)` = a VMCB12-dependent conditional bit, `plain` = decided by `route.reflect` alone, `masked` = not in `ACCEPTED` (never in `wants`, never intercepted by VMCB02), `chain` = code ≥ C0h, handled by the compare chain of §C |
| **CA*n*, SA*n*, MS*n*, BK*n*** | rows of `state-mapping.md` (control area, save area, MSRs, bookkeeping); an unprefixed C*n*/A*n*/B*n*/G*n* is an anchor id |
| **Ph** | the phase that implements and verifies the row (`phases/phase-0N-*.md`); the constants of §A exist from phase 0 (task 0.9) |
| `raise_in_l2(e)` | `architecture.md` §7.5: if 12 intercepts e's vector → synthesized exit 40h+vector (§E), else combined with the event in delivery and injected into VMCB02.EVENTINJ |
| "step L2" | 02.RIP ← 02.nRIP through `Completion` (`exits/src/instruction.rs:12-31`); an owed `#DB` goes through `raise_in_l2` |

## Main table

| Code | Name | VMCB02 bit | Produced | Class | Decision and L0 action | Exit info on reflect | Mask | Ph |
|---|---|---|---|---|---|---|---|---|
| 00h | VMEXIT_CR0_READ | 000h b0 · w0.0 | iff 12 | R | 12's bit → reflect | std (E1 with DA: MOV → GPR in 3:0, bit 63 = 1; SMSW → 0) | plain | 2 |
| 01h | VMEXIT_CR1_READ | 000h b1 · w0.1 | never in practice: MOV from CR1 is `#UD`, checked before the intercept [Tbl.15-7 p.534] | R | 12's bit → reflect | std | plain | 2 |
| 02h | VMEXIT_CR2_READ | 000h b2 · w0.2 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR, bit 63) | plain | 2 |
| 03h | VMEXIT_CR3_READ | 000h b3 · w0.3 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR, bit 63) | plain | 2 |
| 04h | VMEXIT_CR4_READ | 000h b4 · w0.4 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR, bit 63) | plain | 2 |
| 05h | VMEXIT_CR5_READ | 000h b5 · w0.5 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 06h | VMEXIT_CR6_READ | 000h b6 · w0.6 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 07h | VMEXIT_CR7_READ | 000h b7 · w0.7 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 08h | VMEXIT_CR8_READ | 000h b8 · w0.8 | iff 12; **always while 12.V_INTR_MASKING = 0** (`state-mapping.md` CA1) | R; **C while 12.V_INTR_MASKING = 0** | (1) 12's bit → reflect. (2) else (only reachable with V_INTR_MASKING12 = 0): GPR[E1 3:0] (DA; decode L2's instruction when DA is absent) ← L1's `vlapic` TPR[7:4] — what a CR8 read returns with V_INTR_MASKING = 0 [APM2 §15.21.2 p.554], F5; step L2 | std (E1: DA GPR, bit 63) | CONDITIONAL (dep) | 2 / 4 (task 4.1) |
| 09h | VMEXIT_CR9_READ | 000h b9 · w0.9 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 0Ah | VMEXIT_CR10_READ | 000h b10 · w0.10 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 0Bh | VMEXIT_CR11_READ | 000h b11 · w0.11 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 0Ch | VMEXIT_CR12_READ | 000h b12 · w0.12 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 0Dh | VMEXIT_CR13_READ | 000h b13 · w0.13 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 0Eh | VMEXIT_CR14_READ | 000h b14 · w0.14 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 0Fh | VMEXIT_CR15_READ | 000h b15 · w0.15 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 10h | VMEXIT_CR0_WRITE | 000h b16 · w0.16 | iff 12 | R | 12's bit → reflect | std (E1: MOV → DA GPR, bit 63 = 1; LMSW/CLTS → bit 63 = 0) | plain | 2 |
| 11h | VMEXIT_CR1_WRITE | 000h b17 · w0.17 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 12h | VMEXIT_CR2_WRITE | 000h b18 · w0.18 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR, bit 63) | plain | 2 |
| 13h | VMEXIT_CR3_WRITE | 000h b19 · w0.19 | iff 12 | R | 12's bit → reflect (the intercept precedes the TLB flush and the PAE PDPE `#GP`, gotcha 36 — nothing for L0 to do) | std (E1: DA GPR, bit 63) | plain | 2 |
| 14h | VMEXIT_CR4_WRITE | 000h b20 · w0.20 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR, bit 63) | plain | 2 |
| 15h | VMEXIT_CR5_WRITE | 000h b21 · w0.21 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 16h | VMEXIT_CR6_WRITE | 000h b22 · w0.22 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 17h | VMEXIT_CR7_WRITE | 000h b23 · w0.23 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 18h | VMEXIT_CR8_WRITE | 000h b24 · w0.24 | iff 12; **always while 12.V_INTR_MASKING = 0** (CA2) | R; **C while 12.V_INTR_MASKING = 0** | (1) 12's bit → reflect. (2) else: v = GPR[E1 3:0] (or decoded); v[63:4] ≠ 0 → `raise_in_l2(#GP(0))`; else L1's `vlapic` TPR ← v << 4 **and** 02.V_TPR ← v (a CR8 write with V_INTR_MASKING = 0 updates both [APM2 §15.21.2 p.554]; `state-mapping.md` Issue 15); step L2; the Dynamic gate re-evaluates at the next L2 entry | std (E1: DA GPR, bit 63) | CONDITIONAL (dep) | 2 / 4 (task 4.1) |
| 19h | VMEXIT_CR9_WRITE | 000h b25 · w0.25 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 1Ah | VMEXIT_CR10_WRITE | 000h b26 · w0.26 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 1Bh | VMEXIT_CR11_WRITE | 000h b27 · w0.27 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 1Ch | VMEXIT_CR12_WRITE | 000h b28 · w0.28 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 1Dh | VMEXIT_CR13_WRITE | 000h b29 · w0.29 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 1Eh | VMEXIT_CR14_WRITE | 000h b30 · w0.30 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 1Fh | VMEXIT_CR15_WRITE | 000h b31 · w0.31 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 20h | VMEXIT_DR0_READ | 004h b0 · w0.32 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR in 3:0) | plain | 2 |
| 21h | VMEXIT_DR1_READ | 004h b1 · w0.33 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 22h | VMEXIT_DR2_READ | 004h b2 · w0.34 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 23h | VMEXIT_DR3_READ | 004h b3 · w0.35 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 24h | VMEXIT_DR4_READ | 004h b4 · w0.36 | iff 12 while L2's CR4.DE = 0 (alias of DR6); `#UD` first otherwise | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 25h | VMEXIT_DR5_READ | 004h b5 · w0.37 | iff 12 while CR4.DE = 0 (alias of DR7) | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 26h | VMEXIT_DR6_READ | 004h b6 · w0.38 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 27h | VMEXIT_DR7_READ | 004h b7 · w0.39 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 28h | VMEXIT_DR8_READ | 004h b8 · w0.40 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 29h | VMEXIT_DR9_READ | 004h b9 · w0.41 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 2Ah | VMEXIT_DR10_READ | 004h b10 · w0.42 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 2Bh | VMEXIT_DR11_READ | 004h b11 · w0.43 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 2Ch | VMEXIT_DR12_READ | 004h b12 · w0.44 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 2Dh | VMEXIT_DR13_READ | 004h b13 · w0.45 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 2Eh | VMEXIT_DR14_READ | 004h b14 · w0.46 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 2Fh | VMEXIT_DR15_READ | 004h b15 · w0.47 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 30h | VMEXIT_DR0_WRITE | 004h b16 · w0.48 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 31h | VMEXIT_DR1_WRITE | 004h b17 · w0.49 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 32h | VMEXIT_DR2_WRITE | 004h b18 · w0.50 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 33h | VMEXIT_DR3_WRITE | 004h b19 · w0.51 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 34h | VMEXIT_DR4_WRITE | 004h b20 · w0.52 | iff 12 while CR4.DE = 0 | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 35h | VMEXIT_DR5_WRITE | 004h b21 · w0.53 | iff 12 while CR4.DE = 0 | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 36h | VMEXIT_DR6_WRITE | 004h b22 · w0.54 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 37h | VMEXIT_DR7_WRITE | 004h b23 · w0.55 | iff 12 | R | 12's bit → reflect | std (E1: DA GPR) | plain | 2 |
| 38h | VMEXIT_DR8_WRITE | 004h b24 · w0.56 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 39h | VMEXIT_DR9_WRITE | 004h b25 · w0.57 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 3Ah | VMEXIT_DR10_WRITE | 004h b26 · w0.58 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 3Bh | VMEXIT_DR11_WRITE | 004h b27 · w0.59 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 3Ch | VMEXIT_DR12_WRITE | 004h b28 · w0.60 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 3Dh | VMEXIT_DR13_WRITE | 004h b29 · w0.61 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 3Eh | VMEXIT_DR14_WRITE | 004h b30 · w0.62 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 3Fh | VMEXIT_DR15_WRITE | 004h b31 · w0.63 | never in practice (`#UD` first) | R | 12's bit → reflect | std | plain | 2 |
| 40h | VMEXIT_EXCP0 (`#DE`) | 008h b0 · w1.0 | iff 12 (L0 intercepts no exception, §7.5) | R | 12's bit → reflect | std (E1/E2 undefined) | plain | 2 |
| 41h | VMEXIT_EXCP1 (`#DB`) | 008h b1 · w1.1 | iff 12 | R | 12's bit → reflect; also synthesized by `raise_in_l2` for a `#DB` owed after an L0-emulated L2 instruction | std (DR6/DR7 were written before the intercept and reach VMCB12 through the save-area writeback; fault-type → RIP of the instruction, trap-type → next; ICEBP is 88h, not this) | plain | 2 |
| 42h | VMEXIT_EXCP2 (vector 2) | 008h b2 · w1.2 | never: bit masked (undefined effect [APM2 §15.12.3 p.541]) | R | — | — | masked | 2 |
| 43h | VMEXIT_EXCP3 (`#BP`) | 008h b3 · w1.3 | iff 12 | R | 12's bit → reflect | std (RIP = the INT3, nRIP = next) | plain | 2 |
| 44h | VMEXIT_EXCP4 (`#OF`) | 008h b4 · w1.4 | iff 12 | R | 12's bit → reflect | std (RIP = the INTO, nRIP = next) | plain | 2 |
| 45h | VMEXIT_EXCP5 (`#BR`) | 008h b5 · w1.5 | iff 12 | R | 12's bit → reflect | std (nRIP = next) | plain | 2 |
| 46h | VMEXIT_EXCP6 (`#UD`) | 008h b6 · w1.6 | iff 12 | R | 12's bit → reflect; also synthesized by `raise_in_l2(#UD)` (81h, 86h, L2 SVM instructions with `l2_svme` = 0) | std | plain | 2 |
| 47h | VMEXIT_EXCP7 (`#NM`) | 008h b7 · w1.7 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 48h | VMEXIT_EXCP8 (`#DF`) | 008h b8 · w1.8 | iff 12 | R | 12's bit → reflect; also synthesized when a `raise_in_l2` combination yields `#DF` (§E) | std (RIP undefined, anchor G5) | plain | 2 |
| 49h | VMEXIT_EXCP9 (vector 9) | 008h b9 · w1.9 | never: bit masked (undefined effect [APM2 §15.12.10 p.541]) | R | — | — | masked | 2 |
| 4Ah | VMEXIT_EXCP10 (`#TS`) | 008h b10 · w1.10 | iff 12 | R | 12's bit → reflect | std (E1 as hardware wrote it, A-10) | plain | 2 |
| 4Bh | VMEXIT_EXCP11 (`#NP`) | 008h b11 · w1.11 | iff 12 | R | 12's bit → reflect | std (E1 = error code) | plain | 2 |
| 4Ch | VMEXIT_EXCP12 (`#SS`) | 008h b12 · w1.12 | iff 12 | R | 12's bit → reflect | std (E1 = error code) | plain | 2 |
| 4Dh | VMEXIT_EXCP13 (`#GP`) | 008h b13 · w1.13 | iff 12 | R | 12's bit → reflect; also synthesized by `raise_in_l2(#GP)` (MSR faults, CR8 reserved bits, L2 VMLOAD/VMSAVE operand) | std (E1 = error code) | plain | 2 |
| 4Eh | VMEXIT_EXCP14 (`#PF`) | 008h b14 · w1.14 | iff 12 | R | 12's bit → reflect; also synthesized by `raise_in_l2(#PF)` (L2 page-walk write into the hypervisor chunk, `nested-npt.md` §7.3) | std (E1 = `#PF` error code, E2 = fault address, DA bytes for data faults; CR2 not written, gotcha 32) | plain | 2 |
| 4Fh | VMEXIT_EXCP15 (reserved vector) | 008h b15 · w1.15 | never (no such exception) | R | 12's bit → reflect | — | plain | 2 |
| 50h | VMEXIT_EXCP16 (`#MF`) | 008h b16 · w1.16 | iff 12 | R | 12's bit → reflect | std (FSW already written) | plain | 2 |
| 51h | VMEXIT_EXCP17 (`#AC`) | 008h b17 · w1.17 | iff 12 | R | 12's bit → reflect | std (E1 = error code) | plain | 2 |
| 52h | VMEXIT_EXCP18 (`#MC`) | 008h b18 · w1.18 | iff 12 (§8.5: L0 does not intercept `#MC`) | R | 12's bit → reflect | std (MC registers already written) | plain | 2 |
| 53h | VMEXIT_EXCP19 (`#XF`) | 008h b19 · w1.19 | iff 12 | R | 12's bit → reflect | std (MXCSR already written) | plain | 2 |
| 54h | VMEXIT_EXCP20 (reserved vector) | 008h b20 · w1.20 | never (no such exception) | R | 12's bit → reflect | — | plain | 2 |
| 55h | VMEXIT_EXCP21 (`#CP`) | 008h b21 · w1.21 | iff 12 | R | 12's bit → reflect | std (E1 = error code) | plain | 2 |
| 56h | VMEXIT_EXCP22 (reserved vector) | 008h b22 · w1.22 | never (no such exception) | R | 12's bit → reflect | — | plain | 2 |
| 57h | VMEXIT_EXCP23 (reserved vector) | 008h b23 · w1.23 | never | R | 12's bit → reflect | — | plain | 2 |
| 58h | VMEXIT_EXCP24 (reserved vector) | 008h b24 · w1.24 | never | R | 12's bit → reflect | — | plain | 2 |
| 59h | VMEXIT_EXCP25 (reserved vector) | 008h b25 · w1.25 | never | R | 12's bit → reflect | — | plain | 2 |
| 5Ah | VMEXIT_EXCP26 (reserved vector) | 008h b26 · w1.26 | never | R | 12's bit → reflect | — | plain | 2 |
| 5Bh | VMEXIT_EXCP27 (reserved vector) | 008h b27 · w1.27 | never | R | 12's bit → reflect | — | plain | 2 |
| 5Ch | VMEXIT_EXCP28 (`#HV`) | 008h b28 · w1.28 | never (SNP Restricted Injection only) | R | 12's bit → reflect | — | plain | 2 |
| 5Dh | VMEXIT_EXCP29 (`#VC`) | 008h b29 · w1.29 | never (SEV-ES only) | R | 12's bit → reflect | — | plain | 2 |
| 5Eh | VMEXIT_EXCP30 (`#SX`) | 008h b30 · w1.30 | never from hardware (L0 sets no physical R_INIT); synthesized when an L1-level INIT is redirected into L2 (63h) | R | synthesized only: `raise_in_l2(#SX, error code 1)` → 5Eh if 12 intercepts `#SX` | E1 = 1; E2 = 0; nRIP = 0; DA count 0; EII = pending L2 event (§E) | plain | 4 (task 4.5) |
| 5Fh | VMEXIT_EXCP31 (reserved vector) | 008h b31 · w1.31 | never | R | 12's bit → reflect | — | plain | 2 |
| 60h | VMEXIT_INTR | 00Ch b0 · w1.32 | always (CA6) | L0 | Handle: nothing to do for the interrupt itself — the host took it at the switch's `stgi` (§6.3, `vcpu/src/switch.rs:248-253`); a valid 02.EII → `slot.l2_pending` (+ next RIP for software events, Issue 11); resume → L2 entry path (§5.1 step 4) evaluates `route.l1_intr`: deliverable L1-level interrupt ∧ 12.INTR → synthesized 60h to L1; deliverable ∧ ¬12.INTR → injected into L2 (EVENTINJ type INTR, committed in L1's `vlapic`). L2's interrupt shadow: the synthesized 60h ignores it; the injection into L2 waits for it to end (L0 V_IRQ window) (`architecture.md` §7.3, resolution of Issue 4; hardware behavior checked by probe P-3 case p3e) | never reflected by the router; synthesized 60h per §E | L0_OWNED | 2 (Closed/Static) / 4 (Dynamic, injection) |
| 61h | VMEXIT_NMI | 00Ch b1 · w1.33 | always (CA7) | L0 | Handle: the host NMI handler already ran and decided whether the NMI is owed to L1 (`Pending::raise_nmi`, §7.4); 02.EII → `l2_pending`; at the L2 entry an owed L1-level NMI → 12.NMI set: synthesized 61h (the NMI stays owed to L1); clear: injected into L2 (EVENTINJ type NMI) unless L2 is NMI-blocked (`vnmi_l2`: 02.V_NMI_MASK; else `flags.l2_nmi_window`) or — for the injection only — in an interrupt shadow, arming the IRET window (74h) without vNMI; the synthesized 61h ignores the shadow (`architecture.md` §7.3) | never reflected by the router; synthesized 61h per §E | L0_OWNED | 2 / 4 (task 4.3) |
| 62h | VMEXIT_SMI | 00Ch b2 · w1.34 | never: VMCB02 does not intercept SMI (CA8, §7.6) | L0 | Handle → stop with a diagnostic (DEC-17) | — | L0_OWNED | 2 |
| 63h | VMEXIT_INIT | 00Ch b3 · w1.35 | never: physical INIT is not intercepted (CA9, parity with VMCB01) | L0 | Handle → stop. The L1-level INIT (`vlapic::running()` false / `Resumption::Restart`/`StartAt`, §7.6) is decided at the L2 entry: (1) 12.INIT → synthesized 63h, INIT stays pending and resets L1 when L1 runs with GIF = 1 without the intercept (Tbl.15-12); (2) else L1's VM_CR.R_INIT = 1 → `raise_in_l2(#SX, 1)`, INIT consumed [APM2 §15.21.8 p.557] (Issue 3); (3) else L1's vCPU resets: `Nested::reset`, then `Exits::startable` (`exits/src/lib.rs:214-239`) | synthesized 63h per §E | L0_OWNED | 4 (task 4.5) |
| 64h | VMEXIT_VINTR | 00Ch b4 · w1.36 | iff 12, or while `slot.v_irq = L0Window` (CA10) | C | (1) `slot.v_irq = L0Window{l1_request}` (L0's Dynamic-gate window, §7.3): L2 became interruptible — restore 02.V_IRQ/V_INTR_PRIO/V_IGN_TPR/V_INTR_VECTOR from `l1_request`, 02.VINTR ← 12's bit, `v_irq = L1`, resume: the L2 entry path now finds the window open and synthesizes 60h (12.INTR), injects into L2 (¬12.INTR), or finds nothing. (2) else 12's bit → reflect (VMCB02 had VINTR only from 12). (3) else stop | std (V_IRQ is still 1 and is written back, F4) | CONDITIONAL | 2 (reflect) / 4 (window) |
| 65h | VMEXIT_CR0_SEL_WRITE | 00Ch b5 · w1.37 | iff 12 | R | 12's bit → reflect | std (E1 presumably as 10h — inference in the anchor) | plain | 2 |
| 66h | VMEXIT_IDTR_READ | 00Ch b6 · w1.38 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 67h | VMEXIT_GDTR_READ | 00Ch b7 · w1.39 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 68h | VMEXIT_LDTR_READ | 00Ch b8 · w1.40 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 69h | VMEXIT_TR_READ | 00Ch b9 · w1.41 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 6Ah | VMEXIT_IDTR_WRITE | 00Ch b10 · w1.42 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 6Bh | VMEXIT_GDTR_WRITE | 00Ch b11 · w1.43 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 6Ch | VMEXIT_LDTR_WRITE | 00Ch b12 · w1.44 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 6Dh | VMEXIT_TR_WRITE | 00Ch b13 · w1.45 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 6Eh | VMEXIT_RDTSC | 00Ch b14 · w1.46 | iff 12 (L0 composes the offset instead, DEC-19) | R | 12's bit → reflect | std | plain | 2 |
| 6Fh | VMEXIT_RDPMC | 00Ch b15 · w1.47 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 70h | VMEXIT_PUSHF | 00Ch b16 · w1.48 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 71h | VMEXIT_POPF | 00Ch b17 · w1.49 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 72h | VMEXIT_CPUID | 00Ch b18 · w1.50 | always (CA24) | R | 12's bit → reflect; else Handle: answer with **L1's** view (§3.1) — today's `cpuid::exit` logic on L2's registers with `Advertised` for Fn8000_000A and Fn8000_0001_ECX[SKINIT], CR4-derived bits (OSXSAVE, OSPKE) from 02.CR4 (L2's), per-CPU fields as for L1's vCPU; step L2 | std | plain | 2 |
| 73h | VMEXIT_RSM | 00Ch b19 · w1.51 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 74h | VMEXIT_IRET | 00Ch b20 · w1.52 | iff 12, or while `flags.l2_nmi_window` ∧ no IRET awaiting (CA26) | C | (1) `flags.l2_nmi_window` ∧ `l2_iret_awaiting` = none (L0 injected an L1-level NMI into L2 without vNMI, §7.4): `l2_iret_awaiting` ← 02.RIP; drop L0's contribution to 02's IRET intercept (keep 12's), soil I — the mirror of `Pending::intercepted_iret` (`inject/src/lib.rs:209-213`); then 12's bit → reflect, else resume L2 (the IRET executes). Retirement is proven at the next L2 exit whose 02.RIP differs (`complete_iret` mirror, `inject/src/lib.rs:216-221`, run first in `Nested::exit`) → `l2_nmi_window` cleared. (2) else 12's bit → reflect. (3) else stop | std | CONDITIONAL | 2 (reflect) / 4 (task 4.3) |
| 75h | VMEXIT_SWINT | 00Ch b21 · w1.53 | iff 12 | R | 12's bit → reflect | std (E1: DA vector in 7:0) | plain | 2 |
| 76h | VMEXIT_INVD | 00Ch b22 · w1.54 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 77h | VMEXIT_PAUSE | 00Ch b23 · w1.55 | iff 12 (filter count/threshold from 12, `state-mapping.md` CA68/CA69) | R | 12's bit → reflect | std | plain | 2 (filter 5, task 5.3) |
| 78h | VMEXIT_HLT | 00Ch b24 · w1.56 | always (CA30) | C | (1) 12's bit → reflect. (2) else if 12.IDLE_HLT is accepted (never while IdleHltIntercept is unadvertised, CA65) ∧ no virtual interrupt is pending in L1's view (02.V_IRQ with `v_irq = L1`, 02.V_NMI with `vnmi_l2`) → synthesized A6h: VMCB02's forced HLT wins over IDLE_HLT [Tbl.15-7 p.536], so hardware never reports A6h (Issue 6). (3) else L0 parks (DEC-20): step L2 (HLT retires), park like `Exits::halted` (`exits/src/lib.rs:568-581`) with the union wake predicate — L1's V_IRQ request deliverable to L2, `l2_pending`, an L2 NMI, an L1-level event the gate would exit or inject, INIT/startup for L1's vCPU | std | CONDITIONAL | 2 (reflect, simple park) / 4 (task 4.6) |
| 79h | VMEXIT_INVLPG | 00Ch b25 · w1.57 | iff 12 | R | 12's bit → reflect | std (E1: DA linear address) | plain | 2 |
| 7Ah | VMEXIT_INVLPGA | 00Ch b26 · w1.58 | always (CA32) | C | (1) 12's bit → reflect. (2) `slot.l2_svme` = 0 → `raise_in_l2(#UD)` (hardware already raised `#UD` outside protected mode and `#GP` at CPL > 0 before the intercept). (3) else (A-14, DEC-15): `slot.pending_tlb` ← 03h (01h if the host lacks FlushByAsid) for 02's ASID at the next L2 entry — a conservative superset of the single-address invalidation; step L2 | std (no E1: the address is in L2's rAX, the ASID in ECX) | CONDITIONAL | 2 |
| 7Bh | VMEXIT_IOIO | 00Ch b27 · w1.59 | iff 12 (L0 intercepts no port; the IOPM is L1's own page or a byte-exact copy, DEC-10, so multi-byte and trailing-bit semantics are hardware's, gotcha 24) | R | 12's bit → reflect | std (E1: port/sizes/SEG/REP/STR/TYPE; E2: next RIP; nRIP) | plain | 2 |
| 7Ch | VMEXIT_MSR | 00Ch b28 · w1.60 | always (CA34) | C | Inputs: msr = L2's ECX (register block), dir = E1 bit 0. (1) 12's bit clear (12.MSR_PROT = 0) → emulate. (2) msr outside 0000_0000–0000_1FFF, C000_0000–C000_1FFF, C001_0000–C001_1FFF → reflect (with MSR_PROT every uncovered MSR is intercepted [APM2 §15.11 p.539], gotcha 23). (3) bit = MSRPM12[range byte offset (000h/800h/1000h) · 8 + 2·(msr − range base) + dir], read through L1's physical view (zero frame → 0; phase 6: the slot's snapshot validated by the tracked-page generation) → 1: reflect; 0: emulate. **Emulate** = `state-mapping.md` Section A for msr (MS20 for VMLOAD-set MSRs: VMCB01's field, never the physical register — Issue 13); faults → `raise_in_l2(#GP(0))`; success → step L2 | std (E1 = 0 RDMSR / 1 WRMSR; nRIP) | CONDITIONAL | 2 (TSC rows 5, SPEC_CTRL 5) |
| 7Dh | VMEXIT_TASK_SWITCH | 00Ch b29 · w1.61 | iff 12 | R | 12's bit → reflect | std (E1: TSS selector; E2: error code, IRET/JMP/has-error/RF flags) | plain | 2 |
| 7Eh | VMEXIT_FERR_FREEZE | 00Ch b30 · w1.62 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 7Fh | VMEXIT_SHUTDOWN | 00Ch b31 · w1.63 | always (CA37) | R | 12's bit → reflect (control area valid except 060h/061h/068h, save area undefined — L0 writes back as usual, B9, `state-mapping.md` G-5); else Handle: L1's vCPU shuts down — `Pending`'s shutdown state set, the next entry stops the vCPU (`exits/src/lib.rs:417-420`, A-18, gotcha 14) | std | plain | 2 / 4 (task 4.8) |
| 80h | VMEXIT_VMRUN | 010h b0 · w2.0 | always (CA38) | R | 12's bit is always set (NE-13) → reflect: L1 emulates L3 (DEC-01) | std (nRIP) | plain | 2 |
| 81h | VMEXIT_VMMCALL | 010h b1 · w2.1 | always (CA39); also a non-SEV-ES L2's VMGEXIT (gotcha 28) | C | (1) 12's bit → reflect. (2) (DEC-21) a pulzar `PULZ` selector → served as on the L1 path (`hypercall::exit`, `exits/src/lib.rs:378-383`) on L2's registers; portal notifications cannot occur from L2 (DEC-31: no L2 exists before the portal has handed over) and fall under (3). (3) else `raise_in_l2(#UD)` (DEC-21, gotcha 27) — reflected as 46h when 12 intercepts `#UD` (Issue 5) | std (nRIP) | CONDITIONAL | 2 |
| 82h | VMEXIT_VMLOAD | 010h b2 · w2.2 | always, except when `flags.vmsave_virt_l2` ∧ ¬12's bit (CA40) | C | (1) 12's bit → reflect. (2) `vmsave_virt_requested` ∧ the §15.33.1 checks fail from L1's view (12.NP = 0, or L1 not in 64-bit mode at VMRUN) → reflect with this code: the architectural check-failure exit [APM2 §15.33.1 p.610] (Issue 2). (3) `slot.l2_svme` = 0 → `raise_in_l2(#UD)`. (4) else DEC-15 emulation "as if VMSAVE-virt were on": gpa = L2's rAX at the effective address size (L2's CS.L/CS.D and a 67h prefix, `emulate`'s prefix query); misaligned or ≥ 2^PA(L1) → `raise_in_l2(#GP(0))`; translate: 12.NP = 1 → through L1's NPT (a failure is reflected as an NPF, E1 bit 32, RW = 0, E2 = gpa, as the virtualized instruction would produce); 12.NP = 0 → gpa is L1-physical; load the 12 VMLOAD-set items from that page into **VMCB01** (DEC-04; chunk → zeros, §10); step L2 | std (nRIP) | CONDITIONAL | 2 |
| 83h | VMEXIT_VMSAVE | 010h b3 · w2.3 | as 82h (CA41) | C | as 82h with the direction reversed: store VMCB01's VMLOAD set into the page (translation failure → NPF with RW = 1; chunk → write dropped, §10) | std (nRIP) | CONDITIONAL | 2 |
| 84h | VMEXIT_STGI | 010h b4 · w2.4 | always, except when `flags.vgif_l2` ∧ ¬12's bit (CA42) | C | (1) 12's bit → reflect. (2) `slot.l2_svme` = 0 → `raise_in_l2(#UD)` (SKINIT and SVM-Lock are not advertised, so STGI has no SVME = 0 exemption, A-08). (3) else `slot.l2_gif` ← 1; a Parked L1 V_IRQ/V_NMI request goes back into VMCB02 (`state-mapping.md` BK22); L1-level events deferred by the GIF are evaluated at the next L2 entry; step L2 | std (nRIP) | CONDITIONAL | 2 / 4 |
| 85h | VMEXIT_CLGI | 010h b5 · w2.5 | as 84h (CA43) | C | (1) 12's bit → reflect. (2) `l2_svme` = 0 → `raise_in_l2(#UD)`. (3) else `slot.l2_gif` ← 0; L1's V_IRQ/V_NMI request moves to `Parked` (Issue 9 of `state-mapping.md`); step L2 | std (nRIP) | CONDITIONAL | 2 / 4 |
| 86h | VMEXIT_SKINIT | 010h b6 · w2.6 | always (CA44) | C | (1) 12's bit → reflect. (2) else `raise_in_l2(#UD)` (SKINIT not advertised; DEC-15) | std (nRIP) | CONDITIONAL | 2 |
| 87h | VMEXIT_RDTSCP | 010h b7 · w2.7 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 88h | VMEXIT_ICEBP | 010h b8 · w2.8 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 89h | VMEXIT_WBINVD | 010h b9 · w2.9 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 8Ah | VMEXIT_MONITOR | 010h b10 · w2.10 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 8Bh | VMEXIT_MWAIT | 010h b11 · w2.11 | iff 12 | R | 12's bit → reflect (8Bh vs 8Ch chosen by hardware on 12's bits, gotcha 35) | std | plain | 2 |
| 8Ch | VMEXIT_MWAIT_CONDITIONAL | 010h b12 · w2.12 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 8Dh | VMEXIT_XSETBV | 010h b13 · w2.13 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 8Eh | VMEXIT_RDPRU | 010h b14 · w2.14 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| 8Fh | VMEXIT_EFER_WRITE_TRAP | 010h b15 · w2.15 | never: SEV-ES only, bit masked (CA53) | R | — | — | masked | 2 |
| 90h | VMEXIT_CR0_WRITE_TRAP | 010h b16 · w2.16 | never: SEV-ES only, masked (CA54) | R | — | — | masked | 2 |
| 91h | (CR1 write-trap position, reserved in rev 3.45) | 010h b17 · w2.17 | never: reserved, masked (CA55) | R | — | — | masked | 2 |
| 92h | (CR2 write-trap position, reserved) | 010h b18 · w2.18 | never: reserved, masked | R | — | — | masked | 2 |
| 93h | VMEXIT_CR3_WRITE_TRAP | 010h b19 · w2.19 | never: SEV-ES only, masked (CA56) | R | — | — | masked | 2 |
| 94h | VMEXIT_CR4_WRITE_TRAP | 010h b20 · w2.20 | never: SEV-ES only, masked (CA57) | R | — | — | masked | 2 |
| 95h | (CR5 write-trap position, reserved) | 010h b21 · w2.21 | never: reserved, masked (CA58) | R | — | — | masked | 2 |
| 96h | (CR6 write-trap position, reserved) | 010h b22 · w2.22 | never: reserved, masked | R | — | — | masked | 2 |
| 97h | (CR7 write-trap position, reserved) | 010h b23 · w2.23 | never: reserved, masked | R | — | — | masked | 2 |
| 98h | (CR8 write-trap position, reserved) | 010h b24 · w2.24 | never: reserved, masked | R | — | — | masked | 2 |
| 99h | (CR9 write-trap position, reserved) | 010h b25 · w2.25 | never: reserved, masked | R | — | — | masked | 2 |
| 9Ah | (CR10 write-trap position, reserved) | 010h b26 · w2.26 | never: reserved, masked | R | — | — | masked | 2 |
| 9Bh | (CR11 write-trap position, reserved) | 010h b27 · w2.27 | never: reserved, masked | R | — | — | masked | 2 |
| 9Ch | (CR12 write-trap position, reserved) | 010h b28 · w2.28 | never: reserved, masked | R | — | — | masked | 2 |
| 9Dh | (CR13 write-trap position, reserved) | 010h b29 · w2.29 | never: reserved, masked | R | — | — | masked | 2 |
| 9Eh | (CR14 write-trap position, reserved) | 010h b30 · w2.30 | never: reserved, masked | R | — | — | masked | 2 |
| 9Fh | (CR15 write-trap position, reserved) | 010h b31 · w2.31 | never: reserved, masked | R | — | — | masked | 2 |
| A0h | VMEXIT_INVLPGB | 014h b0 · w2.32 | iff 12 | R | 12's bit → reflect (unintercepted INVLPGB runs in hardware with 02's ASID substituted, DEC-08, M-5) | std | plain | 2 |
| A1h | VMEXIT_INVLPGB_ILLEGAL | 014h b1 · w2.33 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| A2h | VMEXIT_INVPCID | 014h b2 · w2.34 | iff 12 | R | 12's bit → reflect | std | plain | 2 |
| A3h | VMEXIT_MCOMMIT | 014h b3 · w2.35 | iff 12 | R | 12's bit → reflect | std (nRIP as hardware wrote it, A-27) | plain | 2 |
| A4h | VMEXIT_TLBSYNC | 014h b4 · w2.36 | iff 12 ∧ TlbiCtl advertised (CA63) | R | 12's bit → reflect | std | plain (masked without TlbiCtl) | 2 |
| A5h | VMEXIT_BUSLOCK | 014h b5 · w2.37 | never: BusLockThreshold not advertised, masked (CA64) | R | — | — | masked | 2 |
| A6h | VMEXIT_IDLE_HLT | 014h b6 · w2.38 | never: masked (CA65) — and even if accepted, VMCB02's forced HLT wins [Tbl.15-7 p.536] | R | only ever synthesized by the 78h evaluator, and only if IdleHltIntercept were advertised | 02's info of the triggering 78h exit (§E) | masked | — |
| A7h–BFh | (reserved vector-5 positions 7–31) | 014h b7–b31 · w2.39–w2.63 | never: reserved, masked (CA66) | R | — | — | masked | 2 |
| 400h | VMEXIT_NPF | — (no intercept bit) | whenever the composed tables (12.NP = 1) or the partition tables (12.NP = 0) refuse an access | C | Compare chain first entry (§C). **12.NP = 0**: never reflected — the address is L1-physical and the fault is L0's: handled as `exits::npf` handles L1 (`exits/src/nested.rs:21-40`, renamed `npf.rs`) but in L2's context: interposed region → the access is performed against the device, decoding L2's instruction through L2's paging (DEC-18, phase 4 task 4.0); chunk write → step L2 over it; L2 walk write into the chunk → `raise_in_l2(#PF)` (defensive only: unreachable because zero entries are not present, `nested-npt.md` §7.3); `Outcome::Tracked` (L2 writes an L1 NPT/MSRPM page L0 tracks) → untrack the page, zap its shadows, put the roots that shadow it into flush-on-flush mode and resume, so the write proceeds natively (`nested-npt.md` §7.3; phase 5 may emulate instead); nothing → as `unaddressable`. **12.NP = 1** (`nested-npt.md` §5, §7): spurious (entry now permits) → resume; walk L1's NPT for g = E2: L1 fault → reflect synthesized NPF; L1 permits → L0's answer for p: RAM/shadow/exposed/sunk → fill and resume; write-tracked page ∧ write → untrack + flush-on-flush + writable leaf (`nested-npt.md` §7.3); interposed → serve (DEC-18); chunk write → step over; walk write into the chunk → `raise_in_l2(#PF)` (defensive, unreachable); nothing → `unaddressable`; L2-physical ≥ 2^48 (5-level L1) → R-9 diagnostic | synthesized NPF: E1 = P, RW (write or walk-write), US = 1, RSV, ID from the L1 walk; bits 32/33 from 02.E1; bit 37 and all others 0; E2 = 02.E2; nRIP = 0; DA count and bytes from 02 (hardware provides them only for data faults, gotcha 43); EII = 02.EII (`nested-npt.md` §7.1) | chain | 2 (NP = 0) / 3 (NP = 1) / 4 (interposed from L2, task 4.0) |
| 401h | AVIC_INCOMPLETE_IPI | — | never: VMCB02 has AVIC = 0 (SEC-6) | L0 | stop with a diagnostic (DEC-17) | — | chain | 2 |
| 402h | AVIC_NOACCEL | — | never: AVIC = 0 | L0 | stop with a diagnostic | — | chain | 2 |
| 403h | VMEXIT_VMGEXIT | — | never: L2 is never SEV-ES; a non-SEV-ES VMGEXIT is a VMMCALL (81h) | L0 | stop with a diagnostic | — | chain | 2 |
| 404h | PAGE_NOT_VALIDATED (#VC code, not in Table C-1) | — | never (SNP only) | L0 | stop with a diagnostic | — | chain | 2 |
| 406h | NOT_RESTARTABLE (#VC code, not in Table C-1) | — | never (Secure AVIC only) | L0 | stop with a diagnostic | — | chain | 2 |
| 407h | VMEXIT_PML_FULL | — | never: PML masked (CA112) | L0 | stop with a diagnostic | — | chain | 2 |
| F000_0000h | (Unused; "Reserved for Host") | — | never written by hardware | L0 | stop with a diagnostic | — | chain | 2 |
| VMEXIT_VC | (value not given by Vol2; SNP ReflectVC) | — | never (SNP only) | L0 | stop with a diagnostic | — | chain | 2 |
| −4 | VMEXIT_INVALID_PMC | — | never (SEV-ES/SNP PMC state) | L0 | stop with a diagnostic | — | chain | 2 |
| −3 | VMEXIT_IDLE_REQUIRED | — | never (SNP SMT protection) | L0 | stop with a diagnostic | — | chain | 2 |
| −2 | VMEXIT_BUSY | — | never (SNP) | L0 | stop with a diagnostic | — | chain | 2 |
| −1 | VMEXIT_INVALID | — | only through an L0 merge bug (B10) | L0 | caught by `Vcpu::run` before the router (`vcpu.rs:409`): it re-runs `invalid::check` on the selected block (VMCB02) with the host's limits and returns `VcpuError::Invalid`, so the vCPU stops with the named rule and L2 is never re-entered (DEC-17, `architecture.md` §10). Never reflected: the VMEXIT_INVALID L1 sees comes from VMCB12 validation (§5 step 5, §6.4), not from this route | — | chain | 2 (task 2.11) |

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
V_INTR_MASKING, VGIF_EN, VMSAVE-virt changed — `state-mapping.md` G-1, BK12):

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
| 81h VMMCALL | w2.1 | Under DEC-21 alone not strictly needed: an unintercepted VMMCALL is a hardware `#UD` in L2, and VMCB02's exception bits (= VMCB12's) route it exactly as `raise_in_l2(#UD)` would. Needed so pulzar's `PULZ` selectors can be served from L2 when L1 leaves VMMCALL unintercepted (DEC-21). Kept per SEC-2 (Issue 5). |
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
    // −1 (hardware VMEXIT_INVALID on VMCB02) never reaches this chain: `Vcpu::run`
    // tests the selected block's exit code before any callback (vcpu.rs:409), re-runs
    // invalid::check on it with the host's limits and stops the vCPU (DEC-17, B10, R5-04)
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
`state-mapping.md` BK2). Everything not listed keeps today's handling
(`exits/src/lib.rs:315-354`).

| Code | VMCB01 intercept | L0 action, in order | Ph |
|---|---|---|---|
| 72h CPUID | always (unchanged, `hv-core/src/main.rs:634`) | Fn8000_000A answered from `Advertised` (EAX host SvmRev, EBX = N, ECX = 0, EDX = host ∩ `ADVERTISABLE`); Fn8000_0001_ECX[SKINIT] ← 0; all else unchanged (§3.1) | 1 |
| 7Ah INVLPGA | always | svme = 0 → `#UD` (A2; hardware already raised `#UD` outside protected mode and `#GP` at CPL > 0). rAX at the effective address size (V-13). ECX = a: a = 0 → `invlpga rax, partition ASID`; 1 ≤ a < N → `invlpga rax, BASE + a − 1`; a ≥ N → no-op (§4.1). It is an L1 flush point (`nested-npt.md` §6.5): pending batch barrier + resync, flush-on-flush roots zapped. Step L1 | 1 (flush point 3) |
| 7Ch MSR — EFER | always (`INTERCEPTED_MSRS`) | read: 01.EFER with SVME ← svme; write: today's rules plus `current-state.md` S3 (`#GP` for SVME with virtual VM_CR.SVMDIS = 1, for an LMA change, for EnhancedTlbi unless advertised); SVME stored in svme, hardware SVME stays 1. svme 1 → 0: drop every slot's VMCB12 identity, set VMCB01's VMLOAD/VMSAVE/STGI/CLGI intercepts (so they `#UD` through L0); 0 → 1: clear them where VMSAVE-virt/VGIF exist (§3.3) | 1 |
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
| 60h INTR | L2 entry path (§5.1 step 4) and the VMRUN boundary (§5 step 6, A-19) | 0 | 0 | 0 | 0 | the not-yet-injected L2 event: `slot.l2_pending`, or 12.EVENTINJ on the first entry (BK36); else V = 0 |
| 61h NMI | same | 0 | 0 | 0 | 0 | same |
| 63h INIT | same (§7.6) | 0 | 0 | 0 | 0 | same |
| 40h + v | `raise_in_l2(v)` while handling an L2 exit, 12 intercepts v (the intercept is tested before combining, F12) | error code for vectors that have one, else 0 | `#PF`: fault address; else 0 | 0 (L0 raises no `#BP`/`#OF`/`#BR`) | 0, except a `#PF` derived from a hardware NPF data fault on the same instruction: 02's | the event in delivery at the triggering exit (02.EII) |
| 48h `#DF` | `raise_in_l2` combination produced `#DF`, 12 intercepts `#DF` (not the raised vector) | 0 | 0 | 0 | 0 | the event whose delivery was in progress (02.EII of the triggering exit), as hardware reports a `#DF` intercept taken while combining [APM2 §15.7.3 pp.531–532] |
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
| 2 | `architecture.md` §5 step 7, §4.2; DEC-15 | VMSAVE-virt for L2 is copied from VMCB12, but its execution-time checks (NP enabled, hypervisor 64-bit, SEV off) must be evaluated from L1's point of view and produce `#VMEXIT(VMLOAD/VMSAVE)` when they fail [APM2 §15.33.1 p.610]; VMCB02 always passes them (NP = 1, L0 64-bit). | `state-mapping.md` CA120 enables it only when 12.NP = 1 and L1 was in 64-bit mode at VMRUN; otherwise 82h/83h step (2) synthesizes the check-failure exit. |
| 3 | `architecture.md` §7.6 ("R_INIT → `#SX` into L1 when GIF = 1") | Correct only while L1 itself runs. An L1-level INIT that arrives while L2 runs, with VMCB12 not intercepting INIT and L1's VM_CR.R_INIT = 1, becomes `#SX` *in the guest*, i.e. in L2, and the INIT is consumed [Tbl.15-12 p.557; APM2 §15.21.8 p.557: "an INIT that asserts during guest execution will result in `#SX` being asserted within the guest"]. §7.6 would reset or redirect L1 instead. | 63h step (2): `raise_in_l2(#SX, 1)` (5Eh when 12 intercepts `#SX`). |
| 4 | `architecture.md` §7.3 (Static gate), §5.1 step 4, §7.4 | The Static gate ignores L2's interrupt shadow. A physical-level (L1-level) interrupt is not recognized during an interrupt shadow whatever V_INTR_MASKING says [APM2 §15.21.5; §8.1.4 p.245], so neither the `#VMEXIT(INTR)` nor the injection into L2 may happen while 02.INTERRUPT_SHADOW = 1; likewise NMIs "may be blocked for one instruction following an STI" [APM2 §15.13.2 p.543]. A V_IRQ window cannot be used when L2's IF = 0 (VINTR needs IF = 1). | 60h/61h: gate additionally on ¬02.INTERRUPT_SHADOW. To get control right after the shadowed instruction, send a self-IPI before the entry: the pending physical interrupt causes `#VMEXIT(INTR)` (L0_OWNED) as soon as the shadow ends; the gate then re-evaluates. Needs an architect decision. |
| 5 | DEC-21 and `architecture.md` §4.2 vs `risks-and-open-questions.md` OQ-4 (interim) and R-2; SEC-2 | DEC-21 says an unreflected L2 VMMCALL is `#UD` and pulzar's interface is not reachable from L2; OQ-4's interim answer serves pulzar's selectors and portal notifications from L2 when L1 does not intercept VMMCALL. Also, under DEC-21 alone VMMCALL need not be in `L0_REQUIRED_02` (hardware's own `#UD` is equivalent). | 81h implements DEC-21 with OQ-4's branch marked open; VMMCALL stays in `L0_REQUIRED_02` so either answer can be chosen without changing the masks. |
| 6 | DEC-14 table, NE-21/NE-22; DEC-05 (`CONDITIONAL` includes HLT) | IdleHltIntercept (vector-5 bit 6, A6h) is neither advertised nor given a masking rule. If it were ever advertised, VMCB02 could not produce A6h at all: VMCB02 always intercepts HLT and "if HLT and IDLE_HLT intercepts are both set, HLT wins" [Tbl.15-7 p.536] — IDLE_HLT would have to be synthesized from 78h. This is the one reason HLT is genuinely conditional. | A6h masked (`state-mapping.md` CA65); 78h step (2) specifies the synthesis for a future advertisement. |
| 7 | `architecture.md` §1 I-2 and §5 step 7 ("minus nothing") vs §7.6 | VMCB12's SMI and INIT bits are not carried into VMCB02, and bits outside `ACCEPTED` are masked, so VMCB02 ⊉ VMCB12. | `STRIP_02`, `ACCEPTED` (§A); `state-mapping.md` Issue 1. |
| 8 | `architecture.md` §4.1 (VMLOAD/VMSAVE: "resolve rAX to ordinary guest RAM (else `#GP(0)`)") vs §10 (operand in the chunk: VMLOAD reads zeros, VMSAVE writes dropped) | The two sections disagree, and §4.1's `#GP(0)` would make the emulated path differ from the VMSAVE-virt hardware path, which simply accesses whatever the address maps to (and whose chunk writes L0's NPF path steps over). Architecturally the only fault is the alignment/PA-width `#GP` (V-08). | §D follows §10 for both paths; 82h/83h (L2) likewise. |
| 9 | `nested-npt.md` §7.3 (L0-owned fault classes), §2.2 (write-tracked: "readable 4 KiB leaf, write denied") | No class covers an L2 *write* to an L1 page L0 write-tracks (an L1 NPT table page or an MSRPM page that L1 maps into L2), with 12.NP = 1 (the composed leaf is read-only because of tracking) or 12.NP = 0 (the partition NPT answers `Outcome::Tracked`). Without it the fault would loop or be misclassified. | 400h: perform L2's write on the real page (decoding through L2's paging, atomics as in §6.4) and call `Composer::written`, then step L2. |
| 10 | `architecture.md` §6.1 step 1 (nRIP "VMCB02's; 0 when hardware wrote 0"; decode bytes "VMCB02's") | For exits L0 synthesizes (§5 step 6, §5.1 step 4, §7.5) there is no hardware exit: VMCB02's nRIP, decode count and EXITINFO fields belong to the previous exit and would leak stale values (gotcha 20). | §E fixes the values per synthesized code. |
| 11 | `architecture.md` §6.2 step 3, §6.3 | Moving a valid EXITINTINFO into `slot.l2_pending` loses the return address of a software event (TYPE 4, TYPE 3 vector 3/4), which the re-injection needs in nRIP (gotcha 21) and which non-instruction exits do not provide (nRIP = 0). The L1 path computes it (`Pending::needs_next_rip` + `emulate::next_rip`, `exits/src/lib.rs:292-307`); the L2 path needs the same, decoding through L2's view. | 60h/61h and every L0-handled exit: record the next RIP with the event (`state-mapping.md` BK21, CA126). |
| 12 | `hot-path.md` §3.2 (comment "fallthrough: handle(code) — L0-owned codes: INTR, NMI, SMI, INIT") | `Handle` is also reached by 72h CPUID and 7Fh SHUTDOWN whenever VMCB12 does not intercept them (they are in `L0_REQUIRED_02` but not in `CONDITIONAL`). | §A dispatch list. |
| 13 | DEC-10 (cached composed MSRPM) with A-23; `architecture.md` §6.2 step 1 ("existing handlers are reused") | Once the composed map is cached, L1 may clear a bit in its MSRPM while L2 runs, so the 7Ch evaluator can decide "emulate" for an MSR that L0 does not virtualize. Today's fallback for such MSRs (`passthrough`, the physical register) is wrong for the VMLOAD-set MSRs (FS/GS base, KernelGsBase, STAR/LSTAR/CSTAR/SFMASK, SYSENTER_*): while L0 runs, the physical registers hold the host snapshot (`vcpu/src/switch.rs:243-247`, `hot-path.md` §2), the guest values live in VMCB01. | 7Ch → `state-mapping.md` MS20: VMLOAD-set MSRs are emulated against VMCB01's fields. |

### Resolution in the core documents (2026-09-29)

| # | Resolved in |
|---|---|
| 1 | `architecture.md` §2 (`Route.high` removed) |
| 2 | `architecture.md` §4.2, §5 step 7; DEC-15 |
| 3 | `architecture.md` §7.6 (R_INIT → `#SX` in L2 while L2 runs) |
| 4 | `architecture.md` §7.3 ("L2's interrupt shadow": exit to L1 ignores it, injection into L2 waits) |
| 5 | DEC-21 amended to the OQ-4 interim rule; `architecture.md` §4.2 |
| 6 | DEC-14 (IdleHltIntercept masked) |
| 7 | `architecture.md` I-2, §5 step 7, SEC-2 |
| 8 | `architecture.md` §4.1, §10; DEC-15 (non-RAM operands: zeros / dropped writes) |
| 9 | `nested-npt.md` §7.3 (untrack + flush-on-flush in phase 3) |
| 10 | `architecture.md` §6.1 (`ExitInfo`; synthesized exits nRIP 0, count 0); `hot-path.md` §3.3 |
| 11 | `architecture.md` §2 (`L2Pending` carries next RIP), §6.2 step 3; phase 3 task 3.4b |
| 12 | `hot-path.md` §3.2 comment |
| 13 | DEC-10 (VMLOAD-set MSRs emulated against VMCB01, never the physical register); `architecture.md` §2 |
