<<<OLD
    /// What this processor found to be ordinary memory of the guest's while
    /// walking the nested tables the guest keeps for its guests.
    remembered: Remembered,
}
===
    /// What this processor found to be ordinary memory of the guest's while
    /// walking the nested tables the guest keeps for its guests.
    remembered: Remembered,
    /// Whether this processor has said that a guest's guest reached past
    /// what composed tables hold.
    beyond_reach: bool,
}
>>>
<<<OLD
            remembered: Remembered::new(),
        })
===
            remembered: Remembered::new(),
            beyond_reach: false,
        })
>>>
