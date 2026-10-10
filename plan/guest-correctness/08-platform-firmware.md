# Firmware and platform observations

Revision `97faccae85a4481beb1d1ec7952d50cea177ef37`; 10 October 2026.
This chapter excludes timing and all vTPM implementation details. Most artifacts
below prove that the boot environment changed, not uniquely that a hypervisor is
currently running. They must not receive the same confidence label as a responding
Pulzar hypercall.

## PLAT-01 — Portal notifications trust marker values rather than their origin

**Medium correctness severity; guest-firmware prerequisite; confirmed trust gap.**

`crates/exits/src/firmware.rs:128-158` dispatches notifications using RDX and
lifecycle stage. It does not require CPL0 or a RIP at a specific portal VMMCALL.
`loader` at lines 163-202 treats the `LoaderUnloaded` marker as sufficient reason
to wipe the loader; `handed` at lines 270-337 treats the successful-EBS marker as
authority to restore tables, mask controllers, adopt devices and start APs. An
arbitrary guest-firmware call can cause those actions while the real UEFI service
has not performed the claimed transition. The public markers are in
`crates/portal/src/lib.rs:367-388`.

This is not a post-boot arbitrary host-memory write: the target range and actions
are fixed and stages constrain when calls work. It is a way to force premature
boot-state changes and expose the portal protocol. Guest firmware already has
substantial control over its own boot, so the practical security impact depends
on whether pre-EBS guest code is trusted.

**Mitigation:** Validate lifecycle, expected CPL and the actual instruction origin
before accepting a marker. Keep state owned by the host and validate returned
status. Origin checks prevent accidental/spurious calls but do not authenticate
an adversarial guest that can jump into the portal; document that trust boundary
and avoid treating guest reports alone as proof that a destructive firmware
operation occurred. Use a protocol whose failure leaves the guest in a defined
state. Do not add a public secret marker and call it authentication.

**Validation:** In a controlled UEFI test image, issue each marker from outside
the portal, with wrong stage/status/CPL, and verify it cannot unload/wipe images,
start APs or retire boot services. Exercise genuine EBS retries and successful
handover as regression cases.

## PLAT-02 — Guest UEFI can inspect and retain the portal and hooked boot table

**Medium observability; easy with guest-firmware access, harder after OS boot;
confirmed temporary exposure.**

`crates/portal/src/portal.S:20-25` replaces ExitBootServices with an address in
the portal, and the stub contains recognizable VMMCALL sequences. Parameters
include the original service pointer and image handles
(`crates/portal/src/lib.rs:292-325`). The guest boot manager is itself executed
under this environment. It can enumerate LoadedImage protocols, inspect the
service address, and copy portal bytes before EBS. Erasing or hiding the original
pages later cannot erase a copy the guest already made.

Current code **does** recompute the boot-table CRC, restore the entire original
table after EBS (`lib.rs:228-250`), unload/wipe the loader when firmware accepts,
and conceal the portal after guest RIP has left it
(`crates/exits/src/firmware.rs:222-249`). Claims that the hook necessarily remains
installed after successful cleanup are stale. However, retirement advances to
`Gone` before a failed conceal/barrier and only logs failure; on that failure path
the recognizable pages remain readable with no retry.

**Mitigation:** Minimize the code/data exposed and enforce concealment completion
before claiming a clean handover. Cleanup failures need an explicit failure or
retry policy. Preserve the current CRC/table restoration and unload semantics.
A guest-firmware adversary can still record the bootstrap interface: eliminating
that observation requires changing the bootstrap trust model, not merely wiping
memory later.

**Validation:** A UEFI guest records table pointers, CRC and protocol handles
before/after EBS, saves a portal copy, and tests retry/error cleanup. Verify that
the original table bytes are restored and portal pages cease being readable
after successful retirement. Execute from aliases as a separate reachability
test; `Portal::holds` compares RIP numerically under an identity-map assumption.

## PLAT-03 — A distinctive persistent reservation changes the memory map

**Low specificity; easy firmware/kernel fingerprint; confirmed.**

`crates/hv-loader/src/firmware.rs:287-314` reserves CHUNK_SIZE+CHUNK_ALIGN below
4 GiB, using EfiReservedMemoryType or EfiRuntimeServicesData as fallback. Alignment
slack remains reserved. `crates/paging/src/chunk.rs:53-65` defines 64 MiB for the
default build, 128 MiB for nested, with 2 MiB alignment: allocations are thus
66/130 MiB before rounding the interior base. Guest firmware and the OS inherit
that loss of usable memory and its location/type. The first EBS call also unloads
an image and can invalidate the guest's map key
(`crates/portal/src/portal.S:112-126`).

Reserved holes and EBS retries happen on real machines for many reasons. A hole
alone is not proof of virtualization. Comparison with a known earlier native
memory map, or correlation with other Pulzar artifacts, is stronger.

**Mitigation:** Keep memory ownership honest; advertising those pages as usable
would corrupt the hypervisor. Reduce the reservation if measured resource needs
permit, and keep descriptors internally consistent. A supported firmware-integrated
reservation can make the map less distinctive but cannot restore RAM actually in
use. Treat remaining memory-map differences as a transparency limit.

**Validation:** Compare UEFI GetMemoryMap descriptors on the same machine with
and without Pulzar, and verify usable ranges cannot overlap host-owned pages.
Include the runtime-data fallback and nested size. Low-memory trampoline cleanup
is separate; it is now allocated as boot-services data, not a permanent hole.

