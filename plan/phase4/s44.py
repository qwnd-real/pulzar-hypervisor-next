import sys

def edit(path, pairs):
    s = open(path, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            sys.exit(f'{path}: {s.count(old)} matches for {old[:120]!r}')
        s = s.replace(old, new)
    open(path, 'w', encoding='utf-8', newline='').write(s)
    print(path, len(pairs))

edit('crates/nested/src/events.rs', [
("""        /// Non-maskable interrupts.
        const NMI = 1 << 1;
    }
}
""",
"""        /// Non-maskable interrupts.
        const NMI = 1 << 1;
    }
}

bitflags! {
    /// What the processor keeps for the guest's guest out of its block, where
    /// the guest asked for it and was told it may.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Virtualized: u8 {
        /// Its global interrupt flag, which its `STGI` and `CLGI` set and
        /// clear without an exit, and which holds its virtual interrupts.
        const GIF = 1 << 0;
        /// Its non-maskable-interrupt masking, with a non-maskable interrupt
        /// the guest posts for it.
        const NMI = 1 << 1;
    }
}

impl Virtualized {
    /// What a block with `interrupts` asks for of what the guest was told of,
    /// `features`: a feature it was not told of is one a machine without it
    /// would have ignored.
    #[must_use]
    pub fn of(interrupts: InterruptControl, features: SvmFeatures) -> Self {
        let mut virtualized = Self::empty();
        virtualized.set(
            Self::GIF,
            interrupts.virtual_gif_enable() && features.contains(SvmFeatures::VGIF),
        );
        virtualized.set(
            Self::NMI,
            interrupts.virtual_nmi_enable() && features.contains(SvmFeatures::VNMI),
        );
        virtualized
    }
}
"""),
("""use log::warn;
use partition::{Addressing, Partition};""",
"""use log::warn;
use partition::{Addressing, Partition};
use processor::SvmFeatures;"""),
("""        !control.event_injection.valid()
            && !held.has_interrupted()
            && held.gif()
            && (halted || !control.interrupt_state.interrupt_shadow())
    }""",
"""        !control.event_injection.valid()
            && !held.has_interrupted()
            && self.inner_gif(vcpu, slot)
            && (halted || !control.interrupt_state.interrupt_shadow())
    }

    /// The global interrupt flag of the guest's guest in `slot`: the block's
    /// own, where the processor keeps it for that guest, and the one this
    /// hypervisor keeps for it otherwise.
    pub(crate) fn inner_gif(&self, vcpu: &Vcpu, slot: AuxiliarySlot) -> bool {
        let held = self.slots.slot(slot);
        if held.virtualized().contains(Virtualized::GIF) {
            vcpu.control().interrupt_control.virtual_gif()
        } else {
            held.gif()
        }
    }"""),
("""    use svm::{control::InterruptControl, intercept::Intercepts1};

    use super::{Gate, Intercepted, Request, WINDOW};""",
"""    use processor::SvmFeatures;
    use svm::{control::InterruptControl, intercept::Intercepts1};

    use super::{Gate, Intercepted, Request, Virtualized, WINDOW};"""),
("""    #[test]
    fn a_request_comes_back_as_it_was_taken() {""",
"""    #[test]
    fn only_what_the_guest_was_told_of_is_kept_for_its_guest() {
        let both = InterruptControl::new()
            .with_virtual_gif_enable(true)
            .with_virtual_nmi_enable(true);
        assert_eq!(
            Virtualized::of(both, SvmFeatures::VGIF | SvmFeatures::VNMI),
            Virtualized::GIF | Virtualized::NMI
        );
        assert_eq!(
            Virtualized::of(both, SvmFeatures::VGIF),
            Virtualized::GIF
        );
        assert_eq!(
            Virtualized::of(InterruptControl::new(), SvmFeatures::all()),
            Virtualized::empty()
        );
    }

    #[test]
    fn a_request_comes_back_as_it_was_taken() {"""),
])

edit('crates/nested/src/slot.rs', [
("""    events::{Gate, Intercepted, Interrupted, Request},""",
"""    events::{Gate, Intercepted, Interrupted, Request, Virtualized},"""),
("""    /// The global interrupt flag of a guest's guest that sets and clears its
    /// own with instructions the guest leaves to this hypervisor.
    gif: bool,""",
"""    /// The global interrupt flag of a guest's guest that sets and clears its
    /// own with instructions the guest leaves to this hypervisor, and what
    /// clearing it held back.
    gif: Gif,"""),
("""    /// Where the guest's guest stands with a non-maskable interrupt this
    /// hypervisor delivered into it.
    nmi: NmiBlocking,""",
"""    /// Where the guest's guest stands with a non-maskable interrupt this
    /// hypervisor delivered into it.
    nmi: NmiBlocking,
    /// What the processor keeps for the guest's guest out of its block.
    virtualized: Virtualized,"""),
("""            gif: true,
            request: None,""",
"""            gif: Gif::Set,
            request: None,"""),
("""            nmi: NmiBlocking::Open,
            msrpm12""",
"""            nmi: NmiBlocking::Open,
            virtualized: Virtualized::empty(),
            msrpm12"""),
("""/// Where a guest's guest stands with a non-maskable interrupt this hypervisor""",
"""/// The global interrupt flag of a guest's guest kept by this hypervisor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gif {
    /// Set.
    Set,
    /// Clear, holding back the non-maskable interrupt the guest posted for its
    /// guest where `nmi` says so — the processor would deliver it whatever the
    /// flag says.
    Clear {
        /// Whether one is held back.
        nmi: bool,
    },
}

/// Where a guest's guest stands with a non-maskable interrupt this hypervisor"""),
("""    /// Starts a run of the guest's guest whose block injects `injected`, the
    /// guest's own interrupts counting while it runs as `gate` says, and those
    /// of the guest's own events `intercepted` names ending its run.
    ///
    /// The block the guest wrote has the extension's enable bit set, because
    /// the processor refuses one without it — so that is what its guest sees
    /// at first.
    pub fn begin(&mut self, injected: Event, gate: Gate, intercepted: Intercepted) {""",
"""    /// Starts a run of the guest's guest whose block injects `injected`, the
    /// guest's own interrupts counting while it runs as `gate` says, those of
    /// the guest's own events `intercepted` names ending its run, and the
    /// processor keeping what `virtualized` names for it.
    ///
    /// The block the guest wrote has the extension's enable bit set, because
    /// the processor refuses one without it — so that is what its guest sees
    /// at first.
    pub fn begin(
        &mut self,
        injected: Event,
        gate: Gate,
        intercepted: Intercepted,
        virtualized: Virtualized,
    ) {"""),
("""        self.gif = true;
        self.request = None;""",
"""        self.gif = Gif::Set;
        self.request = None;"""),
("""        self.intercepted = intercepted;
    }""",
"""        self.intercepted = intercepted;
        self.virtualized = virtualized;
    }"""),
("""    pub const fn gif(&self) -> bool {
        self.gif
    }

    /// Sets or clears that flag.
    pub const fn set_gif(&mut self, gif: bool) {
        self.gif = gif;
    }""",
"""    pub const fn gif(&self) -> bool {
        matches!(self.gif, Gif::Set)
    }

    /// Sets that flag, answering whether clearing it held back a
    /// non-maskable interrupt the guest posted for its guest.
    pub const fn set_gif(&mut self) -> bool {
        let held = matches!(self.gif, Gif::Clear { nmi: true });
        self.gif = Gif::Set;
        held
    }

    /// Clears that flag, holding back the non-maskable interrupt the guest
    /// posted for its guest where `nmi` says one is posted.
    pub const fn clear_gif(&mut self, nmi: bool) {
        self.gif = Gif::Clear { nmi };
    }

    /// Whether clearing that flag holds back a non-maskable interrupt the
    /// guest posted for its guest.
    #[must_use]
    pub const fn parked_nmi(&self) -> bool {
        matches!(self.gif, Gif::Clear { nmi: true })
    }"""),
("""        self.request.is_some() && !self.gif
    }""",
"""        self.request.is_some() && !self.gif()
    }"""),
("""    /// Which of the guest's own events end its guest's run rather than going
    /// into its guest.
    #[must_use]
    pub const fn intercepted(&self) -> Intercepted {
        self.intercepted
    }""",
"""    /// Which of the guest's own events end its guest's run rather than going
    /// into its guest.
    #[must_use]
    pub const fn intercepted(&self) -> Intercepted {
        self.intercepted
    }

    /// What the processor keeps for the guest's guest out of its block.
    #[must_use]
    pub const fn virtualized(&self) -> Virtualized {
        self.virtualized
    }"""),
])

edit('crates/nested/src/svm_insn.rs', [
("""    /// Sets or clears the global interrupt flag of the guest's guest in
    /// `slot`.
    ///
    /// The processor delivers the interrupt the guest requests for its guest
    /// whatever that flag says, so while it is clear the request is held back
    /// out of the block, and put back when it is set. Where this hypervisor's
    /// window has the block's virtual interrupt the request is held already,
    /// and goes back when the window closes.
    fn set_inner_gif(&mut self, vcpu: &mut Vcpu, slot: AuxiliarySlot, gif: bool) {
        let held = self.slots.slot_mut(slot);
        if held.gif() == gif {
            return;
        }
        held.set_gif(gif);
        if held.window() {
            return;
        }
        let interrupts = vcpu.control().interrupt_control;
        let written = if gif {
            let Some(request) = held.request() else {
                return;
            };
            held.set_request(None);
            request.put(interrupts)
        } else {
            held.set_request(Some(Request::of(interrupts)));
            interrupts.with_virtual_irq_pending(false)
        };
        if written != interrupts {""",
"""    /// Sets or clears the global interrupt flag of the guest's guest in
    /// `slot`.
    ///
    /// The processor delivers the interrupt and the non-maskable interrupt the
    /// guest requests for its guest whatever that flag says, so while it is
    /// clear both are held back out of the block, and put back when it is set.
    /// Where this hypervisor's window has the block's virtual interrupt the
    /// request is held already, and goes back when the window closes.
    fn set_inner_gif(&mut self, vcpu: &mut Vcpu, slot: AuxiliarySlot, gif: bool) {
        let held = self.slots.slot_mut(slot);
        if held.gif() == gif {
            return;
        }
        let interrupts = vcpu.control().interrupt_control;
        let mut written = interrupts;
        if gif {
            if held.set_gif() {
                written = written.with_virtual_nmi_pending(true);
            }
        } else {
            held.clear_gif(interrupts.virtual_nmi_pending());
            written = written.with_virtual_nmi_pending(false);
        }
        if !held.window() {
            if gif {
                if let Some(request) = held.request() {
                    held.set_request(None);
                    written = request.put(written);
                }
            } else {
                held.set_request(Some(Request::of(interrupts)));
                written = written.with_virtual_irq_pending(false);
            }
        }
        if written != interrupts {"""),
])

edit('crates/nested/src/merge.rs', [
("""use crate::{
    route::{self, Inputs, Route},
    slot::Maps,
};""",
"""use crate::{
    events::Virtualized,
    route::{self, Inputs, Route},
    slot::Maps,
};"""),
("""    /// Whether the return-address predictor is emptied on the way in, so that
    /// nothing the guest left in it steers its guest's returns.
    pub clear_rap: bool,
}""",
"""    /// Whether the return-address predictor is emptied on the way in, so that
    /// nothing the guest left in it steers its guest's returns.
    pub clear_rap: bool,
    /// What the processor keeps for the guest's guest out of its block.
    pub virtualized: Virtualized,
}"""),
("""    interrupts(&mut vmcb02.control, control, &mut changed);""",
"""    interrupts(&mut vmcb02.control, control, context.virtualized, &mut changed);"""),
("""    inputs.set(
        Inputs::INTERRUPT_MASKING,
        control.interrupt_control.intercept_interrupt_masking(),
    );""",
"""    inputs.set(
        Inputs::INTERRUPT_MASKING,
        control.interrupt_control.intercept_interrupt_masking(),
    );
    inputs.set(
        Inputs::VGIF_VIRTUALIZED,
        context.virtualized.contains(Virtualized::GIF),
    );"""),
("""/// The guest's guest's virtual interrupt state: the guest's request for an
/// interrupt in it and its task priority, with interrupt masking virtualized
/// whatever the guest asked.
///
/// Nothing else of the word is carried. The guest is not told of a global
/// interrupt flag or non-maskable-interrupt masking for its guest, nor of
/// hardware-driven interrupt delivery.
fn interrupts(vmcb02: &mut ControlArea, control: &ControlArea, changed: &mut Changed) {
    let from = control.interrupt_control;
    let interrupts = InterruptControl::new()
        .with_virtual_tpr(from.virtual_tpr())
        .with_virtual_irq_pending(from.virtual_irq_pending())
        .with_virtual_priority(from.virtual_priority())
        .with_ignore_virtual_tpr(from.ignore_virtual_tpr())
        .with_virtual_vector(from.virtual_vector())
        .with_intercept_interrupt_masking(true);""",
"""/// The guest's guest's virtual interrupt state: the guest's request for an
/// interrupt in it and its task priority, with interrupt masking virtualized
/// whatever the guest asked — and its global interrupt flag and
/// non-maskable-interrupt masking, with the non-maskable interrupt the guest
/// posts for it, where `virtualized` says the processor keeps them.
///
/// Nothing else of the word is carried. The guest is not told of
/// hardware-driven interrupt delivery.
fn interrupts(
    vmcb02: &mut ControlArea,
    control: &ControlArea,
    virtualized: Virtualized,
    changed: &mut Changed,
) {
    let from = control.interrupt_control;
    let mut interrupts = InterruptControl::new()
        .with_virtual_tpr(from.virtual_tpr())
        .with_virtual_irq_pending(from.virtual_irq_pending())
        .with_virtual_priority(from.virtual_priority())
        .with_ignore_virtual_tpr(from.ignore_virtual_tpr())
        .with_virtual_vector(from.virtual_vector())
        .with_intercept_interrupt_masking(true);
    if virtualized.contains(Virtualized::GIF) {
        interrupts = interrupts
            .with_virtual_gif_enable(true)
            .with_virtual_gif(from.virtual_gif());
    }
    if virtualized.contains(Virtualized::NMI) {
        interrupts = interrupts
            .with_virtual_nmi_enable(true)
            .with_virtual_nmi_pending(from.virtual_nmi_pending())
            .with_virtual_nmi_masked(from.virtual_nmi_masked());
    }"""),
("""    use super::{Context, merge};
    use crate::{route::L0_REQUIRED, slot::Maps};""",
"""    use super::{Context, merge};
    use crate::{events::Virtualized, route::L0_REQUIRED, slot::Maps};"""),
("""        invlpgb: true,
        tlbsync: false,
        clear_rap: true,
    };""",
"""        invlpgb: true,
        tlbsync: false,
        clear_rap: true,
        virtualized: Virtualized::empty(),
    };"""),
("""    #[test]
    fn only_what_changed_is_read_again() {""",
"""    #[test]
    fn what_the_processor_keeps_for_the_guests_guest_is_carried() {
        let mut from = guest();
        from.control.interrupt_control = from
            .control
            .interrupt_control
            .with_virtual_gif(true)
            .with_virtual_nmi_enable(true)
            .with_virtual_nmi_pending(true)
            .with_virtual_nmi_masked(true);
        from.control.intercept_2 = Intercepts2::from_flags(Intercepts2Flags::VMRUN);
        let mut vmcb02 = Vmcb::zeroed();
        let context = Context {
            virtualized: Virtualized::GIF | Virtualized::NMI,
            ..CONTEXT
        };
        merge(&mut vmcb02, &from.control, &from.save, &context);
        let interrupts = vmcb02.control.interrupt_control;
        assert!(interrupts.virtual_gif_enable() && interrupts.virtual_gif());
        assert!(interrupts.virtual_nmi_enable());
        assert!(interrupts.virtual_nmi_pending() && interrupts.virtual_nmi_masked());
        let intercepts = vmcb02.control.intercept_bitmap();
        assert!(
            !intercepts.intercepts(ExitCode::STGI) && !intercepts.intercepts(ExitCode::CLGI),
            "the processor runs them against the block's own flag"
        );

        merge(&mut vmcb02, &from.control, &from.save, &CONTEXT);
        let interrupts = vmcb02.control.interrupt_control;
        assert!(!interrupts.virtual_gif_enable() && !interrupts.virtual_nmi_enable());
        assert!(!interrupts.virtual_nmi_pending());
        assert!(vmcb02.control.intercept_bitmap().intercepts(ExitCode::STGI));
    }

    #[test]
    fn only_what_changed_is_read_again() {"""),
])

edit('crates/nested/src/vmrun.rs', [
("""    events::{Gate, Intercepted},""", """    events::{Gate, Intercepted, Virtualized},"""),
("""        let interruptible = RFlags::from_bits_retain(guest.rflags).contains(RFlags::INTERRUPT_FLAG);""",
"""        let interruptible = RFlags::from_bits_retain(guest.rflags).contains(RFlags::INTERRUPT_FLAG);
        let virtualized = Virtualized::of(
            accepted.control.interrupt_control,
            self.view.features(),
        );"""),
("""            clear_rap: self.clear_rap,
        };""",
"""            clear_rap: self.clear_rap,
            virtualized,
        };"""),
("""            Intercepted::of(accepted.control.intercept_1),
        );""",
"""            Intercepted::of(accepted.control.intercept_1),
            virtualized,
        );"""),
])

edit('crates/nested/src/reflect.rs', [
("""        // Of the virtual interrupt word, only what the processor writes back:
        // the task priority and whether the requested interrupt is still
        // pending — the guest's own request where it is held out of the block,
        // not whatever this hypervisor put there in its place. The rest stays
        // as the guest wrote it.""",
"""        // Of the virtual interrupt word, only what the processor writes back:
        // the task priority and whether the requested interrupt is still
        // pending — the guest's own request where it is held out of the block,
        // not whatever this hypervisor put there in its place — and the global
        // interrupt flag and non-maskable-interrupt state where the processor
        // kept them for the guest's guest. The rest stays as the guest wrote
        // it."""),
("""        let written = InterruptControl::from_bits(u64::from_le_bytes(word))
            .with_virtual_tpr(control.interrupt_control.virtual_tpr())
            .with_virtual_irq_pending(requested);""",
"""        let ran = control.interrupt_control;
        let mut written = InterruptControl::from_bits(u64::from_le_bytes(word))
            .with_virtual_tpr(ran.virtual_tpr())
            .with_virtual_irq_pending(requested);
        if held.virtualized().contains(Virtualized::GIF) {
            written = written.with_virtual_gif(ran.virtual_gif());
        }
        if held.virtualized().contains(Virtualized::NMI) {
            written = written
                .with_virtual_nmi_pending(ran.virtual_nmi_pending() || held.parked_nmi())
                .with_virtual_nmi_masked(ran.virtual_nmi_masked());
        }"""),
("""use crate::{Level, Nested, NestedError, slot::Vmcb12};""",
"""use crate::{Level, Nested, NestedError, events::Virtualized, slot::Vmcb12};"""),
])

edit('crates/nested/src/handle.rs', [
("""        let requested = held.gif()
            && RFlags""",
"""        let requested = self.inner_gif(vcpu, slot)
            && RFlags"""),
])
