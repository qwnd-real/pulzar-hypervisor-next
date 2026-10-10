import sys

def edit(path, pairs):
    s = open(path, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            sys.exit(f'{path}: {s.count(old)} matches for {old[:120]!r}')
        s = s.replace(old, new)
    open(path, 'w', encoding='utf-8', newline='').write(s)
    print(path, len(pairs))

edit('crates/nested/src/slot.rs', [
("""    /// Which of the guest's own events end its guest's run rather than going
    /// into its guest.
    intercepted: Intercepted,
    /// Where""",
"""    /// Which of the guest's own events end its guest's run rather than going
    /// into its guest.
    intercepted: Intercepted,
    /// Whether the guest's guest is inside the handler of a non-maskable
    /// interrupt this hypervisor delivered into it, and so takes no other
    /// until it returns.
    nmi_blocked: bool,
    /// Where the guest's guest was when its return from that handler was
    /// intercepted, until an exit elsewhere proves the return executed.
    iret_awaiting: Option<u64>,
    /// Where"""),
("""            intercepted: Intercepted::empty(),
            msrpm12""",
"""            intercepted: Intercepted::empty(),
            nmi_blocked: false,
            iret_awaiting: None,
            msrpm12"""),
("""    /// Forgets the block of the guest's the slot was built from, and lets go
    /// of the tree it held.
    fn empty(&mut self, vcpu: &mut Vcpu, partition: &Partition) {
        self.vmcb12 = None;
        self.asid12 = None;""",
"""    /// Forgets the block of the guest's the slot was built from, and lets go
    /// of the tree it held.
    ///
    /// A non-maskable interrupt's blocking goes with the block: it was the
    /// guest's guest's that ran in it, and outlives that guest's runs only for
    /// as long as the guest goes on entering the same guest.
    fn empty(&mut self, vcpu: &mut Vcpu, partition: &Partition) {
        self.vmcb12 = None;
        self.asid12 = None;
        self.unblock_nmi();"""),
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

    /// Whether the guest's guest is inside the handler of a non-maskable
    /// interrupt this hypervisor delivered into it.
    #[must_use]
    pub const fn nmi_blocked(&self) -> bool {
        self.nmi_blocked
    }

    /// Records that this hypervisor delivered one, whose handler's return is
    /// to be watched for afresh.
    pub const fn block_nmi(&mut self) {
        self.nmi_blocked = true;
        self.iret_awaiting = None;
    }

    /// Records that the handler's return executed, or that the guest's guest
    /// whose handler it was is gone.
    pub const fn unblock_nmi(&mut self) {
        self.nmi_blocked = false;
        self.iret_awaiting = None;
    }

    /// Where the guest's guest was when its return from the handler was
    /// intercepted, if it has been and has not been proved executed.
    #[must_use]
    pub const fn iret_awaiting(&self) -> Option<u64> {
        self.iret_awaiting
    }

    /// Records that the return at `rip` was intercepted and let through.
    pub const fn await_iret(&mut self, rip: u64) {
        self.iret_awaiting = Some(rip);
    }"""),
])

edit('crates/nested/src/vmrun.rs', [
("""//! A block that breaks one gets `VMEXIT_INVALID`, which no guest's guest is
//! entered for — and so does one that asks for what is not carried out for a
//! guest's guest: the guest's own non-maskable interrupts delivered into its
//! guest rather than ending its run, or nested paging of the guest's where the
//! guest was not told of it.""",
"""//! A block that breaks one gets `VMEXIT_INVALID`, which no guest's guest is
//! entered for — and so does one that asks for nested paging of the guest's
//! where the guest was not told of it, which nothing composes tables for."""),
("""            Intercepted::of(accepted.control.intercept_1),
        );""",
"""            Intercepted::of(accepted.control.intercept_1),
        );
        // The guest's intercepts were composed afresh, without the return
        // this hypervisor may still be waiting for from the guest's guest.
        self.watch_iret(vcpu, slot);"""),
])

edit('crates/nested/src/validate.rs', [
("""    /// The block does not intercept non-maskable interrupts, so one of the
    /// guest's own arriving while its guest runs would have to be delivered
    /// into that guest, which is not carried out.
    NmisUnintercepted,
""", ""),
("""            Self::NmisUnintercepted => {
                f.write_str("the control block does not intercept non-maskable interrupts")
            }
""", ""),
("""    if !control.intercept_1.contains(Intercepts1::NMI) {
        return Err(Refusal::NmisUnintercepted);
    }
""", ""),
("""        let mut unintercepted = vmcb;
        unintercepted.control.intercept_1.remove(Intercepts1::NMI);
        assert_eq!(
            supported(&unintercepted.control, told),
            Err(Refusal::NmisUnintercepted)
        );
        unintercepted.control.intercept_1 = vmcb.control.intercept_1 - Intercepts1::INTR;
        assert_eq!(
            supported(&unintercepted.control, told),
            Ok(()),
            "interrupts are delivered into the guest's guest"
        );""",
"""        let mut unintercepted = vmcb;
        unintercepted.control.intercept_1 -= Intercepts1::INTR | Intercepts1::NMI;
        assert_eq!(
            supported(&unintercepted.control, told),
            Ok(()),
            "interrupts and non-maskable interrupts are delivered into the guest's guest"
        );"""),
])

edit('crates/nested/src/handle.rs', [
("""            Routed::Decide(code) if reflects(code) => return Ok(Owed::Guest),""",
"""            Routed::Decide(code) if reflects(code) => return Ok(Owed::Guest),
            // The return this hypervisor intercepted, which it has let
            // through once and goes on to execute.
            Routed::Decide(ExitCode::IRET) if held.nmi_blocked() => Answer::Nothing,"""),
])

edit('crates/exits/src/inner.rs', [
("""    guest.partition.after_exit();
    let code = vcpu.control().exit_code;""",
"""    guest.partition.after_exit();
    nested.exiting(vcpu, slot);
    let code = vcpu.control().exit_code;"""),
])
