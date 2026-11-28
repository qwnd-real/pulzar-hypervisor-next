# pulzar

A type-1 hypervisor for AMD machines, booted from UEFI, that slides underneath
the firmware and runs the operating system it boots as its guest.

Pulzar is not a virtual machine manager. There is no VM to create, no machine
model to configure and no guest OS to install for it: firmware boots the
hypervisor, the hypervisor resumes that same firmware as a guest, and the
operating system boots normally on the hardware it expects. Windows and Linux
run unmodified, at native speed, on the machine's own devices.

Everything the guest does is passed through to the hardware. Pulzar steps in
only where the guest must not see the machine as it is — to hide the
hypervisor's memory, to virtualize the virtualization extension itself, to
give the guest a TPM of its own, or to answer a device's identity query with
something other than the truth.

## How it boots

Two images, both UEFI applications:

1. **`hv-loader`** runs first. It snapshots the state firmware was running
   with, reserves the one chunk of physical memory pulzar will own, preloads
   the guest's boot manager without starting it, and maps the hypervisor image
   at a randomized high-half address.
2. **`hv-core`** adopts that address space, establishes its own descriptor
   tables and virtualization state, and drops firmware's identity map.
3. The boot processor enters the guest through a **two-page portal**. The
   portal starts the already-loaded boot manager and wraps
   `ExitBootServices`, so the host learns the moment firmware's services stop
   existing. Only then are the other processors started; each joins the same
   guest and waits to be brought up by it, as a processor still in reset
   would.
4. The portal is taken back once the guest has left it behind. From then on,
   nested paging presents the reserved chunk as an immutable page of zeroes,
   the portal included. The one exception is a writable frame the hardware's
   interrupt controller requires while it delivers the guest's interrupts
   itself; nothing ever reads it back.

To the guest, the machine looks ordinary: `CPUID` reports no hypervisor, the
hypervisor's leaf range is masked, and none of pulzar's memory is mapped. A
guest that inspects the machine sees the hardware it would have seen without
pulzar underneath.

## Features

| Feature | What it does |
|---|---|
| **Pass-through execution** | The guest runs directly on the hardware. Exits happen only for what must be intercepted: privileged state, the hypervisor's own memory, device identity, and the optional layers below. |
| **Nested virtualization** (`nested`) | The guest may be a hypervisor itself. SVM is virtualized for it — the `CPUID` view, the extension's MSRs, ASIDs, and nested page tables composed for its guests — so a guest hypervisor such as Hyper-V can run guests of its own under pulzar. Both images must be built with the feature. |
| **AVIC** | The guest's interrupts are delivered by the hardware's virtual interrupt controller where the machine has one, with the emulated local APIC as the fallback. `no-avic` keeps every interrupt in software. |
| **Virtual TPM** (`vtpm`) | A TPM 2.0 of pulzar's own, built from Microsoft's reference implementation and Intel's cryptography, running as a guest of its own. It answers the command-response-buffer interface the firmware described, and starts from the PCR values the machine's firmware measured. |
| **xHCI takeover** (`xhci`) | The machine's USB host controllers are driven by pulzar, with the guest's rings kept as a shadow. Transfers pulzar adds are invisible to the guest, which is how synthetic mouse input — movement, buttons, wheel, pan — is injected as if it came from the guest's own mouse. |
| **Device identity** | A keyed, format-preserving transform replaces identifying strings with ones of the same shape: NVMe identify data, network interfaces' factory addresses, DIMM SPD serials through an SMBus proxy, and the firmware's SMBIOS identity tables. `dimm` turns off the DIMM/SMBus part and keeps native controller access. |
| **Crash report** | When pulzar cannot go on, it stops the machine where it stands, freezes every other processor, and draws what it knows — cause, per-processor exit history, memory around the fault — on whatever screen it can take over, as text and as QR codes. `no-crash` removes the report and lets a guest triple fault reset the machine. |
| **Hypercall interface** | A versioned `VMMCALL` interface that needs no driver and no privilege: a tool inside the guest issues the instruction from an ordinary process. It serves the debugging tools in `tools/`. |
| **Performance counters** | The guest sees counters that measure its own work, not the hypervisor's. `pmu-passthrough` leaves the machine's counters to the guest untouched. |
| **Idle** | The guest's `HLT` and `MWAIT` enter the machine's real ACPI idle states, so an idle guest idles the hardware. |
| **ACPI** | uACPI parses the firmware's tables at boot; the namespace answers the guest's platform queries. |
| **Windows address spaces** | With the `ntos` tool's offsets, pulzar follows `CR3` writes and attributes each address space a Windows kernel loads to the process that owns it. |

## Requirements

**Machine**

- x86-64 AMD processor with SVM (AMD-V). AVIC is used when present, not
  required. Intel processors are not supported.
- UEFI firmware.
- A guest OS with its own UEFI boot manager: Windows 11 or a Linux
  distribution. The loader starts the boot manager from
  `\EFI\Microsoft\Boot\bootmgfw.efi`; a Linux distribution's loader is copied
  to that path. Exactly one volume may contain it.

**Build host**

- The pinned nightly toolchain from `rust-toolchain.toml`, with `rust-src` and
  the `x86_64-unknown-uefi` target (rustup installs both on first use).
- A C compiler and `bindgen`'s libclang for `uacpi-sys`, on every target.
- For `vtpm`: `clang`, `llvm-ar`, `lld-link`, and NASM 2.16.03 or later. The
  TPM's host tests link only on Windows.

