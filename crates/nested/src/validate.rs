//! The rules a control block of the guest's has to keep for its guest to be
//! entered.
//!
//! The processor checks a control block at entry and refuses one that breaks a
//! rule, and a guest running guests of its own is owed the same: every rule the
//! processor would apply, judged against the machine the guest is shown rather
//! than this one. Most of them are [`vcpu::Invalid`]'s, and are asked of it
//! with the guest's [`Limits`]. The rest are the ones that only exist one level
//! up — a rule about the guest's own state, a feature it was never told of
//! whose enable bit cannot simply be ignored, and the refusals that are this
//! hypervisor's own.
//!
//! # Masked, not refused
//!
//! An enable bit for a feature the guest was not told of is one the processor
//! would ignore on a machine without the feature, so it is ignored here too and
//! the block is judged as though it were clear. The two exceptions are the
//! encrypted-virtualization enables: a guest's guest that expected its memory
//! or its state encrypted would run unencrypted without either level noticing,
//! so those refuse the entry instead.

use core::fmt;

use processor::SvmFeatures;
use svm::{CleanBits, ControlArea, SaveArea};
use vcpu::{Invalid, Limits};
use x86_64::{
    PhysAddr,
    registers::{
        control::{Cr0Flags, Cr4Flags},
        model_specific::EferFlags,
    },
};

/// Why a control block of the guest's is not entered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The guest is still running firmware's boot services, before the
    /// firmware handed the machine over. Every hypervisor this one runs
    /// starts after that, and one that started before it would put the
    /// firmware's own notifications out of this hypervisor's reach.
    BeforeHandover,
    /// The block is not in ordinary memory of the guest's: it is this
    /// hypervisor's own, a region a device is answered for, or nothing at all.
    NotMemory,
    /// The block asks for its guest's memory to be encrypted.
    EncryptedMemory,
    /// The block asks for its guest's state to be encrypted.
    EncryptedState,
    /// The block's guest uses flexible return and event delivery, whose state
    /// is not carried between the levels.
    Fred,
    /// The block asks for nested paging while the guest itself runs without
    /// paging, which the processor refuses.
    NestedPagingUnpaged,
    /// The block asks for nested paging for its guest, and the guest was not
    /// told of it: nothing composes tables for its guests.
    NestedPaging,
    /// The block breaks one of the processor's own rules.
    Invalid(Invalid),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BeforeHandover => f.write_str("the firmware has not handed the machine over"),
            Self::NotMemory => f.write_str("the control block is not in ordinary memory"),
            Self::EncryptedMemory => f.write_str("the control block enables encrypted memory"),
            Self::EncryptedState => f.write_str("the control block enables encrypted state"),
            Self::Fred => f.write_str("the guest's guest enables FRED"),
            Self::NestedPagingUnpaged => {
                f.write_str("the control block enables nested paging with the guest's paging off")
            }
            Self::NestedPaging => f.write_str("the control block enables nested paging"),
            Self::Invalid(invalid) => invalid.fmt(f),
        }
    }
}

impl From<Invalid> for Refusal {
    fn from(invalid: Invalid) -> Self {
        Self::Invalid(invalid)
    }
}

/// The groups of registers a rule is about on its own: the control, debug and
/// feature registers, the segments whose attributes decide the mode, and the
/// supervisor shadow-stack controls.
pub const RULED: CleanBits = CleanBits::CONTROL_REGISTERS
    .union(CleanBits::DEBUG_REGISTERS)
    .union(CleanBits::SEGMENTS)
    .union(CleanBits::CONTROL_FLOW);

/// The first rule the control block with `control` and `save` breaks, judged
/// against `limits` for a guest that runs with paging on where `paging` says
/// so.
///
/// `control` is judged as [`mask`] leaves it: the enables of features the
/// guest was not told of cleared, as the processor of the machine it is shown
/// would ignore them.
///
/// The rules about the registers alone are judged where `registers` says so,
/// and otherwise taken as kept: by registers out of a block judged before, or
/// left by the processor at its guest's exit.
///
/// # Errors
///
/// The [`Refusal`] naming the rule.
pub fn validate(
    control: &ControlArea,
    save: &SaveArea,
    paging: bool,
    limits: Limits,
    registers: bool,
) -> Result<(), Refusal> {
    let encryption = control.nested_paging;
    if encryption.encrypted_memory() {
        return Err(Refusal::EncryptedMemory);
    }
    if encryption.encrypted_state() {
        return Err(Refusal::EncryptedState);
    }
    if save.cr4 & FRED != 0 {
        return Err(Refusal::Fred);
    }
    if control.nested_paging.enabled() && !paging {
        return Err(Refusal::NestedPagingUnpaged);
    }
    let invalid = if registers {
        vcpu::check(control, save, limits)
    } else {
        vcpu::controls(control, save, limits)
    };
    match invalid {
        Some(invalid) => Err(invalid.into()),
        None => Ok(()),
    }
}

