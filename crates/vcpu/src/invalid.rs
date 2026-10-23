//! The entry checks, performed before the processor performs them.
//!
//! `VMRUN` inspects the state it has just loaded and, if any of it is a
//! combination the architecture forbids, exits immediately with
//! `VMEXIT_INVALID` — no guest instruction executed, and no indication of which
//! rule was broken. That is a hard thing to debug from: the report is the same
//! whether a control block names no address space, forgot the one mandatory
//! intercept, or has a single reserved bit set in a control register.
//!
//! So the rules are written out here and checked in software, and what comes
//! back is the rule rather than the verdict.
//!
//! # It under-reports rather than over-reports
//!
//! Several of the architecture's rules are about "any must-be-zero bit" of a
//! register whose must-be-zero bits depend on the guest's paging mode, on the
//! processor's physical address width, or on which features the silicon has.
//! Guessing wide there would refuse control blocks that are perfectly legal,
//! which is a much worse failure than missing one: a refusal stops a guest that
//! would have run, where a miss merely leaves the processor to report what it
//! was going to report anyway.
//!
//! So a rule is checked only where everything it depends on is known. The
//! paging mode is the block's own — its control registers say which it is —
//! and the machine's properties are handed in as one [`Limits`]: the physical
//! address width, which bits of `CR4` and the extended feature register its
//! features implement, how many address spaces it tags, and how far its
//! hardware interrupt delivery reaches ([`AvicLimits`]). Judged against a
//! narrower machine than this one — the one a guest running guests of its own
//! is shown — the same rules are that machine's. The low-order bits of a
//! control register that mean different things from mode to mode, the
//! error-code rules of an injected event and anything that needs the guest's
//! memory or a register outside the block read are left alone; [`pdpes`] and
//! [`user_shadow_stack`] are the rules of those last kinds, for a caller that
//! can read them.
//!
//! [`Invalid::Unexplained`] is what remains: the processor refused a control
//! block that satisfies every rule stated here. It is a real answer and worth
//! reporting as one.
//!
//! # Diagnosis after the fact, and prevention before it
//!
//! [`check`] answers about a block as it stands, which is what a refused entry
//! is explained with. [`arming`] answers about one edit that has not been made
//! yet: turning the interrupt acceleration on. That one is worth asking early
//! because the enable bits are the only part of a control block whose legality
//! turns on fields written long before them — so a block armed and then refused
//! stops a guest that could have gone on being delivered for in software.

use processor::{Svm, SvmFeatures};
use svm::{
    ControlArea, EventKind, SaveArea,
    avic::{AvicPhysicalTable, X2_EXTENDED_MAX_PHYSICAL_ID, X2_MAX_PHYSICAL_ID},
    control::InterruptControl,
    intercept::{Intercepts1, Intercepts2Flags},
    permissions::{IOPM_BYTES, MSRPM_BYTES},
};
use thiserror::Error;
use x86_64::registers::{
    control::{Cr0Flags, Cr4Flags},
    model_specific::{CetFlags, EferFlags},
    rflags::RFlags,
};

