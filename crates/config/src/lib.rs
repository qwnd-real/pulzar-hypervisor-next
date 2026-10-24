//! The machine's own choices, recorded where every part of the hypervisor can
//! read them.
//!
//! Some decisions belong to no subsystem: they are the owner's answers to
//! what this machine should be, and the parts of the hypervisor that act on
//! them should be reading one value rather than each carrying its own copy.
//! Today there is one value of that kind — the seed the identify transforms
//! are keyed by — and it is compiled in, because a machine with no readable
//! storage of its own yet has nowhere else for it to live. Beside it are the
//! choices about what the image itself contains, which are constants for the
//! reason given below.
//!
//! # What is deliberately not here
//!
//! No accessor per value, no loading, no precedence rules. The day
//! configuration is read off a disk, this crate grows the reader and the
//! disk's layout — and the callers keep calling the same functions, which is
//! the reason the answers are behind functions rather than constants.
//!
//! # What is a constant, and why
//!
//! A choice about what the image *contains* is not configuration a disk could
//! change: it decides which code is compiled at all and how much memory is
//! set aside at bring-up, before anything could be read. Those are constants,
//! each one selected by a cargo feature of this crate so that a build chooses
//! it without a source edit, and the code that does not apply is folded away
//! wherever it is tested.

#![no_std]

use spoof::Seed;

/// The seed a machine's identify responses are spoofed with.
///
/// Same seed, same spoofed identities on every boot; a different seed,
/// different identities with no relation between them. It is compiled in
/// for now, so every machine running this build shares one — the disk-loaded
/// configuration that gives each machine its own is the crate's next shape,
/// and this function is the seam it arrives through.
#[must_use]
pub fn serial_seed() -> Seed {
    Seed::new([
        0x4d, 0x17, 0xc2, 0x83, 0x13, 0xf0, 0x9a, 0x5d, 0x0b, 0x76, 0xe1, 0x38, 0xa9, 0x54, 0x2c,
        0xdf,
    ])
}

/// Whether the guest may use the virtualization extension itself, running
/// guests of its own under this hypervisor.
///
/// Off unless the image is built with the `nested` feature. Off, the guest is
/// shown a machine whose firmware disabled the extension, exactly as without
/// this constant.
pub const NESTED: bool = cfg!(feature = "nested");

/// Whether the guest is given a TPM 2.0 of this hypervisor's own, taking over
/// the interface the machine's firmware described.
///
/// Off unless the image is built with the `vtpm` feature. Off, the machine's
/// TPM, if it has one, stays exactly as the firmware left it.
pub const VTPM: bool = cfg!(feature = "vtpm");

/// Whether the machine's xHCI host controllers are taken over, so that input
/// can be injected into what the guest sees of its USB devices.
///
/// Off unless the image is built with the `xhci` feature. Off, the controllers
/// stay exactly as the firmware left them.
pub const XHCI: bool = cfg!(feature = "xhci");

/// Whether the guest's DIMM identities are spoofed through `SMBus` and SMBIOS
/// memory-device records.
///
/// On unless the image is built with the `dimm` feature. Off, no `SMBus`
/// controller is probed or intercepted, and the original SPD and SMBIOS
/// memory-device serials remain unchanged.
pub const DIMM: bool = !cfg!(feature = "dimm");

/// Whether the guest is trusted with the machine: the memory commands of the
/// debugging interface may address the physical memory of the guest it runs
/// under, and the machine's own with no tables in between, which includes the
/// hypervisor's.
///
/// Off unless the image is built with the `trusted-guest` feature. Off, a
/// guest can use those commands on its own memory and nothing else.
pub const TRUSTED_GUEST: bool = cfg!(feature = "trusted-guest");

/// Whether the guest's performance counters are kept for it: their selects
/// and controls answered here, so that they count only what the guest runs.
///
/// On unless the image is built with the `pmu-passthrough` feature. Off, the
/// guest reaches the machine's counters with no exit, and they count whatever
/// the processor runs while they are armed — this hypervisor included.
pub const PMU: bool = !cfg!(feature = "pmu-passthrough");

/// Whether the machine's hardware may deliver the guest's interrupts itself.
///
/// On unless the image is built with the `no-avic` feature. Off, the hardware
/// is never given the guest's controllers, and every interrupt is delivered by
/// this hypervisor from the emulated controllers.
pub const AVIC: bool = !cfg!(feature = "no-avic");

/// Whether a stop is reported: every processor records its guest's last
/// entries and exits as it goes, and when the machine has to stop, the other
/// processors are frozen and the report is drawn on whatever screen can be
/// taken over. The guest's shutdowns and double faults are intercepted to be
/// reported too.
///
/// On unless the image is built with the `no-crash` feature. Off, nothing is
/// recorded on the way into or out of the guest, a stop halts only the
/// processor it happens on after one line to the port, and a guest's triple
/// fault resets the machine.
pub const CRASH: bool = !cfg!(feature = "no-crash");