/// What a control block that keeps every rule may still ask for that is not
/// carried out for a guest's guest, refused rather than run differently from
/// what the guest asked — nested paging among it where `features`, what the
/// guest was told of, does not include it.
///
/// # Errors
///
/// The [`Refusal`] naming what is not carried out.
pub fn supported(control: &ControlArea, features: SvmFeatures) -> Result<(), Refusal> {
    if control.nested_paging.enabled() && !features.contains(SvmFeatures::NESTED_PAGING) {
        return Err(Refusal::NestedPaging);
    }
    Ok(())
}

/// Where the four page-directory-pointer entries the processor loads at entry
/// are, for a block whose guest translates with the physical address extension
/// outside long mode and without nested paging — or `None` for any other.
#[must_use]
pub fn pdpt(control: &ControlArea, save: &SaveArea) -> Option<PhysAddr> {
    let cr0 = Cr0Flags::from_bits_retain(save.cr0);
    let cr4 = Cr4Flags::from_bits_retain(save.cr4);
    let long = save.efer & EferFlags::LONG_MODE_ENABLE.bits() != 0;
    (cr0.contains(Cr0Flags::PAGING)
        && cr4.contains(Cr4Flags::PHYSICAL_ADDRESS_EXTENSION)
        && !long
        && !control.nested_paging.enabled())
    .then(|| PhysAddr::new_truncate(save.cr3 & PDPT_ADDRESS))
}

/// Clears in `control` the enable bits of features the guest was not told of,
/// of all it was told of `features`, as a processor without them ignores them.
///
/// In place, and before anything else reads the block: nothing that follows
/// owes such a feature anything either.
pub fn mask(control: &mut ControlArea, features: SvmFeatures) {
    let mut interrupts = control
        .interrupt_control
        .with_avic_enable(false)
        .with_x2avic_enable(false);
    if !features.contains(SvmFeatures::VNMI) {
        interrupts = interrupts.with_virtual_nmi_enable(false);
    }
    if !features.contains(SvmFeatures::VGIF) {
        interrupts = interrupts.with_virtual_gif_enable(false);
    }
    control.interrupt_control = interrupts;
    if !features.contains(SvmFeatures::GUEST_MODE_EXECUTE_TRAP) {
        control.nested_paging = control.nested_paging.with_guest_mode_execute_trap(false);
    }
    if !features.contains(SvmFeatures::SUPERVISOR_SHADOW_STACK) {
        control.nested_paging = control
            .nested_paging
            .with_supervisor_shadow_stack_check(false);
    }
}

/// `CR4`'s flexible return and event delivery bit.
const FRED: u64 = 1 << 32;

/// The bits of `CR3` holding the page-directory-pointer table's address under
/// the physical address extension outside long mode.
const PDPT_ADDRESS: u64 = 0xFFFF_FFE0;

#[cfg(test)]
mod tests {
    //! Each rule this module adds, and each bit it masks, against a block that
    //! breaks nothing else.

    use processor::SvmFeatures;
    use svm::{
        Vmcb,
        control::{NestedPagingControl, VirtualizationControl},
        intercept::{ErapControl, Intercepts1, Intercepts2, Intercepts2Flags, Intercepts3},
    };
    use vcpu::{AvicLimits, Invalid, Limits};
    use x86_64::{
        PhysAddr,
        registers::{
            control::{Cr0Flags, Cr4Flags},
            model_specific::EferFlags,
        },
    };

    use super::{FRED, Refusal, mask, pdpt, supported, validate};

    /// A guest shown 48 bits of physical address, sixteen identifiers, and no
    /// feature of the controller.
    const LIMITS: Limits = Limits {
        physical_bits: 48,
        avic: AvicLimits {
            avic: false,
            x2avic: None,
        },
        cr4: u32::MAX as u64,
        efer: u64::MAX,
        asids: 16,
    };

    /// A valid block for a guest in 64-bit mode.
    fn valid() -> Vmcb {
        let mut vmcb = Vmcb::zeroed();
        vmcb.save.efer = (EferFlags::SECURE_VIRTUAL_MACHINE_ENABLE
            | EferFlags::LONG_MODE_ENABLE
            | EferFlags::LONG_MODE_ACTIVE)
            .bits();
        vmcb.save.cr0 = (Cr0Flags::PROTECTED_MODE_ENABLE | Cr0Flags::PAGING).bits();
        vmcb.save.cr4 = Cr4Flags::PHYSICAL_ADDRESS_EXTENSION.bits();
        vmcb.save.cs.attributes = vmcb.save.cs.attributes.with_long(true);
        vmcb.control.intercept_2 = Intercepts2::from_flags(Intercepts2Flags::VMRUN);
        vmcb.control.asid = 1;
        vmcb
    }

