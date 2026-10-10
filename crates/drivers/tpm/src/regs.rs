//! The registers of a command response buffer, as the TCG's PC Client
//! platform TPM profile lays them out.
//!
//! Two blocks. The control area, which every start method built on a command
//! response buffer has, is where a command is readied, started and cancelled,
//! and where the buffers are said to be. The locality registers, at the start
//! of each locality's page, say which locality holds the TPM and let one be
//! asked for; only a TPM laid out as the profile lays it out has them, with
//! its control area following them in the same page.

use bitfield_struct::bitfield;
use bitflags::bitflags;

/// Where the control area is in a locality's page, when the TPM has locality
/// registers.
pub(crate) const CONTROL_IN_PAGE: u64 = 0x40;

/// Bytes of a locality's page.
pub(crate) const LOCALITY_PAGE: u64 = 0x1000;

/// Bytes of the control area, through the response buffer's address.
pub(crate) const CONTROL_BYTES: u64 = 0x30;

/// Bytes of the locality registers that precede the control area.
pub(crate) const LOCALITY_BYTES: u64 = CONTROL_IN_PAGE;

/// A register of the control area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Control {
    /// `TPM_CRB_CTRL_REQ`: requests to become ready or idle, cleared by the
    /// TPM once it has.
    Request,
    /// `TPM_CRB_CTRL_STS`: whether the TPM is idle, and whether it has
    /// failed.
    Status,
    /// `TPM_CRB_CTRL_CANCEL`: asks the TPM to abandon the command it is
    /// running.
    Cancel,
    /// `TPM_CRB_CTRL_START`: set to start a command, cleared by the TPM once
    /// its response is in the buffer.
    Start,
    /// `TPM_CRB_CTRL_CMD_SIZE`: bytes of the command buffer.
    CommandSize,
    /// `TPM_CRB_CTRL_CMD_LADDR`: the command buffer's physical address, low
    /// half.
    CommandLow,
    /// `TPM_CRB_CTRL_CMD_HADDR`: the command buffer's physical address, high
    /// half.
    CommandHigh,
    /// `TPM_CRB_CTRL_RSP_SIZE`: bytes of the response buffer.
    ResponseSize,
    /// `TPM_CRB_CTRL_RSP_ADDR`: the response buffer's physical address, low
    /// half.
    ResponseLow,
    /// `TPM_CRB_CTRL_RSP_ADDR`: the response buffer's physical address, high
    /// half.
    ResponseHigh,
}

impl Control {
    /// Every register, for the layout's own check.
    const ALL: [Self; 10] = [
        Self::Request,
        Self::Status,
        Self::Cancel,
        Self::Start,
        Self::CommandSize,
        Self::CommandLow,
        Self::CommandHigh,
        Self::ResponseSize,
        Self::ResponseLow,
        Self::ResponseHigh,
    ];

    /// The register's offset from the start of the control area.
    pub(crate) const fn offset(self) -> u64 {
        match self {
            Self::Request => 0x00,
            Self::Status => 0x04,
            Self::Cancel => 0x08,
            Self::Start => 0x0C,
            Self::CommandSize => 0x18,
            Self::CommandLow => 0x1C,
            Self::CommandHigh => 0x20,
            Self::ResponseSize => 0x24,
            Self::ResponseLow => 0x28,
            Self::ResponseHigh => 0x2C,
        }
    }
}

/// A locality register, of locality 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Locality {
    /// `TPM_LOC_STATE_0`: which locality holds the TPM.
    State,
    /// `TPM_LOC_CTRL_0`: requests for the TPM, and to give it up.
    Control,
    /// `TPM_CRB_INTF_ID_0`, low half: which interface this is.
    Interface,
}

impl Locality {
    /// Every register, for the layout's own check.
    const ALL: [Self; 3] = [Self::State, Self::Control, Self::Interface];

    /// The register's offset from the start of the locality's page.
    pub(crate) const fn offset(self) -> u64 {
        match self {
            Self::State => 0x00,
            Self::Control => 0x08,
            Self::Interface => 0x30,
        }
    }
}

