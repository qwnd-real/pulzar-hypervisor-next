# Device and identity correctness

Audit date: 2026-10-10. Source revision: `97faccae85a4481beb1d1ec7952d50cea177ef37`.

This chapter covers NVMe, Ethernet, PCI adoption and identity transforms. It excludes TPM/vTPM and all latency, cycle-counter and throughput detectors. Completion publication and concurrent observations below are **data-ordering correctness** questions: the observation is different data or effects after an architecturally completed operation, never an elapsed-time threshold. This was a source audit; no controller was reset, no EEPROM was written, and no guest hardware probe was executed. Existing tests reported by the coordinating audit pass, including 42 NVMe and 20 Ethernet tests; those do not establish hardware protocol equivalence.

Many of these observations identify interposition or broken device modeling rather than proving that the interposer specifically is a hypervisor. Native PCI vendor/device IDs, native MAC OUIs and unchanged native device inventory are normal on bare metal. A leaked original identity is a concealment failure; two incompatible answers for the **same documented register or identity** are a stronger correctness detector.

Severity is impact if reachable. Ease and preconditions are separate: **easy** means a few documented queries/register operations; **moderate** means custom admin-queue/device programming; **hard** means a controlled concurrent interleaving, special hardware capability or uncommon lifecycle. Every live probe here requires kernel/driver privilege or delegated raw device access. Most can be implemented in a diagnostic driver; an ordinary application could observe the resulting inconsistent OS device properties but cannot assume unrestricted raw access.

| ID | Severity | Ease / main precondition | Confidence | Finding |
|---|---|---|---|---|
| DEV-01 | High | Easy; adopted writable MAC registers | High | Current MAC writes do not read back and reset effects disagree |
| DEV-19 | High | Easy; Intel indexed I/O register alias | High for fixture; model-dependent hardware | MMIO and port I/O return different values for the same Intel register |
| DEV-03 | High | Easy; supported alternate Identify form | High | Namespace identity disagrees across NVMe Identify forms |
| DEV-04 | High | Moderate; admin SQ/CQ capacity above 17 | High | The seventeenth Identify in a legal batch is unmodified |
| DEV-07 | High | Easy; CAP.NSSRS advertised | High | A defined no-op NSSR write destroys tracking |
| DEV-06 | High | Moderate; documented controller reset | High | Disable/re-enable loses retained queue configuration; old CIDs survive reset |
| DEV-05 | High | Moderate; CAP permits MPS above 4 KiB | High | Wrong PRP split can leak data and write unrelated guest RAM |
| DEV-10 | High | Moderate; nonidentity IOVA or supported controller memory | High | DMA addresses are interpreted as GPA RAM |
| DEV-02 | High | Hard; another observing vCPU | High mechanism; hardware scheduling dependent | CQE is visible before the response has its final identity |
| DEV-08 | High | Moderate/hard; independently consumed admin completions | High mechanism; integration validation needed | CQ observer can be overtaken by a legal unobserved lap |
| DEV-11 | High | Moderate; legal PCI relocation or new function | High | Static traps do not follow PCI configuration/lifecycle |
| DEV-14 | High | Hardware model dependent | High selection bug; model-dependent consequences | Vendor-only matching overlays unrelated register layouts |
| DEV-15 | Medium | Easy on an adopted supported serial EEPROM | High; latent on fixture | EEPROM parser follows one padding sequence and ignores access mode |
| DEV-16 | Medium | Hard; supported writable EEPROM, disposable fixture | High state omission; device conditional | EEPROM writes/reload disagree with immutable shadow |
| DEV-09 | Medium | Hard; split DMA publication | High missing acquisition sequence; manifestation conditional | CQ contents are copied before phase validity is acquired |
| DEV-18 | Medium | Custom boot path or adoption failure | High | Adoption assumes fresh configuration and failure is not transactional |
| DEV-12 | Medium | Fixture/real controller with BAR0 I/O | High | Realtek MMIO adoption selects the wrong BAR |
| DEV-13 | Medium | Easy; documented alternative identity interface | High coverage gap; detector conditional | NVM, logs, DSN/VPD and other factory identity surfaces remain native |
| DEV-20 | Medium | Hard; two particular valid original MAC suffixes | Confirmed by compiled crate | Distinct MAC addresses can become one replacement address |
| DEV-17 | Low | Known original identity or model-specific consistency knowledge | High algorithm facts; heuristic detection | Public shared transform is recognizable and not format/uniqueness preserving |

## High severity

### DEV-01 — Current MAC writes do not read back; reset does not reproduce filter effects

**Evidence.** `crates/drivers/ethernet/src/intel.rs:142-145` stores only an immutable MAC. `intel.rs:159-166` overlays its six bytes on RAL0/RAH0 reads, while `intel.rs:176-181` forwards every write unchanged. The corresponding Realtek state and methods are `crates/drivers/ethernet/src/realtek.rs:224-230`, `245-251`, and `271-281`. Intel adoption reads the live address registers, not a separately modeled permanent-address source (`intel.rs:114-134`).

**Expected / actual.** A documented write to a programmable current receive address must be reflected in the same register's next read. Hardware receives the new address, but Pulzar keeps returning its boot-time replacement. Receive filtering can therefore use a different address from the one reported. After a device reset, hardware can reload its original permanent address while the shadow still returns the replacement; until a driver reprograms the address, the reported address and actual filter need not agree. Preserving the hardware RAH valid/control bits does not fix its six stale address bytes.

**Probe.** Quiesce reception and unlock configuration as required by the exact controller. Program a valid alternate locally administered unicast address with documented access widths, read back, then restore. A second receive-address slot, if documented, provides a useful control. A controlled frame-acceptance test after reset checks the effects independently of register readback. Realtek reachability is limited by DEV-12; Intel is directly implemented for the fixture.

