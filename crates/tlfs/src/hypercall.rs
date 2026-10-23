//! The interface's calling convention.
//!
//! A call is `VMMCALL` from the hypercall page with the input value in `RCX`
//! — in `EDX:EAX` from 32-bit code — naming the call and how its input is
//! passed: in memory, at the guest physical address in `RDX`, or "fast", in
//! `RDX` and `R8` themselves and, where the guest is offered it, in the
//! vector registers after them. The result value comes back in `RAX`: a
//! status, and for a call that repeats over a list, how many of its elements
//! were done.
//!
//! Calls are only made from the most privileged level of protected mode; from
//! anywhere else the instruction is the invalid opcode it would be with
//! nothing to call.

use bitfield_struct::bitfield;

/// The input value of a call.
#[bitfield(u64)]
#[derive(PartialEq, Eq)]
pub struct Input {
    /// Which call.
    pub code: u16,
    /// Whether the input is in registers rather than in memory.
    pub fast: bool,
    /// How many quadwords of variable-sized header follow the fixed one.
    #[bits(10)]
    pub variable_header: u16,
    #[bits(4)]
    __: u8,
    /// Whether the call is for the hypervisor underneath the caller's.
    pub nested: bool,
    /// How many elements a call that repeats over a list is given.
    #[bits(12)]
    pub rep_count: u16,
    #[bits(4)]
    __: u8,
    /// The first element not done yet.
    #[bits(12)]
    pub rep_start: u16,
    #[bits(4)]
    __: u8,
}

impl Input {
    /// Whether a bit the convention reserves is set.
    #[must_use]
    pub const fn reserved(self) -> bool {
        self.into_bits() & RESERVED != 0
    }
}

/// The bits of the input value the convention reserves, which must be zero.
const RESERVED: u64 = (0xF << 27) | (0xF << 44) | (0xF << 60);

/// A call's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Code(u16);

impl Code {
    /// Flushes the caller's linear translations on a set of processors.
    pub const FLUSH_VIRTUAL_ADDRESS_SPACE: Self = Self(0x0002);
    /// The same, for a list of linear addresses.
    pub const FLUSH_VIRTUAL_ADDRESS_LIST: Self = Self(0x0003);
    /// [`Code::FLUSH_VIRTUAL_ADDRESS_SPACE`], with the processors named by a
    /// sparse set.
    pub const FLUSH_VIRTUAL_ADDRESS_SPACE_EX: Self = Self(0x0013);
    /// [`Code::FLUSH_VIRTUAL_ADDRESS_LIST`], with the processors named by a
    /// sparse set.
    pub const FLUSH_VIRTUAL_ADDRESS_LIST_EX: Self = Self(0x0014);
    /// Flushes the nested translations of one of the caller's sets of nested
    /// tables, on every processor.
    pub const FLUSH_GUEST_PHYSICAL_ADDRESS_SPACE: Self = Self(0x00AF);
    /// The same, for a list of ranges of the guest's guest's addresses.
    pub const FLUSH_GUEST_PHYSICAL_ADDRESS_LIST: Self = Self(0x00B0);

    /// The code an input value names.
    #[must_use]
    pub const fn of(input: Input) -> Self {
        Self(input.code())
    }

    /// The code as the input value carries it.
    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Whether this is one of the four calls a guest flushes its own linear
    /// translations with.
    #[must_use]
    pub const fn flushes_virtual(self) -> bool {
        matches!(
            self,
            Self::FLUSH_VIRTUAL_ADDRESS_SPACE
                | Self::FLUSH_VIRTUAL_ADDRESS_LIST
                | Self::FLUSH_VIRTUAL_ADDRESS_SPACE_EX
                | Self::FLUSH_VIRTUAL_ADDRESS_LIST_EX
        )
    }

    /// Whether the call repeats over a list.
    #[must_use]
    pub const fn repeats(self) -> bool {
        matches!(
            self,
            Self::FLUSH_VIRTUAL_ADDRESS_LIST
                | Self::FLUSH_VIRTUAL_ADDRESS_LIST_EX
                | Self::FLUSH_GUEST_PHYSICAL_ADDRESS_LIST
        )
    }

    /// Whether the call names its processors by a sparse set, whose banks are
    /// its variable-sized header.
    #[must_use]
    pub const fn sparse(self) -> bool {
        matches!(
            self,
            Self::FLUSH_VIRTUAL_ADDRESS_SPACE_EX | Self::FLUSH_VIRTUAL_ADDRESS_LIST_EX
        )
    }
}

/// A call's status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Status {
    /// Done.
    Success = 0x0,
    /// No such call.
    InvalidHypercallCode = 0x2,
    /// The input value or its header is malformed.
    InvalidHypercallInput = 0x3,
    /// The input is not where it may be: unaligned, or across a page.
    InvalidAlignment = 0x4,
    /// A parameter has a value the call does not take.
    InvalidParameter = 0x5,
}

