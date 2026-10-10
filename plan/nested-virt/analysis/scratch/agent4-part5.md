### 2.6 Fuzzing (phase 5, task 5.9)

#### 2.6.1 Campaigns

Every campaign is a probe suite (`suites=fuzz`) whose iterations are
independent, deterministic from `(seed, cpu, iteration)`, and run on all CPUs
at once. An iteration builds its inputs, executes one `VMRUN` (or a short
sequence), lets L2 execute a bounded random program, answers every reflected
exit minimally (advance RIP by nRIP or decode length, resume up to 16 times),
and then checks the oracles of §2.6.2.

| Id | Generates | Share of 10⁸ | Notes |
|---|---|---|---|
| FUZZ-VMCB | every VMCB12 field: 70 % of iterations mutate 1–8 fields of `T-VMCB` with values from a dictionary (0, all ones, sign bits, each single bit, PA-width boundaries, canonical boundaries, reserved-bit patterns, every EVENTINJ TYPE × vectors 0–31, 255), 30 % fully random pages | 4 × 10⁷ | the probe's own reference validator (independent of `nested::validate`) predicts INVALID or not |
| FUZZ-MAPS | MSRPM12/IOPM12 content (random, all ones, sparse) and placement: RAM, `CHUNK`, `HOLE`, straddling RAM/hole, overlapping the VMCB12 page, the last page below 2^PA; L2 random `rdmsr`/`wrmsr`/`in`/`out`/string I/O | 1 × 10⁷ | reflected-or-not predicted from the maps and C2/C3 rules |
| FUZZ-NPT | random L1 NPT graphs in all formats: loops (a table entry pointing to itself or an ancestor), shared subtrees, the same table page at two levels, table pages in `CHUNK`/`HOLE`/`E1000E_BAR0`, huge leaves over holes and over the chunk, reserved bits, random A/D/PAT bits; L2 random loads/stores/fetches over the L2-physical space including ≥ 2^PA | 3 × 10⁷ | prediction: the probe walks its own NPT with an independent walker and predicts L1-fault vs success (and the NPF bits) |
| FUZZ-CONC | CPUs pairwise: one runs L2 over a shared root while the other mutates that L1 NPT (every instruction kind of NPT-TRK-04), the VMCB12 of the running L2 (A-23) and its MSRPM/IOPM, and flushes at random | 1 × 10⁷ | only safety oracles (results may legitimately be stale until a flush) |
| FUZZ-SEQ | random sequences of L1 actions: EFER.SVME toggles, VM_CR/VM_HSAVE_PA writes, `VMLOAD`/`VMSAVE`/`INVLPGA` with random operands, `STGI`/`CLGI`, `VMRUN` with random rAX, INIT to a CPU at L2 | 1 × 10⁷ | architectural outcome of each action predicted per §2.2 |

#### 2.6.2 Oracles (every iteration)

1. *No L0 failure*: HEALTH (§2.1.7) — no stop, no panic line, no hardware
   `VMEXIT_INVALID` on VMCB02, `sec_audit_violations` = 0, `canary_violations`
   = 0, `l2_unarmed` = 0; checked through H1 every 10⁴ iterations and at the
   end, and through H4 `CANARY_VERIFY` at the same points.
2. *No hang*: every iteration completes within 50 ms (bare metal); the watchdog
   of §2.1.7 turns a hang into a TIMEOUT with the seed.
3. *Differential*: the observed outcome (INVALID or entered; reflected code;
   NPF E1 bits for FUZZ-NPT) equals the probe's reference model; a mismatch is
   a failure of pulzar or of the model, triaged by the hardware-mode replay of
   the same seed (§2.7.6) on RM-1.
4. *No leak to L2*: L2's random reads of L2-physical addresses that L1's NPT
   does not map to them never return an L1 canary pattern (§2.6.3), and reads
   that resolve to `CHUNK` return 0.
5. *No L1 corruption*: after each iteration a random 1 % sample of L1 canary
   pages (and all L1 NPT pages the iteration did not intend to change) are
   intact.

#### 2.6.3 The L0 canary map

Built into `nested-test` builds (the "canary page map in L0 debug builds" of
task 5.9):

- **The map.** One bit per 4 KiB frame of the chunk (64 MiB → 16 384 bits,
  2 KiB), set for every frame that is L0-private — everything in the chunk
  except the shared zero frame (which L1 and L2 may *read*) — plus a
  per-partition list of device apertures that only the device model may touch.
