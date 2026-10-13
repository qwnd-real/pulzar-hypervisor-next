//! Codes a field holds, kept exactly as they were written.
//!
//! The layer copies events from the controller's rings into the guest's and
//! contexts from the controller's memory into the guest's, and forwards what it
//! does not understand. A reserved or vendor-defined value in such a copy must
//! arrive as it left, which an enum with a fallback variant cannot promise. So
//! these fields hold a code that keeps every value of its width, and name the
//! value through the matching enum only when it is one the specification
//! defines.

use super::{
    aligned::width_exact,
    enums::{CompletionCode, DefaultSpeed, EndpointState, SlotState, TrbType},
};

width_exact! {
    /// The TRB Type field of any TRB, whatever its value: xHCI §6.4.6,
    /// Table 6-91. Values 48 to 63 are the controller vendor's.
    TrbTypeCode(u8, 6)
}

impl TrbTypeCode {
    /// The type this code names, if the specification defines it.
    #[must_use]
    pub const fn known(self) -> Option<TrbType> {
        match TrbType::from_bits(self.0) {
            TrbType::Reserved => None,
            known => Some(known),
        }
    }
}

impl From<TrbType> for TrbTypeCode {
    fn from(known: TrbType) -> Self {
        Self(known.into_bits())
    }
}

/// The Completion Code field of an event, whatever its value: xHCI §6.4.5,
/// Table 6-90. Values 192 to 223 are vendor-defined errors and 224 to 255
/// vendor-defined information.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct CompletionCodeRaw(u8);

impl CompletionCodeRaw {
    /// The code a field's bits hold.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// The bits the field holds for this code.
    #[must_use]
    pub const fn into_bits(self) -> u8 {
        self.0
    }

    /// The completion this code names, if the specification defines it.
    #[must_use]
    pub const fn known(self) -> Option<CompletionCode> {
        match CompletionCode::from_bits(self.0) {
            CompletionCode::Reserved => None,
            known => Some(known),
        }
    }
}

impl From<CompletionCode> for CompletionCodeRaw {
    fn from(known: CompletionCode) -> Self {
        Self(known.into_bits())
    }
}

width_exact! {
    /// The EP State field of an Endpoint Context, whatever its value: xHCI
    /// Table 6-8. Values 5 to 7 are reserved.
    EndpointStateRaw(u8, 3)
}

impl EndpointStateRaw {
    /// The state this code names, if the specification defines it.
    #[must_use]
    pub const fn known(self) -> Option<EndpointState> {
        match EndpointState::from_bits(self.0) {
            EndpointState::Reserved => None,
            known => Some(known),
        }
    }
}

impl From<EndpointState> for EndpointStateRaw {
    fn from(known: EndpointState) -> Self {
        Self(known.into_bits())
    }
}

width_exact! {
    /// The Slot State field of a Slot Context, whatever its value: xHCI
    /// Table 6-7. Values 4 to 31 are reserved.
    SlotStateRaw(u8, 5)
}

impl SlotStateRaw {
    /// The state this code names, if the specification defines it.
    #[must_use]
    pub const fn known(self) -> Option<SlotState> {
        match SlotState::from_bits(self.0) {
            SlotState::Reserved => None,
            known => Some(known),
        }
    }
}

impl From<SlotState> for SlotStateRaw {
    fn from(known: SlotState) -> Self {
        Self(known.into_bits())
    }
}

width_exact! {
    /// The Port Speed field of a port's status, a Protocol Speed ID (PSIV):
    /// xHCI Table 5-27, §7.2.1. Zero is an undefined speed. What the other
    /// values mean is up to the Supported Protocol capability covering the
    /// port: its PSI Dwords define them, and only if it has none do the
    /// defaults of Table 7-13 apply.
    PortSpeedId(u8, 4)
}

impl PortSpeedId {
    /// The speed this ID names by default, for a port whose Supported
    /// Protocol capability defines no PSI Dwords (PSIC = 0); meaningless for
    /// any other port.
    #[must_use]
    pub const fn default_speed(self) -> Option<DefaultSpeed> {
        match DefaultSpeed::from_bits(self.0) {
            DefaultSpeed::Undefined => None,
            known => Some(known),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CompletionCodeRaw, EndpointStateRaw, PortSpeedId, SlotStateRaw, TrbTypeCode};
    use crate::layout::{CompletionCode, DefaultSpeed, EndpointState, SlotState, TrbType};

    #[test]
    fn every_code_is_kept_and_only_defined_ones_are_named() {
        for value in 0..=u8::MAX {
            let code = CompletionCodeRaw::from_bits(value);
            assert_eq!(code.into_bits(), value);
            let defined = value <= 36 && value != 30;
            assert_eq!(code.known().is_some(), defined, "{value}");
            if let Some(known) = code.known() {
                assert_eq!(CompletionCodeRaw::from(known), code);
            }
        }
        for value in 0..64 {
            let code = TrbTypeCode::new(value).expect("six bits");
            assert_eq!(code.into_bits(), value);
            let defined = matches!(value, 1..=25 | 32..=39);
            assert_eq!(code.known().is_some(), defined, "{value}");
        }
        for value in 0..8 {
            let code = EndpointStateRaw::new(value).expect("three bits");
            assert_eq!(code.known().is_some(), value <= 4, "{value}");
        }
        for value in 0..32 {
            let code = SlotStateRaw::new(value).expect("five bits");
            assert_eq!(code.known().is_some(), value <= 3, "{value}");
        }
        for value in 0..16 {
            let id = PortSpeedId::new(value).expect("four bits");
            assert_eq!(id.default_speed().is_some(), (1..=7).contains(&value));
        }
    }

    #[test]
    fn a_named_value_is_written_as_its_code() {
        assert_eq!(TrbTypeCode::from(TrbType::Link).get(), 6);
        assert_eq!(
            CompletionCodeRaw::from(CompletionCode::ShortPacket).into_bits(),
            13
        );
        assert_eq!(EndpointStateRaw::from(EndpointState::Stopped).get(), 3);
        assert_eq!(SlotStateRaw::from(SlotState::Configured).get(), 3);
        assert_eq!(
            PortSpeedId::new(3).and_then(PortSpeedId::default_speed),
            Some(DefaultSpeed::HighSpeed)
        );
    }
}