    /// What `validate` says of `vmcb` for a paging guest told of nothing.
    fn verdict(vmcb: &Vmcb) -> Result<(), Refusal> {
        judged(vmcb, true, SvmFeatures::empty(), true)
    }

    /// What `validate` says of `vmcb`, masked for a guest told of `features`,
    /// running with paging where `paging` says so and judged on its registers
    /// where `registers` does.
    fn judged(
        vmcb: &Vmcb,
        paging: bool,
        features: SvmFeatures,
        registers: bool,
    ) -> Result<(), Refusal> {
        let mut control = vmcb.control;
        mask(&mut control, features);
        validate(&control, &vmcb.save, paging, LIMITS, registers)
    }

    #[test]
    fn a_valid_block_is_entered() {
        assert_eq!(verdict(&valid()), Ok(()));
    }

    #[test]
    fn malformed_event_injection_is_refused_before_entry() {
        let mut vmcb = valid();
        let nmi = svm::Event::nmi();
        let invalid_events = [
            (
                nmi.with_kind(svm::EventKind::Reserved),
                Invalid::EventKindReserved,
            ),
            (
                nmi.with_kind(svm::EventKind::Exception),
                Invalid::EventNotAnException {
                    vector: nmi.vector().number(),
                },
            ),
        ];
        for (event, invalid) in invalid_events {
            vmcb.control.event_injection = event;
            for registers in [false, true] {
                assert_eq!(
                    judged(&vmcb, true, SvmFeatures::empty(), registers),
                    Err(Refusal::Invalid(invalid))
                );
            }
        }
        vmcb.control.event_injection = nmi;
        assert_eq!(verdict(&vmcb), Ok(()));
    }

    #[test]
    fn encryption_is_refused_rather_than_ignored() {
        let mut vmcb = valid();
        vmcb.control.nested_paging = NestedPagingControl::new().with_encrypted_memory(true);
        assert_eq!(verdict(&vmcb), Err(Refusal::EncryptedMemory));
        vmcb.control.nested_paging = NestedPagingControl::new().with_encrypted_state(true);
        assert_eq!(verdict(&vmcb), Err(Refusal::EncryptedState));
    }

    #[test]
    fn fred_is_refused() {
        let mut vmcb = valid();
        vmcb.save.cr4 |= FRED;
        assert_eq!(verdict(&vmcb), Err(Refusal::Fred));
        assert_eq!(
            judged(&vmcb, true, SvmFeatures::empty(), false),
            Err(Refusal::Fred),
            "even in registers judged before, for state this hypervisor does not carry"
        );
    }

    #[test]
    fn registers_judged_before_are_not_judged_again() {
        let mut vmcb = valid();
        vmcb.save.cr3 = 1 << 52;
        assert!(matches!(verdict(&vmcb), Err(Refusal::Invalid(_))));
        assert_eq!(judged(&vmcb, true, SvmFeatures::empty(), false), Ok(()));
        vmcb.control.asid = 0;
        assert_eq!(
            judged(&vmcb, true, SvmFeatures::empty(), false),
            Err(Refusal::Invalid(Invalid::AsidZero)),
            "and everything else is"
        );
    }

    #[test]
    fn nested_paging_needs_the_guest_paging() {
        let mut vmcb = valid();
        vmcb.save.g_pat = 0x0007_0406_0007_0406;
        vmcb.control.nested_paging = NestedPagingControl::new().with_enabled(true);
        assert_eq!(verdict(&vmcb), Ok(()));
        assert_eq!(
            judged(&vmcb, false, SvmFeatures::empty(), true),
            Err(Refusal::NestedPagingUnpaged)
        );
    }

    #[test]
    fn features_the_guest_was_not_told_of_are_ignored() {
        let mut vmcb = valid();
        vmcb.control.interrupt_control = vmcb
            .control
            .interrupt_control
            .with_avic_enable(true)
            .with_x2avic_enable(true)
            .with_virtual_nmi_enable(true)
            .with_virtual_gif_enable(true);
        assert_eq!(verdict(&vmcb), Ok(()));
        assert_eq!(
            judged(&vmcb, true, SvmFeatures::VNMI, true),
            Err(Refusal::Invalid(Invalid::VirtualNmiUnintercepted)),
            "told of virtual NMIs, the guest is held to their rule"
        );
        vmcb.control.intercept_1 |= Intercepts1::NMI;
        assert_eq!(judged(&vmcb, true, SvmFeatures::VNMI, true), Ok(()));
    }

