//! Stepping through a buffer of descriptors.
//!
//! A configuration is returned as one buffer of descriptors back to back,
//! each starting with its length and type (USB 2.0 §9.4.3, §9.5). The walk
//! steps by that length whatever the type, so class-specific, vendor and
//! later-specification descriptors are stepped over without being
//! understood, and the descriptor after one longer than its table is found
//! from the length given rather than the one expected (§9.5).
//!
//! The buffer comes from a device, possibly through a guest, and is not
//! trusted. A walk yields every descriptor that lies wholly inside it and
//! then stops, recording why: the buffer ended cleanly, ended inside a
//! descriptor, or held a length that cannot be a descriptor's. Every step
//! consumes at least two bytes, so a walk of `n` bytes takes at most `n / 2`
//! steps.

use core::iter::FusedIterator;

use thiserror::Error;
use zerocopy::{FromBytes, Immutable, KnownLayout, Unaligned};

use super::{
    ConfigurationDescriptor, DescriptorType, DeviceDescriptor, EndpointDescriptor, HidDescriptor,
    InterfaceDescriptor,
};

/// Bytes every descriptor starts with: `bLength` and `bDescriptorType`.
const HEADER: usize = 2;

/// One descriptor of a buffer: exactly the `bLength` bytes it occupies, its
/// header included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor<'a> {
    bytes: &'a [u8],
}

impl<'a> Descriptor<'a> {
    /// The descriptor's type.
    #[must_use]
    pub fn kind(&self) -> DescriptorType {
        // A walk yields nothing shorter than the header, so the type byte is
        // there.
        DescriptorType::new(self.bytes[1])
    }

    /// The descriptor's bytes, header included.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// The descriptor as `T`, if it is one.
    ///
    /// `None` if it is of another type, or shorter than `T`: a descriptor
    /// whose length is less than its table defines is invalid (USB 2.0 §9.5).
    /// Bytes beyond `T` are ignored, as that section says they are.
    #[must_use]
    pub fn read<T: KnownDescriptor>(&self) -> Option<T> {
        if self.kind() != T::TYPE {
            return None;
        }
        T::read_from_prefix(self.bytes)
            .ok()
            .map(|(descriptor, _)| descriptor)
    }
}

/// A descriptor whose layout this crate declares, and the type identifying
/// it.
pub trait KnownDescriptor: FromBytes + Immutable + KnownLayout + Unaligned + Copy {
    /// The value its `bDescriptorType` holds.
    const TYPE: DescriptorType;
}

impl KnownDescriptor for DeviceDescriptor {
    const TYPE: DescriptorType = DescriptorType::DEVICE;
}

impl KnownDescriptor for ConfigurationDescriptor {
    const TYPE: DescriptorType = DescriptorType::CONFIGURATION;
}

impl KnownDescriptor for InterfaceDescriptor {
    const TYPE: DescriptorType = DescriptorType::INTERFACE;
}

impl KnownDescriptor for EndpointDescriptor {
    const TYPE: DescriptorType = DescriptorType::ENDPOINT;
}

impl KnownDescriptor for HidDescriptor {
    const TYPE: DescriptorType = DescriptorType::HID;
}

/// The descriptors of a buffer, in order.
///
/// Once it has returned `None`, [`DescriptorWalker::outcome`] says why.
#[derive(Clone, Debug)]
pub struct DescriptorWalker<'a> {
    rest: &'a [u8],
    offset: usize,
    outcome: Option<WalkOutcome>,
}

/// How a walk ended: `Ok` if the buffer ended exactly where a descriptor did.
pub type WalkOutcome = Result<(), WalkError>;