- **Software accesses.** Every host-physical frame L0 produces for an access
  made *on behalf of* L1 or L2 — `memory::Physical` and `memory::Composed`
  resolutions, the VMCB12 and IOPM host pointers, the MSRPM12 reads, VMLOAD/
  VMSAVE operand copies, tracked-write emulation, the L1-NPT walker, A/D
  updates, hypercall buffer writes — is checked against the map at the point
  of resolution; a hit increments `canary_violations`, records the address and
  the call site, and the access is refused.
- **Canary frames.** At bring-up L0 reserves 64 otherwise unused chunk frames
  plus one guard frame before and after the nested pool, each slot's MSRPM
  run and the tracker table, and fills them with
  `0xCAFE_0000_0000_0000 ^ host_physical_address` per quadword. H4 verifies
  them; a changed quadword is a violation (it catches stray writes by L0 code
  that bypassed the resolution check, and by hardware through a wrong VMCB02
  pointer or composed leaf).
- **Hardware-reachable pointers** are covered by the SEC audit (§2.1.9): every
  VMCB02 address field and every composed leaf is compared with the partition
  map when it is written.
- **L1 canaries** (the probe's side): every arena page not given to L2 in
  fuzz mode holds `0xC1C1_0000_0000_0000 ^ l1_physical_address`; oracle 4 and
  5 use them.

#### 2.6.4 Counting, throughput, reproduction

The 10⁸ of S6 are counted on RM-1 over all campaigns (16 CPUs; expected
20–200 µs per iteration → about 1–4 h per campaign). Under QEMU the same
campaigns run 10⁶ iterations per phase gate. A failure prints the seed,
iteration, campaign and the mutated fields; `tests=FUZZ-* seed=… iteration=…`
replays one iteration with full field dumps, and the generator's field list is
bisected (revert half the mutations, replay) to a minimal VMCB12/NPT, which
becomes a CORE/NPT regression test.

### 2.7 Hardware probes P-1…P-5 and oracle runs

#### 2.7.1 Where they run: the probe's hardware mode

**Decision.** P-1…P-5 run in `nested-probe.efi` hardware mode (`mode = hw`,
§2.1.1), booted by firmware directly on the bare-metal machine with no pulzar;
the probe enables SVM itself and acts as L0. Phase 5.8 allows "the probe's L0
mode or a debug build of hv-core"; the probe is chosen because:

1. The probes deliberately make `VMRUN` fault (`#GP(0)` with VM_HSAVE_PA = 0)
   or fail (`VMEXIT_INVALID`). In hv-core that `#GP` would be a host exception
   on pulzar's own IDT, needing special cases in its fault handlers; the probe
   owns its IDT and records the fault.
2. P-1 lets the CPU write a host-save area at physical page 0 if it does not
   fault; after `ExitBootServices` the probe owns all memory and can sacrifice
   that page, hv-core cannot (page 0 is guest memory).
3. P-5 needs two CPUs running guests with chosen ASIDs and shared page tables;
   hv-core has one partition ASID and one partition NPT
   (`crates/partition/src/asid.rs`), the probe builds whatever it wants.
4. The same test bodies that run as L1 under pulzar run as L0 on the CPU:
   the hardware mode is a differential oracle for every kind-A test for free —
   the "paired native/Pulzar probes" `docs/instruction-memory-resolution.md`
   asks for.
5. No experimental SVM behavior is ever compiled into the hypervisor image.

In hardware mode the probe first checks VM_CR.SVMDIS = 0 (else it reports
`ABORT svm-disabled-by-firmware`), sets EFER.SVME and VM_HSAVE_PA on each CPU,
and produces the machine's feature record (§1.2). The same mode under QEMU
with `--no-hypervisor` runs on KVM's nested SVM; those results are labelled
`kvm-oracle` and are informational only (they help to tell a pulzar bug from a
KVM one in QEMU runs).

#### 2.7.2 P-1 — `VMRUN` with VM_HSAVE_PA = 0 (A-01, DEC-27, NE-4)

Setup: physical page 0 saved and filled with `0x5A`; a valid VMCB whose guest
executes `vmmcall` at once (VMMCALL intercepted); IDT `#GP` handler records.
Stimulus: `wrmsr VM_HSAVE_PA, 0`; `vmrun`. Observation: `#GP` with error code
0 and RIP = `vmrun` → `p1 = gp`; or a `#VMEXIT(VMMCALL)` → `p1 = runs`, plus
whether page 0 changed (bytes that differ from 0x5A). Five repetitions per
CPU; all CPUs must agree. Consumer: SURF-VMRUN-02's expectation
(`expect.p1`); if `runs`, DEC-27's A-01 row is escalated (pulzar keeps the
`#GP` only if the architect confirms it as policy).

