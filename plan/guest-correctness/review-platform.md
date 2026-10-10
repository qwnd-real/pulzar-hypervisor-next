# Independent review: APIC, devices and firmware

Reviewed 10 October 2026 against Pulzar revision
`97faccae85a4481beb1d1ec7952d50cea177ef37`. This is an independent challenge of
`06-interrupts-apic.md`, `07-devices-identity.md` and
`08-platform-firmware.md`, concentrating on strong findings, native architectural
rules, access prerequisites and mitigations. It is not a second complete audit.
No production source was edited and no privileged guest/hardware experiment was
performed. Timing measurements and vTPM remain excluded.

## Assessment and wording corrections

The strongest findings withstand independent source checks. No finding in these
three chapters was disproved. The documents already distinguish most device
coverage failures from architectural detectors and already avoid several stale
claims. Two small qualifications improve the final report:

1. **APIC-10:** keep the NMI-IPI acceptance finding, but replace the broad phrase
   “global disable disables ... all interrupt types” with the narrower rule being
   tested: globally disabled LAPICs should not be selected as recipients of these
   APIC-originated NMI IPIs. AMD section 16.3.1 states that AE=0 disables the LAPIC
   and its LVT interrupts, while its ICR description separately says ExtINT can
   be delivered even if the APIC is disabled. Those passages should not be
   flattened into a universal assertion about every event source. A native
   model test is still required. Current KVM provides corroborating implementation
   evidence: `kvm_apic_present()` includes the hardware enable bit, and ordinary
   IPI target enumeration skips absent targets before NMI injection. Looking only
   at KVM's final NMI-injection switch would miss that earlier filter.
2. **DEV-20:** the executed collision proves the replacement function is not
   injective and can merge two originally distinct MAC addresses. This is an
   identity-mapping correctness defect. Duplicate MAC addresses can also exist
   on native networks; a duplicated replacement, without the original-address
   relationship or controlled before/after experiment, is not proof of a running
   hypervisor. Retain that distinction in the consolidated index and conclusions.

The APIC chapters' existing native-model qualifications remain particularly
important for APIC-10, APIC-11, APIC-14 and APIC-15. A confirmed source discrepancy
is not the same as an executed bare-metal differential test.

## Independently corroborated APIC findings

- **APIC-01:** visually inspected the original AMD PDF, table 15-22, printed
  page 590 (PDF page 653). The row for `0x500..0x570` explicitly allows reads and
  makes writes traps when host `CPUID.8000000A.EDX[27]=1`; without the bit, reads
  and writes fault. The extracted text misaligns rows, but the rendered table
  resolves them. `Register::avic_access` always calls these writes faults.
  `Answer::of` then selects memory emulation for active xAVIC, and the refusal
  path calls `step_over` at the already advanced RIP. The next-instruction-skip
  mechanism is established. A host with the bit and active xAVIC is required.
- **APIC-02:** the exit path's software priority observation stores
  `Priority::of_class(class)`, erasing TPR's low nibble. A TPR write/read round
  trip therefore suffices on the software path. The proposed fix correctly
  recognizes that equal-class CR8 writes must still clear subpriority and cannot
  be detected merely by comparing the old and new priority classes.
- **APIC-03:** AMD figure 16-2 defines APIC base address bits 51:12 as R/W and
  BSC/BSP bit 8 as RO. `ApicBase::written` reconstructs the base using
  `DEFAULT_PAGE`, discarding the supplied address. The report correctly treats
  base relocation and BSP-bit writability as different questions.
- **APIC-04 and APIC-05:** the software injector marks NMI blocked before entry;
  harvest of interrupted NMI delivery only raises NMI debt. IRET tracking keeps
  only the prior RIP and clears the block after any later differing RIP.
  AMD section 8.1.4 explicitly requires IRET completion, or the outgoing-TSS
  update boundary for task switching, and explicitly keeps NMI masked during a
  handler for an IRET fault before those points. The report is using the AMD
  rule, not an assumed Intel rule. Faulting-IRET and interrupted-delivery guest
  tests remain unexecuted.
