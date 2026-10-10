import sys

def edit(path, pairs):
    s = open(path, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            sys.exit(f'{path}: {s.count(old)} matches for {old[:120]!r}')
        s = s.replace(old, new)
    open(path, 'w', encoding='utf-8', newline='').write(s)
    print(path, len(pairs))

edit('crates/descriptors/src/vector.rs', [
("""    /// `#GP`, which is what the processor raises for an instruction that is""",
"""    /// `#SX`, the security exception: what an `INIT` arrives as on a processor
    /// whose virtualization extension was asked to redirect it.
    pub const SECURITY: Self = Self(30);

    /// `#GP`, which is what the processor raises for an instruction that is"""),
])

edit('crates/nested/src/virtual_svm.rs', [
("""    /// The guest's host save address.
    #[must_use]
    pub const fn host_save(&self) -> u64 {""",
"""    /// Whether the guest asked for an `INIT` that nothing intercepts to arrive
    /// as a security exception rather than a reset.
    #[must_use]
    pub const fn init_redirect(&self) -> bool {
        self.vm_cr.init_redirect()
    }

    /// The guest's host save address.
    #[must_use]
    pub const fn host_save(&self) -> u64 {"""),
])

edit('crates/nested/src/events.rs', [
("""//! A non-maskable interrupt of the guest's own is told of or delivered the""",
"""//! An `INIT` the guest's processor is sent while its guest runs is taken as
//! the architecture takes one with the global interrupt flag set, which it is
//! while a guest runs: an exit of the guest's guest where the guest intercepts
//! `INIT`, the `INIT` staying pending for the guest to take once its own flag
//! allows; a security exception in the guest's guest where the guest asked for
//! `INIT`s to arrive as one, which consumes it; and otherwise the reset of the
//! guest's processor, which is the guest's own and its guest's with it.
//!
//! A non-maskable interrupt of the guest's own is told of or delivered the"""),
("""        /// Non-maskable interrupts.
        const NMI = 1 << 1;
    }
}

bitflags! {""",
"""        /// Non-maskable interrupts.
        const NMI = 1 << 1;
        /// `INIT`.
        const INIT = 1 << 2;
    }
}

bitflags! {"""),
("""        intercepted.set(Self::NMI, intercepts.contains(Intercepts1::NMI));
        intercepted""",
"""        intercepted.set(Self::NMI, intercepts.contains(Intercepts1::NMI));
        intercepted.set(Self::INIT, intercepts.contains(Intercepts1::INIT));
        intercepted"""),
("""    /// The guest, which was told of an exit of its guest instead and is entered
    /// in its place.
    Guest,
}""",
"""    /// The guest, which was told of an exit of its guest instead and is entered
    /// in its place.
    Guest,
    /// Neither: an `INIT` reset the guest's processor, which waits to be
    /// started again.
    Reset,
}

/// What the guest's processor does about an `INIT` it was sent, at an entry of
/// the guest itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Init {
    /// Holds it pending: the guest's global interrupt flag is clear.
    Hold,
    /// Takes it as a security exception, as the guest asked.
    Redirect,
    /// Resets.
    Reset,
}"""),
("""    /// # Errors
    ///
    /// As [`Nested::reflect`], and [`NestedError::Vlapic`] if the guest's
    /// controller could not be reached for the interrupt it injects.
    pub fn enter_inner(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        pending: &mut Pending,
        slot: AuxiliarySlot,
    ) -> Result<Entered, NestedError> {
        self.reinject(vcpu, slot);
        let decision""",
"""    /// An `INIT` the guest's processor was sent goes before all of it.
    ///
    /// # Errors
    ///
    /// As [`Nested::reflect`], and [`NestedError::Vlapic`] if the guest's
    /// controller could not be reached for the interrupt it injects or the
    /// `INIT` it redirects.
    pub fn enter_inner(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        pending: &mut Pending,
        slot: AuxiliarySlot,
    ) -> Result<Entered, NestedError> {
        self.reinject(vcpu, slot);
        if !vlapic::running().unwrap_or(true)
            && let Some(entered) = self.init_inner(vcpu, partition, pending, slot)?
        {
            return Ok(entered);
        }
        let decision"""),
("""    /// Counts an entry of the guest's guest that was decided to arm this""",
"""    /// Takes an `INIT` the guest's processor was sent while its guest in
    /// `slot` runs, answering which level the entry runs instead — or `None`
    /// where the guest's guest is still entered, with the security exception
    /// the `INIT` became put into it.
    fn init_inner(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        pending: &mut Pending,
        slot: AuxiliarySlot,
    ) -> Result<Option<Entered>, NestedError> {
        if self
            .slots
            .slot(slot)
            .intercepted()
            .contains(Intercepted::INIT)
        {
            let interrupted = self.undelivered(vcpu, slot);
            let exit = ExitInfo::synthesized(ExitCode::INIT, 0, 0, interrupted);
            self.synthesize(vcpu, partition, slot, exit)?;
            return Ok(Some(Entered::Guest));
        }
        if !self.svm.init_redirect() {
            return Ok(Some(Entered::Reset));
        }
        if vlapic::redirect_init()? {
            self.raise_inner(vcpu, partition, pending, slot, redirected(), None)?;
        }
        Ok(self.inner().is_none().then_some(Entered::Guest))
    }

    /// What the guest's processor does at an entry of the guest itself about
    /// an `INIT` it was sent: holds it while the guest's global interrupt flag
    /// is clear, and otherwise takes it as the guest asked, as a reset or as a
    /// security exception.
    #[must_use]
    pub fn guest_init(&self, vcpu: &Vcpu) -> Init {
        if !self.gif(vcpu) {
            Init::Hold
        } else if self.svm.init_redirect() {
            Init::Redirect
        } else {
            Init::Reset
        }
    }

    /// Counts an entry of the guest's guest that was decided to arm this"""),
("""/// Injects the guest's highest deliverable interrupt into its guest, putting""",
"""/// The security exception an `INIT` is redirected as.
#[must_use]
pub const fn redirected() -> Event {
    Event::exception_with_code(Vector::SECURITY, REDIRECTED_INIT)
}

/// The error code of a security exception an `INIT` became.
const REDIRECTED_INIT: u32 = 1;

/// Injects the guest's highest deliverable interrupt into its guest, putting"""),
("""        assert_eq!(
            Intercepted::of(Intercepts1::NMI | Intercepts1::INTR),
            Intercepted::INTR | Intercepted::NMI
        );""",
"""        assert_eq!(
            Intercepted::of(Intercepts1::NMI | Intercepts1::INTR | Intercepts1::INIT),
            Intercepted::all()
        );"""),
])

edit('crates/nested/src/lib.rs', [
("""    /// Whether the machine lets a guest execute the broadcast invalidations
    /// only where its block says so, rather than always.
    invlpgb: bool,""",
"""    /// Whether the machine lets a guest execute the broadcast invalidations
    /// only where its block says so, rather than always.
    invlpgb: bool,
    /// Whether an `INIT` is held for the guest's global interrupt flag, which
    /// keeps its `STGI` intercepted to say when the flag is set.
    init_held: bool,"""),
("""                .contains(processor::SvmFeatures::INVLPGB_TLBSYNC),
            census""",
"""                .contains(processor::SvmFeatures::INVLPGB_TLBSYNC),
            init_held: false,
            census"""),
("""        self.svm.reset();
        self.set_gif(vcpu, true);
        self.intercept(vcpu);
        Ok(())
    }""",
"""        self.svm.reset();
        self.init_held = false;
        self.set_gif(vcpu, true);
        self.intercept(vcpu);
        Ok(())
    }

    /// Records whether an `INIT` is held for the guest's global interrupt
    /// flag, and keeps the guest's `STGI` intercepted while it is: where the
    /// guest's own block keeps the flag the instruction otherwise sets it
    /// without an exit, and nothing would say the `INIT` can be taken.
    pub fn hold_init(&mut self, vcpu: &mut Vcpu, held: bool) {
        if self.init_held == held {
            return;
        }
        self.init_held = held;
        self.intercept(vcpu);
    }"""),
("""    /// Two pairs are run for the guest that way: `VMLOAD` and `VMSAVE` where
    /// the guest's block has their virtualization on, and `STGI` and `CLGI`
    /// where it has its own global interrupt flag.
    fn intercept(&self, vcpu: &mut Vcpu) {""",
"""    /// Two pairs are run for the guest that way: `VMLOAD` and `VMSAVE` where
    /// the guest's block has their virtualization on, and `STGI` and `CLGI`
    /// where it has its own global interrupt flag — but for `STGI` while an
    /// `INIT` is held for that flag.
    fn intercept(&self, vcpu: &mut Vcpu) {"""),
("""        let intercepts = if self.svm.enabled() {
            control.intercept_2.without_flags(run)
        } else {""",
"""        let held = if self.init_held {
            run.intersection(Intercepts2Flags::STGI)
        } else {
            Intercepts2Flags::empty()
        };
        let intercepts = if self.svm.enabled() {
            control
                .intercept_2
                .without_flags(run.difference(held))
                .with_flags(held)
        } else {"""),
])

edit('crates/exits/src/lib.rs', [
("""use nested::{Nested, events::Entered};""",
"""use nested::{
    Nested,
    events::{self, Entered, Init},
};"""),
("""        // A startup message is not something an entry can carry: it says this
        // processor's guest no longer exists, so the loop takes the processor
        // back rather than entering a guest that has been reset out from under
        // it.
        if !vlapic::running().unwrap_or(true) {
            self.left = Left::Held;
            return Flow::Leave;
        }""",
"""        // A startup message is not something an entry can carry: it says this
        // processor's guest no longer exists, so the loop takes the processor
        // back rather than entering a guest that has been reset out from under
        // it — unless the guest runs guests of its own, whose global interrupt
        // flag holds the INIT off while it is clear, and who may have asked
        // for INITs to arrive as an exception instead.
        let init = if vlapic::running().unwrap_or(true) {
            None
        } else {
            Some(self.nested.as_ref().map_or(Init::Reset, |nested| nested.guest_init(vcpu)))
        };
        if let Some(nested) = &mut self.nested {
            nested.hold_init(vcpu, init == Some(Init::Hold));
        }
        match init {
            Some(Init::Reset) => {
                self.left = Left::Held;
                return Flow::Leave;
            }
            Some(Init::Redirect) if vlapic::redirect_init().unwrap_or(false) => {
                self.interrupts.raise_exception(vcpu, events::redirected());
            }
            Some(Init::Hold | Init::Redirect) | None => {}
        }"""),
("""            match Self::enter_inner(nested, slot, vcpu, self.partition, &mut self.interrupts) {
                Ok(Entered::Inner) => return Flow::Resume,
                Ok(Entered::Guest) => {}""",
"""            match Self::enter_inner(nested, slot, vcpu, self.partition, &mut self.interrupts) {
                Ok(Entered::Inner) => return Flow::Resume,
                Ok(Entered::Guest) => {}
                Ok(Entered::Reset) => {
                    self.left = Left::Held;
                    return Flow::Leave;
                }"""),
("""    /// What the entry of a guest's guest has in common with the guest's is
    /// what is about the guest's processor: a non-maskable interrupt another
    /// processor sent it, and a startup message that reset it. What it does""",
"""    /// What the entry of a guest's guest has in common with the guest's is
    /// what is about the guest's processor: a non-maskable interrupt another
    /// processor sent it, and an `INIT` — which the guest's own block decides
    /// the fate of, and [`Nested::enter_inner`] answers. What it does"""),
("""        while vlapic::take_nmi().unwrap_or(false) {
            interrupts.raise_nmi();
        }
        if !vlapic::running().unwrap_or(true) {
            return Err(Left::Held);
        }
        let entered""",
"""        while vlapic::take_nmi().unwrap_or(false) {
            interrupts.raise_nmi();
        }
        let entered"""),
("""        vcpu.primary_control().event_injection.valid()
            || self.interrupts.owed()
            || !vlapic::running().unwrap_or(true)""",
"""        vcpu.primary_control().event_injection.valid()
            || self.interrupts.owed()
            || (!vlapic::running().unwrap_or(true) && inject::gif(vcpu, self.software_gif()))"""),
])
