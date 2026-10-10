---

## Appendix A — Coverage matrix

Row ids are those of `exit-routing.md` (exit codes) and `state-mapping.md`
(CA, SA, MS, BK, NE/SEC). "UT" = host unit tests of §6 only.

**Totals.**

| Source | Rows | Covered by probe/real-L1 tests | Covered by unit tests only | Deliberately untested |
|---|---|---|---|---|
| `exit-routing.md` main table | 181 | 169 | 10 (unproducible by construction) | 2 (no safe stimulus) — both still covered by UT-NST-ROUTE-2 |
| `state-mapping.md` Table 1 (CA) | 161 | 161 (CA36 structurally only) | — | — |
| Table 2 (SA) | 121 | 121 | — | — |
| Section A (MS) | 21 | 21 | — | — |
| Section B (BK) | 38 | 36 | 1 (BK15 release path) | 1 (BK14) |
| Section C (NE-1…NE-24, SEC-1…SEC-10) + NE-25 | 35 | 35 | — | — |
| `architecture.md` §1 invariants | 9 | 9 (Appendix B) | — | — |

### A.1 Exit codes (`exit-routing.md`)

| Codes | Tests |
|---|---|
| 00h, 02h–04h, 10h, 12h–14h | CORE-X-CR-01, CORE-X-CR-03 (10h), CORE-X-UNINT-01 |
| 01h, 05h–07h, 09h–0Fh, 11h, 15h–17h, 19h–1Fh | CORE-X-CR-02 (`#UD` precedes the intercept) |
| 08h, 18h | CORE-X-CR-01 (reflect), EVT-CR8-02 (conditional branch), EVT-CR8-03 (conditional bit reflected) |
| 20h–23h, 26h, 27h, 30h–33h, 36h, 37h | CORE-X-DR-01 |
| 24h, 25h, 34h, 35h | CORE-X-DR-02 |
| 28h–2Fh, 38h–3Fh | CORE-X-DR-03 |
| 40h, 43h–45h, 47h, 4Ah–4Ch, 50h, 51h, 53h | CORE-X-EXC-01, CORE-DA-01 |
| 41h | CORE-X-EXC-01, CORE-RAISE-02, EVT-DBG-02, EVT-DBG-03 |
| 46h | CORE-X-EXC-01, CORE-X-CR-02, CORE-X-DR-02/03, CORE-L2SVM-02, CORE-L2SVM-08 |
| 48h | CORE-X-EXC-01 (hardware), UT-NST-EVT-3 (synthesized combination) |
| 4Dh | CORE-X-EXC-01, CORE-RAISE-01, CORE-MSR-02 |
| 4Eh | CORE-X-EXC-01, CORE-EII-01 |
| 55h | CORE-X-EXC-01 (Ph 5, CET hosts) |
| 42h, 49h | CORE-MASK-01 |
| 4Fh, 54h, 56h–5Dh, 5Fh | CORE-X-EXC-02 (never produced; 02 bits as 12's) |
| 52h | **untested** (§A.7) — UT-NST-ROUTE-2 |
| 5Eh | EVT-INIT-02 |
| 60h | CORE-INTR-01…03, CORE-HLT-02, CORE-A19-01/02, EVT-GATE-01…05, EVT-SHADOW-01/02, EVT-VMUX-01, EVT-HLT-01, EVT-STORM-01, B3 |
| 61h | CORE-NMI-01, EVT-NMI-01…04, EVT-HLT-04 |
| 62h | CORE-DESTR-02 |
| 63h | EVT-INIT-01…03 (synthesized), CORE-DESTR-02 (hardware form) |
| 64h | EVT-VIRQ-04, EVT-VMUX-01/02 |
| 65h | CORE-X-CR-04 |
| 66h–71h, 73h, 76h, 79h, 7Dh | CORE-X-MISC-01, CORE-X-UNINT-01 (not 76h) |
| 72h | CORE-X-CPUID-01, B1, B2, B8 |
| 74h | CORE-X-MISC-01, EVT-NMI-02, EVT-NMI-03 |
| 75h | CORE-X-SWINT-01 |
| 77h | CORE-X-MISC-01, CORE-PAUSE-01/02 |
| 78h | CORE-HLT-01/02, EVT-HLT-01…05, CORE-MASK-01 (IDLE_HLT masked), SURF-GIF-03 (L1 side) |
| 7Ah | CORE-L2SVM-02, CORE-L2SVM-07; L1 side SURF-INVLPGA-01/02 |
| 7Bh | CORE-X-IOIO-01…06 |
| 7Ch | CORE-X-MSR-01…07, CORE-MSR-02 |
| 7Eh | **untested** (§A.7) — UT-NST-ROUTE-2 |
| 7Fh | CORE-SHUT-01, CORE-DESTR-03, UT-NST-EVT-3 (synthesized) |
| 80h | CORE-X-L3-01, RL-7.6; L1 side SURF-VMRUN-*, SURF-NE-* |
| 81h | CORE-L2SVM-09, CORE-RUN-01 (report channel); L1 side SURF-VMMCALL-01…03 |
| 82h, 83h | CORE-L2SVM-01…05; L1 side SURF-VMLS-01…04 |
| 84h, 85h | CORE-L2SVM-02, CORE-L2SVM-06, EVT-L2GIF-01/02, EVT-VGIF-01; L1 side SURF-GIF-01/02 |
| 86h | CORE-L2SVM-08; L1 side SURF-SKINIT-01 |
| 87h, 89h–8Eh | CORE-X-MISC-01 |
| 88h | CORE-X-SWINT-01 |
| 8Fh–9Fh, A5h, A6h, A7h–BFh | CORE-MASK-01 |
| A0h–A3h | CORE-X-MISC-01 (SKIP where the feature is absent) |
| A4h | CORE-X-MISC-01 (TlbiCtl advertised) / CORE-MASK-01 (not advertised) |
| 400h | NPT-L1F-01…08, NPT-L0-01…08, NPT-NP0-01, NPT-EII-01, CORE-L2SVM-05, FUZZ-NPT, B4 |
| 401h | CORE-DESTR-02 (injected) |
| 402h, 403h, 404h, 406h, 407h, F000_0000h, VMEXIT_VC, −4, −3, −2 | UT-NST-ROUTE-3 only (§A.7) |
| −1 | CORE-DESTR-01 |

### A.2 `state-mapping.md` Table 1 (control area)

| Rows | Tests |
|---|---|
| CA1, CA2 | CORE-X-CR-01…03, EVT-CR8-02/03, CORE-MASK-02, CORE-NW-01 |
| CA3, CA4 | CORE-X-DR-01…03, CORE-NW-01 |
| CA5 | CORE-X-EXC-01/02, CORE-MASK-01 |
| CA6 | CORE-INTR-01…03, EVT-GATE-*, CORE-MASK-02 |
| CA7 | CORE-NMI-01, EVT-NMI-01…05, SURF-NE-20 |
| CA8, CA9 | CORE-MASK-02 (stripped from 02), EVT-INIT-01…03 (CA9 decides the L1-level INIT) |
| CA10 | EVT-VIRQ-04, EVT-VMUX-01 |
| CA11 | CORE-X-CR-04 |
| CA12–CA19, CA21–CA23, CA25, CA28, CA31, CA35 | CORE-X-MISC-01, CORE-X-UNINT-01 |
| CA20 | CORE-X-MISC-01, CORE-TSC-01 |
| CA24 | CORE-X-CPUID-01 |
| CA26 | CORE-X-MISC-01, EVT-NMI-02/03 |
| CA27 | CORE-X-SWINT-01 |
| CA29 | CORE-X-MISC-01, CORE-PAUSE-01 |
| CA30 | CORE-HLT-01/02, EVT-HLT-* |
| CA32 | CORE-L2SVM-07 |
| CA33 | CORE-X-IOIO-01…04 |
| CA34 | CORE-X-MSR-01…05 |
| CA36 | CORE-MASK-02 and CORE-NW-01 (bit carried; the exit itself untested, §A.7) |
| CA37 | CORE-SHUT-01, CORE-DESTR-03 |
| CA38 | SURF-NE-13, CORE-X-L3-01 |
| CA39 | CORE-L2SVM-09 |
| CA40, CA41 | CORE-L2SVM-01…05 |
| CA42, CA43 | CORE-L2SVM-06, EVT-L2GIF-01, EVT-VGIF-01 |
| CA44 | CORE-L2SVM-08 |
| CA45, CA47–CA52 | CORE-X-MISC-01 |
| CA46 | CORE-X-SWINT-01 |
| CA53–CA58 | CORE-MASK-01, SURF-NE-22 |
| CA59–CA62 | CORE-X-MISC-01 |
| CA63 | CORE-X-MISC-01 / CORE-MASK-01, SURF-NE-21 |
| CA64–CA67 | CORE-MASK-01, SURF-NE-22 |
| CA68, CA69 | CORE-PAUSE-01/02, SURF-NE-21, CORE-NW-01 |
| CA70 | CORE-X-IOIO-01…06, SURF-NE-14, CORE-NW-01 |
| CA71 | CORE-X-MSR-01…07, SURF-NE-14, CORE-NW-01 |
| CA72 | CORE-TSC-01, CORE-MSR-02 (MS7, MS8), CORE-SEC-01 |
| CA73 | CORE-ASID-01, SURF-NE-15, NPT-FLUSH-01 |
| CA74 | CORE-TLB-01…03, CORE-L2SVM-07, CORE-EPOCH-01, NPT-TIGHT-01 |
| CA75, CA76 | CORE-ERAP-01 |
| CA77, CA81, CA84, CA87, CA91, CA95, CA97, CA98, CA111, CA113, CA123, CA125 | CORE-MASK-01, CORE-NW-01 |
| CA78 | CORE-SA-01/02, EVT-VIRQ-01/02, EVT-CR8-01…03 |
| CA79 | EVT-VIRQ-01…05, EVT-VMUX-01/02, EVT-L2GIF-01 |
| CA80 | EVT-VGIF-01, CORE-FIX-01, SURF-VMRUN-05 |
| CA82, CA83 | EVT-NMI-05, EVT-L2GIF-01 |
| CA85, CA86, CA94 | EVT-VIRQ-01…03 |
| CA88 | CORE-SEC-01, EVT-GATE-04/05, EVT-CR8-02 |
| CA89 | EVT-VGIF-01, SURF-NE-21 |
| CA90 | SURF-NE-20, EVT-NMI-05 |
| CA92, CA93, CA104–CA109, CA112, CA114, CA116, CA119, CA121, CA122, CA129–CA160 | SURF-NE-22, CORE-NW-01 |
| CA96 | EVT-SHADOW-01…04, SURF-VMRUN-05 |
| CA99–CA102 | every reflect (REFLECT-OK), INVALID-OK, CORE-EII-01/02, CORE-A19-01, CORE-RAISE-01 |
| CA103 | SURF-NE-18, SURF-NE-18L, CORE-SEC-01 |
| CA110 | SURF-NE-21, MP-05 |
| CA115 | CORE-NW-01 |
| CA117 | CORE-INJ-01…06, SURF-NE-16, CORE-A19-01 |
| CA118 | SURF-NE-18, CORE-SEC-01, NPT-FMT-01, NPT-ROOT-* |
| CA120 | CORE-L2SVM-04/05, SURF-NE-21 |
| CA124 | CORE-CLEAN-01…03 |
| CA126 | CORE-INJ-04/05, CORE-DA-01, NPT-EII-01 |
| CA127, CA128 | CORE-DA-01, CORE-X-EXC-01 (`#PF` bytes) |
| CA161 | CORE-NW-01 |

### A.3 Table 2 (state-save area)

| Rows | Tests |
|---|---|
| SA1–SA16 | CORE-SA-01/02, SURF-NE-12 (SA6), SURF-NE-23 |
| SA17–SA24, SA29–SA32, SA37–SA40 | CORE-VMLS-L2-01, CORE-NW-01 |
| SA25, SA26, SA33, SA34, SA41, SA43, SA45, SA58, SA66, SA84, SA92, SA94, SA112, SA121 | CORE-NW-01 |
| SA27, SA28, SA35, SA36 | CORE-SA-01/02 |
| SA42 | CORE-SA-02, SURF-NE-23 |
| SA44 | CORE-SA-01/02, CORE-MSR-02 (MS1), SURF-NE-06/11/12 |
| SA46–SA57, SA67–SA69 | CORE-NW-01, CORE-MSR-02 (MS21: PMC shared live state) |
| SA59–SA61 | CORE-SA-01/02, SURF-NE-07/08/09/12/19/24 |
| SA62, SA63 | CORE-SA-01/02, CORE-FIX-01, SURF-NE-10 |
| SA64 | CORE-SA-01/02, EVT-DBG-02/03, SURF-VMRUN-05/06 |
| SA65, SA70, SA74 | CORE-SA-01/02, CORE-FIX-01, SURF-VMRUN-01 (SA74) |
| SA71–SA73 | CORE-CET-01, SURF-NE-17, CORE-NW-01 (no CET) |
| SA75–SA82 | CORE-VMLS-L2-01, CORE-X-MSR-06 (MS20) |
| SA83 | CORE-SA-01/02, CORE-FIX-01, CORE-X-EXC-01 (`#PF` CR2 rules) |
| SA85 | CORE-SA-01, CORE-SA-03, CORE-SA-04, SURF-NE-18, NPT-MT-01 |
| SA86–SA91, SA95–SA111, SA113–SA120 | CORE-NW-01, SURF-NE-22 (LBR/IBS masked) |
| SA93 | CORE-SPEC-01 (DEC-28 option (c)) |

### A.4 Section A (MSRs) and Section B (bookkeeping)

| Rows | Tests |
|---|---|
| MS1–MS19, MS21 | CORE-MSR-02 (one sub-case each), CORE-X-MSR-01/03/04/05 |
| MS9 | CORE-SPEC-01 |
| MS20 | CORE-X-MSR-06 |
| BK1 | REFLECT-OK everywhere, EVT-INIT-01/03, STRESS-04, UT-NST-LVL-1 |
| BK2–BK5 | SURF-EFER-01/04, SURF-VMCR-02/03, SURF-HSAVE-01, SURF-MSRRESET-01, SURF-GIF-01/02 (`fallbacks`), CORE-MSR-02 (MS2, MS3) |
| BK6, BK7 | SURF-VMRUN-01, SURF-VMRUN-07, REFLECT-OK |
| BK8, BK13 | EVT-GATE-01…05, CORE-INTR-01/02 |
| BK9 | SURF-VMRUN-06, EVT-DBG-01 |
| BK10 | CORE-SLOT-01/02 |
| BK11 | SURF-CPUID-02, HEALTH |
| BK12 | CORE-MASK-02 |
| BK14 | **untested** (§A.7) |
| BK15 | MP-09 (allocation at join); release path UT-VCPU-1 only |
| BK16 | CORE-SLOT-02/03, CORE-EPOCH-01, SURF-EFER-04, EVT-INIT-01 |
| BK17 | CORE-CLEAN-01…03, SURF-VMRUN-04 |
| BK18 | CORE-X-MSR-04, CORE-X-MSR-07 |
| BK19 | CORE-X-IOIO-05/06 |
| BK20 | NPT-ROOT-01/02, NPT-POOL-02 |
| BK21 | CORE-EII-02, NPT-EII-01 |
| BK22 | EVT-VMUX-01/02, EVT-L2GIF-01 |
| BK23 | CORE-L2SVM-06, EVT-L2GIF-01/02 |
| BK24 | CORE-SA-03/04, NPT-* |
| BK25 | EVT-GATE-04/05, EVT-CR8-02 |
| BK26 | EVT-VGIF-01 |
| BK27 | EVT-NMI-05 |
| BK28 | CORE-X-CR-01 (E1 with/without DecodeAssists), CORE-DA-01 |
| BK29, BK31 | EVT-NMI-02/03 |
| BK30 | CORE-L2SVM-04/05 |
| BK32 | CORE-MSR-02 (MS1), CORE-L2SVM-02 |
| BK33 | NPT-FLUSH-01 |
| BK34 | CORE-L2SVM-07 |
| BK35 | CORE-SPEC-01 (under option (c) the fold is never armed; the fold itself only if task 6.6b adopts option (b), then BN-SPEC) |
| BK36 | CORE-A19-01 |
| BK37 | CORE-FIX-01 (H2 snapshots of both blocks), UT-VCPU-2 |
| BK38 | CORE-CLEAN-03, CORE-TLB-01 |

### A.5 Section C (nested-entry rules) and SEC rules

| Rule | Tests |
|---|---|
| NE-1 | SURF-UD-01 |
| NE-2 | SURF-UD-02 |
| NE-3 | SURF-VMRUN-01, SURF-VMRUN-03 |
| NE-4 | SURF-VMRUN-02, HW-P1 |
| NE-5 … NE-25 | SURF-NE-05 … SURF-NE-25 (one test per rule; NE-18 also SURF-NE-18L) |
| SEC-1 | SURF-NE-05, SURF-VMLS-04, CORE-X-IOIO-06, CORE-L2SVM-03, NPT-L1F-08, FUZZ-* with the canary map |
| SEC-2 | CORE-MASK-02, CORE-SEC-01 |
| SEC-3 | CORE-X-MSR-05, SEC audit |
| SEC-4 | CORE-SEC-01, SEC audit |
| SEC-5 | CORE-ASID-01 |
| SEC-6 | SURF-NE-21/22, CORE-MASK-01 |
| SEC-7 | CORE-SEC-01 |
| SEC-8 | CORE-TSC-01, CORE-MSR-02 (MS7) |
| SEC-9 | SEC audit at every install, NPT-SIZE-01, NPT-TRK-*, FUZZ-NPT |
| SEC-10 | SEC audit, CORE-DESTR-01 (the verdict names the rule) |

### A.6 Phase-document items without a state-mapping or exit-routing row

| Item | Tests |
|---|---|
| phase 0.1 (VM_HSAVE_PA in all configurations) | SURF-HSAVE-01, OFF-05 |
| phase 0.4 (switch), 0.5 (auxiliary blocks), 0.6 (caller audit) | REG-2, UT-VCPU-*, CORE-FIX-01, CORE-VMLS-L2-01, CORE-MSR-02 (MS10/MS12 use L1's TSC domain) |
| phase 1.7 / §7.2 (GIF terms) | SURF-GIF-01…03, EVT-INIT-04 |
| DEC-18 / task 5.1 (interposed MMIO from L2) | NPT-L0-06, RL-HV-2 |
| DEC-20 (HLT park) | CORE-HLT-02, EVT-HLT-* |
| DEC-25 / `nested-npt.md` §8 (pools) | NPT-POOL-01…03, MP-11 |
| R-2 | RL-R2, the `l1-preebs` synthetic reproduction |
| R-6 / OQ-12 | HW-P5, MP-05 |
| R-8 | EVT-STORM-03, STRESS-03 |

### A.7 Rows deliberately left without an integration test

| Row | Why | What covers it instead |
|---|---|---|
| 52h `#MC` | no stimulus exists that is safe on a live machine (no architectural machine-check injection; vendor error-injection MSRs differ per family and poison real state); L0 intercepts no `#MC` (§8.5), so the path is the plain bitmap | UT-NST-ROUTE-2; CORE-MASK-02 shows the bit carried |
| 7Eh FERR_FREEZE | needs the legacy FERR#/IGNNE# external logic with CR0.NE = 0, which the reference platforms do not provide; plain bitmap row | UT-NST-ROUTE-2; CORE-MASK-02 |
| 402h–404h, 406h, 407h, F000_0000h, VMEXIT_VC, −2, −3, −4 | cannot be produced by construction: VMCB02 never enables AVIC, SEV-ES, SNP or PML (SEC-6) and F000_0000h is never written by hardware; forcing each through H5 `OverrideNextExitCode` would cost one AP per code for the same compare-chain branch that 401h already exercises end to end (CORE-DESTR-02) | UT-NST-ROUTE-3 (every code), CORE-DESTR-02 (401h as the representative) |
| BK14 `route.high` | the field was removed (`exit-routing.md` Issue 1, resolved in `architecture.md` §2); the row describes nothing | — |
| BK15 release of VMCB02 frames | a vCPU is never released while the machine runs | UT-VCPU-1 |
| "L2 walk write into the chunk → `raise_in_l2(#PF)`" (`nested-npt.md` §7.3, 400h) | unreachable while the chunk reads as zeros: a zero entry is not present, so the walk faults before any write (see the last section) | UT-NST-NPF-2 |

---

## Appendix B — Invariants (`architecture.md` §1)

| Invariant | Tests |
|---|---|
| I-1 hardware runs only VMCB01 or L0-built VMCB02; no L1 address used as host-physical except a proven IOPM | SEC audit (SEC-1, SEC-4), CORE-X-IOIO-06, SURF-NE-05, FUZZ-* (canary map) |
| I-2 VMCB02 intercepts ⊇ required; MSRPM02 ⊇ MSRPM01 ∪ (MSR_PROT ? MSRPM12 : ∅) | CORE-MASK-02, CORE-X-MSR-05, SEC audit |
| I-3 composed leaves ⊆ both levels | SEC audit at install, NPT-SIZE-01, NPT-TRK-01…05, MP-03, NPT-TIGHT-01, FUZZ-NPT/CONC |
| I-4 VMCB01 changes during L2 only in the named ways | CORE-FIX-01 (snapshot comparison), CORE-VMLS-L2-01, CORE-MSR-02 (MS7/MS8) |
| I-5 one GPR set and one VMLOAD set | CORE-GPR-01, CORE-VMLS-L2-01 |
| I-6 L2 exits never reach L1-only code | CORE-RUN-03 (L1 census unchanged), UT-EXITS-1 |
| I-7 L1's and L2's event records exchange only architecturally | CORE-EII-02, CORE-INTR-01 (vector not consumed), EVT-GATE-03, EVT-STORM-01/02 |
| I-8 V_INTR_MASKING = 1 in every VMCB hardware runs | CORE-SEC-01 |
| I-9 composed table pages never reused while reachable | UT-NPT-12, NPT-POOL-01, MP-11, SEC audit, canary map |