## PLAT-04 — Boot files, parent-image relationships, and measured boot persist

**Low-to-medium specificity; easy with ESP/firmware access or a trusted baseline;
confirmed file/boot-chain exposure, measurements conditional on platform.**

`crates/hv-loader/src/firmware.rs:55` opens `\\pulzar.efi`, and lines 183-190 load
the guest with the loader handle as parent. Firmware starts a different image
chain from a native OS boot. On-disk PE contents, signatures/hashes, ESP directory
entries and firmware boot variables can identify the deployment. Renaming a file
does not change its code or signing identity. Current successful unload/wipe
removes the in-memory loader, not files, prior observations, or external records.

On a platform that measures boot, the event log and real hardware measurements
can record a changed loader chain. This is a property of the platform trust chain;
no vTPM code was inspected. A guest or verifier with a known-good native baseline
can observe a difference even if CPU instruction emulation is perfect.

**Mitigation:** Define the supported deployment and attestation policy, account
for the additional images and signatures, and expose truthful measurements to
authorized verifiers. Clean up temporary deployment artifacts when appropriate,
but do not promise that an active trusted verifier or preexisting copy can be
made unaware through runtime CPU fixes. Altering names alone is cosmetic.

**Validation:** Inspect only the intended boot volume, LoadedImage relationships
before unload, and the platform's ordinary boot evidence. Compare hashes/signatures
to an authorized native baseline. Do not confuse a file's presence with proof that
that image is currently executing underneath the OS.

## PLAT-05 — Logging shares guest-visible hardware; quiet does not skip probing

**Low specificity, potentially visible state interference; configuration-dependent;
confirmed.**

`crates/serial/src/lib.rs:252-273` always probes debugcon or a standard COM port
and initializes the selected backend. `crates/serial/src/uart.rs:142-149,168-194`
configures the UART and performs its probe. `quiet` removes normal log records
through a static log level (`lib.rs:116-134`), but the initialization path itself
has no quiet early return. Guest port I/O is not generally intercepted. UART
configuration/loopback state or contention with a real guest UART driver can
therefore differ from the native boot.

The framebuffer backend is retired **before first guest entry**
(`crates/hv-core/src/main.rs:476`), so continued host overwriting of the OS screen
is not an established defect. Pixels drawn during bring-up can still remain until
the guest redraws them. A normal UART receiver does not automatically receive its
own transmitter output; reading emitted log text from inside the guest requires
a loopback/reader arrangement. Port configuration is the simpler valid observation.

**Mitigation:** For a configuration promising minimal hardware disturbance, avoid
initializing an unused backend and restore/protect hardware state at handover.
Keep diagnostic logging on an explicitly owned device or mediated interface.
Retain the current screen retirement. Test quiet initialization as well as the
absence of log records.

**Validation:** Read UART settings before/after controlled loader entry, exercise
a guest serial driver, and compare initial framebuffer pixels. Separate debugcon
fixture behavior from real-hardware behavior; do not use output latency as a test.

## PLAT-06 — Suspend/resume and SMM require an explicit supported-platform boundary

**Potentially high lifecycle impact; currently a coverage gap, not a demonstrated
guest detector.**

The code establishes SVM, host-save pages, page tables, per-core descriptors and
interrupt ownership during boot (`crates/hv-core/src/main.rs:virtualize` and
`crates/vcpu/src/host.rs:109-154`). No full ACPI S3 wake/reinitialization path was
found. Virtual APIC software intentionally does not carry arbitrary SMI delivery
into host execution; the interrupt chapter covers that behavior. A physical SMI
and firmware SMM execution are a different surface from a guest-requested SMI.

CPU and interrupt-controller state across sleep/resume, firmware management code,
warm reset and hotplug can invalidate boot-established invariants. Absence of a
named function is not proof that a particular sleep transition fails on every
platform; some transitions reboot through firmware or are unavailable.

**Mitigation:** State which power/hotplug/SMM scenarios are supported, implement
the necessary re-entry and state restoration before advertising them as supported,
and test firmware interactions per platform. Do not silently rely on SVM state
surviving a power transition when the hardware specification does not guarantee it.

**Validation:** A hardware matrix for S3, S4, warm/cold restart, firmware-triggered
SMIs and CPU online/offline, checking registers, memory/interrupt ownership and
functional outcomes. No wake-duration or SMI-duration measurements are required.

## PLAT-07 — The QEMU fixture has independent outer-hypervisor fingerprints

**Easy detection in the fixture; not evidence of a Pulzar defect on real hardware.**

`crates/xtask/src/vm.rs:175-182` selects Q35/KVM and OVMF; lines 217-241 add
emulated NVMe and Ethernet devices. ACPI/SMBIOS/PCI model details, OVMF and debugcon
can reveal the outer VM even if Pulzar masks the standard hypervisor CPUID range.
Pulzar does not implement a complete synthetic platform replacement.

**Mitigation/validation:** Use the same fixture without Pulzar to separate outer
VM artifacts from Pulzar regressions, and use native hardware for a claim about
bare-metal transparency. Replacing strings alone does not make an emulated
platform identical to the actual machine.

## Additional validation-harness observation

The current `xtask` staging table writes the core as
`EFI/Microsoft/Boot/bootmgfw.efi` (`crates/xtask/src/esp.rs:16-19`), while the loader
opens `\\pulzar.efi` and selects the Microsoft path as its guest. This is a staging
contract mismatch, not a non-timing guest detector. It should be resolved before
using a freshly staged fixture as boot-validation evidence. No deployment was
changed as part of this audit.
