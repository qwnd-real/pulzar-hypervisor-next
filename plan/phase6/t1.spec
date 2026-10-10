<<<OLD
            for slot in self.slots.iter_mut() {
                if slot.key != 0 && slot.tier != Tier::Tracked as u16 {
                    slot.tier = Tier::Settling as u16;
                    settling += 1;
                }
            }
===
            for slot in self.slots.iter_mut() {
                if slot.key != 0
                    && (slot.tier == Tier::Pending as u16 || slot.tier == Tier::Settling as u16)
                {
                    slot.tier = Tier::Settling as u16;
                    settling += 1;
                }
            }
>>>
<<<OLD
        Some(match self.slots[slot].tier {
            0 => Tier::Pending,
            1 => Tier::Settling,
            _ => Tier::Tracked,
        })
    }
===
        Some(match self.slots[slot].tier {
            0 => Tier::Pending,
            1 => Tier::Settling,
            3 => Tier::Unwatched,
            _ => Tier::Tracked,
        })
    }

    /// The slot holding `page`, put in the table where it is not, with its
    /// writes watched — from now, where they were not.
    fn enter(&mut self, npt: &Npt, page: PhysAddr) -> Result<usize, Refused> {
        if let Some(slot) = self.find(page) {
            let tier = self.slots[slot].tier;
            if tier == Tier::Unwatched as u16 || !npt.watching(page) {
                npt.track(page).map_err(Refused::Untracked)?;
                // Watched again from now, which no barrier already passed or
                // being passed is for.
                if tier == Tier::Tracked as u16 || tier == Tier::Unwatched as u16 {
                    self.pending += 1;
                }
                self.slots[slot].tier = Tier::Pending as u16;
                self.note(page);
            }
            return Ok(slot);
        }
        let slot = self.vacancy(page).ok_or(Refused::Full)?;
        npt.track(page).map_err(Refused::Untracked)?;
        self.slots[slot] = Slot {
            key: key(page),
            head: END,
            tier: Tier::Pending as u16,
            holders: 0,
        };
        self.used += 1;
        self.pending += 1;
        self.note(page);
        Ok(slot)
    }

    /// Takes the page in `slot`, which is `page`, out of the table where no
    /// table shadows it and nothing holds it any more, and stops watching its
    /// writes.
    fn leave(&mut self, npt: &Npt, slot: usize, page: PhysAddr) {
        let left = self.slots[slot];
        if left.head != END || left.holders != 0 {
            return;
        }
        if left.tier == Tier::Pending as u16 || left.tier == Tier::Settling as u16 {
            self.pending -= 1;
        }
        self.vacate(slot);
        if left.tier != Tier::Unwatched as u16 {
            give_back(npt, page);
        }
    }
>>>
<<<OLD
        self.slots[gap] = Slot {
            key: 0,
            head: END,
            tier: 0,
        };
        self.used -= 1;
    }
}
===
        self.slots[gap] = Slot {
            key: 0,
            head: END,
            tier: 0,
            holders: 0,
        };
        self.used -= 1;
    }
}

/// Gives the writes of `page` back, which grants permission and so owes
/// nothing.
///
/// A failure leaves the page watched by nothing, whose writes fault and are
/// let through by whoever answers them.
fn give_back(npt: &Npt, page: PhysAddr) {
    if let Err(cause) = npt.untrack(page).and_then(|change| npt.barrier(change)) {
        error!("npt: the writes of guest physical {page:#x} could not be given back: {cause}");
    }
}
>>>