/// A rule this control block breaks.
///
/// One variant per rule, named for what is wrong rather than for where it was
/// found, because the point of the whole module is to answer "why would this
/// not run" in one line.
///
/// Most of these are the architecture's own consistency rules. Two are not:
/// [`Invalid::AvicCr8Intercepted`] and [`Invalid::AvicPointerZero`] are
/// defence-in-depth about the interrupt controller, where the architecture
/// leaves a combination legal that this hypervisor could only have produced by
/// mistake and whose consequence is a write into memory that belongs to
/// somebody else. Each says so in its own documentation; nothing else here is
/// anything but a rule of the architecture's.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum Invalid {
    /// The guest's extended feature register does not enable the extension.
    /// A guest that writes that register without preserving the bit disables
    /// itself, which is why this is the first rule and the most common one.
    #[error("the guest's EFER.SVME is clear")]
    SvmeClear,
    /// Caching is on while write-through is off, which is a combination the
    /// processor refuses to run in.
    #[error("the guest's CR0 has NW set with CD clear")]
    CacheDisableWithoutWriteThrough,
    /// The upper half of the first control register is reserved.
    #[error("the guest's CR0 has bits set above 31")]
    Cr0Upper,
    /// The third control register names an address wider than the processor
    /// implements.
    #[error("the guest's CR3 has bits set above physical bit {bits}")]
    Cr3TooWide {
        /// How many bits of physical address this processor implements.
        bits: u8,
    },
    /// The upper half of the fourth control register is reserved.
    #[error("the guest's CR4 has bits set above 31")]
    Cr4Upper,
    /// The fourth control register enables a feature the processor does not
    /// implement.
    #[error("the guest's CR4 sets {bits:#x}, which this processor does not implement")]
    Cr4Reserved {
        /// The bits in question.
        bits: u64,
    },
    /// The upper half of the debug status register is reserved.
    #[error("the guest's DR6 has bits set above 31")]
    Dr6Upper,
    /// The upper half of the debug control register is reserved.
    #[error("the guest's DR7 has bits set above 31")]
    Dr7Upper,
    /// A reserved bit of the extended feature register is set.
    #[error("the guest's EFER has a reserved bit set")]
    EferReserved,
    /// Long mode with paging needs the physical address extension.
    #[error("the guest enables long mode and paging without CR4.PAE")]
    LongModeWithoutPae,
    /// Long mode with paging needs protected mode.
    #[error("the guest enables long mode and paging without CR0.PE")]
    LongModeWithoutProtection,
    /// A code segment cannot be both 64-bit and 32-bit at once.
    #[error("the guest's CS is both long and default-size in long mode")]
    LongAndDefaultSize,
    /// A guest allowed to enter a guest of its own could run one this
    /// hypervisor never saw, so the architecture refuses to start it.
    #[error("the VMRUN intercept is clear")]
    VmrunNotIntercepted,
    /// The port permission bitmap runs past the end of physical memory.
    #[error("the port permission bitmap ends above physical bit {bits}")]
    IoMapTooHigh {
        /// How many bits of physical address this processor implements.
        bits: u8,
    },
    /// The model-specific register permission bitmap runs past the end of
    /// physical memory.
    #[error("the register permission bitmap ends above physical bit {bits}")]
    MsrMapTooHigh {
        /// How many bits of physical address this processor implements.
        bits: u8,
    },
    /// The event to be injected uses a type the architecture reserves.
    #[error("the event to inject has a reserved type")]
    EventKindReserved,
    /// The event to be injected is an exception on a vector that names none —
    /// which includes vector 2, the non-maskable interrupt, since that is a
    /// type of its own here.
    #[error("the event to inject is an exception on vector {vector}, which names no exception")]
    EventNotAnException {
        /// The vector in question.
        vector: u8,
    },
    /// Address space zero is the host's, and no guest may be tagged with it.
    #[error("the guest's ASID is zero, which belongs to the host")]
    AsidZero,
    /// The address space is one the processor does not have.
    #[error("the guest's ASID {asid} is not below the {limit} the processor has")]
    AsidTooLarge {
        /// The address space the block names.
        asid: u32,
        /// How many the processor has, the host's own among them.
        limit: u32,
    },
    /// The event to be injected is one the guest cannot take in the mode it
    /// is about to run in, such as the bound-range exception in 64-bit mode,
    /// whose instruction does not exist there.
    #[error("the event to inject is vector {vector}, which the guest's mode cannot raise")]
    EventImpossible {
        /// The vector in question.
        vector: u8,
    },
    /// Virtual non-maskable interrupts are enabled while physical ones are
    /// not intercepted, which would let the guest's take one the host is owed.
    #[error("virtual NMIs are enabled without the NMI intercept")]
    VirtualNmiUnintercepted,
    /// The supervisor shadow-stack check restricts pages of the second set of
    /// page tables, which a block without nested paging has none of.
    #[error("the supervisor shadow-stack check is enabled without nested paging")]
    ShadowStackCheckUnpaged,
    /// A reserved bit of the supervisor shadow-stack controls is set.
    #[error("the guest's S_CET has a reserved bit set")]
    ShadowStackReserved,
    /// A page-directory-pointer entry of a guest translating with the physical
    /// address extension and no nested paging is present and sets a reserved
    /// bit, which the processor finds when it loads the four entries at entry.
    #[error("the guest's page-directory-pointer entry {index} has a reserved bit set")]
    PdpeReserved {
        /// Which of the four.
        index: u8,
    },
    /// Control-flow enforcement requires write protection.
    #[error("the guest enables CR4.CET without CR0.WP")]
    ControlFlowWithoutWriteProtect,
    /// Control-flow enforcement is on in virtual-8086 mode while the user
    /// shadow stack is enabled.
    #[error("the guest enables CR4.CET in virtual-8086 mode with U_CET's shadow stack on")]
    ShadowStackInVirtual8086,
    /// The nested table root names an address wider than the processor
    /// implements.
    #[error("the nested table root has bits set above physical bit {bits}")]
    NestedCr3TooWide {
        /// How many bits of physical address this processor implements.
        bits: u8,
    },
    /// A field of the guest's page-attribute table holds a type encoding the
    /// architecture does not define, or a reserved bit.
    #[error("the guest's PAT field {field} holds {encoding:#x}, which is not a memory type")]
    PatEncoding {
        /// Which of the eight fields.
        field: u8,
        /// What it held.
        encoding: u8,
    },
    /// The hardware drives a guest's controller in 32-bit mode only by
    /// driving it at all: the wider mode's bit beside the enable bit and not
    /// with it names a configuration the architecture does not have.
    #[error("x2AVIC is enabled without AVIC")]
    X2AvicWithoutAvic,
    /// The hardware is asked to drive a guest's controller on a processor
    /// whose virtualization extension cannot.
    #[error("AVIC is enabled on a processor without the extension")]
    AvicUnsupported,
    /// The same for the wider mode, which is a feature of its own: the enable
    /// bit is reserved on a processor that has only the eight-bit mode, and a
    /// block setting it is refused with no rule of the architecture's broken.
    #[error("x2AVIC is enabled on a processor without it")]
    X2AvicUnsupported,
    /// The hardware delivers into a guest's controller through the guest's
    /// own second-level translation, so it cannot be asked to while that is
    /// off.
    #[error("AVIC is enabled without nested paging")]
    AvicWithoutNestedPaging,
    /// The hardware answers a guest's task-priority changes itself while it
    /// drives the controller; an intercept on the register that changes it
    /// would race the hardware.
    ///
    /// Not one of the architecture's own consistency rules: the processor
    /// refuses the combination, and this names it before the refusal.
    #[error("AVIC is enabled while writes of CR8 are intercepted")]
    AvicCr8Intercepted,
    /// The table of virtual processors names more of them than the mode can
    /// address.
    #[error("AVIC's max index {index:#x} is above the mode's limit of {limit:#x}")]
    AvicMaxIndex {
        /// What the table held.
        index: u16,
        /// What the mode allows.
        limit: u16,
    },
    /// One of the controller's pointer fields is not page aligned, or names an
    /// address the processor cannot form.
    #[error(
        "AVIC's {field} pointer {address:#x} is not a page-aligned address within physical bit {bits}"
    )]
    AvicPointerAlignment {
        /// Which of the four fields.
        field: AvicField,
        /// What it held.
        address: u64,
        /// How many bits of physical address this processor implements.
        bits: u8,
    },
    /// One of the two host-owned pointer fields is zero while the hardware is
    /// asked to drive the controller.
    ///
    /// Not one of the architecture's rules, and it cannot become one: physical
    /// page zero is a legal, page-aligned address inside every implemented
    /// width, so nothing about the value is wrong to the processor. What is
    /// wrong is whose page it is. The hardware serves the guest's controller
    /// registers out of the backing page and recomputes priorities in it, so a
    /// block entered with a zero pointer has the guest writing, and the
    /// processor recomputing, in a host page nothing gave it — the one AVIC
    /// field combination whose consequence is somebody else's memory rather
    /// than a refused entry.
    #[error("AVIC's {field} pointer is zero while the hardware is asked to drive the controller")]
    AvicPointerZero {
        /// Which of the two fields.
        field: AvicField,
    },
    /// Every rule above holds and the processor refused the block anyway.
    ///
    /// Not a failure of this module so much as its honest edge: the checks here
    /// are the ones that hold in every mode and on every processor, and the
    /// architecture has rules that do not. Reporting this rather than nothing
    /// is what says the block was examined and came back clean.
    #[error("the processor refused a control block that breaks no rule pulzar checks")]
    Unexplained,
}

/// Which of the interrupt controller's pointer fields a rule is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AvicField {
    /// The base the guest's controller is reached at.
    ApicBar,
    /// The page one virtual processor's registers live in.
    BackingPage,
    /// The table translating logical destinations.
    LogicalTable,
    /// The table of virtual processors.
    PhysicalTable,
}

impl core::fmt::Display for AvicField {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::ApicBar => "APIC bar",
            Self::BackingPage => "backing page",
            Self::LogicalTable => "logical table",
            Self::PhysicalTable => "physical table",
        })
    }
}

