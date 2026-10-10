<<<OLD
    nested::{Chain, ComposedLeaf, Composer, Fill, Installed, RootKey, RootRef, Shadowed, Written},
===
    nested::{
        Chain, ComposedLeaf, Composer, Fill, Held, Installed, RootKey, RootRef, Shadowed, Written,
    },
>>>
<<<OLD
    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.npt.epoch()
    }
===
    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.npt.epoch()
    }

    /// How many times what an address of this guest's means has been made
    /// stricter.
    ///
    /// Narrower than [`Partition::epoch`], which also moves for barriers that
    /// change no meaning — those that make watching a page's writes take
    /// effect everywhere, and those that free what the tables gave up. What
    /// was found out about an address while this read some value still holds
    /// for as long as it reads that value, against every change that could
    /// have made it false.
    #[must_use]
    pub fn tightened(&self) -> u64 {
        self.npt.tightened()
    }
>>>
<<<OLD
    pub fn forsake(&self, page: PhysAddr) {
        self.composer.forsake(self.npt, page);
    }
===
    pub fn forsake(&self, page: PhysAddr) {
        self.composer.forsake(self.npt, page);
    }

    /// Holds the guest's page `page` for its contents, watching its writes
    /// until it is let go of — and answers how far watching it has come, or
    /// `None` where it cannot be watched, in which case nothing is held.
    #[must_use]
    pub fn hold(&self, page: PhysAddr) -> Option<Held> {
        self.composer.hold(self.npt, page)
    }

    /// Lets go of one hold of the guest's page `page`.
    pub fn unhold(&self, page: PhysAddr) {
        self.composer.unhold(self.npt, page);
    }

    /// How many writes have been reported to pages held for their contents,
    /// and how many times watching one of them was given up: what was built
    /// out of held pages while this read some value is current for as long
    /// as it does, once watching them is in force everywhere.
    #[must_use]
    pub fn rewritten(&self) -> u64 {
        self.composer.rewritten()
    }
>>>