impl<'a> DescriptorWalker<'a> {
    /// A walk over `bytes`.
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self {
            rest: bytes,
            offset: 0,
            outcome: None,
        }
    }

    /// How the walk ended, or `None` while it has not.
    #[must_use]
    pub const fn outcome(&self) -> Option<WalkOutcome> {
        self.outcome
    }

    /// The bytes not yet walked, starting at the next descriptor.
    #[must_use]
    pub const fn remaining(&self) -> &'a [u8] {
        self.rest
    }

    /// Walks the rest of the buffer, and says how the walk ended.
    ///
    /// # Errors
    ///
    /// Why the walk stopped before the end of the buffer.
    pub fn finish(mut self) -> WalkOutcome {
        loop {
            if self.next().is_none() {
                return self.outcome.unwrap_or(Ok(()));
            }
        }
    }

    /// Ends the walk with `outcome`, returning the `None` that ends the
    /// iteration.
    fn end<T>(&mut self, outcome: WalkOutcome) -> Option<T> {
        self.outcome = Some(outcome);
        None
    }
}

impl<'a> Iterator for DescriptorWalker<'a> {
    type Item = Descriptor<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.outcome.is_some() {
            return None;
        }
        let offset = self.offset;
        let Some(&length) = self.rest.first() else {
            return self.end(Ok(()));
        };
        let length = usize::from(length);
        if self.rest.len() < HEADER {
            return self.end(Err(WalkError::Truncated { offset }));
        }
        if length < HEADER {
            return self.end(Err(WalkError::Malformed { offset }));
        }
        let Some((bytes, rest)) = self.rest.split_at_checked(length) else {
            return self.end(Err(WalkError::Truncated { offset }));
        };
        self.rest = rest;
        self.offset += length;
        Some(Descriptor { bytes })
    }
}

impl FusedIterator for DescriptorWalker<'_> {}