/// How far this processor's hardware interrupt delivery reaches.
///
/// Which of the two controller modes the extension implements, and — for the
/// wider one, whose table may span more than one page of entries — the highest
/// index it can name. Both are properties of the machine rather than of a
/// control block, and a rule about the controller's fields cannot be decided
/// without them: judging a block against a number alone accepts one that
/// enables a mode the silicon does not have, where the processor sees a
/// reserved bit set and refuses the entry with nothing to say about why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AvicLimits {
    /// Whether the extension can drive a guest's controller at all.
    pub avic: bool,
    /// The highest table index its 32-bit mode may name, or `None` on a
    /// processor that has no 32-bit mode.
    pub x2avic: Option<u16>,
}

impl AvicLimits {
    /// What the extension's own feature words say.
    ///
    /// The wider mode's limit is asked only of a processor that has the mode,
    /// which is what keeps the extended table's bit from answering on a
    /// machine with nothing for it to extend.
    #[must_use]
    pub fn of(features: SvmFeatures) -> Self {
        Self {
            avic: features.contains(SvmFeatures::AVIC),
            x2avic: features.contains(SvmFeatures::X2AVIC).then(|| {
                if features.contains(SvmFeatures::X2AVIC_EXT) {
                    X2_EXTENDED_MAX_PHYSICAL_ID
                } else {
                    X2_MAX_PHYSICAL_ID
                }
            }),
        }
    }
}

/// What a control block is judged against.
///
/// Every rule here that is not about the block alone is about the processor the
/// block would be entered on: how wide its physical addresses are, which
/// feature bits it implements, how many address spaces it tags, and how far
/// its hardware interrupt delivery reaches. Those are properties of the
/// machine rather than of the block, which is why they are handed in rather
/// than read here — and why a block can be judged against a machine other than
/// this one, such as the narrower one a guest running guests of its own is
/// shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// How many bits of physical address the processor implements.
    pub physical_bits: u8,
    /// How far its hardware interrupt delivery reaches.
    pub avic: AvicLimits,
    /// The bits of `CR4` its features implement.
    pub cr4: u64,
    /// The bits of the extended feature register its features implement.
    pub efer: u64,
    /// How many address spaces it tags translations with, the host's own
    /// among them.
    pub asids: u32,
}

impl Limits {
    /// This machine's limits, on a processor whose extension is `svm`.
    #[must_use]
    pub fn host(svm: Svm) -> Self {
        let implemented = processor::implemented();
        Self {
            physical_bits: processor::physical_address_bits(),
            avic: AvicLimits::of(svm.features),
            cr4: implemented.cr4,
            efer: implemented.efer,
            asids: svm.asids,
        }
    }
}

/// The first rule this control block breaks, or `None` if it breaks none.
///
/// `limits` describes the processor the guest would run on.
///
/// One of the architecture's rules is missing on purpose: a guest may not
/// enable long mode on a processor that has none, and no processor without long
/// mode can execute this image, so there is nothing here that could be false.
#[must_use]
pub fn check(control: &ControlArea, save: &SaveArea, limits: Limits) -> Option<Invalid> {
    state(save, limits).or_else(|| controls(control, save, limits))
}

/// The first rule of [`check`]'s that is about more than the block's own
/// registers, or `None` if it breaks none of those.
///
/// Every rule [`check`] applies is either one of these or one about the
/// state-save area's registers alone — the control, debug and feature
/// registers, and the supervisor shadow-stack controls. A block whose
/// registers are already known to keep their rules is judged in full by these:
/// one whose registers were taken from a block judged before, or left by the
/// processor at its guest's last exit.
#[must_use]
pub fn controls(control: &ControlArea, save: &SaveArea, limits: Limits) -> Option<Invalid> {
    let bits = limits.physical_bits;
    if !control
        .intercept_2
        .flags()
        .contains(Intercepts2Flags::VMRUN)
    {
        return Some(Invalid::VmrunNotIntercepted);
    }
    if control.asid == 0 {
        return Some(Invalid::AsidZero);
    }
    if control.asid >= limits.asids {
        return Some(Invalid::AsidTooLarge {
            asid: control.asid,
            limit: limits.asids,
        });
    }
    if let Some(invalid) = maps(control, bits) {
        return Some(invalid);
    }
    let sixty_four = long_mode(save) && save.cs.attributes.long();
    if let Some(invalid) = injection(control, sixty_four) {
        return Some(invalid);
    }
    if control.interrupt_control.virtual_nmi_enable()
        && !control.intercept_1.contains(Intercepts1::NMI)
    {
        return Some(Invalid::VirtualNmiUnintercepted);
    }
    if control.nested_paging.supervisor_shadow_stack_check() && !control.nested_paging.enabled() {
        return Some(Invalid::ShadowStackCheckUnpaged);
    }
    if control.nested_paging.enabled() {
        if above(control.nested_cr3, bits) {
            return Some(Invalid::NestedCr3TooWide { bits });
        }
        if let Some(invalid) = pat(save.g_pat) {
            return Some(invalid);
        }
    }
    avic(
        control,
        control.interrupt_control,
        control.avic_physical_table,
        bits,
        limits.avic,
    )
}

/// The first rule the block's own state breaks — its control, debug and
/// feature registers, judged against `limits` — or `None` if it breaks none.
fn state(save: &SaveArea, limits: Limits) -> Option<Invalid> {
    let bits = limits.physical_bits;
    let efer = EferFlags::from_bits_retain(save.efer);
    let cr0 = Cr0Flags::from_bits_retain(save.cr0);
    let cr4 = Cr4Flags::from_bits_retain(save.cr4);
    let long = long_mode(save);

    if !efer.contains(EferFlags::SECURE_VIRTUAL_MACHINE_ENABLE) {
        return Some(Invalid::SvmeClear);
    }
    if cr0.contains(Cr0Flags::NOT_WRITE_THROUGH) && !cr0.contains(Cr0Flags::CACHE_DISABLE) {
        return Some(Invalid::CacheDisableWithoutWriteThrough);
    }
    if save.cr0 & UPPER_HALF != 0 {
        return Some(Invalid::Cr0Upper);
    }
    if save.cr4 & UPPER_HALF != 0 {
        return Some(Invalid::Cr4Upper);
    }
    if save.cr4 & !limits.cr4 != 0 {
        return Some(Invalid::Cr4Reserved {
            bits: save.cr4 & !limits.cr4,
        });
    }
    if save.dr6 & UPPER_HALF != 0 {
        return Some(Invalid::Dr6Upper);
    }
    if save.dr7 & UPPER_HALF != 0 {
        return Some(Invalid::Dr7Upper);
    }
    if save.efer & !limits.efer != 0 {
        return Some(Invalid::EferReserved);
    }
    if long {
        if !cr4.contains(Cr4Flags::PHYSICAL_ADDRESS_EXTENSION) {
            return Some(Invalid::LongModeWithoutPae);
        }
        if !cr0.contains(Cr0Flags::PROTECTED_MODE_ENABLE) {
            return Some(Invalid::LongModeWithoutProtection);
        }
        if cr4.contains(Cr4Flags::PHYSICAL_ADDRESS_EXTENSION)
            && save.cs.attributes.long()
            && save.cs.attributes.default_size()
        {
            return Some(Invalid::LongAndDefaultSize);
        }
    }
    if cr4.contains(Cr4Flags::CONTROL_FLOW_ENFORCEMENT) && !cr0.contains(Cr0Flags::WRITE_PROTECT) {
        return Some(Invalid::ControlFlowWithoutWriteProtect);
    }
    // The supervisor shadow-stack controls exist only where shadow stacks do.
    if limits.cr4 & Cr4Flags::CONTROL_FLOW_ENFORCEMENT.bits() != 0
        && save.s_cet & SHADOW_STACK_RESERVED != 0
    {
        return Some(Invalid::ShadowStackReserved);
    }
    if above(save.cr3, bits) {
        return Some(Invalid::Cr3TooWide { bits });
    }
    // Outside long mode the register holds a 32-bit physical address.
    if !long && above(save.cr3, LEGACY_CR3_BITS) {
        return Some(Invalid::Cr3TooWide {
            bits: LEGACY_CR3_BITS,
        });
    }
    None
}

