//! The TPM2 table: how the machine's TPM 2.0 is reached.
//!
//! Firmware describes its TPM in two places. The namespace holds the device,
//! under the identifier `MSFT0101`, with whatever methods it needs; this table
//! says how commands reach it: the start method, and for the methods built on a
//! command response buffer, where that buffer's control area is. The control
//! area in turn says where the buffers are, so this table is all the geometry a
//! driver starts from.
//!
//! Two layouts of the table are in use, and they differ only in the four bytes
//! after the header — flags in the first revision, a platform class and a
//! reserved field in later ones. Neither is read here. Everything this parse
//! reads is at the same offset in both.
//!
//! Every start method is kept, including those nothing in pulzar drives: which
//! ones a driver supports is that driver's decision, and a method it refuses
//! should be refused by name.
//!
//! The start method is also the one field written back ([`set_start_method`]):
//! a TPM presented in the machine's TPM's place may be started differently
//! from it, and what boots afterwards reads how from here.

use core::fmt::{self, Display, Formatter};

use log::info;
use x86_64::PhysAddr;

use crate::{AcpiError, Signature, raw::Fields, tables::Held};

/// Offset of the physical address of the command response buffer's control
/// area.
const CONTROL_AREA: usize = 40;

/// Offset of the start method.
const START_METHOD: usize = 48;

/// Start method: the command is started by an ACPI method of the device, and
/// the buffers are where firmware's own interface says.
const ACPI: u32 = 2;

/// Start method: a command response buffer as the TCG's PC Client platform TPM
/// profile defines it, started through its own register.
const CRB: u32 = 7;

/// Start method: a command response buffer whose start register has to be
/// followed by the device's ACPI start method.
const CRB_ACPI: u32 = 8;

/// The machine's TPM 2.0, as firmware describes reaching it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tpm2 {
    revision: u8,
    control_area: Option<PhysAddr>,
    start_method: StartMethod,
}

impl Tpm2 {
    /// The revision of the table's own definition.
    #[must_use]
    pub const fn revision(&self) -> u8 {
        self.revision
    }

    /// Physical address of the command response buffer's control area, or
    /// `None` if firmware gave none, which it does for the start methods that
    /// have no such buffer.
    #[must_use]
    pub const fn control_area(&self) -> Option<PhysAddr> {
        self.control_area
    }

    /// How a command is started.
    #[must_use]
    pub const fn start_method(&self) -> StartMethod {
        self.start_method
    }

    /// Logs the table.
    pub fn describe(&self, who: &str) {
        match self.control_area {
            Some(control_area) => info!(
                "{who}: tpm2 revision {}, {}, control area at {:#x}",
                self.revision,
                self.start_method,
                control_area.as_u64(),
            ),
            None => info!(
                "{who}: tpm2 revision {}, {}, no control area",
                self.revision, self.start_method,
            ),
        }
    }

    /// Parses the table.
    ///
    /// # Errors
    ///
    /// [`AcpiError::Truncated`] if the table ends before its start method, or
    /// [`AcpiError::BadAddress`] if the control area's address has bits set
    /// above the physical address space.
    pub(crate) fn parse(table: &Fields<'_>) -> Result<Self, AcpiError> {
        let control_area = table.u64(CONTROL_AREA)?;
        Ok(Self {
            revision: table.u8(crate::sdt::REVISION)?,
            control_area: (control_area != 0)
                .then(|| crate::address(control_area))
                .transpose()?,
            start_method: StartMethod::from(table.u32(START_METHOD)?),
        })
    }
}

/// How a command is started on the machine's TPM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartMethod {
    /// By the device's ACPI start method alone.
    Acpi,
    /// By the command response buffer's own start register.
    Crb,
    /// By the start register, followed by the device's ACPI start method.
    CrbAcpi,
    /// A method this crate does not model, kept by its number so that a
    /// consumer can say what it refused.
    Other(u32),
}

impl StartMethod {
    /// The number the table carries this method as.
    #[must_use]
    pub const fn number(self) -> u32 {
        match self {
            Self::Acpi => ACPI,
            Self::Crb => CRB,
            Self::CrbAcpi => CRB_ACPI,
            Self::Other(method) => method,
        }
    }
}

/// Rewrites the machine's TPM2 table to say its TPM is started by `method`,
/// keeping the table's checksum whole, and answers the method it said before —
/// or `None` if the machine has no TPM2 table, which leaves nothing changed.
///
/// # Errors
///
/// [`AcpiError::Uacpi`] if uACPI refused the lookup, or
/// [`AcpiError::Truncated`] if the table ends before its start method.
///
/// # Safety
///
/// The mapping uACPI hands tables out through is writable, and nothing else
/// reads or writes the table while this runs.
pub unsafe fn set_start_method(method: StartMethod) -> Result<Option<StartMethod>, AcpiError> {
    let Some(held) = Held::find(Signature::TPM2)? else {
        return Ok(None);
    };
    let was = StartMethod::from(held.fields()?.u32(START_METHOD)?);
    // SAFETY: the caller guarantees what a rewrite asks.
    unsafe { held.rewrite(START_METHOD, &method.number().to_le_bytes()) }?;
    Ok(Some(was))
}

