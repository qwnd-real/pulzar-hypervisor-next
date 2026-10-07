//! The extension's model-specific registers, as a guest that runs guests of
//! its own programs them.
//!
//! Four registers decide whether the guest may use the extension and where it
//! keeps its own state meanwhile: the enable bit of the extended feature
//! register, `VM_CR`, `VM_HSAVE_PA` and `SVM_KEY`. None of them may reach the
//! machine's — the machine's are this hypervisor's, and the enable bit is set
//! there whatever the guest says, because the processor will not run the guest
//! without it — so each is a value of the guest's own, answered and checked
//! here exactly as the processor would answer and check it.
//!
//! The lock mechanism is not offered: the guest is never told it exists, the
//! lock reads clear for ever and a write setting it is dropped, and the key
//! register is the write-only register a machine without a key has.

use svm::msr::{HostSaveAddress, SVM_KEY, VM_CR, VM_HSAVE_PA, VmCr};
use x86_64::registers::model_specific::EferFlags;

/// One of the registers answered here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Register {
    /// `VM_CR`, which says whether the extension may be enabled.
    VmCr,
    /// `VM_HSAVE_PA`, the page the guest's own state is swapped through.
    HostSave,
    /// `SVM_KEY`, the write-only register a lock could be lifted through.
    Key,
}

impl Register {
    /// Which register a model-specific register index names, or `None` for one
    /// answered elsewhere.
    #[must_use]
    pub const fn of(msr: u32) -> Option<Self> {
        match msr {
            VM_CR => Some(Self::VmCr),
            VM_HSAVE_PA => Some(Self::HostSave),
            SVM_KEY => Some(Self::Key),
            _ => None,
        }
    }
}

/// A write the architecture answers with a general protection fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault;

/// The guest's own copies of the extension's registers, one set per virtual
/// processor as the machine's are per processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VirtualSvm {
    /// The extended feature register's enable bit as the guest last wrote it.
    enabled: bool,
    vm_cr: VmCr,
    host_save: u64,
    /// The guest's global interrupt flag, where the processor cannot keep it
    /// for the guest.
    gif: bool,
}

impl VirtualSvm {
    /// The registers of a processor coming out of reset: the extension not
    /// enabled, nothing in `VM_CR`, no host save area, and the global interrupt
    /// flag set.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            enabled: false,
            vm_cr: VmCr::new(),
            host_save: 0,
            gif: true,
        }
    }

    /// Puts every register back the way [`VirtualSvm::new`] has it, which is
    /// what `INIT` does to a processor whose `VM_CR` is not locked — and this
    /// one never is.
    pub const fn reset(&mut self) {
        *self = Self::new();
    }

    /// Whether the guest has enabled the extension.
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    /// The guest's global interrupt flag.
    #[must_use]
    pub const fn gif(&self) -> bool {
        self.gif
    }

    /// Sets or clears the guest's global interrupt flag.
    pub const fn set_gif(&mut self, gif: bool) {
        self.gif = gif;
    }

    /// Whether the guest asked for an `INIT` that nothing intercepts to arrive
    /// as a security exception rather than a reset.
    #[must_use]
    pub const fn init_redirect(&self) -> bool {
        self.vm_cr.init_redirect()
    }

    /// The guest's host save address.
    #[must_use]
    pub const fn host_save(&self) -> u64 {
        self.host_save
    }

    /// What a read of `register` returns.
    ///
    /// None of them faults a read. The key register reads zero, as it does on
    /// every machine.
    #[must_use]
    pub const fn read(&self, register: Register) -> u64 {
        match register {
            Register::VmCr => self.vm_cr.into_bits(),
            Register::HostSave => self.host_save,
            Register::Key => 0,
        }
    }

    /// Writes `value` to `register`, on a guest shown `physical_bits` bits of
    /// physical address.
    ///
    /// # Errors
    ///
    /// [`Fault`] where the processor faults the write: a reserved bit of
    /// `VM_CR`, or its disable bit set while the guest has the extension
    /// enabled; a host save address with any of its low twelve bits set or
    /// beyond the physical address width. A write of the lock bit is dropped
    /// without a fault, and a write of the key register is dropped entirely.
    pub const fn write(
        &mut self,
        register: Register,
        value: u64,
        physical_bits: u8,
    ) -> Result<(), Fault> {
        match register {
            Register::VmCr => {
                if value & VmCr::RESERVED != 0 {
                    return Err(Fault);
                }
                let written = VmCr::from_bits(value).with_lock(false);
                if written.svm_disabled() && self.enabled {
                    return Err(Fault);
                }
                self.vm_cr = written;
                Ok(())
            }
            Register::HostSave => {
                if !HostSaveAddress::writable(value, physical_bits) {
                    return Err(Fault);
                }
                self.host_save = value;
                Ok(())
            }
            Register::Key => Ok(()),
        }
    }

    /// The extended feature register the guest reads, given the one it runs
    /// with: the enable bit is the guest's own, whatever the processor has.
    #[must_use]
    pub const fn efer(&self, running: u64) -> u64 {
        if self.enabled {
            running | SVME
        } else {
            running & !SVME
        }
    }

    /// Records the enable bit of a write of the extended feature register.
    ///
    /// Only the one bit: every other rule for the register is the caller's,
    /// because they are the same whether the guest may use the extension or
    /// not.
    ///
    /// # Errors
    ///
    /// [`Fault`] for setting the enable bit while `VM_CR` disables the
    /// extension, which the processor treats as a reserved bit.
    pub const fn write_efer(&mut self, value: u64) -> Result<(), Fault> {
        let enabled = value & SVME != 0;
        if enabled && self.vm_cr.svm_disabled() {
            return Err(Fault);
        }
        self.enabled = enabled;
        Ok(())
    }
}

