# Risks and open questions

## Risks

| # | Risk | Mitigation |
|---|---|---|
| R1 | Start method 2/8: the guest's driver also evaluates the `_DSM` start, which pokes the *physical* TPM. It then runs whatever its (now unreachable) physical buffer holds | Leave a read-only command last in the physical buffer (§7 step 5); the guest's completion is our START bit, so the physical answer is never read |
| R2 | Firmware geometry where buffer pages also hold unrelated data | Back whole pages initialized from the physical bytes; log the geometry; refuse (fail open) if a buffer page overlaps anything firmware's memory map calls ordinary RAM |
| R3 | Timer multiplexing subtleties: periodic phase, masked counting used for calibration, mode changes while host-owned, deadline rebasing on TSC-offset changes | Pure decision functions with exhaustive host tests; hand back periodic timers only at an expiry edge; `adjust_deadline` applied to the software model too |
| R4 | MWAIT interception while work is pending changes the guest's idle into short quanta (more exits, spurious wakes) | Only while work is pending; quantum tuned in phase 9 |
| R5 | IPP merged-build prefixing may not cover internal symbols | Verified by a link test in 1.1; fallback `llvm-objcopy --prefix-symbols` per variant |
| R6 | IPP contexts are not `memcpy`-safe (internal alignment) | Pack/Unpack/Duplicate for every copy; static size asserts + runtime `GetSize` check |
| R7 | Secret-dependent timing in `BnModExp`/ECC scalar multiplication | Constant-time IPP paths for secret operands; review in 1.6/1.7 |
| R8 | Cross-context side channels (branch predictors, SMT) between guest and enclave | Constant-time crypto; IBPB on entry is OQ6, decided by measurement |
| R9 | Enclave stack depth (bignum frames) | 256 KiB with NPT guards; stack painting in host tests reports the high-water mark |
| R10 | Physical TPM left in an odd state by firmware (locality held, not idle, long-running command) | Follow the PTP state machine, use its timeouts, fail open |
| R11 | Fully volatile NV (U2): EK, SRK and every OS-created key change each boot; anything the OS sealed to the vTPM does not survive a reboot | Accepted by the user; stated in the feature's documentation |
| R12 | Image size inside the chunk | Measured in 2.4; chunk grows for `vtpm` only if needed (then both images take the feature) |
| R13 | Build time of two IPP variants | Compile only the IPP directories the backend reaches; `cc` parallelism |
| R14 | No QEMU here: every **[boot]** check is owed to phase 10 | Host tests carry everything that can run without a machine |

## Open questions (recommended default first)

| # | Question | Default |
|---|---|---|
| OQ1 | Algorithm profile | PC Client defaults of §8.1 (no RSA-4096, no SM*, no Camellia/TDES) |
| OQ2 | Reported TPM properties (manufacturer/vendor strings, firmware version) | The reference implementation's defaults |
| OQ3 | Tunables | `POLL` 1 ms, `T_STARVE` 1 ms, `S_FORCED` 2 ms, `Q_MWAIT` 100 µs, re-measured in phase 9 |
| OQ4 | I/O-port C-state reads as idle hints (needs a per-vCPU IOPM) | Not in scope; revisit if phase 9 shows forced slices dominating on idle-ish machines |
| OQ5 | `vtpm` feature default | Off until phase 10 passes |
| OQ6 | IBPB on every guest→enclave switch | Decide on measured cost in phase 9 |
| OQ7 | Pluton (start method 13), FIFO/TIS (6), TPM 1.2 | Out of scope: physical TPM left visible |
| OQ8 | `VTPM_DUMP` hypercall + debug-dump view | Yes, as in the nested work |
| OQ9 | Commit granularity | One commit per task, supporting crate changes separate (as phases 2–6 of nested) |
