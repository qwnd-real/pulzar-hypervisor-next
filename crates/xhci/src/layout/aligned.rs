//! Field types that own an alignment, a width or a bit position.
//!
//! A pointer in an xHCI register or data structure keeps only the high-order
//! bits of an address whose alignment makes the low-order ones zero: bits 63:4
//! of a TRB pointer, 63:6 of a ring segment's base (xHCI §6.1, §6.4, §6.5). The
//! type of such a field makes the shift between the field and the [`Iova`] it
//! holds, here and nowhere else, so no structure declares one. The flags of an
//! Input Control Context are a set indexed by bit position, and their type is
//! the one place that turns an index into a bit.
//!
//! A numeric field narrower than every integer type, such as the 17-bit TRB
//! Transfer Length, gets a type whose constructor refuses a value that does
//! not fit. The generated setter of a field panics on such a value; a field of
//! one of these types never receives one, so its setter cannot.
//!
//! # Invariants
//!
//! - An [`Aligned`] holds an address whose low `LOW` bits are zero.
//! - A [`ContextFlags`] holds no flag below `FIRST`.
//! - A width-exact field type holds a value that fits its width.

use crate::Iova;

/// An [`Iova`] aligned to `2^LOW` bytes, held as a pointer field holds it:
/// bits 63:`LOW` of the address.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct Aligned<const LOW: u32>(Iova);

/// A pointer to a 16-byte aligned structure, in a field of bits 63:4: a TRB,
/// a transfer ring, an input context, an event ring's dequeue pointer.
pub type Ptr16 = Aligned<4>;

/// A pointer to a 64-byte aligned structure, in a field of bits 63:6: the
/// command ring, a device context or its base address array, an event ring
/// segment or the table of them.
pub type Ptr64 = Aligned<6>;

/// A pointer to a page, in a field of bits 63:12: a scratchpad buffer
/// (xHCI §6.6). A controller whose pages are larger than 4 KiB also requires
/// the bits above bit 11 that its page size makes zero to be zero (§6.6.1).
pub type PtrPage = Aligned<12>;

impl<const LOW: u32> Aligned<LOW> {
    /// The null pointer, which every pointer field holds when its structure is
    /// first zeroed.
    pub const NULL: Self = Self(Iova::new(0));

    /// `iova` as this kind of pointer, if it has the alignment.
    #[must_use]
    pub const fn new(iova: Iova) -> Option<Self> {
        if iova.as_u64().trailing_zeros() >= LOW {
            Some(Self(iova))
        } else {
            None
        }
    }

    /// The pointer to the aligned structure the byte at `iova` lies in:
    /// `iova` rounded down to the alignment, so for an aligned `iova` the
    /// pointer to it.
    #[must_use]
    pub const fn containing(iova: Iova) -> Self {
        Self::from_bits(iova.as_u64() >> LOW)
    }

    /// The address pointed to.
    #[must_use]
    pub const fn iova(self) -> Iova {
        self.0
    }

    /// The pointer a field's bits hold. Bits above the field's width, which a
    /// field never holds, are dropped.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Self {
        Self(Iova::new(bits << LOW))
    }

    /// The bits the field holds for this pointer.
    #[must_use]
    pub const fn into_bits(self) -> u64 {
        self.0.as_u64() >> LOW
    }
}

/// A set of contexts by index, as an Input Control Context's flags hold it:
/// the flag of the context at index `n` is bit `n` of its Dword (xHCI
/// Figure 6-6). Indices below `FIRST` have no flag, and the field holds bits
/// 31:`FIRST`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct ContextFlags<const FIRST: u32>(u32);

/// The Drop Context flags D2 to D31: contexts 0 and 1, the slot and the
/// default control endpoint, cannot be dropped (xHCI Table 6-15).
pub type DropContextFlags = ContextFlags<2>;

/// The Add Context flags A0 to A31 (xHCI Table 6-16).
pub type AddContextFlags = ContextFlags<0>;

impl<const FIRST: u32> ContextFlags<FIRST> {
    /// No context.
    pub const NONE: Self = Self(0);

