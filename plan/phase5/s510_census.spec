<<<OLD
    /// Entries of the guest's guest with an interrupt of the guest's owed and
    /// nothing armed to deliver it. Zero.
    pub unarmed: u64,
}
===
    /// Entries of the guest's guest with an interrupt of the guest's owed and
    /// nothing armed to deliver it. Zero.
    pub unarmed: u64,
    /// Nested page faults of a guest's guest past what composed tables hold,
    /// at an address the guest's five-level tables may translate.
    pub beyond_reach: u64,
}
>>>
<<<OLD
        flush_points: 0,
        unarmed: 0,
    };
===
        flush_points: 0,
        unarmed: 0,
        beyond_reach: 0,
    };
>>>
<<<OLD
    /// Counts a `VMRUN` of the guest's, entered where `entered` says so and
===
    /// Counts a nested page fault of a guest's guest past what composed tables
    /// hold, at an address the guest's five-level tables may translate,
    /// answering whether it is the first this processor has counted.
    pub const fn beyond_reach(&mut self) -> bool {
        self.window.beyond_reach = self.window.beyond_reach.saturating_add(1);
        self.lifetime.beyond_reach = self.lifetime.beyond_reach.saturating_add(1);
        self.lifetime.beyond_reach == 1
    }

    /// Counts a `VMRUN` of the guest's, entered where `entered` says so and
>>>
<<<OLD
                window.unarmed
            );
        }
===
                window.unarmed
            );
        }
        if window.beyond_reach != 0 {
            info!(
                "nested:   {} nested page faults past what composed tables hold",
                window.beyond_reach
            );
        }
>>>
