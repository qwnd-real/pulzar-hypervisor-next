exec(open('.tmp/phase6/lib_edit.py').read())

edit('crates/nested/src/lib.rs', [(
"""    /// What this processor found to be ordinary memory of the guest's while
    /// walking the nested tables the guest keeps for its guests.
    remembered: Remembered,
}""",
"""    /// What this processor found to be ordinary memory of the guest's while
    /// walking the nested tables the guest keeps for its guests.
    remembered: Remembered,
    /// What [`vlapic::news`] read when the guest's controller last had no
    /// interrupt the guest would take, while the guest's guest ran: the same
    /// answer for as long as it reads the same. Forgotten whenever the guest
    /// runs, which changes what its controller holds back without a word.
    ///
    /// A cell, because the question is asked by the decisions about the
    /// guest's guest's entries, which only read everything else.
    quiet: Cell<Option<u32>>,
}"""), (
"""            census: NestedCensus::new(),
            remembered: Remembered::new(),
        })""",
"""            census: NestedCensus::new(),
            remembered: Remembered::new(),
            quiet: Cell::new(None),
        })"""), (
"""        self.init_held = false;
        self.host.stepped = false;""",
"""        self.init_held = false;
        self.host.stepped = false;
        self.quiet.set(None);"""), (
"""#![no_std]
""",
"""#![no_std]
"""), (
"""use emulate::EmulateError;""",
"""use core::cell::Cell;

use emulate::EmulateError;""")])

edit('crates/nested/src/events.rs', [(
"""        let gate = held.gate();
        if gate == Gate::Closed || !interrupt_owed(vcpu) {""",
"""        let gate = held.gate();
        if gate == Gate::Closed || !self.interrupt_owed(vcpu) {"""), (
"""    /// Intercepts the return of the guest's guest in `slot` from a
    /// non-maskable interrupt's handler, where this hypervisor is waiting for
    /// one to end the blocking it started and has not seen it yet.
    pub(crate) fn watch_iret(""",
"""    /// Whether the guest's controller has a maskable interrupt the guest would
    /// take now, asked of the controller only where something may have given
    /// it one since it last answered no.
    ///
    /// An entry of the guest's guest after an exit this hypervisor answered is
    /// the most frequent entry there is, and almost always finds nothing owed;
    /// one load answers it then, where the look it replaces scans two banks of
    /// the controller and, under the acceleration, the backing page.
    fn interrupt_owed(&self, vcpu: &Vcpu) -> bool {
        // Before the look, so that whatever arrives during it moves this past
        // what the look answered.
        let news = vlapic::news().ok();
        if news.is_some() && news == self.quiet.get() {
            return false;
        }
        let owed = interrupt_owed(vcpu);
        if !owed {
            self.quiet.set(news);
        }
        owed
    }

    /// Intercepts the return of the guest's guest in `slot` from a
    /// non-maskable interrupt's handler, where this hypervisor is waiting for
    /// one to end the blocking it started and has not seen it yet.
    pub(crate) fn watch_iret(""")])

edit('crates/nested/src/vmrun.rs', [(
"""        self.level = Level::Inner(slot);
        Ok(())
    }""",
"""        // The guest ran up to its `VMRUN`, which may have changed what its
        // controller holds back without anything counting it.
        self.quiet.set(None);
        self.level = Level::Inner(slot);
        Ok(())
    }""")])
