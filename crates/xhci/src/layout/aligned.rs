//! Field types that own an alignment or a width.
//!
//! A pointer in an xHCI register or data structure keeps only the high-order
//! bits of an address whose alignment makes the low-order ones zero: bits 63:4
//! of a TRB pointer, 63:6 of a ring segment's base (xHCI §6.1, §6.4, §6.5). The
//! type of such a field makes the shift between the field and the [`Iova`] it
//! holds, here and nowhere else, so no structure declares one.
//!
//! A numeric field narrower than every integer type, such as the 17-bit TRB
//! Transfer Length, gets a type whose constructor refuses a value that does
//! not fit. The generated setter of a field panics on such a value; a field of
//! one of these types never receives one, so its setter cannot.
//!
//! # Invariants
//!
//! - An [`Aligned`] holds an address whose low `LOW` bits are zero.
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
        CompletionParameter, EndpointId, InterrupterTarget, Ptr16, Ptr64, PtrPage, ResidualLength,
        TdSize, TransferLength,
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
    fn a_misaligned_address_is_no_pointer() {
        assert_eq!(Ptr16::new(Iova::new(0x18)), None);
        assert_eq!(Ptr64::new(Iova::new(0x20)), None);
        assert_eq!(PtrPage::new(Iova::new(0x800)), None);
        assert_eq!(Ptr16::new(Iova::new(0)), Some(Ptr16::NULL));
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