**Mitigation.** Separate virtual permanent address from virtual current address. Track accepted current-address writes and device reset/autoload behavior, and program the physical receive filter consistently before reception can resume. Preserve control/valid bits and model write locks. Capture the permanent source deliberately, rather than assuming the firmware's current RAL0 is permanent.

**Validation.** Two distinct addresses; supported byte/dword forms; lock/unlock; RAH valid bit; reset/autoload; actual directed frame filtering. Check both the data returned and its effects. This is a deterministic register-semantic mismatch on an adopted controller.

### DEV-19 — Intel indexed port I/O bypasses the MMIO overlay for the same register

**Evidence.** Only the MMIO filter page at BAR0+0x5000 is registered (`crates/drivers/ethernet/src/intel.rs:100-104`), with RAL0 at page offset 0x400 (`intel.rs:48-53`). Initial interception contains MSR protection and VMRUN, not IOIO (`crates/vcpu/src/vcpu.rs:359-360`), and there is no Ethernet port-I/O handler. Current QEMU `hw/net/e1000e.c` exposes IOADDR/IODATA: `e1000e_io_read()` resolves `ioaddr` and calls `e1000e_core_read()`; `e1000e_io_write()` updates the index or the same core registers. Its PCI I/O BAR is registered separately from the MMIO BAR. This is the `e1000e` device actually selected by `crates/xtask/src/vm.rs:237`.

**Expected / actual.** Where the controller documents this indexed register window, both access mechanisms name the same RAL0/RAH0. MMIO returns the substituted MAC, while I/O returns the physical register's address. Unlike comparing permanent NVM against a changed current MAC, this compares two aliases of the **same current register** and has no legitimate permanent/current distinction.

**Probe.** Discover the supported I/O BAR from PCI. Read RAL0/RAH0 through documented MMIO dword accesses and through IOADDR/IODATA indices 0x5400/0x5404, with the normal index/data serialization. No EEPROM write or reset is needed. The exact I/O BAR and supported indirect range must be verified for each physical Intel family; the fixture implementation has been checked, but was not booted here.

**Mitigation.** Interpose the supported indexed port window and route both interfaces through the same register state, preserving index/data atomicity and concurrent index writers. Discover its BAR and follow its relocation. Cover other documented MMIO/flash/mailbox aliases per supported model.

**Validation.** Alias equality before and after current-MAC writes and reset; index readback; independent CPUs using serialized index/data pairs; relocation and I/O-decode disable/enable. This extends the earlier identity checklist with a stronger, direct alias comparison.

### DEV-03 — NVMe identifies the same namespace differently through alternate forms

**Evidence.** `crates/drivers/nvme/src/command.rs:112-121` recognizes only opcode Identify with CNS 0x00 or 0x01. Its claim that descriptors carry nothing replaced is false for NGUID/EUI64 descriptors. `crates/drivers/nvme/src/identify.rs:104-114` changes those identifiers in CNS 0x00. It changes only serial, NGUID and EUI64 (`identify.rs:4-11`).

**Expected / actual.** CNS 0x03 Namespace Identification Descriptor List may represent the same NGUID/EUI64 returned in CNS 0x00; CNS 0x11 can return the standard Identify Namespace structure for an allocated namespace. Those currently pass through unchanged. When both forms contain the same populated identifier, they disagree. UUID-only descriptor namespaces remain native, but do not necessarily offer a contradictory NGUID/EUI64 comparison.

**Probe.** Query supported CNS 0x00 and 0x03 for one namespace with a populated common identifier, then CNS 0x11 where supported. Compare only fields whose documented semantics identify the same namespace. Repeat across namespaces.

**Mitigation.** Keep one canonical virtual identity per namespace/controller and serialize it into every supported identity representation. Parse descriptors rather than patching unrelated fixed offsets. Include UUID and supported command-set-specific forms only where their defined payload carries identity. Keep zero/absent encodings, lengths, descriptor tags and terminators valid. Broader NQN/log coverage is DEV-13.

**Validation.** Cross-form equality; empty/zero identifiers; UUID-only cases; multiple namespaces; namespace creation/deletion/re-attachment; reset. This requires the device to support matching fields, not just any successful CNS query.

### DEV-04 — A legal batch of 17 Identifies exhausts tracking

**Evidence.** `crates/drivers/nvme/src/controller.rs:51` fixes `PENDING` at 16. `controller.rs:282-307` collects all commands before the hardware doorbell; `571-578` simply declines the seventeenth pending Identify. `276` still submits the complete guest batch. The existing overflow test explicitly expects the seventeenth command to pass unwatched.

**Expected / actual.** Identical successful queries to the same unchanged controller should return the same serial. With 17 outstanding valid requests, at most the tracked 16 get replacements; the remainder retain the native response. No delayed completion or elapsed-time observation is needed.

**Probe.** Use advertised/admin depths such as 32 that support at least 17 outstanding requests, with distinct CIDs and buffers, and ring once. Compare all successful responses. Avoid full-ring/tail-equals-head cases; this test needs no invalid queue state.

**Mitigation.** Size pending state from the accepted queue capacity at configuration time, or own shadow submission/backpressure so an identity command cannot reach hardware without tracked storage. Increasing one arbitrary constant only moves the discrepancy threshold.

**Validation.** Batches 1, 16, 17 and maximum legal depth; non-Identify commands interspersed; queue wrap; out-of-order completions; all response buffers receive one consistent identity.

### DEV-07 — A no-op NSSR write destroys the queue shadow