/// Why a walk stopped before the end of its buffer.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum WalkError {
    /// The buffer ends inside the descriptor starting here: its header, or
    /// the length its header gives, runs past the end.
    #[error("the buffer ends inside the descriptor at byte {offset}")]
    Truncated {
        /// Where that descriptor starts.
        offset: usize,
    },
    /// The descriptor starting here gives a length shorter than its own
    /// header, which no descriptor can have.
    #[error("the descriptor at byte {offset} is shorter than its header")]
    Malformed {
        /// Where that descriptor starts.
        offset: usize,
    },
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use proptest::prelude::{any, prop_assert, prop_assert_eq, proptest};

    use super::{DescriptorWalker, WalkError};
    use crate::{DescriptorType, EndpointDescriptor, HidDescriptor, InterfaceDescriptor, fixtures};

    /// The offsets at which the Appendix E configuration's descriptors start,
    /// and its length.
    const BOUNDARIES: [usize; 8] = [0, 9, 18, 27, 34, 43, 52, 59];

    #[test]
    fn the_appendix_e_configuration_walks_to_its_end() {
        let mut walker = DescriptorWalker::new(&fixtures::APPENDIX_E_CONFIGURATION);
        let kinds: Vec<_> = walker
            .by_ref()
            .map(|descriptor| descriptor.kind())
            .collect();
        assert_eq!(
            kinds,
            [
                DescriptorType::CONFIGURATION,
                DescriptorType::INTERFACE,
                DescriptorType::HID,
                DescriptorType::ENDPOINT,
                DescriptorType::INTERFACE,
                DescriptorType::HID,
                DescriptorType::ENDPOINT,
            ]
        );
        assert_eq!(walker.outcome(), Some(Ok(())));
        assert!(walker.remaining().is_empty());
        assert_eq!(walker.next(), None, "a finished walk stays finished");
    }

    #[test]
    fn a_prefix_of_any_length_yields_the_descriptors_wholly_inside_it() {
        let bytes = &fixtures::APPENDIX_E_CONFIGURATION;
        for length in 0..=bytes.len() {
            let mut walker = DescriptorWalker::new(&bytes[..length]);
            let yielded = walker.by_ref().count();
            let whole = BOUNDARIES[1..]
                .iter()
                .take_while(|&&end| end <= length)
                .count();
            assert_eq!(yielded, whole, "{length} bytes");
            let expected = if BOUNDARIES.contains(&length) {
                Ok(())
            } else {
                Err(WalkError::Truncated {
                    offset: BOUNDARIES[whole],
                })
            };
            assert_eq!(walker.outcome(), Some(expected), "{length} bytes");
        }
    }

    #[test]
    fn a_length_shorter_than_a_header_stops_the_walk() {
        for length in [0, 1] {
            let bytes = [0x07, 0x05, 0x81, 0x03, 0x08, 0x00, 0x0A, length, 0x05, 0x00];
            let mut walker = DescriptorWalker::new(&bytes);
            assert_eq!(walker.by_ref().count(), 1);
            assert_eq!(
                walker.outcome(),
                Some(Err(WalkError::Malformed { offset: 7 }))
            );
            assert_eq!(walker.remaining(), &bytes[7..]);
        }
    }

    #[test]
    fn unknown_descriptors_are_stepped_over_by_their_length() {
        let bytes = [
            // An interface association descriptor (type 0x0B, 8 bytes).
            0x08, 0x0B, 0x00, 0x02, 0x03, 0x00, 0x00, 0x00, //
            // An endpoint with two bytes more than Table 9-13 defines.
            0x09, 0x05, 0x81, 0x03, 0x40, 0x00, 0x01, 0xAA, 0xBB, //
            // A SuperSpeed endpoint companion (type 0x30, 6 bytes).
            0x06, 0x30, 0x00, 0x00, 0x08, 0x00,
        ];
        let mut walker = DescriptorWalker::new(&bytes);
        let descriptors: Vec<_> = walker.by_ref().collect();
        assert_eq!(walker.outcome(), Some(Ok(())));
        let kinds: Vec<_> = descriptors.iter().map(|d| d.kind().code()).collect();
        assert_eq!(kinds, [0x0B, 0x05, 0x30]);
        assert_eq!(descriptors[1].bytes().len(), 9);
        let endpoint = descriptors[1]
            .read::<EndpointDescriptor>()
            .expect("extra bytes are ignored");
        assert_eq!(endpoint.w_max_packet_size.max_packet_size(), 64);
        assert_eq!(endpoint.b_interval, 1);
    }

    #[test]
    fn reading_checks_the_type_and_the_minimum_length() {
        let bytes = [
            // An interface descriptor one byte short of Table 9-12.
            0x08, 0x04, 0x00, 0x00, 0x01, 0x03, 0x01, 0x02, //
            // A complete one.
            0x09, 0x04, 0x01, 0x00, 0x01, 0x03, 0x00, 0x00, 0x00,
        ];
        let descriptors: Vec<_> = DescriptorWalker::new(&bytes).collect();
        assert_eq!(descriptors[0].read::<InterfaceDescriptor>(), None);
        let interface = descriptors[1]
            .read::<InterfaceDescriptor>()
            .expect("nine bytes of interface");
        assert_eq!(interface.b_interface_number, 1);
        assert_eq!(descriptors[1].read::<HidDescriptor>(), None);
    }

    proptest! {
        #[test]
        fn any_buffer_walks_to_an_outcome_without_losing_a_byte(
            bytes in proptest::collection::vec(any::<u8>(), 0..512)
        ) {
            let mut walker = DescriptorWalker::new(&bytes);
            let mut walked = 0;
            let mut steps = 0;
            for descriptor in walker.by_ref() {
                prop_assert!(descriptor.bytes().len() >= 2);
                prop_assert_eq!(usize::from(descriptor.bytes()[0]), descriptor.bytes().len());
                walked += descriptor.bytes().len();
                steps += 1;
            }
            prop_assert!(steps <= bytes.len() / 2);
            prop_assert_eq!(walked + walker.remaining().len(), bytes.len());
            let outcome = walker.outcome();
            prop_assert!(outcome.is_some());
            if outcome == Some(Ok(())) {
                prop_assert!(walker.remaining().is_empty());
            }
        }
    }
}