/// Whether the block's state enables long mode with paging, which is what
/// makes the processor run it in long mode.
fn long_mode(save: &SaveArea) -> bool {
    save.efer & EferFlags::LONG_MODE_ENABLE.bits() != 0 && save.cr0 & Cr0Flags::PAGING.bits() != 0
}

/// The rule that would make turning the interrupt acceleration on refuse this
/// block, or `None` if none would.
///
/// The same rules [`check`] applies, asked of an arming that has not happened
/// yet: `x2avic` says which of the two modes the acceleration would be armed
/// in, and `max_index` the extent the table would be published with. Every
/// other field is the block's own, because every other field was written
/// before this decision was reached.
///
/// Answering before the bits are set is the whole point. The processor's own
/// verdict arrives as `VMEXIT_INVALID`, which executes no guest instruction and
/// cannot be resumed from — so a block armed and then refused ends its guest,
/// where one refused here is one the host goes on delivering interrupts for in
/// software.
#[must_use]
pub fn arming(
    control: &ControlArea,
    x2avic: bool,
    max_index: u16,
    bits: u8,
    limits: AvicLimits,
) -> Option<Invalid> {
    avic(
        control,
        control
            .interrupt_control
            .with_avic_enable(true)
            .with_x2avic_enable(x2avic),
        control.avic_physical_table.with_max_index(max_index),
        bits,
        limits,
    )
}

/// Whether one of the rules about the interrupt controller's fields is
/// broken.
///
/// Consulted only when the controller is enabled in one mode or the other: a
/// block that leaves it off may hold anything in those fields, because the
/// processor reads none of them.
///
/// `interrupts` and `table` are passed rather than read out of `control` so
/// that the same rules answer for an arming that is being considered as for one
/// that has happened; every caller in this module supplies either the block's
/// own or exactly one prospective edit of it.
///
/// # Why the pointers are judged and the extents are not
///
/// [`maps`] next door computes where a permission bitmap *ends* and judges
/// that, and the asymmetry is the architecture's rather than an oversight: it
/// states the last-byte rule for the permission maps and states only the
/// pointers for these structures. So the base is exactly the rule that always
/// holds. The one structure with an extent worth asking about is the table of
/// virtual processors, which may span eight pages — and its tail is inside the
/// reserved chunk by construction, because the run is allocated to the order
/// the table's own size asks for.
fn avic(
    control: &ControlArea,
    interrupts: InterruptControl,
    table: AvicPhysicalTable,
    bits: u8,
    limits: AvicLimits,
) -> Option<Invalid> {
    if !interrupts.avic_enable() && !interrupts.x2avic_enable() {
        return None;
    }
    if interrupts.x2avic_enable() && !interrupts.avic_enable() {
        return Some(Invalid::X2AvicWithoutAvic);
    }
    if !limits.avic {
        return Some(Invalid::AvicUnsupported);
    }
    if !control.nested_paging.enabled() {
        return Some(Invalid::AvicWithoutNestedPaging);
    }
    if control.intercept_control_registers.intercepts_write(CR8) {
        return Some(Invalid::AvicCr8Intercepted);
    }
    // Asked in this order because the wider mode's limit is only a number on a
    // machine that has the mode: a block enabling it anywhere else is refused
    // for the mode rather than judged against a limit that does not exist.
    let limit = if interrupts.x2avic_enable() {
        match limits.x2avic {
            Some(limit) => limit,
            None => return Some(Invalid::X2AvicUnsupported),
        }
    } else {
        XAVIC_INDEX_LIMIT
    };
    if table.max_index() > limit {
        return Some(Invalid::AvicMaxIndex {
            index: table.max_index(),
            limit,
        });
    }
    for (field, address) in [
        (AvicField::ApicBar, control.avic_apic_bar),
        (AvicField::BackingPage, control.avic_backing_page),
        (AvicField::LogicalTable, control.avic_logical_table),
        // The table's own pointer, whose low twelve bits hold the maximum
        // index and are read separately above. Only the width half of the rule
        // below can speak for this one: the type shifts a page number up rather
        // than storing an address, so it cannot express a misaligned pointer at
        // all — which is the point of the type, and is why the two halves are
        // written as one rule over all four fields rather than as a rule per
        // field.
        (AvicField::PhysicalTable, table.address().as_u64()),
    ] {
        if address & PAGE_MASK != 0 || above(address, bits) {
            return Some(Invalid::AvicPointerAlignment {
                field,
                address,
                bits,
            });
        }
    }
    // The two the host owns and the hardware writes through. The bar is the
    // guest's own physical address and zero is a legal one for it; the logical
    // table is legitimately zero under the wider mode, where the hardware does
    // not read it at all.
    for (field, address) in [
        (AvicField::BackingPage, control.avic_backing_page),
        (AvicField::PhysicalTable, table.address().as_u64()),
    ] {
        if address == 0 {
            return Some(Invalid::AvicPointerZero { field });
        }
    }
    None
}

/// Whether either permission bitmap reaches an address the processor cannot
/// form.
///
/// A map is only consulted when the matching intercept is set, but the rule is
/// not conditional on that: the architecture checks where the tables *extend
/// to*, so a stale address left in a block whose intercept is clear is still a
/// refused entry.
fn maps(control: &ControlArea, bits: u8) -> Option<Invalid> {
    let ends = |base: u64, len: usize| base.saturating_add(len as u64).saturating_sub(1);
    if above(ends(control.io_permissions, IOPM_BYTES), bits) {
        return Some(Invalid::IoMapTooHigh { bits });
    }
    if above(ends(control.msr_permissions, MSRPM_BYTES), bits) {
        return Some(Invalid::MsrMapTooHigh { bits });
    }
    None
}

