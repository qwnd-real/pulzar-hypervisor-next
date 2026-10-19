//! The hypercall a kernel makes to switch address spaces, where it is told to
//! make one rather than write `CR3`.
//!
//! A kernel that runs under a hypervisor can be asked not to write `CR3` itself
//! but to ask the hypervisor to, which is the hypervisor's way of seeing every
//! address space the kernel loads. The call is Hyper-V's: the call code and its
//! flags in `RCX`, and the address space — a `CR3` value — in `RDX` where the
//! call is fast, or in the eight bytes at the guest-physical address `RDX`
//! names where it is not.

/// The call that switches address spaces.
const SWITCH_VIRTUAL_ADDRESS_SPACE: u64 = 0x0001;

/// The bits of the call word that say which call it is.
const CALL_CODE: u64 = 0xFFFF;

/// The bit that says the input is in registers rather than memory.
const FAST: u64 = 1 << 16;

/// Where a switch names the address space to load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Switch {
    /// In the register: the `CR3` value itself.
    Fast(u64),
    /// In memory, at this guest-physical address.
    Memory(u64),
}

/// What the call word and the first input register of an intercepted `VMMCALL`
/// say, if it is a switch of address spaces.
///
/// Every other bit of the call word is a repetition count, a header size or
/// reserved, and none of them is anything a switch has: a word that sets one is
/// a call the hypervisor above will refuse, and so one that loads nothing.
pub(crate) const fn switch(call: u64, first: u64) -> Option<Switch> {
    if call & !(CALL_CODE | FAST) != 0 || call & CALL_CODE != SWITCH_VIRTUAL_ADDRESS_SPACE {
        return None;
    }
    Some(if call & FAST != 0 {
        Switch::Fast(first)
    } else {
        Switch::Memory(first)
    })
}

#[cfg(test)]
mod tests {
    //! Only the one call, with only the flag it may have.

    use super::{SWITCH_VIRTUAL_ADDRESS_SPACE, Switch, switch};

    #[test]
    fn a_switch_names_its_address_space_where_the_flag_says() {
        assert_eq!(
            switch(SWITCH_VIRTUAL_ADDRESS_SPACE, 0x1000),
            Some(Switch::Memory(0x1000))
        );
        assert_eq!(
            switch(SWITCH_VIRTUAL_ADDRESS_SPACE | (1 << 16), 0x2000),
            Some(Switch::Fast(0x2000))
        );
    }

    #[test]
    fn any_other_call_is_not_one() {
        for call in [
            0,
            0x0002,
            0x0011,
            // The same code with a bit that is not the flag.
            SWITCH_VIRTUAL_ADDRESS_SPACE | (1 << 17),
            SWITCH_VIRTUAL_ADDRESS_SPACE | (1 << 32),
            SWITCH_VIRTUAL_ADDRESS_SPACE | (1 << 63),
            u64::MAX,
        ] {
            assert_eq!(switch(call, 0x3000), None, "{call:#x}");
        }
    }
}