impl Default for VirtualSvm {
    fn default() -> Self {
        Self::new()
    }
}

/// The extended feature register's enable bit for the extension.
const SVME: u64 = EferFlags::SECURE_VIRTUAL_MACHINE_ENABLE.bits();

#[cfg(test)]
mod tests {
    //! Every rule a write is judged by, both ways, and what `INIT` leaves.

    use svm::msr::{SVM_KEY, VM_CR, VM_HSAVE_PA, VmCr};

    use super::{Fault, Register, SVME, VirtualSvm};

    /// The physical address width the tests show the guest.
    const BITS: u8 = 48;

    #[test]
    fn the_three_registers_are_named_by_their_indices() {
        assert_eq!(Register::of(VM_CR), Some(Register::VmCr));
        assert_eq!(Register::of(VM_HSAVE_PA), Some(Register::HostSave));
        assert_eq!(Register::of(SVM_KEY), Some(Register::Key));
        assert_eq!(Register::of(0xC000_0080), None);
    }

    #[test]
    fn vm_cr_keeps_what_is_written_but_the_lock() {
        let mut svm = VirtualSvm::new();
        let written = VmCr::DEFINED;
        assert_eq!(svm.write(Register::VmCr, written, BITS), Ok(()));
        assert_eq!(
            svm.read(Register::VmCr),
            VmCr::from_bits(written).with_lock(false).into_bits()
        );
        assert_eq!(
            svm.write(Register::VmCr, 1 << 5, BITS),
            Err(Fault),
            "a reserved bit faults"
        );
    }

    #[test]
    fn the_extension_cannot_be_disabled_while_enabled_nor_enabled_while_disabled() {
        let mut svm = VirtualSvm::new();
        assert_eq!(svm.write_efer(SVME), Ok(()));
        assert!(svm.enabled());
        let disable = VmCr::new().with_svm_disabled(true).into_bits();
        assert_eq!(svm.write(Register::VmCr, disable, BITS), Err(Fault));

        assert_eq!(svm.write_efer(0), Ok(()));
        assert_eq!(svm.write(Register::VmCr, disable, BITS), Ok(()));
        assert_eq!(svm.write_efer(SVME), Err(Fault));
        assert!(!svm.enabled());
    }

    #[test]
    fn the_enable_bit_read_back_is_the_guests() {
        let mut svm = VirtualSvm::new();
        assert_eq!(svm.efer(SVME | 1), 1);
        assert_eq!(svm.write_efer(SVME), Ok(()));
        assert_eq!(svm.efer(1), SVME | 1);
    }

    #[test]
    fn the_host_save_address_is_judged_as_the_processor_judges_it() {
        let mut svm = VirtualSvm::new();
        assert_eq!(svm.write(Register::HostSave, 0x0010_0000, BITS), Ok(()));
        assert_eq!(svm.read(Register::HostSave), 0x0010_0000);
        assert_eq!(svm.write(Register::HostSave, 0x0010_0800, BITS), Err(Fault));
        assert_eq!(svm.write(Register::HostSave, 1 << BITS, BITS), Err(Fault));
        assert_eq!(svm.write(Register::HostSave, 0, BITS), Ok(()));
        assert_eq!(svm.host_save(), 0);
    }

    #[test]
    fn the_key_reads_zero_and_takes_any_write() {
        let mut svm = VirtualSvm::new();
        assert_eq!(svm.write(Register::Key, u64::MAX, BITS), Ok(()));
        assert_eq!(svm.read(Register::Key), 0);
    }

    #[test]
    fn init_leaves_a_processor_coming_out_of_reset() {
        let mut svm = VirtualSvm::new();
        assert_eq!(svm.write(Register::VmCr, 0b111, BITS), Ok(()));
        assert_eq!(svm.write(Register::HostSave, 0x1000, BITS), Ok(()));
        assert_eq!(svm.write_efer(SVME), Ok(()));
        svm.set_gif(false);
        svm.reset();
        assert_eq!(svm, VirtualSvm::new());
        assert!(svm.gif());
    }
}