/// Whether the event waiting to be injected is one the guest could take, in
/// 64-bit mode where `sixty_four` says the guest is about to run in it.
///
/// A reserved type, an exception on a vector that names no exception, and an
/// event impossible in the guest's mode — the one the architecture names, the
/// bound-range exception in 64-bit mode, whose instruction does not exist
/// there. The error-code rules are left to the processor: which vectors it
/// refuses an error code for is not stated, and refusing one it accepts would
/// stop a guest that would have run.
fn injection(control: &ControlArea, sixty_four: bool) -> Option<Invalid> {
    let event = control.event_injection;
    if !event.valid() {
        return None;
    }
    match event.kind() {
        EventKind::Reserved => Some(Invalid::EventKindReserved),
        EventKind::Exception
            if !event.vector().is_exception() || event.vector() == svm::Event::nmi().vector() =>
        {
            Some(Invalid::EventNotAnException {
                vector: event.vector().number(),
            })
        }
        EventKind::Exception if sixty_four && event.vector().number() == BOUND_RANGE => {
            Some(Invalid::EventImpossible {
                vector: BOUND_RANGE,
            })
        }
        _ => None,
    }
}

/// The first rule the four page-directory-pointer entries a guest translating
/// with the physical address extension starts with break, on a processor
/// implementing `bits` bits of physical address — or `None` if they break none.
///
/// The processor loads the four entries at entry when nested paging is off,
/// and refuses the entry if a present one sets a reserved bit. Reading them
/// takes the guest's memory, which this module does not reach, so the caller
/// reads them and asks.
#[must_use]
pub fn pdpes(entries: [u64; 4], bits: u8) -> Option<Invalid> {
    let reserved = PDPE_RESERVED | address_bits_from(bits);
    (0..)
        .zip(entries)
        .find(|&(_, entry)| entry & PDPE_PRESENT != 0 && entry & reserved != 0)
        .map(|(index, _)| Invalid::PdpeReserved { index })
}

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
    if (bits as u32) < u64::BITS {
        !0 << bits
    } else {
        0
    }
}

/// Whether every field of a page-attribute table holds a memory type.
///
/// Only read when nested paging is on, which is the only time the processor
/// loads this register from the control block at all — and asked of a guest's
/// write of the register before it is stored, so that a value the entry check
/// would refuse becomes the fault the guest is owed instead.
pub(crate) fn pat(g_pat: u64) -> Option<Invalid> {
    for field in 0..PAT_FIELDS {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "one field of the register is one byte by construction"
        )]
        let encoding = (g_pat >> (u32::from(field) * u8::BITS)) as u8;
        if !matches!(encoding, 0 | 1 | 4 | 5 | 6 | 7) {
            return Some(Invalid::PatEncoding { field, encoding });
        }
    }
    None
}

/// Whether an address has a bit set above what the processor implements.
///
/// The one rule about a physical address that holds in every paging mode: the
/// low-order bits of a control register mean different things from mode to
/// mode, but a bit above the implemented width is reserved in all of them.
fn above(address: u64, bits: u8) -> bool {
    // A processor implementing all sixty-four would leave nothing above, and the
    // shift itself would be undefined.
    u32::from(bits) < u64::BITS && address >> bits != 0
}

/// Bits of a value that lie above the low thirty-two.
const UPPER_HALF: u64 = !0 << 32;

/// How many bits of physical address the third control register holds
/// outside long mode.
const LEGACY_CR3_BITS: u8 = 32;

/// The bound-range exception's vector.
const BOUND_RANGE: u8 = 5;

/// The supervisor shadow-stack controls' reserved bits: everything above the
/// two enables.
const SHADOW_STACK_RESERVED: u64 = !0b11;

/// A page-directory-pointer entry's present bit.
const PDPE_PRESENT: u64 = 1;

/// The bits of a page-directory-pointer entry reserved whatever the address
/// width: the two beside the present bit, and the four above the cache
/// controls.
const PDPE_RESERVED: u64 = 0b1_1110_0110;

/// How many memory-type fields a page-attribute table has.
const PAT_FIELDS: u8 = 8;

/// The task-priority control register, whose writes the architecture refuses
/// to intercept while the hardware drives the guest's interrupt controller.
const CR8: u8 = 8;

/// The highest table index an eight-bit controller may name.
///
/// One more than a table entry can usefully hold, because the all-ones
/// identifier means "every processor" — the architecture still permits it, so
/// this is the entry check's limit rather than the useful one.
const XAVIC_INDEX_LIMIT: u16 = 0xFF;

/// Bits of an address below page alignment.
const PAGE_MASK: u64 = 0xFFF;

#[cfg(test)]
mod tests {
    use svm::{
        Vmcb,
        avic::{AvicPhysicalTable, X2_EXTENDED_MAX_PHYSICAL_ID, X2_MAX_PHYSICAL_ID},
        control::NestedPagingControl,
        intercept::{ControlRegisterIntercepts, Intercepts2},
    };
    use x86_64::PhysAddr;

    use super::*;

    /// How many bits of physical address these tests assume.
    const BITS: u8 = 48;

    /// A machine with both controller modes and the extended table, which is
    /// what most of these tests want out of the way.
    const BOTH_MODES: AvicLimits = AvicLimits {
        avic: true,
        x2avic: Some(X2_EXTENDED_MAX_PHYSICAL_ID),
    };

    /// Where the fixture's backing page is. Any non-zero page-aligned address
    /// inside the width will do; what matters is that it is not zero, which is
    /// a rule of its own.
    const BACKING: u64 = 0x0001_0000;

    /// Where the fixture's table of virtual processors is.
    const TABLE: u64 = 0x0002_0000;

    /// A control block that satisfies every rule, with the controller driving
    /// interrupts in eight-bit mode.
    fn avic_enabled() -> Vmcb {
        let mut vmcb = Vmcb::zeroed();
        vmcb.save.efer = EferFlags::SECURE_VIRTUAL_MACHINE_ENABLE.bits();
        vmcb.control.intercept_2 = Intercepts2::from_flags(Intercepts2Flags::VMRUN);
        vmcb.control.asid = 1;
        vmcb.control.nested_paging = NestedPagingControl::new().with_enabled(true);
        vmcb.control.interrupt_control = vmcb.control.interrupt_control.with_avic_enable(true);
        vmcb.control.avic_backing_page = BACKING;
        vmcb.control.avic_physical_table = table(0);
        vmcb
    }

    /// The fixture's table of virtual processors, with this largest valid
    /// index.
    fn table(max_index: u16) -> AvicPhysicalTable {
        AvicPhysicalTable::new()
            .with_max_index(max_index)
            .with_address(PhysAddr::new(TABLE))
    }