**Evidence.** Every write starting at NSSR calls `admin.reset()` and marks the controller disabled (`crates/drivers/nvme/src/controller.rs:185-190`). No value or CAP.NSSRS check exists. `regs.rs:13-27` extracts only CAP.DSTRD. Microsoft's `NVME_NVM_SUBSYSTEM_RESET` definition states that 0x4e564d65 requests reset and other values have no functional effect; current QEMU's `NVME_REG_NSSR` switch corroborates this.

**Expected / actual.** On a controller advertising NSSR, a full-dword zero write changes no hardware state. Pulzar forgets its live queues, so subsequent Identifies can return original identities while the physical controller continues normally.

**Probe.** Check CAP.NSSRS, issue Identify, write zero to NSSR with the documented dword width, issue Identify on the same live queues, compare. **If CAP.NSSRS is clear, this range is reserved and is not a universally valid hardware no-op probe.** A specific emulated device's defined behavior can still be compared separately.

**Mitigation.** Apply a reset transition only for a supported, accepted reset value/access. For a real subsystem reset, invalidate the state of every controller in that subsystem. Preserve state for defined no-ops.

**Validation.** Supported nonmagic writes preserve queues and identity; magic reset has proper scope; unsupported NSSR follows its actual specified reserved-register policy. This is deterministic when its capability precondition holds.

### DEV-06 — Controller reset loses retained configuration and carries old CID filters into new queues

**Evidence.** Falling CC.EN invokes `reset()` (`crates/drivers/nvme/src/controller.rs:501-505`), which erases AQA, ASQ and ACQ (`658-664`). Hardware controller reset preserves those configuration registers; current QEMU `nvme_ctrl_reset()` clears CC and transient queues but retains AQA/ASQ/ACQ. Pulzar then passes commands unwatched if its SQ is absent (`268-273`). Separately, `reset()` clears stragglers and completion state **before** calling `abandoned()` (`665-666`). `abandoned()` recreates old-CID stragglers at position zero because the completion queue is already gone (`624-640`); `378-385` and `606-616` can suppress a fresh command with the same CID at the first new CQ slot.

**Expected / actual.** After the documented disable/RDY-clear/reinitialize-queue-memory/enable sequence, software may reuse retained queue configuration. Hardware can operate while Pulzar no longer knows its queues. Even if all registers are rewritten, resetting with an outstanding tracked command can leave a stale CID rule in the new generation. The first new successful Identify with that CID is then ignored, and its real response remains.

**Probe.** On a disposable controller, disable/re-enable while retaining valid AQA/ASQ/ACQ register values and properly resetting queue memory, then compare Identify. Separately use a controller model to hold a command, reset, reprogram all queue registers, and complete a fresh reused CID at slot zero. Follow the device's RDY state protocol; do not use a duration as the observation.

**Mitigation.** Separate persistent register values from transient queue generation, cursors, phase and pending commands. Reconstruct queue state from retained registers on enable. Cancel old-generation pending/straggler state rather than treating reset commands as merely late. Distinguish controller, subsystem and PCI function reset domains.

**Validation.** No queue-register rewrite; partial rewrites with retained high halves; above-4-GiB queues; reset with outstanding commands; immediate CID reuse; different reset domains; no stale writes into a new buffer owner.

### DEV-05 — PRP traversal uses CPU page size instead of NVMe CC.MPS

**Evidence.** CC only models EN (`crates/drivers/nvme/src/regs.rs:31-40`); `controller.rs:183` records only that bit. `regs.rs:101` fixes PAGE=4096, and `crates/drivers/nvme/src/identify.rs:238-253` uses it to split PRP1/PRP2. Queue alignment is also fixed to that constant (`controller.rs:689-690`).

**Expected / actual.** NVMe PRP interpretation uses the controller's accepted memory page size. With MPS=1 and an Identify buffer at an 8-KiB page base+0xff0, the complete 4096-byte transfer fits in that actual page and PRP2 is unused. Pulzar instead splits at the internal 4-KiB boundary. It reads/writes part of the serial or namespace IDs through PRP2, leaving real response bytes untouched and potentially corrupting unrelated guest RAM if that unused pointer names reachable writable RAM. With zero or unmapped PRP2, errors may prevent some writes; corruption is conditional, not inevitable.

**Probe.** Only on CAP.MPSMIN/MAX allowing a larger page: use valid larger-page queue bases and the above valid PRP1 geometry. Compare fields and place sentinels in reachable unused-PRP2 memory in a controller test model. Never assume an out-of-range CC.MPS setting is a valid test.

**Mitigation.** Track accepted CC.MPS, validate against CAP, and pass negotiated page size through a typed DMA-buffer traversal routine. Interpret PRP2 only if the actual transfer crosses its first controller page. Reuse that routine for every supported identity form.

**Validation.** Every supported MPS; true boundary versus a 4-KiB boundary internal to a larger page; page-aligned buffers; fields crossing a true boundary; unused PRP2; untouched external sentinels. A 4096-byte Identify transfer spans at most two legal pages, so the absence of a general PRP-list walker is **not** an independent current Identify defect.

### DEV-10 — Device DMA addresses are treated as guest physical RAM

**Evidence.** ASQ/ACQ addresses go directly to `Partition::with_physical` (`crates/drivers/nvme/src/controller.rs:286-294`, `356-363`). PRPs become `PhysAddr` (`crates/drivers/nvme/src/command.rs:126-140`) and use generic `Physical::read/write` (`identify.rs:153-160`, `181-188`). That view translates through NPT (`crates/memory/src/physical.rs:42-45`, `68-81`), not the device's IOMMU context. No IOMMU/IVRS runtime interposition was found in the current Rust source search.

