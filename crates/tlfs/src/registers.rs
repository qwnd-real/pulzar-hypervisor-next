//! The interface's model-specific registers.
//!
//! They sit in the range `0x4000_0000` up, which the register permission map
//! cannot describe, so every access to one exits whatever the map says, and
//! none of them reaches the machine: a register of this range the guest is
//! not offered is a general protection fault, as it is under a Hyper-V that
//! did not give the guest the privilege.
//!
//! Two of them are the guest's as a whole rather than any one processor's —
//! the guest's identity and the hypercall page — and live in [`Interface`],
//! which every processor shares. The rest are one processor's, or are a face
//! of something else: the processor's index, the frequencies of its counter
//! and its timer, and three registers of its interrupt controller.
//!
//! # Migration
//!
//! Three registers are how a hypervisor running as the guest learns that its
//! partition was moved to another machine, and has its timestamp counter
//! emulated until it has caught up with the new one's rate. A Hyper-V reads
//! and writes them as it starts whether or not it was given the privilege for
//! them. This guest is never moved, so they hold what was written: no
//! notification is ever sent, and the counter is never being emulated.
//!
//! # The hypercall page
//!
//! The guest names a page for the code that makes a call, and this hypervisor
//! writes [`HYPERCALL_CODE`] there: `VMMCALL` and a return. Into the guest's
//! own memory, as other hypervisors do, rather than over it — the page is the
//! guest's, it chose it, and the guest's tables are what decide whether it
//! can be written afterwards.

use core::sync::atomic::{AtomicU64, Ordering};

use bitfield_struct::bitfield;
use spin::Mutex;

/// The guest's identity, which it writes before it may enable the hypercall
/// page.
pub const GUEST_OS_ID: u32 = 0x4000_0000;

/// Where the hypercall page is, and whether it is enabled.
pub const HYPERCALL: u32 = 0x4000_0001;

/// The processor's index.
pub const VP_INDEX: u32 = 0x4000_0002;

/// The timestamp counter's frequency, in hertz.
pub const TSC_FREQUENCY: u32 = 0x4000_0022;

/// The local timer's frequency before division, in hertz.
pub const APIC_FREQUENCY: u32 = 0x4000_0023;

/// The interrupt controller's end of interrupt.
pub const EOI: u32 = 0x4000_0070;

/// The interrupt controller's command register, both halves.
pub const ICR: u32 = 0x4000_0071;

/// The interrupt controller's task priority.
pub const TPR: u32 = 0x4000_0072;

/// Where the processor's assist page is, and whether it is enabled.
pub const VP_ASSIST_PAGE: u32 = 0x4000_0073;

/// Whether the timestamp counter is reported invariant.
pub const TSC_INVARIANT_CONTROL: u32 = 0x4000_0118;

/// Which vector, sent to which processor, says the partition was moved.
pub const REENLIGHTENMENT_CONTROL: u32 = 0x4000_0106;

/// Whether the timestamp counter is to be emulated after a move.
pub const TSC_EMULATION_CONTROL: u32 = 0x4000_0107;

/// Whether the timestamp counter is being emulated now.
pub const TSC_EMULATION_STATUS: u32 = 0x4000_0108;

/// The code the hypercall page holds: `VMMCALL`, then a near return.
pub const HYPERCALL_CODE: [u8; 4] = [0x0F, 0x01, 0xD9, 0xC3];

/// One of the registers the interface offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Register {
    /// [`GUEST_OS_ID`].
    GuestOsId,
    /// [`HYPERCALL`].
    Hypercall,
    /// [`VP_INDEX`].
    VpIndex,
    /// [`TSC_FREQUENCY`].
    TscFrequency,
    /// [`APIC_FREQUENCY`].
    ApicFrequency,
    /// [`EOI`].
    EndOfInterrupt,
    /// [`ICR`].
    InterruptCommand,
    /// [`TPR`].
    TaskPriority,
    /// [`VP_ASSIST_PAGE`].
    VpAssistPage,
    /// [`TSC_INVARIANT_CONTROL`].
    TscInvariantControl,
    /// [`REENLIGHTENMENT_CONTROL`].
    ReenlightenmentControl,
    /// [`TSC_EMULATION_CONTROL`].
    TscEmulationControl,
    /// [`TSC_EMULATION_STATUS`].
    TscEmulationStatus,
}

impl Register {
    /// The register at index `msr`, if it is one the interface offers.
    #[must_use]
    pub const fn of(msr: u32) -> Option<Self> {
        Some(match msr {
            GUEST_OS_ID => Self::GuestOsId,
            HYPERCALL => Self::Hypercall,
            VP_INDEX => Self::VpIndex,
            TSC_FREQUENCY => Self::TscFrequency,
            APIC_FREQUENCY => Self::ApicFrequency,
            EOI => Self::EndOfInterrupt,
            ICR => Self::InterruptCommand,
            TPR => Self::TaskPriority,
            VP_ASSIST_PAGE => Self::VpAssistPage,
            TSC_INVARIANT_CONTROL => Self::TscInvariantControl,
            REENLIGHTENMENT_CONTROL => Self::ReenlightenmentControl,
            TSC_EMULATION_CONTROL => Self::TscEmulationControl,
            TSC_EMULATION_STATUS => Self::TscEmulationStatus,
            _ => return None,
        })
    }
}