#### 2.7.3 P-2 — the VMCB after `VMEXIT_INVALID` (A-03)

Setup: a VMCB built from `T-VMCB` whose every byte that is not an input the
check needs is a distinct pattern (control outputs 070h–08Fh, 0C8h, 0D0h–0DFh
filled with sentinels; save-area fields with values that would be
canonicalized if loaded, e.g. non-canonical segment bases). Stimulus: one
consistency violation per sub-case — C1 (SVME = 0), C2, C4, C8, C13, C14,
C16, C21 (PAE PDPE), C22/C23/C24 (EVENTINJ), C25, C27 — then `vmrun`.
Observation: the list of bytes that changed. Expected (DEC-27): only EXITCODE
(070h–077h). Consumer: INVALID-OK (§2.1.7) and G-3; any other changed byte is
escalated.

#### 2.7.4 P-3 — EVENTINJ.V after injection (A-04, A-19, OQ-9)

Sub-cases, each read after the `#VMEXIT`:

| Case | Setup | Records | Consumer |
|---|---|---|---|
| p3a | EVENTINJ = {V, TYPE 0, vector 0x40}; the guest's handler executes `vmmcall` | EVENTINJ.V; EII | CORE-INJ-01, CA117 |
| p3b | the same event whose IDT gate is not present; `#NP` intercepted | EVENTINJ.V; EII = the event | CORE-INJ-06 |
| p3c | host `clgi`, a self-IPI pending (host IF = 1, INTR intercept), EVENTINJ = {V, TYPE 0, vector 0x40}, `vmrun` | exit code (INTR before any guest instruction, or after the injection), guest RIP, EII, EVENTINJ.V | CORE-A19-01, EVT-SHADOW-02, DEC-27 A-19 row |
| p3d | vNMI host: V_NMI_ENABLE = 1, EVENTINJ NMI | V_NMI_MASK after the exit | EVT-NMI-05, CA83 |
| p3e | as p3c without EVENTINJ, but INTERRUPT_SHADOW = 1 and guest IF = 1 | whether the INTR exit is taken before the first guest instruction (shadow ignored) or after it | EVT-SHADOW-02 (supplementary to DEC-27; settles the conflict listed in the last section) |

The recorded V values become `expect.p3a…d`; DEC-27's default (clear V when
delivered or reported) holds unless the reference machine disagrees, in which
case CA117's rule is changed to match it (DEC-27 "mirror what the host
processor does").

#### 2.7.5 P-4 — G_PAT writeback (A-11) and P-5 — guest INVLPGB scope (A-32, R-6)

**P-4.** (a) NP = 1, G_PAT = X, the guest `wrmsr` PAT = Y (not intercepted),
`vmmcall`: record VMCB.G_PAT (expected Y) and the host PAT (expected
unchanged). (b) NP = 0: the guest `wrmsr` PAT = Y: record the host PAT MSR
after the exit (expected Y, E8) and VMCB.G_PAT (expected unchanged).
(c) NP = 1: the guest `rdmsr` PAT returns X. Consumer: CORE-SA-03/04, SA85,
MS6.

**P-5** (needs INVLPGB). CPUs A and B each run a guest with ASID 5, NP = 1 with
one shared host NPT, the guests sharing one guest page-table page that maps
VA v → page P1. Protocol, 10⁴ trials: B's guest touches v (caches P1) and
spins reading v; A (host) rewrites the guest PTE of v to P2 *without* any
flush; A's guest executes `invlpgb` for v with (i) the ASID-valid bit and
ASID 5, (ii) ASID 7, (iii) ASID 0/not valid, each followed by `tlbsync`; B's
guest reports the first P2 read. Controls: (0) no `invlpgb` at all — shows that
staleness is observable on this machine (if B never keeps P1 in the control,
the trial set is inconclusive and repeated with a larger working set);
(iv) B's guest runs ASID 6 instead of 5. Records: per variant the fraction of
trials where B saw P2 within 1 µs of `tlbsync` completing. Expected (DEC-08,
`crates/vcpu/src/vcpu.rs:280-289`): in guest mode the processor substitutes
the running VMCB's ASID, so (i), (ii), (iii) all invalidate B's ASID-5 entry
and (iv) is not invalidated. Consumer: R-6/OQ-12 (whether pulzar must
intercept INVLPGB), MP-05.

#### 2.7.6 Oracle runs