    #[test]
    fn no_enable_of_a_feature_the_guest_was_not_told_of_refuses_a_block() {
        // Every enable the guest may set for a feature it was not told of,
        // each of which the processor would judge if it were carried: none of
        // them is, so none of them is judged.
        let mut vmcb = valid();
        vmcb.control.interrupt_control = vmcb
            .control
            .interrupt_control
            .with_avic_enable(true)
            .with_x2avic_enable(true)
            .with_virtual_nmi_enable(true)
            .with_virtual_gif_enable(true);
        vmcb.control.nested_paging = NestedPagingControl::new()
            .with_guest_mode_execute_trap(true)
            .with_supervisor_shadow_stack_check(true)
            .with_read_only_guest_page_tables(true)
            .with_invlpgb_enable(true);
        vmcb.control.virtualization_control = VirtualizationControl::new()
            .with_last_branch_record(true)
            .with_vmsave_vmload(true)
            .with_instruction_based_sampling(true)
            .with_performance_counters(true);
        vmcb.control.intercept_3 = Intercepts3::all();
        vmcb.control.erap_control = ErapControl::all();
        vmcb.control.pause_filter_count = u16::MAX;
        vmcb.control.pause_filter_threshold = u16::MAX;
        vmcb.control.bus_lock_threshold = u16::MAX;
        vmcb.control.vmsa_pointer = u64::MAX;
        vmcb.control.ghcb_gpa = u64::MAX;
        vmcb.control.avic_apic_bar = u64::MAX;
        vmcb.control.avic_backing_page = u64::MAX;
        vmcb.control.allowed_sev_features = u64::MAX;
        vmcb.control.guest_sev_features = u64::MAX;
        assert_eq!(verdict(&vmcb), Ok(()));
        assert_eq!(supported(&vmcb.control, SvmFeatures::empty()), Ok(()));
    }

    #[test]
    fn the_shadow_stack_check_is_judged_only_where_the_guest_was_told_of_it() {
        let mut vmcb = valid();
        vmcb.control.nested_paging =
            NestedPagingControl::new().with_supervisor_shadow_stack_check(true);
        assert_eq!(
            judged(&vmcb, true, SvmFeatures::empty(), true),
            Ok(()),
            "ignored, as a processor without it ignores it"
        );
        assert_eq!(
            judged(&vmcb, true, SvmFeatures::SUPERVISOR_SHADOW_STACK, true),
            Err(Refusal::Invalid(Invalid::ShadowStackCheckUnpaged)),
            "and judged where the guest was told of it"
        );
        vmcb.control.nested_paging = vmcb.control.nested_paging.with_enabled(true);
        assert_eq!(
            judged(&vmcb, true, SvmFeatures::SUPERVISOR_SHADOW_STACK, true),
            Ok(())
        );
    }

    #[test]
    fn the_processors_rules_are_judged_against_the_guests_machine() {
        let mut vmcb = valid();
        vmcb.control.asid = 16;
        assert_eq!(
            verdict(&vmcb),
            Err(Refusal::Invalid(Invalid::AsidTooLarge {
                asid: 16,
                limit: 16,
            }))
        );
    }

    #[test]
    fn what_is_not_carried_out_is_refused() {
        let mut vmcb = valid();
        vmcb.control.intercept_1 |= Intercepts1::INTR | Intercepts1::NMI;
        let told = SvmFeatures::NESTED_PAGING;
        assert_eq!(supported(&vmcb.control, told), Ok(()));

        let mut paged = vmcb;
        paged.control.nested_paging = NestedPagingControl::new().with_enabled(true);
        assert_eq!(
            supported(&paged.control, told),
            Ok(()),
            "nested paging, where the guest was told of it"
        );
        assert_eq!(
            supported(&paged.control, SvmFeatures::empty()),
            Err(Refusal::NestedPaging),
            "and where it was not"
        );

        let mut unintercepted = vmcb;
        unintercepted.control.intercept_1 -= Intercepts1::INTR | Intercepts1::NMI;
        assert_eq!(
            supported(&unintercepted.control, told),
            Ok(()),
            "interrupts and non-maskable interrupts are delivered into the guest's guest"
        );
    }

    #[test]
    fn only_pae_paging_outside_long_mode_without_nested_paging_loads_pdpes() {
        let mut vmcb = valid();
        vmcb.save.cr3 = 0x1234_5FE7;
        assert_eq!(pdpt(&vmcb.control, &vmcb.save), None, "long mode");
        vmcb.save.efer = EferFlags::SECURE_VIRTUAL_MACHINE_ENABLE.bits();
        assert_eq!(
            pdpt(&vmcb.control, &vmcb.save),
            Some(PhysAddr::new(0x1234_5FE0))
        );
        vmcb.control.nested_paging = NestedPagingControl::new().with_enabled(true);
        assert_eq!(pdpt(&vmcb.control, &vmcb.save), None, "nested paging");
        vmcb.control.nested_paging = NestedPagingControl::new();
        vmcb.save.cr4 = 0;
        assert_eq!(pdpt(&vmcb.control, &vmcb.save), None, "legacy paging");
    }
}
