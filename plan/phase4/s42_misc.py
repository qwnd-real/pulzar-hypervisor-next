import subprocess, sys

def edit(path, pairs):
    s = open(path, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            sys.exit(f'{path}: {s.count(old)} matches for {old[:120]!r}')
        s = s.replace(old, new)
    open(path, 'w', encoding='utf-8', newline='').write(s)
    print(path, len(pairs))

edit('crates/nested/src/slot.rs', [
("""    events::{Gate, Interrupted, Request},""",
"""    events::{Gate, Intercepted, Interrupted, Request},"""),
("""    /// When an interrupt of the guest's own counts while its guest runs.
    gate: Gate,
    /// Where""",
"""    /// When an interrupt of the guest's own counts while its guest runs.
    gate: Gate,
    /// Which of the guest's own events end its guest's run rather than going
    /// into its guest.
    intercepted: Intercepted,
    /// Where"""),
("""            gate: Gate::Closed,
            msrpm12""",
"""            gate: Gate::Closed,
            intercepted: Intercepted::empty(),
            msrpm12"""),
("""    /// Starts a run of the guest's guest whose block injects `injected`, the
    /// guest's own interrupts counting while it runs as `gate` says.
    ///
    /// The block the guest wrote has the extension's enable bit set, because
    /// the processor refuses one without it — so that is what its guest sees
    /// at first.
    pub fn begin(&mut self, injected: Event, gate: Gate) {""",
"""    /// Starts a run of the guest's guest whose block injects `injected`, the
    /// guest's own interrupts counting while it runs as `gate` says, and those
    /// of the guest's own events `intercepted` names ending its run.
    ///
    /// The block the guest wrote has the extension's enable bit set, because
    /// the processor refuses one without it — so that is what its guest sees
    /// at first.
    pub fn begin(&mut self, injected: Event, gate: Gate, intercepted: Intercepted) {"""),
("""        self.gate = gate;
    }""",
"""        self.gate = gate;
        self.intercepted = intercepted;
    }"""),
("""    /// When an interrupt of the guest's own counts while its guest runs.
    #[must_use]
    pub const fn gate(&self) -> Gate {
        self.gate
    }""",
"""    /// When an interrupt of the guest's own counts while its guest runs.
    #[must_use]
    pub const fn gate(&self) -> Gate {
        self.gate
    }

    /// Which of the guest's own events end its guest's run rather than going
    /// into its guest.
    #[must_use]
    pub const fn intercepted(&self) -> Intercepted {
        self.intercepted
    }"""),
])

edit('crates/nested/src/vmrun.rs', [
("""//! guest's guest: the guest's own interrupts and non-maskable interrupts
//! delivered into its guest rather than ending its run, or nested paging of
//! the guest's where the guest was not told of it.""",
"""//! guest's guest: the guest's own non-maskable interrupts delivered into its
//! guest rather than ending its run, or nested paging of the guest's where the
//! guest was not told of it."""),
("""    events::Gate,""", """    events::{Gate, Intercepted},"""),
("""        held.begin(accepted.control.event_injection, gate);""",
"""        held.begin(
            accepted.control.event_injection,
            gate,
            Intercepted::of(accepted.control.intercept_1),
        );"""),
])

edit('crates/nested/src/validate.rs', [
("""    /// The block does not intercept physical interrupts, so an interrupt of
    /// the guest's own arriving while its guest runs would have to be
    /// delivered into that guest, which is not carried out.
    InterruptsUnintercepted,
    /// The block does not intercept non-maskable interrupts, with the same
    /// consequence for a non-maskable interrupt of the guest's own.
    NmisUnintercepted,""",
"""    /// The block does not intercept non-maskable interrupts, so one of the
    /// guest's own arriving while its guest runs would have to be delivered
    /// into that guest, which is not carried out.
    NmisUnintercepted,"""),
("""            Self::InterruptsUnintercepted => {
                f.write_str("the control block does not intercept interrupts")
            }
""", ""),
("""    if !control.intercept_1.contains(Intercepts1::INTR) {
        return Err(Refusal::InterruptsUnintercepted);
    }
""", ""),
("""        for (missing, refusal) in [
            (Intercepts1::INTR, Refusal::InterruptsUnintercepted),
            (Intercepts1::NMI, Refusal::NmisUnintercepted),
        ] {
            let mut unintercepted = vmcb;
            unintercepted.control.intercept_1.remove(missing);
            assert_eq!(supported(&unintercepted.control, told), Err(refusal));
        }""",
"""        let mut unintercepted = vmcb;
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
        );"""),
])

edit('crates/nested/src/handle.rs', [
("""        matches!(self.decide(vcpu, pending, slot, true), Decision::Exit(_))""",
"""        matches!(
            self.decide(vcpu, pending, slot, true),
            Decision::Exit(_) | Decision::Inject(_)
        )"""),
])

edit('crates/nested/src/census.rs', [
("""    /// Points at which the guest relied on its edits to its nested tables.
    pub flush_points: u64,
}""",
"""    /// Points at which the guest relied on its edits to its nested tables.
    pub flush_points: u64,
    /// Entries of the guest's guest with an interrupt of the guest's owed and
    /// nothing armed to deliver it. Zero.
    pub unarmed: u64,
}"""),
("""        flush_points: 0,
    };""",
"""        flush_points: 0,
        unarmed: 0,
    };"""),
("""    /// Counts a `VMRUN` of the guest's, entered where `entered` says so and""",
"""    /// Counts an entry of the guest's guest with an interrupt of the guest's
    /// owed and nothing armed to deliver it, answering whether it is the first
    /// this processor has counted.
    pub const fn unarmed(&mut self) -> bool {
        self.window.unarmed = self.window.unarmed.saturating_add(1);
        self.lifetime.unarmed = self.lifetime.unarmed.saturating_add(1);
        self.lifetime.unarmed == 1
    }

    /// Counts a `VMRUN` of the guest's, entered where `entered` says so and"""),
("""        if window.others != 0 {
            info!("nested:   {} of other codes", window.others);
        }""",
"""        if window.others != 0 {
            info!("nested:   {} of other codes", window.others);
        }
        if window.unarmed != 0 {
            info!(
                "nested:   {} entries with an interrupt owed and nothing armed",
                window.unarmed
            );
        }"""),
("""        census.vmrun(true);
        census.flush_point();""",
"""        census.vmrun(true);
        census.flush_point();
        assert!(census.unarmed(), "the first is reported");
        assert!(!census.unarmed());"""),
("""        assert_eq!((lifetime.entered, lifetime.flush_points), (1, 1));""",
"""        assert_eq!((lifetime.entered, lifetime.flush_points), (1, 1));
        assert_eq!((lifetime.unarmed, census.window.unarmed), (2, 0));"""),
])