Every kind-A test of §2.2–§2.5 also runs in hardware mode on RM-1 and RM-2
(the probe is then the host; hook sub-assertions and policy rows are
skipped). A kind-A test that fails there has a wrong expectation or has found
a place where the design disagrees with the hardware; either way it is
escalated with the recorded values before the phase gate closes. Results that
parameterize expectations (`expect.a05.*` for the EVENTINJ corner cases of
A-05, per-code nRIP and DA values for CORE-DA-01, the `#TS` error code for
A-10, the PAUSE count semantics of A-09, the reserved-byte writeback of
CORE-NW-01) are stored in the machine's feature record and passed to `l1`
runs through `probe.cfg`.

### 2.8 Multi-CPU and stress tests

| Id | Ph | Kind | Situation (`architecture.md` §9) | Stimulus | Expected |
|---|---|---|---|---|---|
| MP-01 | 2 | P | M-1: every CPU runs its own L2s | all CPUs run CORE-RUN-03 and CORE-X-MISC-01 concurrently for 60 s | all PASS; HEALTH on every CPU; **[H]** no slot is shared between CPUs |
| MP-02 | 3 | P | M-2: one L1 NPT root on all CPUs | = NPT-ROOT-01 at 16 CPUs for 60 s | one root; correctness |
| MP-03 | 3 | A | M-3: L1 edits on CPU A while CPU B runs L2 | B's L2 continuously touches entries of table T (fills); A remaps entries of T between p1/p2 with every instruction kind of NPT-TRK-04, then signals B; B's L1 resumes L2 with TLB_CONTROL = 03h; B's L2 reads the remapped g — **10⁷ iterations** (phase-3 exit criterion) | after each flush point on B, B reads the current mapping's marker, never the previous one; **[H]** trapped writes = edits, zero audit violations |
| MP-04 | 3 | P, H | M-4: flush points are per CPU; pending protection completes before any flush | A shadows new tables (pending > 0) and B executes a flush point | **[H]** B's flush point runs the batch barrier before completing (barriers + 1, pending → 0) |
| MP-05 | 4 | A | M-5: L2 `invlpgb` broadcast (INVLPGB in L1's view, TlbiCtl advertised or implicit) | P-5's protocol one level down: two L2s with the same L1 ASID on A and B share a page-table page; A's L2 `invlpgb v; tlbsync` after rewriting the PTE | B's L2 sees P2 after A's `tlbsync`, in the same fractions P-5 measured on hardware for variant (i) |
| MP-06 | 2 | P | M-6: one VMCB12 migrated between CPUs | L1 runs VMCB12 V on CPU A, then on CPU B, then on A again, 1 000 times | correct; **[H]** the first entry on each CPU after a move publishes clean = 0 |
| MP-07 | 2 | P | M-7: one VMCB12 on two CPUs at once (an L1 bug) | A and B `VMRUN` the same V concurrently 10⁵ times | no L0 failure (HEALTH); each CPU's L2 runs; the VMCB12 writebacks race only in L1 memory |
| MP-08 | 3 | P, H | M-8: L0 tightens its NPT while L2 runs everywhere | = NPT-TIGHT-01 repeated 1 000 times under MP-01 load | every CPU publishes 01h on its next entry after each barrier; correctness |
| MP-09 | 2 | P | M-9: APs join after the boot processor used nested | the coordinator runs L2 before starting any AP, then starts the APs and each runs CORE-RUN-01 at once | all PASS (`Exits::joining` built `Nested` for them) |
| MP-10 | 4 | P | M-10: L1-level IPIs to CPUs in L2 | = EVT-STORM-01/02 | exact counts |
| MP-11 | 3 | P, H | M-11: reclamation under load | `tiny-pool` build, MP-02 load for 10 min | **[H]** reclamations > 0; correctness; I-9 (no audit violation, no canary violation) |
| STRESS-01 | 4 | P | mixed | all non-destructive tests of §2.2–§2.5 in random order with random seeds on all CPUs, 1 h | all PASS, HEALTH |
| STRESS-02 | 5 | P | soak | STRESS-01 plus FUZZ-* at 10 % duty, 8 h (RM-1) | all PASS, HEALTH, pool high-water < 90 % |
| STRESS-03 | 4 | P | R-8 | EVT-STORM-01/02 for 1 h with the normal build (AVIC for L1) and with `software-apic` | exact counts; no `unarmed()` |
| STRESS-04 | 4 | P | INIT/startup at L2 | 10⁴ INIT-SIPI-SIPI cycles to APs that are at L2 (random phase of their L2 run) | every AP restarts; **[H]** every reset dropped the slots; HEALTH |