    /// Whether the context at `index` is in the set.
    #[must_use]
    pub const fn contains(self, index: EndpointId) -> bool {
        let index = index.get() as u32;
        index >= FIRST && (self.0 >> index) & 1 == 1
    }

    /// The set with the context at `index` added, if it has a flag.
    #[must_use]
    pub const fn with(self, index: EndpointId) -> Option<Self> {
        let index = index.get() as u32;
        if index >= FIRST {
            Some(Self(self.0 | (1 << index)))
        } else {
            None
        }
    }

    /// The set a field's bits hold. Bits above the field's width, which a
    /// field never holds, are dropped.
    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits << FIRST)
    }

    /// The bits the field holds for this set.
    #[must_use]
    pub const fn into_bits(self) -> u32 {
        self.0 >> FIRST
    }
}

/// Declares a width-exact field type: a `$repr` that holds at most `$bits`
/// bits.
macro_rules! width_exact {
    ($(#[$attribute:meta])* $name:ident($repr:ty, $bits:literal)) => {
        $(#[$attribute])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(transparent)]
        pub struct $name($repr);

        impl $name {
            /// How many bits wide the field is.
            pub const BITS: u32 = $bits;

            /// The largest value the field holds.
            pub const MAX: Self = Self(<$repr>::MAX >> (<$repr>::BITS - Self::BITS));

            /// `value`, if the field can hold it.
            #[must_use]
            pub const fn new(value: $repr) -> Option<Self> {
                if value <= Self::MAX.0 {
                    Some(Self(value))
                } else {
                    None
                }
            }

            /// The value held.
            #[must_use]
            pub const fn get(self) -> $repr {
                self.0
            }

            /// The value a field's bits hold. Bits above the field's width,
            /// which a field never holds, are dropped.
            #[must_use]
            pub const fn from_bits(bits: $repr) -> Self {
                Self(bits & Self::MAX.0)
            }

            /// The bits the field holds for this value.
            #[must_use]
            pub const fn into_bits(self) -> $repr {
                self.0
            }
        }
    };
}

pub(super) use width_exact;

width_exact! {
    /// TRB Transfer Length of a transfer TRB: bytes to send, or the size of
    /// the buffer to receive into (xHCI Table 6-21). Valid values are 0 to
    /// 64 KiB, which takes 17 bits.
    TransferLength(u32, 17)
}

width_exact! {
    /// TD Size of a transfer TRB: an indicator of the packets that remain in
    /// the TD after this TRB (xHCI Table 6-21, §4.11.2.4).
    TdSize(u8, 5)
}

width_exact! {
    /// Interrupter Target: the index of the interrupter whose event ring
    /// receives the events a TRB or a slot generates (xHCI Tables 6-6, 6-21).
    /// Valid values are below `MaxIntrs`, which is at most 1024.
    InterrupterTarget(u16, 10)
}

width_exact! {
    /// Endpoint ID: the Device Context Index of an endpoint, as events and
    /// commands name it (xHCI §4.5.1, Tables 6-39, 6-65).
    EndpointId(u8, 5)
}

width_exact! {
    /// TRB Transfer Length of a Transfer Event: the bytes of a TRB that were
    /// not transferred, or with Event Data the bytes of the TD that were
    /// (xHCI Table 6-38, §4.11.5.2).
    ResidualLength(u32, 24)
}

width_exact! {
    /// Command Completion Parameter of a Command Completion Event: a value a
    /// command may report besides its completion code (xHCI Table 6-41).
    CompletionParameter(u32, 24)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{
        AddContextFlags, CompletionParameter, DropContextFlags, EndpointId, InterrupterTarget,
        Ptr16, Ptr64, PtrPage, ResidualLength, TdSize, TransferLength,
    };
    use crate::Iova;

    #[test]
    fn each_pointer_field_starts_where_its_alignment_ends() {
        // Bits 63:4, 63:6 and 63:12 (xHCI Tables 6-10, 5-24, 6-96).
        assert_eq!(Ptr16::from_bits(1).iova(), Iova::new(0x10));
        assert_eq!(Ptr64::from_bits(1).iova(), Iova::new(0x40));
        assert_eq!(PtrPage::from_bits(1).iova(), Iova::new(0x1000));
    }

    #[test]
    fn a_pointer_to_what_holds_a_byte_is_the_byte_rounded_down() {
        assert_eq!(
            Ptr16::containing(Iova::new(0x1_2348)).iova(),
            Iova::new(0x1_2340)
        );
        assert_eq!(
            Ptr16::containing(Iova::new(0x1_2340)).iova(),
            Iova::new(0x1_2340)
        );
        assert_eq!(
            Ptr64::containing(Iova::new(0x1_237F)).iova(),
            Iova::new(0x1_2340)
        );
    }

    #[test]
    fn a_misaligned_address_is_no_pointer() {
        assert_eq!(Ptr16::new(Iova::new(0x18)), None);
        assert_eq!(Ptr64::new(Iova::new(0x20)), None);
        assert_eq!(PtrPage::new(Iova::new(0x800)), None);
        assert_eq!(Ptr16::new(Iova::new(0)), Some(Ptr16::NULL));
    }

    #[test]
    fn a_context_flag_is_the_bit_its_index_names() {
        let index = |n| EndpointId::new(n).expect("below 32");
        // D2 is bit 2 of the Dword, the lowest bit of the 30-bit field.
        let drop = DropContextFlags::from_bits(1);
        assert!(drop.contains(index(2)));
        assert!(!drop.contains(index(3)));
        assert_eq!(drop.into_bits(), 1);
        assert_eq!(DropContextFlags::NONE.with(index(1)), None);
        assert_eq!(DropContextFlags::NONE.with(index(2)), Some(drop));
        let add = AddContextFlags::NONE
            .with(index(0))
            .and_then(|flags| flags.with(index(31)))
            .expect("A0 and A31 exist");
        assert_eq!(add.into_bits(), 0x8000_0001);
        assert!(add.contains(index(0)) && add.contains(index(31)));
        assert!(!add.contains(index(1)));
    }

    #[test]
    fn the_largest_value_of_each_width_fits_and_the_next_does_not() {
        assert_eq!(TransferLength::MAX.get(), 0x1_FFFF);
        assert_eq!(TransferLength::new(0x1_FFFF), Some(TransferLength::MAX));
        assert_eq!(TransferLength::new(0x2_0000), None);
        assert_eq!(TdSize::new(31), Some(TdSize::MAX));
        assert_eq!(TdSize::new(32), None);
        assert_eq!(InterrupterTarget::new(1023), Some(InterrupterTarget::MAX));
        assert_eq!(InterrupterTarget::new(1024), None);
        assert_eq!(EndpointId::new(31), Some(EndpointId::MAX));
        assert_eq!(EndpointId::new(32), None);
        assert_eq!(ResidualLength::new(0xFF_FFFF), Some(ResidualLength::MAX));
        assert_eq!(ResidualLength::new(0x100_0000), None);
        assert_eq!(
            CompletionParameter::new(0xFF_FFFF),
            Some(CompletionParameter::MAX)
        );
        assert_eq!(CompletionParameter::new(0x100_0000), None);
    }

    proptest! {
        #[test]
        fn an_aligned_pointer_survives_its_field(address in any::<u64>()) {
            let address = address - address % 16;
            let pointer = Ptr16::new(Iova::new(address)).expect("the address is aligned");
            prop_assert_eq!(Ptr16::from_bits(pointer.into_bits()), pointer);
            prop_assert!(pointer.into_bits() < 1 << 60);
        }

        #[test]
        fn a_pointer_is_made_only_of_an_aligned_address(address in any::<u64>()) {
            prop_assert_eq!(Ptr64::new(Iova::new(address)).is_some(), address % 64 == 0);
        }

        #[test]
        fn a_field_value_survives_its_field(value in any::<u32>()) {
            let length = TransferLength::from_bits(value);
            prop_assert!(length <= TransferLength::MAX);
            prop_assert_eq!(TransferLength::new(length.into_bits()), Some(length));
            prop_assert_eq!(TransferLength::new(value).is_some(), value < 1 << 17);
        }
    }
}
