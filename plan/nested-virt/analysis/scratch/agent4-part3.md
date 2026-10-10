### 2.3 Suite "core" (phase 2)

L2 runs, without nested paging unless a row says NP = 1 (those rows join the
gate in phase 3). The suite covers the entry and exit machinery, every
intercept class reflected when L1 intercepts it and handled when it does not,
the L1-virtual MSRs as L2 sees them, the L2 SVM instructions, events at their
phase-2 depth, slots and clean bits, ASIDs, TLB control and TSC composition.
Rows marked Ph 4/5/6 belong to later gates but live here because they test the
same fields.

#### 2.3.1 Entry, writeback and the VMCB01 fix-up

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-RUN-01 | 2 | A | `T-VMCB`, `P64` | L2 computes a software CRC-32 over 1 MiB of its memory 16 times, stores it, reports | result equals L1's own computation; 12.EXITCODE = 81h; 12.RIP = the `vmmcall`; 12.nRIP = RIP + 3; 12.RAX = the report word; 12.EII.V = 0; REFLECT-OK | §5, §6.1, 81h reflect |
| CORE-RUN-02 | 2 | A | `T-VMCB` with each payload `P64U`, `PCMP`, `PPAE`, `PLEG`, `PP32`, `PR16`, `PPR` (+`#PF` intercept), `PV86` | the same computation in each mode | correct result in every mode; 12.CR0/CR4/EFER/CS.attributes after the reflect equal what was loaded (L2 changed none) | modes of SA44/SA59/SA61/SA6; NE-23/24 acceptance |
| CORE-RUN-03 | 2 | A | `T-VMCB`, `P64` | 10⁶ report/resume round trips (L1 resumes L2 with RIP = 12.nRIP each time) | L2's counter = 10⁶; after every reflect all VMCB12 bytes L1 did not change are unchanged except the defined outputs (EXITCODE, E1, E2, EII, nRIP, DA, EVENTINJ.V) and the save-area fields L2 changed (RIP, RAX); **[H]** the L1 exit census (H1) grew by exactly 10⁶ exits of code 80h and nothing for 81h — L2 exits never reach L1-only code | steady state, G-1, I-6 |
| CORE-SA-01 | 2 | A | `T-VMCB` with distinctive values: ES/SS/DS/CS selectors whose GDT descriptors differ from the VMCB12 hidden state (base, limit, attributes); GDTR, IDTR limits and bases; CR0, CR2, CR3, CR4, DR6 = 0xFFFF_0FF1, DR7 = 0x401 (L0 of DR0, DR0 = an unused address), RFLAGS with DF and AC, RIP, RSP, RAX; V_TPR = 7 | L2's first instructions: store RAX, RSP, `lea` of its RIP; `pushf`; `sgdt`, `sidt`; `mov` from CR0, CR2, CR3, CR4, DR6, DR7, CR8; segment-relative loads that reveal the hidden base; a load at the hidden limit + 1; a write through a read-only hidden DS attribute (`PP32`); `rdmsr` EFER; `rdmsr` PAT | every value equals VMCB12's (CR8 = V_TPR = 7); the DS-relative load returns memory at the VMCB12 base (not the GDT's); limit + 1 faults (`#GP`/`#SS`); the read-only write faults `#GP(0)`; EFER read = 12.EFER (SVME = 1, via MS1); PAT read = 01.G_PAT (L1's PAT) for NP = 0 and = 12.G_PAT for NP = 1 (Ph 3) | SA1–SA16, SA27, SA28, SA35, SA36, SA42, SA44, SA59–SA65, SA70, SA74, SA83, SA85, CA78 |
| CORE-SA-02 | 2 | A | `T-VMCB`, `P64`; VMCB12 pre-filled | L2 loads new ES/DS/SS (new descriptors), a new CS by far return, `lgdt`, `lidt`, toggles CR0.TS and CR0.AM, loads a new CR3, toggles CR4.PGE, writes CR2 = 0xC2C2_0000_0000_1000, DR6 = 0xFFFF_0FF2, DR7 = 0x404, `popf` with DF, sets RSP, `wrmsr` EFER toggling NXE, CR8 = 9, goes to CPL 3 by `iretq`, reports from CPL 3 | 12 holds every new value: segments (selector, attributes in VMCB format, limit, base), GDTR, IDTR, CR0, CR2, CR3, CR4, DR6, DR7, RFLAGS, RIP, RSP, RAX, CPL = 3 (byte 4CBh), EFER with the new NXE and SVME = 1, V_TPR = 9; **L1 after `VMRUN`**: CR2 = 0xC2C2_0000_0000_1000 and DR6 = 0xFFFF_0FF2 (L2's values persist, A-12), DR7 = 0x400, L1's CR0/CR3/CR4/EFER/GDTR/IDTR/segment selectors/RSP unchanged | SA1–SA16, SA27, SA28, SA35, SA36, SA42, SA44, SA59–SA65, SA70, SA74, SA83; CA78 writeback; G-4 |
| CORE-SA-03 | 2 | A | NP = 0 | L2 `wrmsr` PAT = 0x0006_0406_0007_0406, reports | 12.G_PAT bytes unchanged (no gPAT with NP = 0, SA85 Issue 8); L1 `rdmsr` PAT = the new value (E8); **[H]** VMCB01 snapshot G_PAT = new | SA85 (NP = 0), MS6 |
| CORE-SA-04 | 3 | A | NP = 1 | L2 `wrmsr` PAT = new value, reports | 12.G_PAT = new (A-11, P-4); L1's PAT unchanged; **[H]** H1 roots created unchanged (01.G_PAT is part of `RootKey` and did not change) | SA85 (NP = 1), MS6 |
| CORE-NW-01 | 2 | P | VMCB12: every byte not written by the emulated `#VMEXIT` pre-filled with `0xA5` (reserved ranges) or holding L1's value (fields) — control 000h–067h except the written V_TPR/V_IRQ bits of 060h, 068h bits 63:1, 090h–0C7h except EVENTINJ.V, 0E0h–3FFh; save area FS, GS, LDTR, TR (all four words), GDTR/IDTR selector and attribute words, 4A0h–4CAh, 4CCh–4CFh, 4D8h–53Fh, 540h–547h, 580h–5D7h, 5E0h–5F7h (when CET is not in L1's view), 600h–667h, 668h (NP = 0), 670h–FFFh | one reflect (81h) | every pre-filled byte unchanged (`architecture.md` §6.1 step 1 "reserved bytes left as L1 wrote them", B3; `hot-path.md` §3.3 CPL written as a byte). Also run in hardware mode, informational: the oracle reports what the real CPU does with reserved bytes | every "nw" cell of Table 1 and Table 2: CA1–CA77, CA81, CA84–CA95, CA97, CA98, CA103–CA116, CA118–CA125, CA129–CA161; SA17–SA41, SA43, SA45–SA58, SA66–SA69, SA71–SA73 (no CET), SA75–SA82, SA84, SA86–SA121 |
| CORE-FIX-01 | 2 | A | L1 sets DF = 1, a known CR2 and DR6 before `VMRUN` | one reflect | L1 RIP/RAX/DR7 per REFLECT-OK; DF still 1 (L1's RFLAGS restored); CR2/DR6 = L2's; **[H]** VMCB01 snapshot: RIP = next RIP, RAX = GPA, DR7 = 0x400, CR2 = 02.CR2, DR6 = 02.DR6, RFLAGS.RF = 0, INTERRUPT_SHADOW = 0, V_GIF = 0 (VGIF hosts), clean bits of DRx, CR2, TPR cleared; G_PAT unchanged with NP = 1; compared with a VMCB01 snapshot taken before the `VMRUN`, no other field differs except the VMLOAD set (I-4) | `architecture.md` §6.1 step 2, SA62–SA65, SA74, SA83, CA80, CA96, B4–B6, I-4, BK37 |
| CORE-GPR-01 | 2 | A | L1 loads RBX, RCX, RDX, RSI, RDI, RBP, R8–R15 with values A before `VMRUN` | L2 checks it sees A in all 14 at entry, sets them to B, reports | L2 saw A; after `VMRUN` L1 sees B in the 14 registers, RAX = GPA, RSP = its own | I-5, `hot-path.md` §7 |
| CORE-VMLS-L2-01 | 2 | A | L1 `VMLOAD`s set A; VMCB12's FS/GS/TR/LDTR/STAR/LSTAR/CSTAR/SFMASK/KernelGsBase/SYSENTER fields hold B ≠ A | L2 `rdmsr` of the eight MSRs, `str`, `sldt`, an FS-relative load; then `wrmsr` C into the MSRs, `lldt`/`ltr` new selectors, reports | L2 read A (the live registers, not VMCB12's B); after `VMRUN` L1 reads C live; 12's fields still B; L1 `VMSAVE` stores C; **[H]** VMCB01 snapshot holds C, VMCB02's copies are 0 | DEC-04, I-5, SA17–SA24, SA29–SA32, SA37–SA40, SA75–SA82 (shared rows), B6 |
| CORE-SPEC-01 | 2 | A | host with SPEC_CTRL (Fn8000_0008 EBX IBRS/STIBP/SSBD); L1 `wrmsr` SPEC_CTRL = STIBP | L2 `rdmsr` SPEC_CTRL; `wrmsr` SSBD; reports | L2 read STIBP; after `VMRUN` L1 reads SSBD; 12.SPEC_CTRL (6E0h) unchanged; no L2 7Ch exit (**[H]** H1); **[H]** VMCB02 at nested entry SPEC_CTRL = STIBP, VMCB01 snapshot after the reflect = SSBD; Fn8000_000A_EDX[20] = 0 | DEC-28 option (c), SA93, MS9 |
| CORE-ERAP-01 | 2 | P, H | ERAPS host (RM-3); on other hosts the same assertions with every bit 0 | `RUN` twice; second with 12.CLEAR_RAP = 1 and 12.ALLOW_LARGER_RAP = 1 | **[H]** 02.CLEAR_RAP = 1 on the first L2 entry after each nested entry, 0 on later L2 entries unless 12 requests it; 02.ALLOW_LARGER_RAP = 0; VMCB01 CLEAR_RAP = 1 on the first L1 entry after each reflect | DEC-30, CA75, CA76 |
| CORE-CET-01 | 5 | A | CET/SHSTK in L1's view; `T-VMCB` with CR4.CET, S_CET.SH_STK_EN, SSP, ISST_ADDR | L2 `rdmsr` S_CET, `rdsspq`, a `call`/`ret` pair, `incsspq 1`, reports | values equal 12's at entry; after the reflect 12.SSP = L2's new SSP, S_CET and ISST as loaded; L2 `wrmsr` PL0_SSP visible to L1 afterwards (shared live state) | task 5.7, SA71–SA73, NE-17 |