    /// The first rule this block breaks on a machine with both modes.
    fn verdict(vmcb: &Vmcb) -> Option<Invalid> {
        verdict_on(vmcb, BOTH_MODES)
    }

    /// The same, judged on this machine.
    fn verdict_on(vmcb: &Vmcb, limits: AvicLimits) -> Option<Invalid> {
        super::check(
            &vmcb.control,
            &vmcb.save,
            Limits {
                avic: limits,
                ..EVERYTHING
            },
        )
    }

    /// A machine implementing every feature bit and every address space, so
    /// that only the rule a test is about can refuse its block.
    const EVERYTHING: Limits = Limits {
        physical_bits: BITS,
        avic: BOTH_MODES,
        cr4: u32::MAX as u64,
        efer: u64::MAX,
        asids: u32::MAX,
    };

    /// A block in 64-bit mode with paging, satisfying every rule.
    fn long_mode() -> Vmcb {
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

    #[test]
    fn a_feature_bit_the_machine_does_not_implement_is_refused() {
        let mut vmcb = long_mode();
        let limits = Limits {
            cr4: Cr4Flags::PHYSICAL_ADDRESS_EXTENSION.bits(),
            efer: vmcb.save.efer,
            ..EVERYTHING
        };
        assert_eq!(check(&vmcb.control, &vmcb.save, limits), None);
        vmcb.save.cr4 |= Cr4Flags::L5_PAGING.bits();
        assert_eq!(
            check(&vmcb.control, &vmcb.save, limits),
            Some(Invalid::Cr4Reserved {
                bits: Cr4Flags::L5_PAGING.bits(),
            })
        );
        let mut vmcb = long_mode();
        vmcb.save.efer |= EferFlags::TRANSLATION_CACHE_EXTENSION.bits();
        assert_eq!(
            check(&vmcb.control, &vmcb.save, limits),
            Some(Invalid::EferReserved)
        );
    }

    #[test]
    fn the_rules_about_the_registers_alone_are_left_out_of_the_rest() {
        let mut vmcb = long_mode();
        vmcb.save.cr3 = 1 << BITS;
        assert_eq!(
            check(&vmcb.control, &vmcb.save, EVERYTHING),
            Some(Invalid::Cr3TooWide { bits: BITS })
        );
        assert_eq!(
            controls(&vmcb.control, &vmcb.save, EVERYTHING),
            None,
            "a rule about a register alone"
        );
        vmcb.control.event_injection = svm::Event::from_bits(INJECTED_BOUND_RANGE);
        assert_eq!(
            controls(&vmcb.control, &vmcb.save, EVERYTHING),
            Some(Invalid::EventImpossible { vector: 5 }),
            "a rule about an injection, which the registers' mode decides"
        );
    }

    #[test]
    fn cr3_holds_a_32_bit_address_outside_long_mode() {
        let mut vmcb = long_mode();
        vmcb.save.cr3 = 1 << 40;
        assert_eq!(verdict(&vmcb), None);
        vmcb.save.cr3 = 1 << BITS;
        assert_eq!(verdict(&vmcb), Some(Invalid::Cr3TooWide { bits: BITS }));

        vmcb.save.efer &= !(EferFlags::LONG_MODE_ENABLE | EferFlags::LONG_MODE_ACTIVE).bits();
        vmcb.save.cs.attributes = vmcb.save.cs.attributes.with_long(false);
        vmcb.save.cr3 = 1 << 32;
        assert_eq!(verdict(&vmcb), Some(Invalid::Cr3TooWide { bits: 32 }));
        vmcb.save.cr3 = 0xFFFF_F000;
        assert_eq!(verdict(&vmcb), None);
    }

    #[test]
    fn the_address_space_has_to_be_one_the_machine_has() {
        let mut vmcb = long_mode();
        let limits = Limits {
            asids: 16,
            ..EVERYTHING
        };
        vmcb.control.asid = 15;
        assert_eq!(check(&vmcb.control, &vmcb.save, limits), None);
        vmcb.control.asid = 16;
        assert_eq!(
            check(&vmcb.control, &vmcb.save, limits),
            Some(Invalid::AsidTooLarge {
                asid: 16,
                limit: 16,
            })
        );
    }

    /// A valid exception event on the bound-range vector.
    const INJECTED_BOUND_RANGE: u64 = (1 << 31) | (3 << 8) | 5;

    #[test]
    fn all_reserved_injection_types_are_rejected_only_when_valid() {
        // Valid events with the four reserved TYPE encodings: 1, 5, 6 and 7.
        const RESERVED_EVENTS: [u64; 4] = [0x8000_0100, 0x8000_0500, 0x8000_0600, 0x8000_0700];
        let mut vmcb = long_mode();
        for bits in RESERVED_EVENTS {
            vmcb.control.event_injection = svm::Event::from_bits(bits);
            assert_eq!(verdict(&vmcb), Some(Invalid::EventKindReserved));
            vmcb.control.event_injection = vmcb.control.event_injection.with_valid(false);
            assert_eq!(verdict(&vmcb), None);
        }
    }

    #[test]
    fn exception_injection_rejects_the_nmi_vector() {
        let mut vmcb = long_mode();
        let nmi = svm::Event::nmi();
        vmcb.control.event_injection = nmi.with_kind(EventKind::Exception);
        assert_eq!(
            verdict(&vmcb),
            Some(Invalid::EventNotAnException {
                vector: nmi.vector().number(),
            })
        );
        vmcb.control.event_injection = nmi;
        assert_eq!(verdict(&vmcb), None);
        vmcb.control.event_injection = nmi.with_kind(EventKind::Exception).with_valid(false);
        assert_eq!(verdict(&vmcb), None);
    }

    #[test]
    fn a_bound_range_exception_cannot_be_injected_into_64_bit_code() {
        let mut vmcb = long_mode();
        vmcb.control.event_injection = svm::Event::from_bits(INJECTED_BOUND_RANGE);
        assert_eq!(verdict(&vmcb), Some(Invalid::EventImpossible { vector: 5 }));
        vmcb.save.cs.attributes = vmcb.save.cs.attributes.with_long(false);
        assert_eq!(
            verdict(&vmcb),
            None,
            "compatibility mode has the instruction"
        );
    }

    #[test]
    fn virtual_nmis_need_the_nmi_intercept() {
        let mut vmcb = long_mode();
        vmcb.control.interrupt_control =
            vmcb.control.interrupt_control.with_virtual_nmi_enable(true);
        assert_eq!(verdict(&vmcb), Some(Invalid::VirtualNmiUnintercepted));
        vmcb.control.intercept_1 |= Intercepts1::NMI;
        assert_eq!(verdict(&vmcb), None);
    }

    #[test]
    fn the_shadow_stack_check_needs_nested_paging() {
        let mut vmcb = long_mode();
        vmcb.control.nested_paging =
            NestedPagingControl::new().with_supervisor_shadow_stack_check(true);
        assert_eq!(verdict(&vmcb), Some(Invalid::ShadowStackCheckUnpaged));
        vmcb.control.nested_paging = vmcb.control.nested_paging.with_enabled(true);
        assert_eq!(verdict(&vmcb), None);
        vmcb.control.nested_paging = NestedPagingControl::new();
        assert_eq!(verdict(&vmcb), None, "a check left clear needs nothing");
    }

    #[test]
    fn shadow_stack_controls_have_two_bits() {
        let mut vmcb = long_mode();
        vmcb.save.s_cet = 0b11;
        assert_eq!(verdict(&vmcb), None);
        vmcb.save.s_cet = 0b100;
        assert_eq!(verdict(&vmcb), Some(Invalid::ShadowStackReserved));
        let without = Limits {
            cr4: Cr4Flags::PHYSICAL_ADDRESS_EXTENSION.bits(),
            ..EVERYTHING
        };
        assert_eq!(
            check(&vmcb.control, &vmcb.save, without),
            None,
            "a machine without shadow stacks has no such register to judge"
        );
    }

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
        assert_eq!(super::pdpes([0x1001, 0x2019, 0, 0], BITS), None);
        assert_eq!(
            super::pdpes([0x1001, 0x1003, 0, 0], BITS),
            Some(Invalid::PdpeReserved { index: 1 })
        );
        assert_eq!(
            super::pdpes([0, 0, 0, 1 | (1 << BITS)], BITS),
            Some(Invalid::PdpeReserved { index: 3 })
        );
        assert_eq!(
            super::pdpes([0xFFFF_FFFF_FFFF_FFFE, 0, 0, 0], BITS),
            None,
            "an entry that is not present is not read"
        );
    }

