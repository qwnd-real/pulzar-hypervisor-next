<<<OLD
//! error-code rules of an injected event and anything that needs the guest's
//! memory read are left alone; [`pdpes`] is the one rule of that last kind,
//! for a caller that can read the memory.
===
//! error-code rules of an injected event and anything that needs the guest's
//! memory or a register outside the block read are left alone; [`pdpes`] and
//! [`user_shadow_stack`] are the rules of those last kinds, for a caller that
//! can read them.
>>>
<<<OLD
    /// Control-flow enforcement requires write protection.
    #[error("the guest enables CR4.CET without CR0.WP")]
    ControlFlowWithoutWriteProtect,
===
    /// Control-flow enforcement requires write protection.
    #[error("the guest enables CR4.CET without CR0.WP")]
    ControlFlowWithoutWriteProtect,
    /// Control-flow enforcement is on in virtual-8086 mode while the user
    /// shadow stack is enabled.
    #[error("the guest enables CR4.CET in virtual-8086 mode with U_CET's shadow stack on")]
    ShadowStackInVirtual8086,
>>>
<<<OLD
/// Every bit of an address at or above `bits`.
const fn address_bits_from(bits: u8) -> u64 {
===
/// The rule a block whose guest is to run in virtual-8086 mode with
/// control-flow enforcement on breaks where the user shadow stack is enabled,
/// or `None` if it breaks none.
///
/// The user controls are not in the block: the processor checks the register
/// it holds, which is the guest's own, so the caller reads it — `user_cet` is
/// asked only where the block's state makes it matter. Asked after [`check`],
/// which refuses control-flow enforcement on a processor without it, which is
/// the only kind without the register.
#[must_use]
pub fn user_shadow_stack(save: &SaveArea, user_cet: impl FnOnce() -> u64) -> Option<Invalid> {
    let enforcing =
        Cr4Flags::from_bits_retain(save.cr4).contains(Cr4Flags::CONTROL_FLOW_ENFORCEMENT);
    let virtual_8086 = RFlags::from_bits_retain(save.rflags).contains(RFlags::VIRTUAL_8086_MODE);
    (enforcing
        && virtual_8086
        && CetFlags::from_bits_retain(user_cet()).contains(CetFlags::SS_ENABLE))
    .then_some(Invalid::ShadowStackInVirtual8086)
}

/// Every bit of an address at or above `bits`.
const fn address_bits_from(bits: u8) -> u64 {
>>>
<<<OLD
use x86_64::registers::{
    control::{Cr0Flags, Cr4Flags},
    model_specific::EferFlags,
};
===
use x86_64::registers::{
    control::{Cr0Flags, Cr4Flags},
    model_specific::{CetFlags, EferFlags},
    rflags::RFlags,
};
>>>
<<<OLD
    #[test]
    fn a_present_pdpe_may_not_set_a_reserved_bit() {
===
    #[test]
    fn virtual_8086_code_runs_without_a_user_shadow_stack() {
        let mut vmcb = Vmcb::zeroed();
        vmcb.save.cr4 = Cr4Flags::CONTROL_FLOW_ENFORCEMENT.bits();
        vmcb.save.rflags = RFlags::VIRTUAL_8086_MODE.bits();
        let enabled = || CetFlags::SS_ENABLE.bits();
        assert_eq!(
            super::user_shadow_stack(&vmcb.save, enabled),
            Some(Invalid::ShadowStackInVirtual8086)
        );
        assert_eq!(
            super::user_shadow_stack(&vmcb.save, || CetFlags::SS_WRITE_ENABLE.bits()),
            None,
            "only the shadow stack's own enable counts"
        );
        vmcb.save.rflags = 0;
        assert_eq!(
            super::user_shadow_stack(&vmcb.save, || unreachable!("not consulted")),
            None,
            "outside virtual-8086 mode the register is not read"
        );
        vmcb.save.rflags = RFlags::VIRTUAL_8086_MODE.bits();
        vmcb.save.cr4 = 0;
        assert_eq!(
            super::user_shadow_stack(&vmcb.save, || unreachable!("not consulted")),
            None,
            "nor without control-flow enforcement"
        );
    }

    #[test]
    fn a_present_pdpe_may_not_set_a_reserved_bit() {
>>>