**Expected / actual.** A guest using the real IOMMU can program nonidentity IOVAs for queues and buffers. Hardware follows device DMA translation; Pulzar instead uses the same numeric value as GPA, potentially reading unrelated RAM, missing commands or rewriting the wrong buffer. Supported controller-memory queue/data placement (CMB/PMR) is a separate valid address-space case: the physical controller may support it while the guest RAM view refuses it.

**Current correction.** The earlier assertion that a CMB/MMIO hole necessarily risks an unchecked host direct-map dereference is fixed for this path. `Physical::ram_span()` now validates actual host RAM membership and returns `NonRam` before access (`physical.rs:263-293`), and read/write use it. Supported CMB/PMR operation can therefore still cause fail-open identity behavior, but the earlier direct host-fault allegation is not carried forward.

**Probe.** Give one valid SQ, CQ or Identify buffer a nonidentity IOVA and compare the response to identity-mapped operation. Independently place only the queues/buffers explicitly supported by the device in its controller memory. In a model, use sentinels at the numeric-GPA alias to reveal mistaken writes.

**Mitigation.** Represent pointers as device DMA addresses and resolve the active device translation context, including changes/invalidation and permitted controller-memory regions. A shadow-queue design with owned DMA buffers supplies the natural publication boundary but still must translate guest queue/data addresses correctly. Do not equate NPT translation with DMA translation.

**Validation.** Independent mappings for SQ/CQ/data; remapping and invalidation; identity/nonidentity modes; supported CMB/PMR placements; rejection before host-pointer use; no modifications to unrelated GPA aliases. Overall DMA isolation is addressed in the memory chapter.

### DEV-02 — NVMe exposes completion before rewriting data

**Evidence.** `crates/drivers/nvme/src/controller.rs:276-277` rings the real SQ and then observes its completion. `361-392` reads a DMA-published CQE, checks phase, then modifies the response in its original guest DMA buffer. `crates/drivers/nvme/src/lib.rs:68-77` acknowledges concurrent visibility. There are no shadow CQEs or private response buffers.

**Expected / actual.** Once a successful CQE is visible, the command's data is complete and stable until the guest permits reuse. Another vCPU can see a valid CQE, read the original identity and later read the replacement for the same completed command. The multi-byte replacement may also be observed partly applied. Worse, the guest can acknowledge and legitimately reuse the buffer after the visible completion, and Pulzar can subsequently overwrite the new owner's contents. Pausing only the submitting vCPU does not establish buffer ownership against other vCPUs or DMA observers.

**Probe.** Submit on one vCPU; route the completion interrupt to another or poll the CQ there. The observer checks phase normally and retains copies of completed data. A device model can stop at the publication boundary and exercise immediate acknowledgement/reuse deterministically. The finding is high-confidence ordering; natural occurrence on a given controller depends on the interleaving.

**Mitigation.** Own completion publication: private identity response DMA, shadow admin queues, rewrite first, copy final bytes to the guest, then publish the guest CQE with correct release ordering and deliver its interrupt. Include CID/buffer lifetime, guest CQ-head consumption, reset and abort cancellation. Interrupt suppression alone leaves polling and the original DMA bytes visible.

**Validation.** Polling and interrupt observers on another CPU; producer held immediately after physical completion; buffer reuse after guest CQE acknowledgement; concurrent controllers; reset/abort. Every guest-visible completed response must already be final and must receive no later interposer writes.

### DEV-08 — Ignoring CQ-head doorbells lets the observer miss an entire lap

**Evidence.** All nonzero doorbell offsets, including admin CQ head, are forwarded without updating admin observation (`crates/drivers/nvme/src/controller.rs:219-227`). `answered()` returns after one harvest if no Identify is pending (`332-338`). `harvested()` stops at the first unexpected phase (`375-376`).

**Expected / actual.** Legal non-Identify commands can complete and be consumed between SQ doorbells. For example, an ASQ of depth 8 and ACQ of depth 4 can submit six non-Identify commands in one batch, drain CQEs through CQ-head updates, and then submit Identify. If the opportunistic harvest ran before those completions, Pulzar can remain at slot0/phase1 while the real CQ has reached slot2/phase0. It then stops at slot0's phase0 and never observes the later Identify at slot2, leaving the original response. The command itself succeeded; identity depends on unrelated prior queue history.

**Probe.** A controlled controller model supplies the above completion/consumption sequence, respecting CQ capacity and legal SQ occupancy. Verify the new successful Identify without measuring how long the interposer waits. Naturally reproducing the sequence on real controllers requires suitable scheduling.

**Mitigation.** Integrate CQ consumption and producer ownership so the observation cursor cannot be overtaken. Shadow queues are a robust solution. An occasional SQ-doorbell harvest and an assumption of serialized admin commands are insufficient.

**Validation.** Unequal SQ/CQ depths; non-Identify batches spanning a CQ lap; independent CQ consumer CPU; phase wrap; out-of-order completion; Identify after a long history of unrelated valid traffic. Reuse of CIDs must be tied to command/queue generation, not a guessed completion position.

### DEV-11 — PCI relocation and lifecycle bypass fixed traps

**Evidence.** NVMe captures one BAR0, mapping and extent at adoption (`crates/drivers/nvme/src/controller.rs:132-138`, `149-161`); its module explicitly omits relocation (`lib.rs:62-66`). Ethernet registrations are likewise fixed (`intel.rs:100-104`, `realtek.rs:107-138`). PCI is a one-time inventory and does not discover later functions (`crates/pci/src/lib.rs:7-8`, `44-49`). The drivers iterate only that snapshot (`nvme/src/lib.rs:147-152`, `ethernet/src/lib.rs:134-145`). No config-space observers follow BAR/decode/FLR/power changes.