    #[test]
    fn a_block_the_controller_drives_through_is_accepted() {
        assert_eq!(verdict(&avic_enabled()), None);
    }

    #[test]
    fn x2avic_needs_avic_beside_it() {
        let mut vmcb = avic_enabled();
        vmcb.control.interrupt_control = vmcb
            .control
            .interrupt_control
            .with_avic_enable(false)
            .with_x2avic_enable(true);
        assert_eq!(verdict(&vmcb), Some(Invalid::X2AvicWithoutAvic));
    }

    #[test]
    fn x2avic_with_both_bits_is_a_mode_not_a_mistake() {
        let mut vmcb = avic_enabled();
        vmcb.control.interrupt_control = vmcb.control.interrupt_control.with_x2avic_enable(true);
        assert_eq!(verdict(&vmcb), None);
    }

    #[test]
    fn the_controller_needs_the_processor_to_have_one() {
        let vmcb = avic_enabled();
        assert_eq!(
            verdict_on(
                &vmcb,
                AvicLimits {
                    avic: false,
                    x2avic: None,
                }
            ),
            Some(Invalid::AvicUnsupported),
            "a machine whose extension cannot drive a controller at all"
        );
    }

    #[test]
    fn the_wider_mode_needs_the_processor_to_have_it() {
        let mut vmcb = avic_enabled();
        vmcb.control.interrupt_control = vmcb.control.interrupt_control.with_x2avic_enable(true);
        // The eight-bit mode alone: the wider mode's enable bit is reserved
        // here, and judging its table against a limit that does not exist is
        // exactly what accepted a block the processor refuses.
        assert_eq!(
            verdict_on(
                &vmcb,
                AvicLimits {
                    avic: true,
                    x2avic: None,
                }
            ),
            Some(Invalid::X2AvicUnsupported),
        );
    }

    #[test]
    fn the_controller_needs_nested_paging() {
        let mut vmcb = avic_enabled();
        vmcb.control.nested_paging = NestedPagingControl::new();
        assert_eq!(verdict(&vmcb), Some(Invalid::AvicWithoutNestedPaging));
    }

    #[test]
    fn the_controller_races_an_intercepted_task_priority() {
        let mut vmcb = avic_enabled();
        vmcb.control.intercept_control_registers = ControlRegisterIntercepts::EMPTY.with_write(CR8);
        assert_eq!(verdict(&vmcb), Some(Invalid::AvicCr8Intercepted));
    }

    #[test]
    fn an_eight_bit_table_cannot_name_two_hundred_and_fifty_six_processors() {
        let mut vmcb = avic_enabled();
        vmcb.control.avic_physical_table = table(XAVIC_INDEX_LIMIT + 1);
        assert_eq!(
            verdict(&vmcb),
            Some(Invalid::AvicMaxIndex {
                index: XAVIC_INDEX_LIMIT + 1,
                limit: XAVIC_INDEX_LIMIT,
            })
        );
    }

    #[test]
    fn every_modes_index_limit_is_the_boundary_it_says_it_is() {
        // Pinned as literals, because a wrong hex digit here is a machine that
        // either refuses a block the processor would have run or arms one it
        // will not: 0xFF is the eight-bit mode's broadcast identifier, which
        // the architecture still permits in this field, 0x1FF one page of
        // entries, and 0xFFF the eight the extended table may span. Nothing is
        // above the last of them — the field is twelve bits wide, so the
        // extended mode's largest index is also the largest a control block can
        // express.
        for (x2avic, limit, over) in [
            (false, 0x0FF_u16, Some(0x100_u16)),
            (true, 0x1FF, Some(0x200)),
            (true, 0xFFF, None),
        ] {
            let limits = AvicLimits {
                avic: true,
                x2avic: x2avic.then_some(limit),
            };
            let mut vmcb = avic_enabled();
            vmcb.control.interrupt_control =
                vmcb.control.interrupt_control.with_x2avic_enable(x2avic);
            vmcb.control.avic_physical_table = table(limit);
            assert_eq!(verdict_on(&vmcb, limits), None, "{limit:#x}");
            if let Some(over) = over {
                vmcb.control.avic_physical_table = table(over);
                assert_eq!(
                    verdict_on(&vmcb, limits),
                    Some(Invalid::AvicMaxIndex { index: over, limit }),
                    "{over:#x}"
                );
            }
        }
    }

    #[test]
    fn a_thirty_two_bit_table_is_judged_against_the_machines_limit() {
        let mut vmcb = avic_enabled();
        vmcb.control.interrupt_control = vmcb.control.interrupt_control.with_x2avic_enable(true);
        vmcb.control.avic_physical_table = table(0x200);
        assert_eq!(
            verdict_on(
                &vmcb,
                AvicLimits {
                    avic: true,
                    x2avic: Some(X2_MAX_PHYSICAL_ID),
                }
            ),
            Some(Invalid::AvicMaxIndex {
                index: 0x200,
                limit: X2_MAX_PHYSICAL_ID,
            })
        );
        assert_eq!(verdict(&vmcb), None);
    }