/// A page register: the hypercall page's or the processor assist page's.
#[bitfield(u64)]
#[derive(PartialEq, Eq)]
pub struct PageRegister {
    /// Whether the page is in use.
    pub enabled: bool,
    /// Bits kept as the guest wrote them: the hypercall page's lock among
    /// them, which is not offered here.
    #[bits(11)]
    pub preserved: u16,
    /// The page's frame number.
    #[bits(52)]
    pub frame: u64,
}

impl PageRegister {
    /// The page's guest physical address.
    #[must_use]
    pub const fn address(self) -> u64 {
        self.frame() << PAGE_SHIFT
    }
}

/// The interface's registers every processor shares.
#[derive(Debug)]
pub struct Interface {
    guest_os_id: AtomicU64,
    hypercall: AtomicU64,
    tsc_invariant: AtomicU64,
    reenlightenment: AtomicU64,
    tsc_emulation: AtomicU64,
    /// Held while the two registers that depend on each other are written, so
    /// that a page is never enabled for a guest that had just said it is no
    /// one.
    writing: Mutex<()>,
}

impl Interface {
    /// The registers as a guest that has written none finds them.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            guest_os_id: AtomicU64::new(0),
            hypercall: AtomicU64::new(0),
            tsc_invariant: AtomicU64::new(0),
            reenlightenment: AtomicU64::new(0),
            tsc_emulation: AtomicU64::new(0),
            writing: Mutex::new(()),
        }
    }

    /// The guest's identity.
    #[must_use]
    pub fn guest_os_id(&self) -> u64 {
        self.guest_os_id.load(Ordering::Acquire)
    }

    /// Records the guest's identity. A guest that says it is no one, with
    /// zero, disables the hypercall page.
    pub fn set_guest_os_id(&self, value: u64) {
        let _writing = self.writing.lock();
        self.guest_os_id.store(value, Ordering::Release);
        if value == 0 {
            let page = self.hypercall_page().with_enabled(false);
            self.hypercall.store(page.into_bits(), Ordering::Release);
        }
    }

    /// The hypercall page register.
    #[must_use]
    pub fn hypercall_page(&self) -> PageRegister {
        PageRegister::from_bits(self.hypercall.load(Ordering::Acquire))
    }

    /// Whether the guest has a hypercall page, and so may make calls.
    #[must_use]
    pub fn hypercalls_enabled(&self) -> bool {
        self.hypercall_page().enabled()
    }

    /// Writes `value` to the hypercall page register.
    ///
    /// The page stays disabled for a guest that has not said who it is. A page
    /// to be enabled is handed to `fill`, which writes [`HYPERCALL_CODE`]
    /// into it; where it cannot, the write is refused and the register keeps
    /// what it held. Answers whether the write was taken.
    pub fn write_hypercall_page(&self, value: u64, fill: impl FnOnce(u64) -> bool) -> bool {
        let _writing = self.writing.lock();
        let mut page = PageRegister::from_bits(value);
        if self.guest_os_id.load(Ordering::Acquire) == 0 {
            page.set_enabled(false);
        }
        if page.enabled() && !fill(page.address()) {
            return false;
        }
        self.hypercall.store(page.into_bits(), Ordering::Release);
        true
    }

    /// The invariant timestamp counter control register.
    #[must_use]
    pub fn tsc_invariant(&self) -> u64 {
        self.tsc_invariant.load(Ordering::Acquire)
    }

    /// Writes the invariant timestamp counter control register, answering
    /// whether the value is one it may hold: only its enable bit is defined.
    #[must_use]
    pub fn set_tsc_invariant(&self, value: u64) -> bool {
        if value & !TSC_INVARIANT_ENABLE != 0 {
            return false;
        }
        self.tsc_invariant.store(value, Ordering::Release);
        true
    }
}

impl Default for Interface {
    fn default() -> Self {
        Self::new()
    }
}

impl Interface {
    /// The migration notification control register.
    #[must_use]
    pub fn reenlightenment(&self) -> u64 {
        self.reenlightenment.load(Ordering::Acquire)
    }

    /// Writes the migration notification control register, answering
    /// whether the value is one it may hold: its reserved fields are zero.
    #[must_use]
    pub fn set_reenlightenment(&self, value: u64) -> bool {
        if value & REENLIGHTENMENT_RESERVED != 0 {
            return false;
        }
        self.reenlightenment.store(value, Ordering::Release);
        true
    }

    /// The timestamp counter emulation control register.
    #[must_use]
    pub fn tsc_emulation(&self) -> u64 {
        self.tsc_emulation.load(Ordering::Acquire)
    }