**Expected / actual.** After a documented disable-decode/program-valid-BAR/re-enable sequence, hardware moves but Pulzar's trap remains at the old address. New-address access can expose the native identity; old-address access still meets a stale interposer and potentially a different device. Hot-added devices or newly enabled VFs are not adopted. PCI function reset and power transitions can also invalidate current state without informing the shadow.

**Probe.** Relocate an adopted device to a valid unused aperture with correct bridge windows/alignment and compare identity. Test new functions only where hotplug/SR-IOV is actually supported. A guest is allowed to perform legal reconfiguration even if a typical boot driver rarely does so.

**Mitigation.** Observe both ECAM and legacy CF8/CFC configuration mechanisms. Track BARs, decode bits, bridge windows, resets, power states and function creation/removal; update host mappings and traps transactionally with the required global translation synchronization. Reuse existing PCI inventory and capability types as input to a deliberate runtime state model.

**Validation.** Below/above-4-GiB relocation; split 64-bit BAR writes in both orders; bridge changes; decode disable/enable; FLR; D-state transitions; supported VF lifecycle. Confirm the old aperture stops answering for the old device.

### DEV-14 — Vendor-only Ethernet matching is not a hardware support model

**Evidence.** `crates/drivers/ethernet/src/lib.rs:137-145` matches Ethernet class and vendor only. Intel always interprets BAR0+0x5400 as RAL0/RAH0 (`intel.rs:48-53`, `114-134`); Realtek always interprets the classic 256-byte register file and 0x50 serial control byte (`realtek.rs:51-65`). No PCI device/revision/layout check precedes either overlay.

**Expected / actual.** Intel's vendor space includes controllers whose MAC is read through an admin queue or VF mailbox, not this register pair. The checked Linux i40e implementation obtains MACs via `i40e_aq_mac_address_read()` from `i40e_get_mac_addr()`. On an incompatible model, adoption can replace unrelated register bytes or fail to interpose the actual identity path. Which wrong-register effect occurs requires that model's documentation; vendor matching alone does not prove every Intel device will malfunction. In particular, ixgbe's RAL0 is also 0x5400 and is not a sound example of a differing first-register offset.

**Probe.** For an affected device, compare the real driver's documented identity query with the assumed overlay, and inspect documented register semantics at the overlaid address. Use actual device capabilities; do not invent a register meaning for an unsupported family.

**Mitigation.** Explicit device/revision/family support table, including BAR selection and reset/write semantics. Adopt only known supported layouts. Add additional admin-queue/mailbox families deliberately, leaving unsupported models as reported coverage gaps rather than intercepting arbitrary offsets.

**Validation.** A matrix of supported device IDs and revisions, VFs, i40e/ice candidates and Realtek generations; no unrelated register bytes changed. Device ID tests alone are insufficient without lifecycle and alternate-interface tests.

## Medium severity

### DEV-15 — Realtek EEPROM parsing assumes padding and ignores access mode

**Evidence.** `crates/drivers/ethernet/src/eeprom.rs:52-60` fixes command length at `5 + address_bits`; `148-179` counts every clock from select, rather than seeking the serial start bit. Decode occurs only at that fixed length (`209-218`). Input mode bits 7:6 are never inspected by `wrote()`, and `drives()` overrides output whenever selected (`203-205`). `realtek.rs:271-275` sends every write spanning the control byte to it, and `245-261` overlays output without a mode check. Existing tests generate the same fixed padding (`eeprom.rs:281-298`).

**Expected / actual.** Supported Microwire parts synchronize on the start bit and accept differing leading-zero counts. Pulzar can decode response clocks as command bits or return shifted/wrong data for otherwise equivalent legal reads, even for unchanged configuration words. The RTL8139 register's normal/autoload/programming/config-write modes also select different behavior; the current model can consume/drive serial state outside EEPROM programming mode. Current QEMU's parser waits for the first one, and its Cfg9346 access passes wires to the EEPROM only in programming mode (0x80).

**Probe.** On a genuinely adopted supported EEPROM, read a nonidentity word with the minimum legal start+opcode+address sequence and with extra leading zeros. Compare defined output/control behavior across documented access modes. Do not rely on undefined simultaneous chip-select/clock transitions.

**Mitigation.** Implement the exact supported chip's start/opcode/address/data state machine and controller mode gating, including deselect and autoload behavior. Keep native chip semantics separate from QEMU-specific stream behavior.

**Validation.** Several leading-zero counts, every address, partial command deselect, mode transitions, sequential reads and wrap as documented for the chip. **Correction:** sequential address advance/wrap now exists at `eeprom.rs:181-192`; it is not a currently missing implementation. Fixture reachability remains latent because of DEV-12.

### DEV-16 — Writable EEPROM effects are hidden behind an immutable snapshot

**Evidence.** EEPROM words are immutable (`crates/drivers/ethernet/src/eeprom.rs:69-78`). Only Read/Silent operations exist (`103-109`, `209-215`). `realtek.rs:271-281` forwards all physical wire writes; the shadow never performs accepted write, erase or protection operations. `drives()` always supplies its own output while selected, so hardware ready/busy signaling is not transparently forwarded either. Harvest modifies only three address words (`realtek.rs:216-220`).

**Expected / actual.** For a writable supported EEPROM, hardware may accept a write to a nonidentity configuration word while the guest keeps reading the original snapshot. A subsequent reload can change hardware behavior without changing the shadow's reported contents. Where the particular image format has a checksum over MAC words, changing those words alone also invalidates that checksum. No universal RTL8139 checksum requirement is asserted.