    #[test]
    fn a_pointer_must_be_page_aligned() {
        let mut vmcb = avic_enabled();
        vmcb.control.avic_apic_bar = 0x1001;
        assert_eq!(
            verdict(&vmcb),
            Some(Invalid::AvicPointerAlignment {
                field: AvicField::ApicBar,
                address: 0x1001,
                bits: BITS,
            })
        );
    }

    #[test]
    fn a_pointer_must_not_run_past_physical_memory() {
        let mut vmcb = avic_enabled();
        vmcb.control.avic_backing_page = 1 << BITS;
        assert_eq!(
            verdict(&vmcb),
            Some(Invalid::AvicPointerAlignment {
                field: AvicField::BackingPage,
                address: 1 << BITS,
                bits: BITS,
            })
        );
    }

    #[test]
    fn the_two_pointers_the_hardware_writes_through_may_not_be_zero() {
        let mut vmcb = avic_enabled();
        vmcb.control.avic_backing_page = 0;
        assert_eq!(
            verdict(&vmcb),
            Some(Invalid::AvicPointerZero {
                field: AvicField::BackingPage,
            })
        );

        // The index bits are not part of the address, so a table pointer of
        // nothing is one whose page number is zero however many processors it
        // claims to describe.
        let mut vmcb = avic_enabled();
        vmcb.control.avic_physical_table = AvicPhysicalTable::new().with_max_index(7);
        assert_eq!(
            verdict(&vmcb),
            Some(Invalid::AvicPointerZero {
                field: AvicField::PhysicalTable,
            })
        );
    }

    #[test]
    fn the_bar_and_the_logical_table_are_legitimately_zero() {
        // The bar is a guest physical address, and the logical table is a
        // structure the wider mode does not read — so neither is a host page
        // the hardware would write through.
        let mut vmcb = avic_enabled();
        vmcb.control.avic_apic_bar = 0;
        vmcb.control.avic_logical_table = 0;
        assert_eq!(verdict(&vmcb), None);
    }

    #[test]
    fn a_block_with_the_controller_off_may_hold_a_zero_pointer() {
        let mut vmcb = avic_enabled();
        vmcb.control.interrupt_control = vmcb.control.interrupt_control.with_avic_enable(false);
        vmcb.control.avic_backing_page = 0;
        vmcb.control.avic_physical_table = AvicPhysicalTable::new();
        assert_eq!(verdict(&vmcb), None);
    }

    #[test]
    fn the_table_pointer_is_judged_without_its_index_bits() {
        let mut vmcb = avic_enabled();
        vmcb.control.avic_physical_table = AvicPhysicalTable::new()
            .with_max_index(3)
            .with_address(PhysAddr::new(0x2000));
        assert_eq!(verdict(&vmcb), None);

        vmcb.control.avic_physical_table = AvicPhysicalTable::new()
            .with_max_index(3)
            .with_address(PhysAddr::new(1 << BITS));
        assert_eq!(
            verdict(&vmcb),
            Some(Invalid::AvicPointerAlignment {
                field: AvicField::PhysicalTable,
                address: 1 << BITS,
                bits: BITS,
            })
        );
    }

    #[test]
    fn a_block_that_leaves_the_controller_off_is_not_judged_on_its_fields() {
        let mut vmcb = avic_enabled();
        vmcb.control.interrupt_control = vmcb.control.interrupt_control.with_avic_enable(false);
        vmcb.control.avic_apic_bar = 1;
        // An unaligned bar, an index past the eight-bit mode's limit, and a
        // racing intercept: each would be a verdict of its own if the
        // controller were on.
        vmcb.control.avic_physical_table = table(0xFFF);
        vmcb.control.intercept_control_registers = ControlRegisterIntercepts::EMPTY.with_write(CR8);
        assert_eq!(verdict(&vmcb), None);
    }

    #[test]
    fn an_arming_is_judged_before_it_happens() {
        // The block carries the acceleration off, which is what every block
        // does until an entry boundary turns it on — so the rules are inert
        // against it and answer only about the arming being considered.
        let mut vmcb = avic_enabled();
        vmcb.control.interrupt_control = vmcb.control.interrupt_control.with_avic_enable(false);
        assert_eq!(verdict(&vmcb), None);
        assert_eq!(
            super::arming(&vmcb.control, false, 0, BITS, BOTH_MODES),
            None
        );
        assert_eq!(
            super::arming(&vmcb.control, false, 0x100, BITS, BOTH_MODES),
            Some(Invalid::AvicMaxIndex {
                index: 0x100,
                limit: XAVIC_INDEX_LIMIT,
            }),
            "the arming's own extent, not the one the block still carries"
        );
        assert_eq!(
            super::arming(&vmcb.control, true, 0x100, BITS, BOTH_MODES),
            None,
            "the same extent is inside the wider mode's limit"
        );
        assert_eq!(
            super::arming(
                &vmcb.control,
                true,
                0,
                BITS,
                AvicLimits {
                    avic: true,
                    x2avic: None,
                }
            ),
            Some(Invalid::X2AvicUnsupported),
        );
    }

    #[test]
    fn an_arming_sees_the_fields_the_block_already_carries() {
        let mut vmcb = avic_enabled();
        vmcb.control.interrupt_control = vmcb.control.interrupt_control.with_avic_enable(false);
        vmcb.control.avic_backing_page = 0;
        assert_eq!(
            super::arming(&vmcb.control, false, 0, BITS, BOTH_MODES),
            Some(Invalid::AvicPointerZero {
                field: AvicField::BackingPage,
            }),
        );
    }

    #[test]
    fn a_machine_with_only_the_narrow_mode_has_no_wider_limit() {
        let narrow = AvicLimits::of(SvmFeatures::AVIC);
        assert_eq!(
            narrow,
            AvicLimits {
                avic: true,
                x2avic: None,
            }
        );
        // The extended table's bit without the mode it extends is not a limit
        // of any kind: the mode is what the bit is about.
        assert_eq!(
            AvicLimits::of(SvmFeatures::AVIC | SvmFeatures::X2AVIC_EXT),
            narrow
        );
    }

    #[test]
    fn the_wider_modes_limit_follows_the_extended_table() {
        assert_eq!(
            AvicLimits::of(SvmFeatures::AVIC | SvmFeatures::X2AVIC).x2avic,
            Some(X2_MAX_PHYSICAL_ID)
        );
        assert_eq!(
            AvicLimits::of(SvmFeatures::AVIC | SvmFeatures::X2AVIC | SvmFeatures::X2AVIC_EXT)
                .x2avic,
            Some(X2_EXTENDED_MAX_PHYSICAL_ID)
        );
        assert!(
            !AvicLimits::of(SvmFeatures::empty()).avic,
            "a processor whose extension cannot drive a controller at all"
        );
    }
}
