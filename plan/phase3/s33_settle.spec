    /// Moves every page not yet watched everywhere to the tier a barrier is
    /// being passed for, and answers how many there were.
    pub(crate) fn settle(&mut self) -> u32 {
        let mut moved = 0;
        for slot in self.slots.iter_mut() {
            if slot.key != 0 && slot.tier == Tier::Pending as u32 {
                slot.tier = Tier::Settling as u32;
                moved += 1;
            }
        }
        moved
    }
@@@@
    /// Moves every page not yet watched everywhere to the tier a barrier is
    /// being passed for, and answers how many are in it — those a barrier
    /// that could not be finished left there among them.
    pub(crate) fn settle(&mut self) -> u32 {
        let mut settling = 0;
        for slot in self.slots.iter_mut() {
            if slot.key != 0 && slot.tier != Tier::Tracked as u32 {
                slot.tier = Tier::Settling as u32;
                settling += 1;
            }
        }
        settling
    }