/// The result value of a call that ended with `status` having done `reps`
/// elements of its list.
#[must_use]
pub const fn result(status: Status, reps: u16) -> u64 {
    status as u64 | ((reps as u64) << REPS_SHIFT)
}

/// Where in the result value the count of elements done is.
const REPS_SHIFT: u32 = 32;

/// Judges the input value of a call with `code` against the convention:
/// no reserved bit set, a variable-sized header only where the call has one,
/// and a list only where it repeats over one — with its start inside it.
///
/// # Errors
///
/// [`Status::InvalidHypercallInput`] for any of those broken.
pub const fn judge(code: Code, input: Input) -> Result<(), Status> {
    if input.reserved() || (input.variable_header() != 0 && !code.sparse()) {
        return Err(Status::InvalidHypercallInput);
    }
    let listed = input.rep_count() != 0 || input.rep_start() != 0;
    if code.repeats() {
        if input.rep_count() == 0 || input.rep_start() >= input.rep_count() {
            return Err(Status::InvalidHypercallInput);
        }
    } else if listed {
        return Err(Status::InvalidHypercallInput);
    }
    Ok(())
}

/// Where a call's input in memory has to be: aligned to eight bytes, and the
/// `bytes` of it on one page.
///
/// # Errors
///
/// [`Status::InvalidAlignment`] where it is not.
pub const fn placed(address: u64, bytes: u64) -> Result<(), Status> {
    let offset = address & PAGE_MASK;
    if !address.is_multiple_of(ALIGNMENT) || offset + bytes > PAGE_BYTES {
        return Err(Status::InvalidAlignment);
    }
    Ok(())
}

/// The alignment a call's input in memory must have.
const ALIGNMENT: u64 = 8;

/// Bytes in a page.
const PAGE_BYTES: u64 = 4096;

/// The bits of an address below its page.
const PAGE_MASK: u64 = PAGE_BYTES - 1;

#[cfg(test)]
mod tests {
    //! The input value's fields and rules, and the result value.

    use super::{Code, Input, Status, judge, placed, result};

    #[test]
    fn the_input_value_decodes_field_by_field() {
        let input = Input::from_bits(0x0FFF_0003_8001_00AF | (0x5 << 17));
        assert_eq!(input.code(), 0xAF);
        assert!(input.fast());
        assert_eq!(input.variable_header(), 5);
        assert!(input.nested());
        assert_eq!(input.rep_count(), 3);
        assert_eq!(input.rep_start(), 0xFFF);
        assert!(!input.reserved());
        for bit in (27..31).chain(44..48).chain(60..64) {
            assert!(Input::from_bits(1 << bit).reserved(), "bit {bit}");
        }
    }

    #[test]
    fn simple_calls_take_no_list_and_lists_need_one() {
        let space = Code::FLUSH_GUEST_PHYSICAL_ADDRESS_SPACE;
        let list = Code::FLUSH_GUEST_PHYSICAL_ADDRESS_LIST;
        assert_eq!(judge(space, Input::new()), Ok(()));
        assert_eq!(
            judge(space, Input::new().with_rep_count(1)),
            Err(Status::InvalidHypercallInput)
        );
        assert_eq!(
            judge(list, Input::new()),
            Err(Status::InvalidHypercallInput)
        );
        assert_eq!(judge(list, Input::new().with_rep_count(2)), Ok(()));
        assert_eq!(
            judge(list, Input::new().with_rep_count(2).with_rep_start(2)),
            Err(Status::InvalidHypercallInput)
        );
    }

    #[test]
    fn only_sparse_calls_have_a_variable_header() {
        let header = Input::new().with_variable_header(2);
        assert_eq!(judge(Code::FLUSH_VIRTUAL_ADDRESS_SPACE_EX, header), Ok(()));
        assert_eq!(
            judge(Code::FLUSH_VIRTUAL_ADDRESS_SPACE, header),
            Err(Status::InvalidHypercallInput)
        );
    }

    #[test]
    fn the_four_virtual_flushes_and_nothing_else() {
        for code in [0x2, 0x3, 0x13, 0x14] {
            assert!(Code::of(Input::new().with_code(code)).flushes_virtual());
        }
        for code in [0x0, 0x8, 0xB, 0x15, 0xAF, 0xB0] {
            assert!(!Code::of(Input::new().with_code(code)).flushes_virtual());
        }
    }

    #[test]
    fn input_in_memory_is_aligned_and_on_one_page() {
        assert_eq!(placed(0x1000, 24), Ok(()));
        assert_eq!(placed(0x1FE8, 24), Ok(()));
        assert_eq!(placed(0x1FF0, 24), Err(Status::InvalidAlignment));
        assert_eq!(placed(0x1004, 8), Err(Status::InvalidAlignment));
    }

    #[test]
    fn the_result_carries_the_status_and_the_elements_done() {
        assert_eq!(result(Status::Success, 0), 0);
        assert_eq!(result(Status::InvalidAlignment, 0), 4);
        assert_eq!(result(Status::Success, 0xFFF), 0xFFF_0000_0000);
    }
}