**Probe.** Prefer a device model. Use documented write enable, writable scratch/config word, ready protocol, readback, protection and reload. No physical EEPROM write was performed during this audit; an on-device write requires a sacrificial/recoverable test setup.

**Mitigation.** Either implement supported operations against a coherent virtual NVM image, including persistence and reload effects, or proxy accepted operations while keeping shadow and physical effects consistent. A read-only policy must reproduce documented write protection, not physically accept writes behind stale reads. Update only actual format-defined checksums.

**Validation.** Write/erase/protect/readback; ready state, without duration measurements; reset/autoload; identity and nonidentity words; checksum consistency for each supported image format. Conditional on the device being writable and successfully adopted.

### DEV-09 — Completion acquisition still reads payload before status validity

**Evidence.** `crates/drivers/nvme/src/controller.rs:361-375` reads a 16-byte CQE, then tests phase and uses the copied CID. `crates/memory/src/physical.rs:68-81` delegates the copy to `DirectMap::read`. For 16 bytes the current implementation uses opaque `rep movsb` (`crates/paging/src/direct.rs:275-279`, `434-441`), not a dedicated status-acquire followed by stable payload reads.

**Expected / actual.** A DMA consumer must establish the validity/phase publication before depending on the remaining fields. A producer can write the entry fields and publish status last; reading bytes before that publication can combine old content with a fresh phase. The current opaque assembly prevents the earlier ordinary-Rust-copy/compiler-aliasing issue, but it does not convert a multi-byte read begun before publication into an acquired complete CQE. A Rust mutex orders host threads, not device DMA.

**Probe.** Use a producer model that writes payload and then phase separately while the consumer copies the entry. Verify it never consumes an old CID with a fresh phase. Real controller manifestations depend on DMA transaction granularity and actual execution; this is not claimed to be a deterministic probe on every x86 build.

**Mitigation.** Introduce an appropriate foreign/DMA status read of its atomic width, followed by the platform's required compiler/hardware acquire ordering and stable field/data reads. Corresponding release publication is needed for shadow CQEs. Reuse the existing opaque foreign-memory boundary rather than returning to ordinary racing Rust copies.

**Validation.** Split producer publication, CQ reuse and phase wrap; optimized access inspection; never mix old/new CID or status; response reads only after acquired completion. **Correction:** the old `copy_nonoverlapping` premise is fixed and is not evidence for the current finding.

### DEV-18 — Adoption starts from fictitious disabled queues; failures can leave partial interposition

**Evidence.** NVMe adoption reads CAP and constructs `Admin::new()` (`crates/drivers/nvme/src/controller.rs:117-138`), with disabled/empty queue state (`482-493`). It does not capture current CC/AQA/ASQ/ACQ or live cursors. Devices are adopted only at the firmware handoff (`crates/exits/src/firmware.rs:299-314`). Failures log and continue (`nvme/src/lib.rs:153-186`, `ethernet/src/lib.rs:147-168`). `Partition::interpose()` protects NPT before registering a device and returns early on a later failure (`crates/partition/src/lib.rs:176-195`); previous registrations and protection are not rolled back with their accumulated `Change`.

**Expected / actual.** A guest retaining a valid initialized controller across handoff can keep issuing commands through queues Pulzar never learned, then see different identity once it reprograms those registers. Successful adoption does not imply complete coverage of live state. On registration failure, a device reported as left alone may instead have part of its interception installed. BAR sizing also assumes the takeover boundary makes its temporary decode changes safe (`crates/pci/src/size.rs:55-64`); live DMA/controller ownership deserves explicit quiescence rather than inference from CPU ownership alone.

**Probe.** Controlled boot harness retains initialized queues and does no unnecessary reset after handoff. Fault-inject registration at each allocation/map/second-region step and inspect both NPT and registered device state. Before/after-boot identity comparison belongs jointly to the firmware chapter.

**Mitigation.** Adopt at a known owned/quiescent controller boundary, or capture all relevant live state coherently. Make installation transactional, or complete/roll back a documented safe state and pay required translation barriers even on error. Declare unsupported coverage instead of calling a partial interception native passthrough.

**Validation.** Already-enabled controller, retained queues, delayed reprogramming, outstanding DMA at takeover, per-step registration failures and multiple controllers with one failure. Exact hardware disturbance is conditional; absence of live queue capture and transactional installation is confirmed.

### DEV-12 — Realtek MMIO adoption uses BAR0 even when BAR0 is port I/O

**Evidence.** `crates/drivers/ethernet/src/realtek.rs:91-99` uses only BAR0's `memory_base()` and sizes slot0. `crates/pci/src/bar.rs:84-88` refuses a port BAR as memory. The fixture selects `rtl8139` (`crates/xtask/src/vm.rs:242`); current QEMU `hw/net/rtl8139.c` registers BAR0 as I/O and BAR1 as MMIO. This was rechecked from current source.

**Expected / actual.** That fixture is rejected as `Unaddressed` before its Realtek MAC/EEPROM overlay exists. Conventional real controllers with that layout are likewise skipped. This is a coverage failure and explains why tests against the intended fixture may never exercise EEPROM emulation; a native Realtek identity alone does not prove Pulzar's presence.

**Probe.** Compare the PCI BAR inventory with registered interception and actual MMIO/PIO identities. The fixture's Realtek path should currently remain native.

**Mitigation.** For each explicitly supported model, select and validate its documented memory BAR using the existing typed BAR inventory. Interpose its I/O alias too; merely choosing BAR1 leaves an alternate path.