    /// Writes the timestamp counter emulation control register, answering
    /// whether the value is one it may hold: only its enable bit is defined.
    #[must_use]
    pub fn set_tsc_emulation(&self, value: u64) -> bool {
        if value & !TSC_EMULATION_ENABLE != 0 {
            return false;
        }
        self.tsc_emulation.store(value, Ordering::Release);
        true
    }
}

/// The timestamp counter emulation status register: never emulating, since
/// the guest is never moved.
pub const TSC_EMULATION_IDLE: u64 = 0;

/// The bits of the migration notification control register that are
/// reserved: those between the vector and the enable bit, and those between
/// the enable bit and the target processor.
const REENLIGHTENMENT_RESERVED: u64 = 0xFF00 | 0xFFFE_0000;

/// The only bit of the timestamp counter emulation control register.
const TSC_EMULATION_ENABLE: u64 = 1;

/// The only bit of the invariant timestamp counter control register.
const TSC_INVARIANT_ENABLE: u64 = 1;

/// The bits of an address below its page.
const PAGE_SHIFT: u32 = 12;

#[cfg(test)]
mod tests {
    //! The registers' rules, without a guest.

    use super::{
        APIC_FREQUENCY, EOI, GUEST_OS_ID, HYPERCALL, ICR, Interface, PageRegister,
        REENLIGHTENMENT_CONTROL, Register, TPR, TSC_EMULATION_CONTROL, TSC_EMULATION_STATUS,
        TSC_FREQUENCY, TSC_INVARIANT_CONTROL, VP_ASSIST_PAGE, VP_INDEX,
    };

    #[test]
    fn every_offered_register_is_named_and_nothing_else() {
        for msr in [
            GUEST_OS_ID,
            HYPERCALL,
            VP_INDEX,
            TSC_FREQUENCY,
            APIC_FREQUENCY,
            EOI,
            ICR,
            TPR,
            VP_ASSIST_PAGE,
            TSC_INVARIANT_CONTROL,
            REENLIGHTENMENT_CONTROL,
            TSC_EMULATION_CONTROL,
            TSC_EMULATION_STATUS,
        ] {
            assert!(Register::of(msr).is_some(), "{msr:#x}");
        }
        for msr in [
            0x4000_0003,
            0x4000_0010,
            0x4000_0020,
            0x4000_0080,
            0x4000_00B0,
        ] {
            assert_eq!(Register::of(msr), None, "{msr:#x}");
        }
    }

    #[test]
    fn the_page_stays_disabled_until_the_guest_says_who_it_is() {
        let interface = Interface::new();
        let mut filled = None;
        assert!(interface.write_hypercall_page(0x1234_5001, |page| {
            filled = Some(page);
            true
        }));
        assert_eq!(filled, None);
        assert!(!interface.hypercalls_enabled());
        assert_eq!(interface.hypercall_page().address(), 0x1234_5000);

        interface.set_guest_os_id(0x8100_0000_0000_0001);
        assert!(interface.write_hypercall_page(0x1234_5001, |page| {
            filled = Some(page);
            true
        }));
        assert_eq!(filled, Some(0x1234_5000));
        assert!(interface.hypercalls_enabled());

        interface.set_guest_os_id(0);
        assert!(!interface.hypercalls_enabled(), "no identity, no page");
        assert_eq!(interface.hypercall_page().address(), 0x1234_5000);
    }

    #[test]
    fn a_page_that_cannot_be_filled_refuses_the_write() {
        let interface = Interface::new();
        interface.set_guest_os_id(1);
        assert!(!interface.write_hypercall_page(0x9000_0001, |_| false));
        assert_eq!(interface.hypercall_page(), PageRegister::new());
    }

    #[test]
    fn page_registers_keep_what_the_guest_wrote() {
        let page = PageRegister::from_bits(0xABCD_E00F);
        assert!(page.enabled());
        assert_eq!(page.preserved(), 0b111);
        assert_eq!(page.address(), 0xABCD_E000);
    }

    #[test]
    fn only_the_invariant_enable_bit_may_be_written() {
        let interface = Interface::new();
        assert!(interface.set_tsc_invariant(1));
        assert_eq!(interface.tsc_invariant(), 1);
        assert!(!interface.set_tsc_invariant(2));
        assert_eq!(interface.tsc_invariant(), 1);
        assert!(interface.set_tsc_invariant(0));
    }

    #[test]
    fn migration_registers_hold_what_is_written_and_refuse_reserved_bits() {
        let interface = Interface::new();
        let control = 0x0000_0003_0001_00EF;
        assert!(interface.set_reenlightenment(control));
        assert_eq!(interface.reenlightenment(), control);
        assert!(!interface.set_reenlightenment(1 << 8));
        assert!(!interface.set_reenlightenment(1 << 17));
        assert_eq!(interface.reenlightenment(), control);
        assert!(interface.set_tsc_emulation(1));
        assert!(!interface.set_tsc_emulation(2));
        assert_eq!(interface.tsc_emulation(), 1);
    }
}
