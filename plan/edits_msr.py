pairs = [
('''//! Seven kinds are answered here, and they fail differently. The timestamp
//! counter and its adjustment register are backed by the control block's
//! offset, keeping native `RDTSC` and `RDTSCP` reads on the zero-exit path. The
//! two registers that decide whether the virtualization extension may be used
//! are answered with a lie the guest is entitled to believe, because a guest
//! allowed at the machine's own copies could turn the extension off underneath
//! the hypervisor running it. The host save address is answered out of a value
//! of the guest's own: the machine's register names the page this processor
//! swaps the hypervisor's state through, and a guest reaching it could find
//! that page or move it. The extended feature register is the guest's own, and
//! is answered by hiding one bit of it and forcing that same bit back on
//! whatever the guest writes.''','''//! Seven kinds are answered here, and they fail differently. The timestamp
//! counter and its adjustment register are backed by the control block's
//! offset, keeping native `RDTSC` and `RDTSCP` reads on the zero-exit path. The
//! two registers that decide whether the virtualization extension may be used
//! are answered out of copies of the guest's own, because a guest allowed at
//! the machine's could turn the extension off underneath the hypervisor
//! running it. The host save address is answered out of a value of the guest's
//! own: the machine's register names the page this processor swaps the
//! hypervisor's state through, and a guest reaching it could find that page or
//! move it. The extended feature register is the guest's own but for one bit:
//! the extension's enable bit is answered out of the guest's copy of it, and
//! forced back on whatever the guest writes.'''),
('''//! # The extension is presented as firmware-disabled, consistently
//!
//! `CPUID` denies the extension exists, and [`VmCr`] is the one place a guest
//! can look afterwards — firmware does look. It is answered as a machine whose
//! firmware turned virtualization off and locked that decision, which is a
//! state guests already know how to be told about: the lock and the disable
//! both read back set, and the key that could lift the lock is answered as one
//! no firmware ever armed.
//!
//! The extended feature register has to agree with that story. Its
//! virtualization-enable bit is genuinely set, because the processor refuses to
//! enter a guest whose save area has it clear, so a guest reading the register
//! would otherwise find the extension switched on in the very machine whose
//! `CPUID` says it has none. It is hidden on the way out and forced back on the
//! way in, which leaves the guest a consistent view and the processor the bit
//! it insists on.''','''//! # Two personalities, each consistent
//!
//! Where the image does not let the guest run guests of its own, the extension
//! is presented as one firmware turned off. `CPUID` reports it, as it does on
//! such a machine, and [`VmCr`] is where the guest learns it may not be used —
//! firmware does look. It is answered as a machine whose firmware turned
//! virtualization off and locked that decision, which is a state guests already
//! know how to be told about: the lock and the disable both read back set, the
//! key that could lift the lock is answered as one no firmware ever armed, and
//! setting the enable bit faults exactly as the disable makes it fault there.
//!
//! Where the image lets the guest run guests of its own, the four registers are
//! [`nested`]'s model of them instead: an enable bit the guest may set, a
//! `VM_CR` with no lock, a host save address and a key — each answered and
//! checked as the processor would.
//!
//! The extended feature register has to agree with either story. Its
//! virtualization-enable bit is genuinely set, because the processor refuses to
//! enter a guest whose save area has it clear, so a guest reading the register
//! would otherwise find the extension switched on whatever it last wrote. What
//! it reads is its own copy of the bit, and the bit is forced back on the way
//! in, which leaves the guest a consistent view and the processor the bit it
//! insists on.'''),
('''use inject::Pending;
use log::{error, trace};
use svm::{''','''use inject::Pending;
use log::{error, trace};
use nested::{
    Nested,
    virtual_svm::{self, Register, VirtualSvm},
};
use svm::{'''),
('''/// What one processor's guest has been told about this machine's virtualization
/// extension.
///
/// The emulated [`VmCr`] and the guest's host save address need remembering.
/// The extended feature register is the guest's own and lives in its save
/// area, and the key register holds nothing a guest may read back — so this is
/// the whole of the state, and it is per processor because the registers it
/// stands for are.''','''/// What one processor's guest has been told about this machine's virtualization
/// extension, where it may not use it.
///
/// The emulated [`VmCr`] and the guest's host save address need remembering.
/// The extended feature register is the guest's own and lives in its save
/// area, and the key register holds nothing a guest may read back — so this is
/// the whole of the state, and it is per processor because the registers it
/// stands for are. Where the guest may run guests of its own, [`Nested`] holds
/// the registers instead and these two are not consulted.'''),
('''    /// are its own state rather than this type's — the two kinds of
    /// register have nothing in common but arriving through the same exit.
    pub(crate) fn exit(
        &mut self,
        vcpu: &mut Vcpu,
        mtrrs: &mut Mtrrs,
        interrupts: &mut Pending,
        completed: Completion,
    ) -> Flow {''','''    /// are its own state rather than this type's — the two kinds of
    /// register have nothing in common but arriving through the same exit.
    /// `nested` is this processor's share of the guest's own guests, which
    /// answers for the extension's registers where the image lets the guest
    /// run any.
    pub(crate) fn exit(
        &mut self,
        vcpu: &mut Vcpu,
        mtrrs: &mut Mtrrs,
        nested: Option<&mut Nested>,
        interrupts: &mut Pending,
        completed: Completion,
    ) -> Flow {'''),
('''        let answered = match MsrAccess::from_exit_info(vcpu.control().exit_info_1) {
            MsrAccess::Read => {
                let value = self.read(vcpu, register);
                answer(vcpu, value);
                Ok(())
            }
            MsrAccess::Write => self.write(vcpu, register, written(vcpu)),
        };''','''        let svm = nested.map(Nested::svm_mut);
        let answered = match MsrAccess::from_exit_info(vcpu.control().exit_info_1) {
            MsrAccess::Read => {
                let value = self.read(vcpu, register, svm.as_deref());
                answer(vcpu, value);
                Ok(())
            }
            MsrAccess::Write => self.write(vcpu, register, written(vcpu), svm),
        };'''),
('''    /// What the guest reads from one of them.
    ///
    /// None of the five can fault a read. Three are the emulated answer and
    /// nothing else; the other two are the guest's own registers out of its
    /// save area, one of them with the single bit removed that would
    /// contradict what it has been told.
    fn read(self, vcpu: &Vcpu, register: Hidden) -> u64 {
        match register {
            Hidden::VmCr => self.vm_cr.into_bits(),
            // Write-only in the strong sense — a read gives zero rather than
            // what firmware stored — so this is both what the guest would see on
            // this machine and the answer that keeps it consistent with a lock
            // nothing can lift.
            Hidden::Key => NO_KEY,
            Hidden::HostSave => self.host_save,
            Hidden::Efer => vcpu.save().efer & !SVME,
            // The guest's own table of memory types, which is a field of the save
            // area and not the register of that name. Answering from the register
            // would hand the guest the host's types and contradict its own last
            // write.
            Hidden::Pat => vcpu.guest_pat(),
        }
    }

    /// What a write of one of them does.
    fn write(&mut self, vcpu: &mut Vcpu, register: Hidden, value: u64) -> Result<(), Fault> {
        match register {
            Hidden::VmCr => self.write_vm_cr(value),
            // Dropped, and this is the register where dropping matters most: the
            // guest's write would land on the machine's own key, storing one
            // while the lock is open or lifting the lock while it is shut. Either
            // would put the host's extension at the disposal of the guest running
            // under it.
            Hidden::Key => {
                trace!("exits: dropped the guest's write of the extension's key register");
                Ok(())
            }
            Hidden::HostSave => self.write_host_save(value),
            Hidden::Efer => write_efer(vcpu, value),
            Hidden::Pat => write_pat(vcpu, value),
        }
    }
''','''    /// What the guest reads from one of them.
    ///
    /// None of the five can fault a read. Three are the emulated answer and
    /// nothing else — `svm`'s where the guest may run guests of its own, this
    /// type's where it may not; the other two are the guest's own registers
    /// out of its save area, the extended feature register with its enable bit
    /// replaced by the guest's own copy of it.
    fn read(self, vcpu: &Vcpu, register: Hidden, svm: Option<&VirtualSvm>) -> u64 {
        match (register, svm) {
            (Hidden::VmCr, Some(svm)) => svm.read(Register::VmCr),
            (Hidden::VmCr, None) => self.vm_cr.into_bits(),
            (Hidden::Key, Some(svm)) => svm.read(Register::Key),
            // Write-only in the strong sense — a read gives zero rather than
            // what firmware stored — so this is both what the guest would see on
            // this machine and the answer that keeps it consistent with a lock
            // nothing can lift.
            (Hidden::Key, None) => NO_KEY,
            (Hidden::HostSave, Some(svm)) => svm.read(Register::HostSave),
            (Hidden::HostSave, None) => self.host_save,
            (Hidden::Efer, Some(svm)) => svm.efer(vcpu.save().efer),
            // The disable reads set for good, so the guest's copy of the enable
            // bit is clear for good.
            (Hidden::Efer, None) => vcpu.save().efer & !SVME,
            // The guest's own table of memory types, which is a field of the save
            // area and not the register of that name. Answering from the register
            // would hand the guest the host's types and contradict its own last
            // write.
            (Hidden::Pat, _) => vcpu.guest_pat(),
        }
    }

    /// What a write of one of them does.
    fn write(
        &mut self,
        vcpu: &mut Vcpu,
        register: Hidden,
        value: u64,
        svm: Option<&mut VirtualSvm>,
    ) -> Result<(), Fault> {
        let bits = processor::physical_address_bits();
        match (register, svm) {
            (Hidden::VmCr, Some(svm)) => Ok(svm.write(Register::VmCr, value, bits)?),
            (Hidden::VmCr, None) => self.write_vm_cr(value),
            // Dropped, and this is the register where dropping matters most: the
            // guest's write would land on the machine's own key, storing one
            // while the lock is open or lifting the lock while it is shut. Either
            // would put the host's extension at the disposal of the guest running
            // under it.
            (Hidden::Key, _) => {
                trace!("exits: dropped the guest's write of the extension's key register");
                Ok(())
            }
            (Hidden::HostSave, Some(svm)) => Ok(svm.write(Register::HostSave, value, bits)?),
            (Hidden::HostSave, None) => self.write_host_save(value),
            (Hidden::Efer, svm) => self.write_efer(vcpu, value, svm),
            (Hidden::Pat, _) => write_pat(vcpu, value),
        }
    }

    /// Stores what a write of the extended feature register leaves the guest
    /// running with.
    ///
    /// Four things a guest may not do, every one of which really is a fault on
    /// the machine underneath and would otherwise be discovered much later and
    /// much worse. A reserved bit is refused because the processor's own entry
    /// check refuses a save area holding one — the guest would be stopped by a
    /// control block the hypervisor could not enter, rather than by the
    /// exception its own architecture promised it. Long mode cannot be
    /// requested or withdrawn while paging is enabled, because that is the one
    /// transition the processor cannot make while it is translating addresses.
    /// The long-mode-active bit is the processor's report rather than a
    /// request, and a write that disagrees with it is refused rather than
    /// believed. And the extension cannot be enabled while `VM_CR` disables it:
    /// where the guest may run guests of its own, `svm` is its copy of both and
    /// judges the write; where it may not, the disable reads set for good.
    ///
    /// What is stored then differs from what was written in one bit: the
    /// virtualization-enable bit is forced on, without which the next entry is
    /// refused outright. The guest cannot tell, because what it reads back is
    /// its own copy of the bit.
    fn write_efer(
        &self,
        vcpu: &mut Vcpu,
        value: u64,
        svm: Option<&mut VirtualSvm>,
    ) -> Result<(), Fault> {
        if value & EFER_RESERVED != 0 {
            return Err(Fault);
        }
        let current = vcpu.save().efer;
        let paging = Cr0Flags::from_bits_retain(vcpu.save().cr0).contains(Cr0Flags::PAGING);
        if paging && (value ^ current) & LME != 0 {
            return Err(Fault);
        }
        if (value ^ current) & LMA != 0 {
            return Err(Fault);
        }
        // Last, because the guest's copy of the enable bit is the one thing
        // here that is stored as well as judged.
        match svm {
            Some(svm) => svm.write_efer(value)?,
            None if value & SVME != 0 && self.vm_cr.svm_disabled() => return Err(Fault),
            None => {}
        }
        let efer = value | SVME;
        if efer == current {
            return Ok(());
        }
        vcpu.save_mut().efer = efer;
        vcpu.soil(CleanBits::CONTROL_REGISTERS);
        trace!("exits: the guest's EFER is now {efer:#x}");
        Ok(())
    }
'''),
('''/// A guest access the architecture answers with a general protection fault.
///
/// Carries nothing: every one of them is the same exception with the same error
/// code, and the guest is told no rather than told why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fault;

/// Stores what a write of the extended feature register leaves the guest
/// running with.
///
/// Two things a guest may not do, both of which really are faults on the
/// machine underneath and both of which would otherwise be discovered much
/// later and much worse. A reserved bit is refused because the processor's own
/// entry check refuses a save area holding one — the guest would be stopped by
/// a control block the hypervisor could not enter, rather than by the exception
/// its own architecture promised it. And long mode cannot be requested or
/// withdrawn while paging is enabled, because that is the one transition the
/// processor cannot make while it is translating addresses.
///
/// What is stored then differs from what was written in two bits. The
/// virtualization-enable bit is forced on, without which the next entry is
/// refused outright; the guest cannot tell, because it is hidden again on the
/// way out. And the long-mode-active bit keeps the value the processor gave it,
/// because it is the processor's report rather than a request — a guest that
/// wrote it would otherwise be telling itself it had reached a mode it has not.
fn write_efer(vcpu: &mut Vcpu, value: u64) -> Result<(), Fault> {
    if value & EFER_RESERVED != 0 {
        return Err(Fault);
    }
    let current = vcpu.save().efer;
    let paging = Cr0Flags::from_bits_retain(vcpu.save().cr0).contains(Cr0Flags::PAGING);
    if paging && (value ^ current) & LME != 0 {
        return Err(Fault);
    }
    let efer = (value & !(SVME | LMA)) | (current & LMA) | SVME;
    if efer == current {
        return Ok(());
    }
    vcpu.save_mut().efer = efer;
    vcpu.soil(CleanBits::CONTROL_REGISTERS);
    trace!("exits: the guest's EFER is now {efer:#x}");
    Ok(())
}
''','''/// A guest access the architecture answers with a general protection fault.
///
/// Carries nothing: every one of them is the same exception with the same error
/// code, and the guest is told no rather than told why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fault;

impl From<virtual_svm::Fault> for Fault {
    fn from(_: virtual_svm::Fault) -> Self {
        Self
    }
}
'''),
('''/// The bit of the extended feature register that enables the extension, which
/// the guest never sees and never clears.
const SVME: u64 = EferFlags::SECURE_VIRTUAL_MACHINE_ENABLE.bits();''','''/// The bit of the extended feature register that enables the extension, which
/// the processor always runs the guest with and the guest only ever sees its
/// own copy of.
const SVME: u64 = EferFlags::SECURE_VIRTUAL_MACHINE_ENABLE.bits();'''),
('''/// The bit of the extended feature register the processor reports long mode as
/// active through. It is read-only: the processor sets it when paging is
/// enabled with long mode requested, and a write of the register cannot move
/// it.
const LMA: u64 = EferFlags::LONG_MODE_ACTIVE.bits();''','''/// The bit of the extended feature register the processor reports long mode as
/// active through. It is the processor's to set, when paging is enabled with
/// long mode requested, and a write of the register that disagrees with it
/// faults.
const LMA: u64 = EferFlags::LONG_MODE_ACTIVE.bits();'''),
]