**Validation.** Actual RTL8139 BAR0-I/O/BAR1-MMIO layout; representative supported RTL8168/8169 layouts; unsupported revisions; both I/O and MMIO behavior. Fixing this exposes the latent Realtek correctness defects above, so adoption should not be treated as the only required fix.

### DEV-13 — Alternative factory identity surfaces are still native

**Evidence.** Intel NVM access is explicitly left untrapped (`crates/drivers/ethernet/src/intel.rs:23-32`, `ethernet/src/lib.rs:61-67`). Realtek I/O is explicitly left native (`ethernet/src/lib.rs:69-74`). PCI DSN is read into inventory, not interposed (`crates/pci/src/extended.rs:552-554`); no VPD/DSN rewrite is present in these driver registrations. NVMe only rewrites three fields and ignores other opcodes (`nvme/src/identify.rs:4-11`, `command.rs:112-121`).

**Expected / actual.** Native EEPROM/flash/mailbox factory addresses can remain available alongside claimed replacement permanent identities. NVMe subsystem NQN is unchanged, including devices whose NQN is derived from native identity; supported Persistent Event Log/vendor identity pages can carry additional original identity. PCI DSN/VPD may be independent values or additional representations. Most unhandled NVMe commands do not carry identity, and SMART alone is not asserted to contain a serial.

**Probe.** Enumerate documented advertised identity-bearing interfaces and compare fields only where the specification/device defines their relationship. Comparing current MAC against permanent MAC alone is inconclusive because native software can change current MAC; use reset/permanent semantics or the direct alias DEV-19 instead. Unrelated DSN and disk serial values need not be equal.

**Mitigation.** Decide exactly which identity is being replaced and enumerate all representations per supported controller. Use one canonical mapping, with serialization and checksums appropriate to each interface. Preserve unrelated native vendor/device identity when the goal is architectural transparency. Restricting support explicitly is preferable to promising universal concealment from a partial overlay.

**Validation.** Permanent-address queries, NVM dump APIs, documented flash/mailbox interfaces, port/MMIO aliases, advertised NVMe forms/logs/NQN, and actual documented DSN/VPD relationships. A missing replacement is high-confidence; strength as a virtualization detector is interface dependent.

### DEV-20 — Two distinct valid MAC suffixes produce exactly the same replacement

**Evidence.** `crates/drivers/ethernet/src/mac.rs:80-86` independently transforms only the final three MAC bytes with `spoof::bytes`; that function XORs them with a stream that itself depends on the input (`crates/spoof/src/lib.rs:98-107`, `116-127`). This is not a permutation of the 24-bit suffix domain. A local harness linked against the current release `spoof` crate with the current `config::serial_seed()` bytes produced:

```text
00:03:a7 -> [28, 5f, 9e]
00:12:c2 -> [28, 5f, 9e]
collision: true
```

The result was executed, not inferred from a probability estimate. For any shared first three MAC bytes, those two distinct full input addresses become the same full output address. The harness is saved as `mac-collision.rs` in this report directory. Its successful build used `rustc --edition=2024 -C opt-level=3 -C lto=fat`, matching the existing release crate's LTO mode. An initial standalone link without LTO failed to consume that existing archive; the corrected link and executable both succeeded.

**Expected / actual.** Distinct valid addresses should remain distinct when both are exposed simultaneously. The transform can create duplicate current/permanent identities and, once the guest programs the advertised values into physical filters, ambiguous frame routing. Actual reachability requires matching original suffixes on interfaces with the same prefix; it is not claimed that arbitrary two installed cards collide. A firmware/device model can validly initialize the two current register addresses before adoption to demonstrate it without guessing physical serials.

**Probe.** Two same-prefix interfaces with these original suffixes; compare their advertised addresses after adoption and their receive-filter behavior after ordinary driver programming. The compiled suffix demonstration already establishes the mapping defect; no live network effect was tested. Duplicate MAC addresses alone are not proof of virtualization: native misconfiguration can produce them too. Attribution requires the controlled distinct-input/replacement comparison or corroborating interposition evidence.

**Mitigation.** Use a suitable established keyed permutation over the intended fixed suffix domain when preserving a shared prefix and global one-to-one mapping is required, or maintain a persistent canonical allocation with explicit collision detection for all jointly visible identities. A generic PRF truncated to 24 bits alone is not a uniqueness guarantee. Define how different machine keys and absent identities interact with the uniqueness domain.

**Validation.** Retain this pair as a regression example, check the intended domain for injectivity when practical, and test two-controller enumeration/filter programming. Validate zero and reserved encodings separately.

## Low severity / identity-design limitations

### DEV-17 — The transform is recognizable, only superficially format preserving, and not collision free

**Evidence.** A fixed public 16-byte seed is compiled into every machine (`crates/config/src/lib.rs:33-45`). `crates/spoof/src/lib.rs:82-90`, `98-107`, `116-127`, and `163-167` implement deterministic character-class substitution/binary XOR with a noncryptographic SplitMix64-derived stream. MAC transformation covers only the final three bytes (`crates/drivers/ethernet/src/mac.rs:83-88`). All-zero binary inputs are left unchanged (`spoof/src/lib.rs:98-101`), and the text transform preserves zero positions (`133-142`).

**Expected / actual.** If the guest obtains an original identity from another path, it can calculate the exact replacement for this known build. A public transform over a 24-bit MAC suffix is enumerable and does not establish unlinkability. A valid zero MAC suffix is left unchanged even though it does not mean “absent MAC.” Character-class preservation does not preserve a vendor's prefix/check digit/serial grammar. Changing every NGUID/EUI64 byte ignores structure/allocation fields; whether a result is inconsistent requires the relevant identifier specification and actual manufacturer's rules. Nonzero outputs are not enforced; the independently demonstrated MAC collision is DEV-20.