**Development**

- QEMU with KVM and `qemu-img`; OVMF is fetched into the per-user cache on
  first run.

## Building

The uACPI submodule is compiled into the hypervisor; the TPM submodules are
needed only for `vtpm`.

```sh
git submodule update --init --recursive
```

The two images pin `x86_64-unknown-uefi` themselves, so a plain build works
from the workspace root:

```sh
cargo build -p hv-loader -p hv-core
cargo build -p hv-loader -p hv-core --release
```

The images land in `target/x86_64-unknown-uefi/{debug,release}/`.

Features are set on both images together:

```sh
cargo build -p hv-loader -p hv-core \
    --features hv-core/nested,hv-loader/nested
cargo build -p hv-loader -p hv-core \
    --features hv-core/vtpm
cargo build -p hv-loader -p hv-core \
    --features hv-core/xhci
cargo build -p hv-loader -p hv-core \
    --features hv-core/trusted-guest
```

`trusted-guest` lets the debugging hypercalls reach the physical memory of the
guest pulzar runs under, and the machine's own — the hypervisor's included.
It is what `tools/test-crash` and the memory tools need, and it is off by
default for a reason.

The quality gates are strict and mechanical: every warning is an error, all of
`clippy::pedantic` is denied, and every `unsafe` block needs a `SAFETY:`
comment.

```sh
cargo clippy --all-targets
cargo fmt --all -- --check
cargo test --release -p <crate>
```

## Running under QEMU

`xtask` builds the images, stages an EFI system partition under `dist/esp/`,
provisions guest disks in `~/.cache/pulzar`, and drives QEMU with KVM:

```sh
cargo xtask build [--release] [--silent]
cargo xtask disk linux            # pre-installed Debian, no interaction
cargo xtask disk cachyos          # CachyOS installer, interactive
cargo xtask disk windows --iso <path>   # Windows 11 installer, interactive
cargo xtask run [--os linux|cachyos|windows|none] [--release] [--gdb]
```

`--gdb` exposes QEMU's GDB stub on `127.0.0.1:1234`. `--no-hypervisor` boots
the same disk on bare firmware, which is how a guest fault is told apart from
a hypervisor fault. `--no-console` gives the guest no serial port at all, the
configuration of a machine with no serial header.

## Running on hardware

Write a FAT partition containing:

```
EFI/BOOT/BOOTX64.EFI                 hv-loader
pulzar.efi                           hv-core
EFI/Microsoft/Boot/bootmgfw.efi      the guest's boot manager
```

and boot it. `hv-loader` finds the hypervisor at `\pulzar.efi` and the guest
at the Microsoft path, so a machine whose firmware already boots Windows finds
both where it was looking.

On a machine with no serial header, build with `--features
hv-core/quiet,hv-loader/quiet` (or `cargo xtask build --silent`) and, if the
machine has no debug console either, `hv-core/efifb` for a screen log. The
crash report does not depend on either.

## Tools

Programs that run inside the guest and call the hypervisor directly, from an
ordinary process:

| Tool | Purpose |
|---|---|
| `debug-dump` | A shell onto the hypervisor: nested and machine dumps, TPM and USB state, guest memory reads and writes. |
| `apic-dump` | Prints the interrupt controllers of the processor it runs on. |
| `mem-bench` | Measures the cost of moving guest memory to a tool, and checks what comes back. |
| `mouse` | Lists the USB mice pulzar speaks for and injects movement, clicks, wheel and pan events. |
| `ntos` | Reads a Windows kernel's structure offsets from its symbols and tells pulzar which address space belongs to which process. |
| `test-crash` | Stops the machine as a failure would, to see the crash report before it is needed. Needs `trusted-guest` and an image without `no-crash`. |

## Repository layout

```
crates/
  hv-loader, hv-core         the two UEFI images
  handoff, paging, snapshot  the boot protocol, address spaces, firmware state
  svm, vcpu, npt             the extension, running a guest, nested page tables
  exits, emulate, inject     the exit loop, instruction decoding, event delivery
  vlapic, avic, ipi, apic    interrupt controllers and processor startup
  portal, partition          the guest-callable pages, one guest's identity
  nested, pmu, idle          nested SVM, performance counters, idle states
  memory, ntos, hypercall    guest memory, Windows address spaces, the ABI
  acpi, uacpi-sys, smbios    firmware tables and the identity they carry
  spoof, drivers/*           device identity: NVMe, NIC, DIMM, TPM
  xhci, usb                  the USB host controllers and what they carry
  tpm-guest, vtpm            the TPM as a guest, and the guest's interface to it
  crash, display, serial     stopping with a report, screens, logging
  config, processor, cpu     compile-time choices and what the CPU can do
  clock, pci, probe, ...     timebase, configuration space, MSR probes
  xtask                      host-side build, disk and QEMU runner
tools/                       programs run inside the guest
third_party/                 uACPI, ms-tpm-20-ref, Intel cryptography (submodules)
```

## Status

Experimental. There is no installer and no configuration file: the spoofing
seed is compiled in, one guest runs at a time, and there is no snapshot,
migration or management interface. Windows 11 and Linux guests boot, including
a guest hypervisor such as Hyper-V running as a guest of its own.

## License

MIT. See [LICENSE](LICENSE).