impl From<u32> for StartMethod {
    fn from(method: u32) -> Self {
        match method {
            ACPI => Self::Acpi,
            CRB => Self::Crb,
            CRB_ACPI => Self::CrbAcpi,
            other => Self::Other(other),
        }
    }
}

impl Display for StartMethod {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Acpi => formatter.write_str("started by acpi"),
            Self::Crb => formatter.write_str("command response buffer"),
            Self::CrbAcpi => formatter.write_str("command response buffer started by acpi"),
            Self::Other(method) => write!(formatter, "start method {method}"),
        }
    }
}

#[cfg(test)]
mod tests {
    //! The parse, over tables laid out as the two kinds of machine pulzar
    //! drives describe them.

    use x86_64::PhysAddr;

    use super::{StartMethod, Tpm2};
    use crate::{AcpiError, raw::Fields};

    /// A table of `length` bytes, revision `revision`, with the control area
    /// and start method given.
    fn table(length: usize, revision: u8, control_area: u64, method: u32) -> [u8; 76] {
        let mut bytes = [0; 76];
        bytes[0..4].copy_from_slice(b"TPM2");
        bytes[4..8].copy_from_slice(&u32::try_from(length).expect("fits").to_le_bytes());
        bytes[8] = revision;
        bytes[40..48].copy_from_slice(&control_area.to_le_bytes());
        bytes[48..52].copy_from_slice(&method.to_le_bytes());
        bytes
    }

    #[test]
    fn a_command_response_buffer_at_its_profile_address_is_read() {
        // The layout a TPM emulated with a command response buffer is
        // described with: the control area in the first locality's page, and
        // the event log's area after the start method's parameters.
        let bytes = table(76, 4, 0xFED4_0040, 7);
        let tpm2 = Tpm2::parse(&Fields::new(0, &bytes)).expect("parses");
        assert_eq!(tpm2.revision(), 4);
        assert_eq!(tpm2.control_area(), Some(PhysAddr::new(0xFED4_0040)));
        assert_eq!(tpm2.start_method(), StartMethod::Crb);
    }

    #[test]
    fn a_firmware_tpm_started_by_acpi_is_read() {
        // The layout a firmware TPM is described with: the control area in
        // memory firmware reserved for it, started by the device's method,
        // and no event log's area.
        let bytes = table(64, 3, 0x9_9F5F_E000, 2);
        let tpm2 = Tpm2::parse(&Fields::new(0, &bytes[..64])).expect("parses");
        assert_eq!(tpm2.revision(), 3);
        assert_eq!(tpm2.control_area(), Some(PhysAddr::new(0x9_9F5F_E000)));
        assert_eq!(tpm2.start_method(), StartMethod::Acpi);
    }

    #[test]
    fn every_start_method_is_kept() {
        for (method, expected) in [
            (2, StartMethod::Acpi),
            (6, StartMethod::Other(6)),
            (7, StartMethod::Crb),
            (8, StartMethod::CrbAcpi),
            (11, StartMethod::Other(11)),
        ] {
            let bytes = table(64, 4, 0x1000, method);
            let tpm2 = Tpm2::parse(&Fields::new(0, &bytes)).expect("parses");
            assert_eq!(tpm2.start_method(), expected);
        }
    }

    #[test]
    fn every_start_method_is_the_number_it_was_read_from() {
        for method in [2, 6, 7, 8, 11] {
            assert_eq!(StartMethod::from(method).number(), method);
        }
    }

    #[test]
    fn no_control_area_is_absent_rather_than_at_zero() {
        let bytes = table(64, 4, 0, 6);
        let tpm2 = Tpm2::parse(&Fields::new(0, &bytes)).expect("parses");
        assert_eq!(tpm2.control_area(), None);
    }

    #[test]
    fn a_table_ending_before_its_start_method_is_refused() {
        let bytes = table(48, 4, 0xFED4_0040, 7);
        assert!(matches!(
            Tpm2::parse(&Fields::new(0, &bytes[..50])),
            Err(AcpiError::Truncated { offset: 48, .. })
        ));
    }

    #[test]
    fn a_control_area_beyond_physical_memory_is_refused() {
        let bytes = table(64, 4, 1 << 63, 7);
        assert!(matches!(
            Tpm2::parse(&Fields::new(0, &bytes)),
            Err(AcpiError::BadAddress { value }) if value == 1 << 63
        ));
    }
}