**Probe.** Compare known original/replacement pairs or documented model relationships, not generic “random-looking serial” heuristics. The fixture retains its conventional `52:54:00` OUI (`crates/xtask/src/vm.rs:58-61`); this identifies the underlying QEMU fixture, not necessarily Pulzar. Native OUIs are expected on bare metal.

**Mitigation.** If identity pseudonyms are a product requirement, use a persistent per-machine secret and an established keyed primitive with explicit field domains, legal structured serialization and collision handling. Preserve genuine absent encodings, not every zero suffix or arbitrary original position. If the only objective is faithful hardware semantics, native identity is already the least surprising behavior; identity concealment is a separate design choice, not a prerequisite of virtualization correctness.

**Validation.** Known-input recognition, cross-boot stability, different machine keys, zero-suffix valid MACs, model grammar, structured NGUID/EUI64 rules, and generated collision/zero-output populations. Do not claim a secret or realistic serial removes other virtualization detectors.

## Claims rechecked and not counted as current confirmed detectors

- **PCIe Admin Identify with an SGL:** not a valid generic bypass. NVMe-over-PCIe Admin commands use PRPs; current QEMU `nvme_admin_cmd()` explicitly rejects non-PRP PSDT. This code's lack of an SGL parser does not justify a valid-Identify finding.
- **PRP lists for current Identify data:** 4096-byte responses and legal controller pages of at least 4096 bytes need at most two data pages. The confirmed defect is CC.MPS interpretation, not missing list traversal for this transfer size. Larger future responses require an appropriate walker.
- **A full SQ ring whose new tail equals its old tail:** not used as a detector; native ring capacity/empty-slot rules already constrain this. DEV-04 uses 17 requests in an adequately sized queue.
- **One-entry queue assumptions, out-of-range doorbells, arbitrary narrow/unaligned/locked/vector MMIO:** code comments/tests make assumptions, but those accesses are not universally defined for every physical device. Only documented supported access forms establish a conclusive native comparison. Common instruction emulation is covered separately.
- **Doorbell Buffer Config silently replacing all Admin MMIO doorbells:** current QEMU's admin-doorbell path quotes the requirement to update the corresponding controller doorbell property as well as the shadow entry. A broad claim that a compliant Admin Identify can omit all such writes is not substantiated here. Device-specific extensions would need their own contract.
- **An absent sequential EEPROM implementation:** no longer true; current `eeprom.rs:181-192` advances and wraps. Actual chip versus QEMU stream semantics still need the native model oracle.
- **Ordinary Rust bulk copying of device-produced data:** current `DirectMap` has an opaque foreign-memory assembly boundary. DEV-09 is specifically about acquire order, not the superseded ordinary-copy premise.
- **Unchecked host direct-map access for a supported CMB/MMIO buffer:** current `Physical::ram_span` checks mapping membership and rejects non-RAM. The remaining gap is valid device-DMA address interpretation and support, not that older unsafe hole.
- **A different layout for every Intel Ethernet family:** false. Match exact models; do not substitute vendor stereotypes for register documentation.

## Verification plan and implementation order

1. Establish exact supported device/revision profiles and identity policy. Fix Realtek BAR selection only together with its protocol fixes; otherwise previously skipped hardware starts encountering the latent faults.
2. Fix simple deterministic contradictions first: current MAC read/write/effects, indexed I/O aliases, namespace cross-form identity, legal queue batch capacity and no-op NSSR transitions.
3. Build an owned NVMe command/completion lifecycle that resolves device DMA addresses, uses CC.MPS, retains reset-domain register state, and publishes final data before guest CQEs. This jointly addresses publication, cursor/lap, buffer lifetime and generation bugs; isolated patches cannot establish the missing ownership boundary.
4. Extend PCI runtime lifecycle handling so those guarantees survive BAR/decode/bridge changes, reset, power state and new functions. Registration needs a transactional failure policy.
5. Validate against a controllable device model before physical experiments: split DMA publication, intentional CQ laps, reset with commands in flight, immutable sentinels and deliberate mapping aliases reveal the state-machine failures without timing measurements. Then run the same valid command/register suite natively and under Pulzar on each supported controller. Existing pure unit tests and image builds are necessary but insufficient.

External source/spec references were reread on 2026-10-10 for corroboration. Implementation sources are not substitutes for the exact hardware specification:

- [Microsoft NVME_NVM_SUBSYSTEM_RESET](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_nvm_subsystem_reset) — nonmagic writes have no functional effect.
- [Microsoft NVME_CONTROLLER_REGISTERS](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_controller_registers) — register/capability context; NSSR use requires support.
- [QEMU NVMe controller](https://github.com/qemu/qemu/blob/master/hw/nvme/ctrl.c) — current PRP/MPS mapping, reset retention, NSSR no-op, descriptor forms, Admin SGL rejection and Admin doorbell-buffer handling.
- [QEMU e1000e](https://github.com/qemu/qemu/blob/master/hw/net/e1000e.c) — indexed port I/O reaches the same core register file as MMIO; separate PCI I/O BAR.
- [QEMU RTL8139](https://github.com/qemu/qemu/blob/master/hw/net/rtl8139.c) — BAR0 I/O/BAR1 MMIO, start-bit synchronization and controller EEPROM mode gating. Its chosen sequential-read behavior is not a universal chip specification.
- [Linux i40e common](https://github.com/torvalds/linux/blob/master/drivers/net/ethernet/intel/i40e/i40e_common.c) — admin-queue MAC-address retrieval rather than a universal vendor register layout.