#### 2.3.2 Exits L1 intercepts: reflect, and the unintercepted counterpart

Common expectation for every reflected hardware exit ("std" in
`exit-routing.md`): 12.EXITCODE = the code; E1/E2 as stated; 12.EII.V = 0
unless an event was in delivery; 12.nRIP = the next instruction's address for
codes where NRIPS defines it ([APM2 §15.7.1 p.530]; confirmed per code by the
oracle run), else 0; 12.RIP = the intercepted instruction (fault-like
intercepts); REFLECT-OK. Common expectation for the unintercepted
counterpart: no reflect, the instruction's architectural effect happens in
L2, and **[H]** H1 shows no L2 exit for the code unless the code is in
`L0_REQUIRED_02`.

| Id | Ph | Kind | Setup (12 intercept) | Stimulus in L2 | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-X-CR-01 | 2 | A | one of CR0/2/3/4/8 read or write bits per sub-case (CR8 with V_INTR_MASKING = 1) | `mov rbx, crN` / `mov crN, rbx` (RBX = the current value) | EXITCODE 00h+N (read) / 10h+N (write); E1 = 0x8000_0000_0000_0003 when DecodeAssists is advertised (bit 63 = MOV, GPR 3), else 0 | 00h, 02h–04h, 08h, 10h, 12h–14h, 18h (reflect branch); CA1, CA2 |
| CORE-X-CR-02 | 2 | A | read and write bits of CR1, CR5–CR7, CR9–CR15 all set, plus the `#UD` intercept | `mov rax, cr1` (and each other number, `0F 20`/`0F 22` with REX.R for 8–15 except 8) | 46h (`#UD`) with RIP at the MOV — the `#UD` precedes the CR intercept [Tbl.15-7 p.534]; never 01h/05h–07h/09h–0Fh/11h/15h–17h/19h–1Fh | 01h, 05h–07h, 09h–0Fh, 11h, 15h–17h, 19h–1Fh |
| CORE-X-CR-03 | 2 | A | CR0 write bit | `lmsw ax`; `clts` | 10h with E1 bit 63 = 0 (LMSW/CLTS carry no GPR) | 10h |
| CORE-X-CR-04 | 2 | A | CR0 selective-write bit only (65h) | `mov cr0` changing TS and MP only; `mov cr0` changing CD; `clts`; `lmsw` | no exit; 65h; no exit (CLTS never triggers it); 65h (LMSW always does) — gotcha 34; with both bits set, a CD change gives 10h (non-selective wins) | 65h, CA11 |
| CORE-X-DR-01 | 2 | A | DR0–DR3, DR6, DR7 read/write bits per sub-case | `mov rbx, drN` / `mov drN, rbx` | 20h+N / 30h+N; E1[3:0] = 3 with DecodeAssists | 20h–23h, 26h, 27h, 30h–33h, 36h, 37h; CA3, CA4 |
| CORE-X-DR-02 | 2 | A | DR4/DR5 read/write bits; `#UD` intercept | with CR4.DE = 0: `mov rbx, dr4`; with CR4.DE = 1: the same | CR4.DE = 0: 24h (and 25h/34h/35h per sub-case); CR4.DE = 1: 46h | 24h, 25h, 34h, 35h |
| CORE-X-DR-03 | 2 | A | DR8–DR15 bits; `#UD` intercept | `mov rbx, dr8` (REX.R) | 46h, never 28h–2Fh/38h–3Fh | 28h–2Fh, 38h–3Fh |
| CORE-X-EXC-01 | 2 | A | one exception bit per sub-case (table §2.3.2a) | the stimulus of the table | reflect 40h+v with E1/E2 of the table; with the bit clear the L2 handler logs the vector, error code, RIP and (for `#PF`) CR2 = the faulting address, and no exit happens | 40h, 41h, 43h–48h, 4Ah–4Eh, 50h, 51h, 53h, 55h; CA5 |
| CORE-X-EXC-02 | 2 | P, H | exception bits 15, 20, 22–31 set | CORE-RUN-01's computation | L2 runs normally, never an exit with those codes; **[H]** 02's exception word has these bits as 12 has them (they cannot fire) | 4Fh, 54h, 56h–5Dh, 5Fh (never produced) |
| CORE-X-SWINT-01 | 2 | A | INTn intercept (75h); separately `#BP` only; ICEBP intercept (88h); separately `#DB` only | `int 0x40`; `int 3` (CD 03); `int3` (CC); `icebp` (F1) | `int 0x40` → 75h, E1 = 0x40 (DecodeAssists), nRIP = next; `CD 03` → 75h E1 = 3 with the INTn bit, and with only `#BP` set no exit (gotcha 33); `CC` → 43h with `#BP`; `icebp` → 88h with its bit, and with only `#DB` set no exit (L2's `#DB` handler runs) | 75h, 88h, 43h, CA27, CA46 |
| CORE-X-MISC-01 | 2 | A | one bit per sub-case (table §2.3.2b) | the stimulus of the table | the code of the table, E1/E2 as given | 66h–71h, 73h, 74h, 76h, 77h, 79h, 7Dh, 87h, 89h–8Eh, A0h–A4h; CA12–CA23, CA25, CA26, CA28, CA29, CA31, CA35, CA45, CA47–CA52, CA59–CA63 |
| CORE-X-UNINT-01 | 2 | A | every plain-row bit clear | each stimulus of §2.3.2b except INVD (never run unintercepted: it discards dirty lines of L0 as well) | no reflect; the effect happens (e.g. `sgdt` stores, `rdtsc` returns L2's TSC, `lgdt` loads, `rsm` gives `#UD`, `mwait` returns); **[H]** zero L2 exits with those codes | "iff 12" rows, route bitmap `reflect` = 0 |
| CORE-X-CPUID-01 | 2 | A | (a) CPUID intercept; (b) none | `cpuid` for every leaf 0…max, 8000_0000h…max (subleaves of 4, 7, 0Bh, 0Dh, 8000_001Dh, 8000_0026h) | (a) 72h, nRIP = next; (b) no reflect, and every answer equals L1's answer for the same leaf on the same CPU — including Fn8000_000A (L1's view, not the host's) and Fn8000_0001_ECX[12] = 0 — except OSXSAVE (1.ECX[27]) and OSPKE (7.0.ECX[4]), which follow L2's CR4 (L2 runs with CR4.OSXSAVE opposite to L1's to prove it) | 72h both branches, CA24, `architecture.md` §3.1 |
| CORE-X-L3-01 | 2 | A | `T-VMCB` (VMRUN intercept mandatory) | L2 executes `vmrun` with RAX = a page | 80h, nRIP = next, 12.RAX = that page; nothing else happens (L1 emulates L3, DEC-01) | 80h, CA38 |

**§2.3.2a Exception stimuli** (payload `P64` unless named):

| v | Stimulus | E1 | E2 | Notes |
|---|---|---|---|---|
| 0 `#DE` | `div` by 0 | — | — | RIP = `div` |
| 1 `#DB` | (a) TF single step over `nop`; (b) DR0 execute breakpoint (DR7.L0, R/W = 00) on a later instruction | — | — | (a) trap: 12.RIP = after the `nop`, 12.DR6.BS = 1; (b) fault: 12.RIP = the instruction, 12.DR6.B0 = 1 (DR6/DR7 reach VMCB12 through the save-area writeback) |
| 3 `#BP` | `int3` | — | — | RIP = `int3`, nRIP = next |
| 4 `#OF` | `into` with OF = 1 (`PCMP`) | — | — | RIP = `into`, nRIP = next |
| 5 `#BR` | `bound` out of range (`PCMP`) | — | — | nRIP = next |
| 6 `#UD` | `ud2` | — | — | |
| 7 `#NM` | CR0.TS = 1, `fninit` | — | — | |
| 8 `#DF` | IDT gate 13 not present, `mov ds, 0x1234` (invalid selector → `#GP` → `#NP` on delivery → `#DF`); only the `#DF` bit set | 0 | — | RIP not checked (G5) |
| 10 `#TS` | `PP32`: `jmp far` to a TSS whose limit < 67h | as the oracle records (A-10) | — | |
| 11 `#NP` | `mov ds, sel` with P = 0 | sel & 0xFFFC | — | |
| 12 `#SS` | `mov rax, [rsp]` with a non-canonical RSP | 0 | — | |
| 13 `#GP` | load from 0x8000_0000_0000_0000 | 0 | — | |
| 14 `#PF` | read of an unmapped VA; write to a read-only page; fetch from an NX page (EFER.NXE = 1); user read of a supervisor page (`P64U`) | 0; 3; 0x11 (P, I/D); 5 | the VA | 12.CR2 = L2's CR2 before the fault (not written, gotcha 32); DA count > 0 and bytes = the instruction for the data faults, count 0 for the fetch fault (DecodeAssists) |
| 16 `#MF` | CR0.NE = 1, unmask ZE, `fld1; fldz; fdivp; fwait` | — | — | FSW already written |
| 17 `#AC` | `P64U`, CR0.AM = 1, RFLAGS.AC = 1, misaligned load | 0 | — | |
| 19 `#XF` | CR4.OSFXSR/OSXMMEXCPT, MXCSR ZE unmasked, `divss` by 0 (byte-encoded in the payload) | — | — | |
| 21 `#CP` | CET in L1's view: shadow-stack mismatch on `ret` | 1 (NEAR-RET) | — | Ph 5 |
| 2, 9 | masked — CORE-MASK-01 | | | |
| 18 `#MC` | none (§A.4) | | | |
| 30 `#SX` | EVT-INIT-02 | | | |

**§2.3.2b Plain instruction intercepts:**

| Code | Stimulus | E1 / E2 |
|---|---|---|
| 66h–69h | `sidt`, `sgdt`, `sldt`, `str` | — |
| 6Ah–6Dh | `lidt`, `lgdt`, `lldt`, `ltr` (valid operands) | — |
| 6Eh | `rdtsc` | — |
| 6Fh | `rdpmc` ECX = 0 | — |
| 70h, 71h | `pushf`, `popf` | — |
| 73h | `rsm` | — (the oracle confirms the intercept precedes `#UD`) |
| 74h | `iretq` to the next instruction | — |
| 76h | `invd` | — |
| 77h | `pause` with 12.PAUSE_FILTER_COUNT = 0 | — (first `pause` exits, A-09) |
| 79h | `invlpg [rbx]` | E1 = RBX (DecodeAssists) |
| 7Dh | `PP32`: `jmp far` to an available 32-bit TSS | E1 = TSS selector; E2 bit 38 (JMP) set, bit 36 (IRET) clear |
| 87h | `rdtscp` | — |
| 89h | `wbinvd` | — |
| 8Ah | `monitor` (RAX = a line) | — |
| 8Bh | `mwait` (unconditional bit) | — |
| 8Ch | armed bit only: `monitor` then `mwait` → 8Ch; `mwait` without `monitor` → no exit | — (gotcha 35) |
| 8Dh | CR4.OSXSAVE = 1, `xsetbv` ECX = 0 with the current XCR0 | — |
| 8Eh | `rdpru` ECX = 0 (only if Fn8000_0008_EBX[4]) | — |
| A0h | `invlpgb` (only if INVLPGB is in L1's view) | — |
| A1h | only the illegal-INVLPGB bit: `invlpgb` with an illegal operand → A1h; a legal one → no exit | — |
| A2h | `invpcid` type 2 (only with INVPCID) | — |
| A3h | `mcommit` (only with MCOMMIT; SKIP otherwise) | nRIP as the oracle records (A-27) |
| A4h | `tlbsync` (only with TlbiCtl advertised; otherwise CORE-MASK-01) | — |

**IOIO and MSR.**

| Id | Ph | Kind | Setup | Stimulus in L2 | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-X-IOIO-01 | 2 | A | IOIO_PROT = 1; IOPM12 bit 0x80 set | `out 0x80, al`; `in eax, dx` (DX = 0x80); `rep outsb` (DS default) | 7Bh; E1 = (port << 16) \| TYPE \| SZ \| A \| STR \| REP \| SEG per [APM2 §15.10.2 p.538] (e.g. `out 0x80, al` in 64-bit mode: 0x0080_0210), E2 = the next RIP, nRIP = next | 7Bh, CA33, CA70 |
| CORE-X-IOIO-02 | 2 | A | bit p clear, bit p + 1 set | 2-byte `in ax, dx` at p | 7Bh (every byte's bit is checked, gotcha 24) | 7Bh multi-byte |
| CORE-X-IOIO-03 | 2 | A | bits 0xFFFF clear, bit 0x10000 (the first trailing bit) set | 4-byte `in eax, dx` at 0xFFFE | 7Bh (the three trailing bits, C3) | 7Bh trailing bits |
| CORE-X-IOIO-04 | 2 | A | IOIO_PROT = 0, IOPM12 all ones | the three stimuli above | no exit (the IOPM is not consulted, CA70 "IOIO_PROT = 0 → 0") | CA33, CA70 |
| CORE-X-IOIO-05 | 2 | P | two CPUs; B's L2 loops `in al, 0x80` with its bit clear | A sets the bit in B's IOPM12 (Direct mode) while B's L2 runs; then A clears it | B's L2 starts exiting (7Bh) without any new `VMRUN` (Direct pointer: the edit takes effect as on hardware, A-23); **[H]** slot IOPM mode Direct | DEC-10, BK19, A-23 |
| CORE-X-IOIO-06 | 2 | P | IOPM12 whose 12 KiB straddle RAM and `HOLE`; separately IOPM12 in `CHUNK` | `in al, dx` at ports mapped by each part | **[H]** IOPM mode Copied; ports whose bits lie in the hole/chunk part never exit (the copy reads zeros), bits in the RAM part work | CA70 Copied, SEC-1 |
| CORE-X-MSR-01 | 2 | A | MSR_PROT = 0 | `rdmsr`/`wrmsr` of every MS1–MS20 MSR (per CORE-MSR-02) | no reflect; results per CORE-MSR-02 (L1 intercepts no MSR at all, C2) | 7Ch step (1), CA34 |
| CORE-X-MSR-02 | 2 | A | MSR_PROT = 1, MSRPM12 zero | `rdmsr` 0x4000_0000; `wrmsr` 0xC002_0000 | 7Ch, E1 = 0 / 1, nRIP = next (MSRs outside the three ranges are always intercepted, gotcha 23) | 7Ch step (2) |
| CORE-X-MSR-03 | 2 | A | MSR_PROT = 1; read bit of 0277h, write bit of C000_0080h, read bit of C001_0114h, read bit of C000_0100h (an MSR L0 does not intercept) | read/write each in both directions | 7Ch with E1 = 0/1 for the set bits; the clear direction: emulated (0277h, C000_0080h, C001_0114h, per CORE-MSR-02) or native (C000_0100h) | 7Ch step (3), bit arithmetic of the three ranges |
| CORE-X-MSR-04 | 2 | P | MSR_PROT = 1, MSRPM12 base in `CHUNK` | read/write of MS rows | no reflect for any MS row (the map reads zeros, §10); 0x4000_0000 still reflects | 7Ch, CA71, §10 |
| CORE-X-MSR-05 | 2 | A | MSR_PROT = 1, MSRPM12 zero; L1 TPR = 0x30 | `rdmsr 0x808` | 0x30 — L2 reached L1's controller through L0, never the physical APIC; **[H]** SEC-3 audit clean | SEC-3, CA71, MS10 |
| CORE-X-MSR-06 | 2 | P | two CPUs; B's MSRPM12 has the LSTAR read bit; B's L2 first `wrmsr` LSTAR = X natively (write bit clear), then loops `rdmsr` LSTAR (each reflected) | A clears the read bit in B's MSRPM12 while B's L2 runs | the next `rdmsr` in B's L2 is not reflected and returns X — MS20: VMCB01's field, never the host snapshot (`exit-routing.md` Issue 13) | 7Ch step (3) with a stale composed bit, MS20, A-23 |
| CORE-X-MSR-07 | 6 | P, H | MSRPM12 cached in a slot (phase-6 caching) | L1 sets a bit in MSRPM12 between runs without clearing the IOPM clean bit | the next nested entry recomposes (**[H]** tracked-page generation changed, recompositions + 1) and the new bit reflects | DEC-10 (b), BK18, CA71 |

**CORE-MSR-02 — Section A of `state-mapping.md` as L2 sees it** (L1 does not
intercept the MSR; one sub-case per row; faults are `raise_in_l2(#GP(0))`,
reflected as 4Dh when 12 intercepts `#GP` and delivered to L2's handler
otherwise — both variants run):

| Row | Stimulus | Expected | Ph |
|---|---|---|---|
| MS1 EFER | `rdmsr`; `wrmsr` toggling NXE; reserved bit; LME change with PG = 1; `wrmsr` SVME = 0, then an unintercepted `stgi` | read = 02.EFER with SVME = 1; NXE toggle visible in 12.EFER after the reflect; `#GP`; `#GP`; SVME write accepted, `stgi` gives `#UD`, 12.EFER.SVME = 0 after the reflect, L1's EFER.SVME still 1 | 2 |
| MS2 VM_CR | `rdmsr` (L1 set DPD = 1); `wrmsr` R_INIT = 1; `wrmsr` SVMDIS = 1 | DPD = 1; L1 reads R_INIT = 1 afterwards; `#GP` | 2 |
| MS3 VM_HSAVE_PA | `wrmsr` P'; `wrmsr` P' + 8 | L1 reads P' afterwards; `#GP` | 2 |
| MS4 SVM_KEY | `rdmsr`; `wrmsr` | 0; ignored | 2 |
| MS5 TSC_RATIO | `rdmsr`; `wrmsr` | `#GP` both | 2 |
| MS6 PAT | CORE-SA-03/04; invalid encoding | as there; `#GP` | 2/3 |
| MS7 TSC | 12.TSC_OFFSET = 10¹²; `wrmsr` TSC = V; `rdtsc` | L2 reads ≥ V and < V + 10⁶; after the reflect L1's `rdtsc` ≈ V − 10¹² (+ elapsed) and L1's TSC_ADJUST moved by the same delta; 12.TSC_OFFSET unchanged; **[H]** 02.TSC_OFFSET = 01 + 12 at the next entry | 5 |
| MS8 TSC_ADJUST | `rdmsr`; `wrmsr` old + 10⁹ | L1's value; L1's TSC advanced by 10⁹ and its TSC_ADJUST = old + 10⁹ | 5 |
| MS9 SPEC_CTRL | CORE-SPEC-01 | no exit | 2 |
| MS10 x2APIC | `rdmsr` 802h, 808h; `wrmsr` 808h = 0x40; `wrmsr` 830h fixed IPI 0x55 to another CPU | L1's APIC id and TPR; L1 reads TPR 0x40 afterwards; the other CPU's L1 handler 0x55 runs once | 2 |
| MS11 APIC_BASE | `rdmsr` 1Bh | L1's value | 2 |
| MS12 TSC_DEADLINE | L1's LVT timer in deadline mode; 12.TSC_OFFSET = 10¹²; L2 arms `L1_TSC + 10⁶` (computed as its TSC − 10¹²) | the L1-level timer interrupt arrives ≈ 10⁶ ticks later (an L2-domain arming would be 10¹² ticks off) | 2 |
| MS13 MTRRcap | `rdmsr`; `wrmsr` | L1's value; `#GP` | 2 |
| MS14–MS17 | `wrmsr` MTRRdefType, a variable pair, a fixed range, SYSCFG MTRR bits; `rdmsr` | L1 reads the same values afterwards | 2 |
| MS18 AVIC doorbell | `rdmsr`/`wrmsr` C001_011Bh | `#GP` both | 2 |
| MS19 outside the ranges | MSR_PROT = 0: `rdmsr` 0x4000_0000 | `#GP` (the physical register's answer, passed through) | 2 |
| MS20 VMLOAD-set | CORE-X-MSR-06 | — | 2 |
| MS21 not intercepted by L0 | `wrmsr` PERF_CTR0 (C001_0004h) = X with the counter disabled | no exit (**[H]** zero 7Ch L2 exits); L1 reads X afterwards (shared live state) | 2 |

#### 2.3.3 L2 SVM instructions and the other L0-required exits

| Id | Ph | Kind | Setup | Stimulus in L2 | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-L2SVM-01 | 2 | P | 12 intercepts none of 82h/83h; NP = 0; `l2_svme` = 1 | `vmsave [P]` (P L1-physical); change FS base; `vmload [P']` with distinct values; read the live state | P holds L2's live VMLOAD set; after `vmload` the live set is P''s (DEC-15 "as if VMSAVE-virt"); **[H]** VMCB01 snapshot holds P''s values | 82h/83h step (4), DEC-15, CA40, CA41 |
| CORE-L2SVM-02 | 2 | P | as -01; L2 first `wrmsr` EFER.SVME = 0 | `vmload`, `vmsave`, `stgi`, `clgi`, `invlpga` | `#UD` for each (46h when 12 intercepts `#UD`) | 7Ah (2), 82h–85h (2)/(3), BK32 |
| CORE-L2SVM-03 | 2 | P | as -01 | `vmsave` with RAX misaligned; RAX = `1 << PA`; RAX in `CHUNK` | `#GP(0)`, `#GP(0)`; the chunk page still reads zeros and `vmload` from it zeroes the set | 82h/83h (4), §10 |
| CORE-L2SVM-04 | 2 | P | VMSAVE-virt advertised; 12 enables it with NP = 0 (and, Ph 3, with NP = 1 but L1 executing `VMRUN` from compatibility mode); 12 does not intercept VMLOAD/VMSAVE | `vmsave`, `vmload` | reflected 82h/83h anyway, with 02's E1/E2/nRIP (nRIP = next) — the §15.33.1 check failure from L1's view | 82h/83h (2), CA120, BK30, `exit-routing.md` §E |
| CORE-L2SVM-05 | 3 | A | VMSAVE-virt advertised; 12 enables it, NP = 1, L1 in 64-bit mode; no intercept | `vmsave` to L2-physical g mapped by L1's NPT to p | no exit (**[H]** zero 83h L2 exits; 02 0B8h bit 1 = 1 and the VMLOAD/VMSAVE intercepts clear); p holds the set; with g unmapped in L1's NPT: reflected 400h with E1 bit 32 and RW = 1, E2 = g, nRIP = 0 | CA120, 82h/83h (4) NP = 1, SEC-2 exception |
| CORE-L2SVM-06 | 2 | P | (a) 12 intercepts STGI and CLGI; (b) neither, no `vgif_l2` | `clgi`; `stgi` | (a) 85h, then 84h reflected, nRIP = next; (b) no reflect; **[H]** slot `l2_gif` = 0 after `clgi`, 1 after `stgi` (the V_IRQ consequence is EVT-L2GIF-01) | 84h/85h (1), (3), BK23 |
| CORE-L2SVM-07 | 2 | P | (a) 12 intercepts INVLPGA; (b) it does not; L2 maps VA v → P1, touches it, rewrites its PTE to P2 | `invlpga` (RAX = v, ECX = 1), then read v | (a) 7Ah reflected, nRIP = next; (b) reads P2; **[H]** the next L2 entry publishes 02.TLB_CONTROL = 03h (01h without FlushByAsid) and the following one 00h | 7Ah (1), (3), BK34, CA32, CA74 |
| CORE-L2SVM-08 | 2 | A/P | (a) SKINIT intercept; (b) none, `#UD` intercept; (c) none | `skinit` | (a) 86h; (b) synthesized 46h with nRIP = 0, DA count 0; (c) L2 `#UD` handler | 86h, 46h synthesized |
| CORE-L2SVM-09 | 2 | P | (a) VMMCALL intercepted (the `T-VMCB` default); (b) not intercepted | `vmmcall` with the `PULZ` `APIC_DUMP` word; then with RAX = 0x1234 | (a) both reflected as 81h (the `PULZ` word in 12.RAX — L1's intercept is enforced, DEC-21); (b) `APIC_DUMP` answered with status Ok and the buffer written through L2's paging, RIP advanced; 0x1234 → `#UD` in L2 (46h if 12 intercepts `#UD`) | 81h (1)–(3), DEC-21, OQ-4 interim |
| CORE-SHUT-01 | 2 | A | SHUTDOWN intercept | L2 triple fault (IDT limit 0, `ud2`) | 7Fh reflected; only EXITCODE is checked (save area undefined, B9, G-5); L1 continues and can run another L2 | 7Fh reflect, CA37 |
| CORE-HLT-01 | 2 | A | HLT intercept | `hlt` | 78h, RIP = `hlt`, nRIP = next | 78h (1), CA30 |
| CORE-HLT-02 | 2 | P | no HLT intercept; INTR intercept; L1 IF = 1 at `VMRUN` (gate `Static`) | `hlt`; 5 ms later another CPU sends an L1-level IPI to this CPU | synthesized 60h; 12.RIP = the instruction after `hlt` (HLT retired); **[H]** H1 shows the CPU parked (at most 3 exits during the 5 ms) | 78h (3), DEC-20 (phase-2 park) |
| CORE-INTR-01 | 2 | P | gate `Static` (INTR intercept, V_INTR_MASKING = 1, L1 IF = 1) | L2 spins; another CPU sends vector 0x61 to this CPU's L1 | synthesized 60h: E1 = E2 = 0, nRIP = 0, DA count 0, EII.V = 0; the vector is not consumed: after the reflect L1's `stgi; sti` takes 0x61 exactly once | 60h, `architecture.md` §7.3 row 2, §E |
| CORE-INTR-02 | 2 | P | gate `Closed` (L1 IF = 0 at `VMRUN`) | the same IPI during a 20 ms L2 loop | no exit during the loop; L2 reports normally; L1 then takes 0x61 once | §7.3 row 1, A-16 |
| CORE-INTR-03 | 2 | P, H | gate `Closed` | H7 `KICK` 10⁴ physical IPIs to this CPU during a 50 ms L2 loop | L2's loop result correct; no reflect; **[H]** H1 "Handle 60h" ≥ 1 and the loop time within 2× its undisturbed time | 60h Handle, §6.3, §8.1 |
| CORE-NMI-01 | 2 | P | NMI intercept | another CPU sends an NMI IPI to this CPU's L1 | synthesized 61h (E1 = E2 = nRIP = 0); after the reflect L1's `stgi` delivers the NMI to L1's handler exactly once | 61h, §7.4 |
| CORE-A19-01 | 2 | P | gate `Static`; `cli; clgi; self-IPI 0x62; sti; vmrun`; 12.EVENTINJ = {V, TYPE 0, vector 0x40} | — | synthesized 60h before any L2 instruction (L2's first instruction increments a counter: 0); 12.RIP = the initial RIP; 12.EII = the EVENTINJ value; 12.EVENTINJ.V per `expect.p3c` (default 0, CA117) | A-19, §5 step 6, BK36, CA102, CA117 |
| CORE-A19-02 | 2 | P | as -01 with EVENTINJ.V = 0 | — | 60h; 12.EII.V = 0 | A-19 |

#### 2.3.4 Event injection, EXITINTINFO, exceptions raised by L0

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-INJ-01 | 2 | A | 12.EVENTINJ = {V, TYPE 0, vector 0x40}; L2 IF = 0 | `RUN` | the 0x40 handler runs first, frame RIP = 12.RIP (injection is unconditional, F2); after the report 12.EVENTINJ.V per `expect.p3a` (default 0) | CA117, A13, A-04 |
| CORE-INJ-02 | 2 | A | TYPE 2 with vector field 0x55 | `RUN` | the vector-2 handler runs (gotcha 22) | CA117 |
| CORE-INJ-03 | 2 | A | TYPE 3 vector 13, EV = 1, error 0x1234; TYPE 3 vector 6, EV = 0 | `RUN` | handler 13 sees error code 0x1234 on its stack; handler 6 sees none | CA117 |
| CORE-INJ-04 | 2 | A | TYPE 4 vector 0x80; 12.nRIP = RIP + 2 | `RUN` | handler's frame RIP = 12.nRIP (gotcha 21) | CA117, CA126 |
| CORE-INJ-05 | 2 | A | TYPE 3 vectors 3 and 4 with 12.nRIP = RIP + 1 | `RUN` | frame RIP = 12.nRIP (V-11) | CA126 |
| CORE-INJ-06 | 2 | A | TYPE 0 vector 0x41 with IDT gate 0x41 not present; `#NP` intercept | `RUN` | 4Bh; E1 = 0x20B (IDT, EXT); EII = {V, TYPE 0, vector 0x41}; 12.EVENTINJ.V per `expect.p3b` | B7, CA102, CA117 |
| CORE-EII-01 | 2 | A | `#PF` intercept; IDT gate 0x42's handler on an unmapped L2 page | L2 `int 0x42` | 4Eh; E2 = the handler address; EII = {V, TYPE 4, vector 0x42}; nRIP as the oracle records | B7, CA102 |
| CORE-EII-02 | 2 | P, H | gate `Closed`; IDT handler 0x43 counts and `iretq` | L2 executes `int 0x43` 10⁶ times while H7 `KICK` sends an IPI every 10 µs | handler count = 10⁶ exactly; every frame RIP is the instruction after its `int`; no reflect; **[H]** H1 `l2_pending` re-injections > 0 (physical INTR exits during soft-int delivery re-injected with their next RIP) | F1, I-7, BK21, `exit-routing.md` Issue 11 |
| CORE-RAISE-01 | 2 | P | (a) `#GP` intercept; (b) none | L2 `rdmsr` C000_0104h (TSC_RATIO) | (a) synthesized 4Dh: E1 = 0, E2 = 0, nRIP = 0, DA count 0, EII.V = 0, 12.RIP = the `rdmsr`; (b) L2's `#GP` handler, error 0, RIP = the `rdmsr` | `raise_in_l2`, §7.5, `exit-routing.md` §E 40h+v |
| CORE-RAISE-02 | 2 | P | L2 RFLAGS.TF = 1; CPUID not intercepted; (a) `#DB` intercept; (b) none | `cpuid` | (a) synthesized 41h after L0 emulated CPUID: 12.RIP = after `cpuid`, 12.DR6.BS = 1; (b) L2's `#DB` handler, frame RIP after `cpuid` | `Completion` owed `#DB` through `raise_in_l2`, 41h |

#### 2.3.5 Slots, clean bits, placement, ASIDs, TLB control, TSC, pause filter, decode assists

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-CLEAN-01 | 2 | P | fresh VMCB12 | `RUN`; then set 12.clean = 0xFFFF_FFFF and change 12.CR4.PGE without clearing the CRx bit; `RUN` | **[H]** first entry publishes 02.clean = 0; phases 2–5: L2 sees the new CR4 (every group re-read); phase ≥ 6: L2 sees the old CR4 (hint honored, G2/G17) | DEC-09, G-1, G-2, CA124, BK17 |
| CORE-CLEAN-02 | 6 | P | 12.clean = all ones after a first run | change, one per sub-case, each field no clean bit covers: RIP, RSP, RAX, RFLAGS, EVENTINJ, TLB_CONTROL, INTERRUPT_SHADOW, V_TPR/V_IRQ (060h), PAUSE threshold (03Ch), NP_ENABLE 0 → 1 with a valid N_CR3, VMSAVE-virt enable, CLEAR_RAP, VGIF_EN, V_NMI_ENABLE | each change takes effect on this entry (G-1, `state-mapping.md` Issue 11) | G-1 always-read set |
| CORE-CLEAN-03 | 6 | P, H | steady VMCB12 | nested entries that change exactly one group | **[H]** 02.clean published with exactly that group's bit clear; groups L0 did not write stay set | G-2, BK38 |
| CORE-SLOT-01 | 2 | P, H | VMCB12s A, B on one CPU | A, B, A, B … ×1 000 | all results correct; **[H]** slot misses = 2, hits = 998 | DEC-02, BK10 |
| CORE-SLOT-02 | 2 | P, H | five VMCB12s | round robin ×100 | all correct; **[H]** misses = 500, evictions = 496; 02.clean = 0 on every entry | DEC-02 (4 slots, LRU), BK10, BK16, BK17 |
| CORE-SLOT-03 | 2 | P | VMCB12 copied from V to V' | `RUN(V')` | correct; **[H]** a miss (new identity) with clean = 0 | BK16 |
| CORE-EPOCH-01 | 2 | P, H | cached slot | H5 `ForceTighten`, then `RUN` | correct; **[H]** VMCB12 re-resolutions + 1, composer epoch + 1, 02.TLB_CONTROL = 01h on that entry | BK16, `nested-npt.md` §6.6, CA74 (partition flush) |
| CORE-ASID-01 | 2 | P, H | 12.ASID = a for a ∈ {1, 2, N − 1} | `RUN` | **[H]** 02.ASID = BASE + a − 1 (BASE, N from H1); two CPUs with the same a get the same hardware ASID | DEC-08, SEC-5, CA73 |
| CORE-TLB-01 | 2 | P, H | 12.TLB_CONTROL ∈ {00h, 01h, 03h, 07h, 02h, 05h, FFh} | `RUN`, then a second L2 entry after an L0-handled exit (H7 `KICK`) | **[H]** first L2 entry 02.TLB_CONTROL = {00h, 01h, 03h, 07h, 01h, 01h, 01h} (03h/07h → 01h without FlushByAsid); later entries 00h | CA74, A-26, DEC-27 |
| CORE-TLB-02 | 2 | A | NP = 0; L2 maps v → P1 (non-global) and touches it; L1 rewrites that PTE (in L1 memory) to P2 | `RUN` with 12.TLB_CONTROL = 03h, then 01h, then 07h | L2 reads P2 in every case | CA74 behaviour, D2 |
| CORE-TLB-03 | 2 | A | as -02 | L1 `invlpga v, a` (a = 12.ASID), then `RUN` with TLB_CONTROL = 0 | L2 reads P2 | DEC-08 INVLPGA mapping, §4.1 |
| CORE-TSC-01 | 2 | A | 12.TSC_OFFSET = D (D = 10¹², then −10¹²) | L1 `rdtsc` (t0) just before `VMRUN`; L2 `rdtsc` (t2) first instruction; L1 `rdtsc` (t1) after the reflect | t0 + D ≤ t2 ≤ t1 + D; with RDTSC intercepted, 6Eh reflected instead; **[H]** 02.TSC_OFFSET = 01.TSC_OFFSET + D (wrapping) | DEC-19, SEC-8, CA20, CA72 |
| CORE-PAUSE-01 | 5 | A | PauseFilter advertised; PAUSE intercept; count C = 100 (and threshold T when PauseFilterThreshold is advertised) | L2 executes `pause` in a tight counting loop; then a loop with each `pause` separated by 10·T cycles | the number of `pause`s before 77h equals the oracle's for C (A-09); slow loop: no exit; 12.PAUSE_FILTER_COUNT unchanged after the exit (not written, gotcha 25) | CA29, CA68, CA69, 77h, task 5.3 |
| CORE-PAUSE-02 | 5 | P, H | count/threshold set but no PAUSE intercept | L2 pauses | no exit; **[H]** 02 count and threshold = 0 | CA68, CA69 |
| CORE-DA-01 | 5 | A | every reflected code of §2.3.2 | the same stimuli; plus, on one slot, a data-`#PF` intercept immediately followed by a synthesized exit (CORE-RAISE-01 (a), CORE-INTR-01) | 12.nRIP and 12.DA count/bytes equal the oracle's for each hardware exit (bytes compared up to the count; count 0 on every non-`#PF`/NPF exit, gotcha 20); the synthesized exits show nRIP = 0 and count 0 although the previous exit had non-zero values | task 5.4, CA126–CA128, G-6, `exit-routing.md` Issue 10 |

#### 2.3.6 Masking and the SEC rules

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-MASK-01 | 2 (5 for the full audit, task 5.6) | P, H | one masked bit per sub-case: exception bits 2 and 9; 8Fh–9Fh positions; A5h (bus lock), A6h (IDLE_HLT), A7h–BFh; A4h without TlbiCtl; 060h bit 10 and the reserved 060h/068h/090h/0B8h/0C0h bits; every NE-21/NE-22 enable | `RUN`; L2 executes the stimulus that would trigger the masked intercept where one exists (`hlt` for IDLE_HLT, `tlbsync`) | accepted (L2 reports); never an exit with a masked code; **[H]** the bit is 0 in VMCB02 and in the slot's route words | `exit-routing.md` §A `ACCEPTED`, 42h, 49h, 8Fh–9Fh, A4h (masked), A5h–BFh, CA5, CA53–CA58, CA64–CA67, CA81, CA84, CA87, CA91, CA95, CA97, CA98, CA111, CA113, CA123, CA125, SEC-6, G-7 |
| CORE-MASK-02 | 2 | P, H | 12's six intercept words random (10⁴ seeds) with V_INTR_MASKING = 1 (and = 0 from Ph 4), VGIF/VMSAVE-virt on and off | `RUN` | **[H]** 02's words = (12 ∩ `ACCEPTED` ∖ `STRIP_02`) ∪ `L0_REQUIRED_02` adjusted by `VMSAVE_VIRT_OFF`/`VGIF_OFF` ∪ `CR8_ACCESS` (when V_INTR_MASKING = 0) — the formula of `exit-routing.md` §A; route `reflect` = 12 ∩ `ACCEPTED` ∖ `L0_OWNED`, `decide` = `CONDITIONAL` ∪ dep | I-2, SEC-2, CA1–CA66 route cells, CA8, CA9 (stripped), BK12 |
| CORE-SEC-01 | 2 | P, H | every test of §2.3–§2.5 | — | HEALTH (SEC audit clean) plus the direct snapshot checks: 02.NP_ENABLE = 1; 02.N_CR3 = the partition root (NP = 0) or a live composed root (NP = 1); 02.V_INTR_MASKING = 1 even when 12's is 0; AVIC, VMSA, GHCB fields 0; 02.TSC_OFFSET = 01 + 12 | SEC-1–SEC-10, I-1, I-8 |

#### 2.3.7 Destructive L0-failure tests (each consumes one AP, run last)

| Id | Ph | Kind | Setup | Stimulus | Expected observation | Covers |
|---|---|---|---|---|---|---|
| CORE-DESTR-01 | 2 | P, H | valid VMCB12 | H5 `CorruptNextVmcb02`, `RUN` | hardware `VMEXIT_INVALID` on VMCB02: pulzar logs the `invalid::check(VMCB02, Limits::host())` verdict naming the VMRUN intercept and stops that vCPU; 12.EXITCODE never becomes −1 (L1 is not blamed, B10); **[H]** H1(AP) `vmcb02_hw_invalid` = 1, `stops` = 1; every other CPU healthy | −1 row, DEC-17, task 2.11 |
| CORE-DESTR-02 | 2 | P, H | valid VMCB12 | H5 `OverrideNextExitCode(0x401)`, then (another AP) `(0x62)`, then `(0x63)` | each: "unexpected exit code" diagnostic and the vCPU stops (never reflected, never resumed) | 401h (chain), 62h, 63h (hardware form), DEC-17, `architecture.md` §10 |
| CORE-DESTR-03 | 4 | P | no SHUTDOWN intercept in 12 | L2 triple fault | L1's vCPU shuts down (A-18, gotcha 14): the AP stops; pulzar logs the shutdown; other CPUs healthy | 7Fh unintercepted, CA37, task 4.8 |