- **APIC-06:** the external path puts the vector into the ordinary request
  machinery despite its own later special ISR treatment. AMD section 16.6.3
  sends ExtINT directly to the core; section 15.13.5 says ExtINT ignores TPR.
  Fixing only the eventual ISR bit would not correct earlier nomination/window
  filtering. A functioning legacy PIC/virtual-wire source is a real prerequisite.
- **APIC-07 and APIC-08:** source-vector restrictions and top-class level-to-edge
  conversion are explicit in the implementation. Host vector reservation is
  independent of architectural guest-vector legality. Passthrough IOAPIC/MSI
  sources remain relevant even where LVT programming refuses a conflicting
  vector. Separating guest TMR readback from physical EOI ownership in the
  proposed mitigation is necessary: changing only TMR would leave remote-IRR and
  reassertion behavior wrong.
- **APIC-09:** physical promotion to x2APIC has no reverse transition;
  `set_logical_routing` refuses writes when the physical controller remains in
  that mode. The implementation explicitly logs the resulting logical-destination
  disagreement. The proposed test correctly compares software IPI routing with
  an independently controlled, passed-through logical device interrupt.
- **APIC-11:** visually inspected AMD figure 16-15, printed page 662 (PDF page
  725). The AMD error LVT actually has message-type bits 10:8. Thus interpreting
  those bits as necessarily Intel-style reserved bits would be a false
  correction. Source accepts an NMI configuration but `delivery::error::raised`
  admits only Fixed. Supported message-type behavior should still be established
  for the exact processor used for a native test.
- **APIC-12:** the successful-register/absent-SMI-effect mismatch is established
  in source. The report correctly requires a known observable SMM operation and
  declines to count arbitrary SMI silence as proof. Forwarding an SMI into the
  real host is not a sufficient fix.
- **APIC-13 and APIC-14:** the report correctly distinguishes xAVIC direct backing
  reads from intercepted x2APIC LVT reads. Table 15-22 explicitly allows other
  unlisted backing locations; clearing a guest capability bit cannot alter the
  host AVIC access classifier. For reserved offsets, retain the documented-error
  and exact-model prerequisites; unspecified read data alone is not a detector.
- **APIC-15:** AMD section 16.6.2 explicitly describes APR selection, focus,
  and highest-APIC-ID tie breaking. The code's vector-based choice does not
  implement those rules. The existing model qualification is prudent because
  modern processor implementations and exposed modes must be established before
  interpreting a hardware result. Correct arithmetic over stale remote priority
  state would still be insufficient.
- **APIC-16:** `CURRENT > INITIAL` is a register-contract observation, so it
  fits the non-timing scope despite involving a timer. The report correctly does
  not infer failure from a negative sample or recommend removing host-progress
  protection without replacing its function.

## Independently corroborated device findings

- **DEV-01:** Intel's read filter holds an immutable captured replacement while
  writes pass through. Read/write disagreement is direct and does not depend on
  guessing an original permanent identity. The proposed separation of permanent
  and current MAC, including physical filter effects, is necessary.
- **DEV-19:** the saved QEMU e1000e implementation uses indexed I/O to reach the
  same core register file, whereas Pulzar only registers the MMIO page. This is
  stronger than comparing permanent NVM with a legitimately changed current MAC.
  Treat fixture evidence and actual physical controller support separately.
- **DEV-03, DEV-04 and DEV-07:** the source matches only CNS 00/01, has a fixed
  sixteen-command holding array, and resets shadow state on every NSSR write.
  The probes correctly require supported matching identity forms, sufficient
  queue depth, and CAP.NSSRS respectively. An unsupported reserved NSSR register
  must not be turned into a universal defined-no-op test.
- **DEV-05:** fixed 4096-byte geometry is present in PRP traversal while CC.MPS is
  not modeled. For larger accepted controller pages, a valid response can cross
  an internal 4-KiB boundary without using PRP2. Keep arbitrary-unused-PRP2
  corruption conditional on the device's ignored-field rules; the wrong split
  and incomplete replacement do not require that stronger corruption outcome.