/// Every register is a four-byte one at a four-byte offset inside the block
/// that is mapped for it, which is what makes reading one through a mapping
/// of the block sound.
const _: () = {
    let mut index = 0;
    while index < Control::ALL.len() {
        let offset = Control::ALL[index].offset();
        assert!(offset.is_multiple_of(4) && offset + 4 <= CONTROL_BYTES);
        index += 1;
    }
    let mut index = 0;
    while index < Locality::ALL.len() {
        let offset = Locality::ALL[index].offset();
        assert!(offset.is_multiple_of(4) && offset + 4 <= LOCALITY_BYTES);
        index += 1;
    }
};

bitflags! {
    /// `TPM_CRB_CTRL_REQ`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Request: u32 {
        /// Become ready to take a command.
        const READY = 1 << 0;
        /// Become idle, which may lose what the buffers hold.
        const IDLE = 1 << 1;
    }

    /// `TPM_CRB_CTRL_STS`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Status: u32 {
        /// The TPM has failed, and takes no command until it is reset.
        const FATAL = 1 << 0;
    }

    /// `TPM_CRB_CTRL_START` and `TPM_CRB_CTRL_CANCEL`, whose one bit is the
    /// whole of what each says.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Invoke: u32 {
        /// Start, or cancel, the command.
        const INVOKE = 1 << 0;
    }

    /// `TPM_LOC_CTRL_x`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct LocalityRequest: u32 {
        /// Ask for the TPM.
        const REQUEST = 1 << 0;
        /// Give the TPM up.
        const RELINQUISH = 1 << 1;
    }
}

/// `TPM_LOC_STATE_x`: which locality holds the TPM.
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
pub(crate) struct LocalityState {
    /// Whether the TPM has been established since it was last reset.
    _established: bool,
    /// Whether some locality holds the TPM.
    pub(crate) assigned: bool,
    /// Which locality holds it, when one does.
    #[bits(3)]
    pub(crate) active: u8,
    /// Reserved.
    #[bits(2)]
    _reserved: u8,
    /// Whether the other bits of this register are meaningful.
    pub(crate) valid: bool,
    /// Reserved.
    #[bits(24)]
    _above: u32,
}

impl LocalityState {
    /// Whether locality 0 holds the TPM, as a register that can be trusted
    /// says.
    pub(crate) const fn held_by_zero(self) -> bool {
        self.valid() && self.assigned() && self.active() == 0
    }
}

/// `TPM_CRB_INTF_ID_x`, low half: which interface this is.
#[bitfield(u32)]
pub(crate) struct Interface {
    /// The interface: one for a command response buffer.
    #[bits(4)]
    pub(crate) kind: u8,
    /// Everything else the register says, about versions and capabilities.
    #[bits(28)]
    _rest: u32,
}

impl Interface {
    /// The interface type of a command response buffer.
    const CRB: u8 = 1;

    /// Whether the register names a command response buffer.
    pub(crate) const fn is_crb(self) -> bool {
        self.kind() == Self::CRB
    }
}

#[cfg(test)]
mod tests {
    //! The decoded registers, against values the profile defines.

    use super::{Interface, LocalityState};

    #[test]
    fn locality_zero_holds_the_tpm_only_when_the_register_says_so_validly() {
        // Valid, assigned, locality 0.
        assert!(LocalityState::from(0x82).held_by_zero());
        // Valid and assigned, but to locality 2.
        assert!(!LocalityState::from(0x8A).held_by_zero());
        // Valid, and nobody holds it.
        assert!(!LocalityState::from(0x80).held_by_zero());
        // Assigned to locality 0, but the register is not yet valid.
        assert!(!LocalityState::from(0x02).held_by_zero());
        // Established makes no difference.
        assert!(LocalityState::from(0x83).held_by_zero());
    }

    #[test]
    fn only_a_command_response_buffer_interface_is_one() {
        // A command response buffer, version 1, with the capability bits a
        // profile TPM reports.
        assert!(Interface::from(0x0000_4011).is_crb());
        // The FIFO interface of the same profile.
        assert!(!Interface::from(0x0000_2010).is_crb());
        // Firmware's memory where no interface is: all ones.
        assert!(!Interface::from(u32::MAX).is_crb());
    }
}