- **DEV-06:** reset drops AQA/ASQ/ACQ and then recreates stragglers from pending
  CIDs after the completion queue has been cleared. The two problems are
  different: loss of retained register configuration and carryover of old queue
  generation state. The suggested reset-domain/generation split addresses both.
- **DEV-02, DEV-08 and DEV-09:** no guest completion publication boundary is
  owned. Post-completion buffer mutation, an observer overtaken by CQ wrap, and
  reading payload before acquiring phase are distinct manifestations. The
  reports correctly avoid calling them elapsed-time tests. Their actual device
  interleavings remain unexecuted and should be exercised with a controlled
  producer before physical hardware. Shadow queues require a complete ownership
  protocol; merely suppressing the interrupt leaves polling observable.
- **DEV-10 and DEV-11:** device DMA addresses are interpreted through guest RAM
  translation, and interception is tied to initial PCI BARs/configuration.
  Neither assumption holds for general guest IOMMU use or legal PCI relocation.
  The updated `ram_span` membership check disproves the old unchecked-CMB-pointer
  claim but does not solve DMA-address interpretation. The report preserves this
  distinction.
- **DEV-12, DEV-14, DEV-15 and DEV-16:** vendor-only model selection and BAR0-only
  Realtek adoption are established. The fixture's BAR0 is I/O, so its EEPROM
  emulation defects must not be described as currently executed by that fixture.
  The report correctly marks the latent path and notes that sequential EEPROM
  reads are now implemented. Correcting adoption alone would expose the existing
  protocol omissions; it is not a complete Realtek fix.
- **DEV-13, DEV-17 and DEV-20:** native remaining identity surfaces, a public
  recognizable transform and the executed suffix collision are valid observations,
  with different evidentiary strength. None makes native vendor IDs, native OUIs,
  or a normal permanent/current MAC difference proof of virtualization.
- **DEV-18:** adoption initializes a fictitious disabled queue model and the
  registration sequence is not transactional. Its exact hardware disturbance
  remains conditional on preexisting device activity or an installation failure.

## Firmware and scope checks

- **PLAT-01:** the marker handler checks stage but not call origin/CPL, and the
  successful-EBS marker reaches table restoration, device adoption and AP start.
  AMD section 15.18 expressly says VMMCALL performs no CPL check, so hardware does
  not rescue the missing origin check. The chapter already explains why validating
  a known portal RIP is not authentication against a guest able to jump there.
- **PLAT-02:** the original boot-services table is restored, and portal retirement
  advances to `Gone` before concealment/barrier succeeds. The current report
  accurately avoids the obsolete permanent-hook claim. A copied bootstrap page
  remains observable regardless of later concealment.
- **PLAT-03 to PLAT-05:** persistent allocation, deployment/boot-chain evidence,
  and serial initialization are legitimate fingerprints, but do not uniquely
  identify an active hypervisor. Quiet logging still reaches hardware probing
  and initialization. The framebuffer is retired before first guest entry.
- **PLAT-06 and PLAT-07:** a lifecycle coverage gap and outer-QEMU artifacts are
  correctly separated from demonstrated Pulzar failures on bare metal. The
  staging-path mismatch belongs in validation notes, not the detector count.

## Evidence and remaining validation

The primary architectural authority was AMD64 APM volume 2, publication 24593,
revision 3.45 (July 2026), using both the local text extraction and original PDF.
The independently inspected table images are `apm-avic-table-review.png` and
`apm-error-lvt-review.png`. The review additionally downloaded current Linux KVM
`arch/x86/kvm/lapic.c` and `lapic.h` on 10 October 2026, saved as
`kvm-lapic-review.txt` and `kvm-lapic-header-review.txt`; this is corroborating
implementation evidence, not a replacement for AMD hardware rules. The device
chapter's saved QEMU references were read as model-specific evidence.

No native APIC disable, relocation, NMI, SMI, PMC, EEPROM, device-reset or DMA
operation was executed. No Pulzar guest was booted. Previously passing unit
tests and image checks were not rerun because this review changes only local
audit artifacts. The strongest next validation work remains controlled AMD
guest instruction/event tests and deterministic device publication/reset tests,
followed by the same legal operations on the exact supported bare-metal models.
