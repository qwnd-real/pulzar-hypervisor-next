//! The commands this driver sends, and reading the TPM's responses to them.
//!
//! Every field of a command or response is big-endian, and every structure is
//! a run of fields with no padding, so a command is written field by field and
//! a response read the same way. None of the commands here carries a session,
//! so a response's parameters follow its header directly.
//!
//! A response is the TPM's to write, and the TPM is the machine's, so nothing
//! in one is trusted: every read is checked against the bytes the response
//! holds, and a response that does not have the shape its command's must is
//! refused rather than read past.

use alloc::vec::Vec;

use crate::{TpmError, crb::HEADER_BYTES, selection::Selection};

/// `TPM_ST_NO_SESSIONS`: the tag of a command or response without sessions.
const NO_SESSIONS: u16 = 0x8001;

/// `TPM_CC_GetCapability`.
const GET_CAPABILITY: u32 = 0x0000_017A;

/// `TPM_CC_PCR_Read`.
const PCR_READ: u32 = 0x0000_017E;

/// `NO`: false, as a TPM marshals a yes-or-no.
const NO: u8 = 0;

/// `TPM_RC_SUCCESS`: the response code of a command that did what it was
/// asked.
const SUCCESS: u32 = 0;

/// What `TPM2_GetCapability` is asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Capability {
    /// `TPM_CAP_PCRS`: which registers each bank has.
    Pcrs,
    /// `TPM_CAP_TPM_PROPERTIES`: the TPM's properties, from one on.
    Properties,
}

impl Capability {
    /// How the TPM names it.
    const fn code(self) -> u32 {
        match self {
            Self::Pcrs => 0x0000_0005,
            Self::Properties => 0x0000_0006,
        }
    }
}

/// `TPM_PT_STARTUP_CLEAR`: the property holding which hierarchies are
/// enabled.
pub(crate) const STARTUP_CLEAR: u32 = 0x0000_0201;

/// `TPM2_GetCapability` for `count` values of `capability`, from `property`
/// on.
pub(crate) fn get_capability(capability: Capability, property: u32, count: u32) -> Vec<u8> {
    let mut command = Writer::command(GET_CAPABILITY);
    command.u32(capability.code());
    command.u32(property);
    command.u32(count);
    command.finish()
}

/// `TPM2_PCR_Read` of the registers `selection` selects.
pub(crate) fn pcr_read(selection: &Selection) -> Vec<u8> {
    let mut command = Writer::command(PCR_READ);
    selection.marshal(&mut command);
    command.finish()
}

/// Whether the TPM has more of a capability than one response held, and a
/// reader of what this one held, out of the parameters of a response to
/// `TPM2_GetCapability` for `capability`.
///
/// # Errors
///
/// [`TpmError::Malformed`] if the parameters end before the capability's
/// data, or the data is of another capability.
pub(crate) fn capability_data(
    parameters: &[u8],
    capability: Capability,
) -> Result<(bool, Reader<'_>), TpmError> {
    let mut reader = Reader::new(parameters);
    let more = reader.u8()? != NO;
    if reader.u32()? != capability.code() {
        return Err(TpmError::Malformed);
    }
    Ok((more, reader))
}

/// The parameters of a response to a command without sessions, once its
/// header says it is one and that the command succeeded.
///
/// # Errors
///
/// [`TpmError::Refused`] if the response code is not success, or
/// [`TpmError::Malformed`] if the header is not one of a response without
/// sessions, or gives a size the response does not have.
pub(crate) fn parameters(response: &[u8]) -> Result<&[u8], TpmError> {
    let mut header = Reader::new(response);
    let tag = header.u16()?;
    let size = header.u32()?;
    let code = header.u32()?;
    // A refusal has no parameters, and may be tagged either way.
    if code != SUCCESS {
        return Err(TpmError::Refused { code });
    }
    if tag != NO_SESSIONS || usize::try_from(size).ok() != Some(response.len()) {
        return Err(TpmError::Malformed);
    }
    response.get(HEADER_BYTES..).ok_or(TpmError::Malformed)
}

/// A run of fields, as it is being written: a command, or a structure of one.
pub(crate) struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    /// No fields yet.
    pub(crate) const fn new() -> Self {
        Self { bytes: Vec::new() }
    }

    /// Starts a command without sessions, whose code is `code`.
    fn command(code: u32) -> Self {
        let mut writer = Self::new();
        writer.u16(NO_SESSIONS);
        // The size, filled in by `finish` once it is known.
        writer.u32(0);
        writer.u32(code);
        writer
    }

    /// Appends a byte.
    pub(crate) fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }

    /// Appends a 16-bit field.
    pub(crate) fn u16(&mut self, value: u16) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    /// Appends a 32-bit field.
    pub(crate) fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    /// Appends bytes as they are.
    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// What was written.
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// The command started by [`Writer::command`], its size filled in.
    fn finish(mut self) -> Vec<u8> {
        // The commands here are a few dozen bytes, against a 32-bit size.
        let size = u32::try_from(self.bytes.len()).unwrap_or(u32::MAX);
        if let Some(field) = self.bytes.get_mut(2..6) {
            field.copy_from_slice(&size.to_be_bytes());
        }
        self.bytes
    }
}

/// A response, as it is being read.
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    /// Reads `bytes` from the start.
    pub(crate) const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// The next byte.
    ///
    /// # Errors
    ///
    /// [`TpmError::Malformed`] if the response has no more bytes.
    pub(crate) fn u8(&mut self) -> Result<u8, TpmError> {
        self.array().map(u8::from_be_bytes)
    }

    /// The next 16-bit field.
    ///
    /// # Errors
    ///
    /// As [`Reader::u8`].
    pub(crate) fn u16(&mut self) -> Result<u16, TpmError> {
        self.array().map(u16::from_be_bytes)
    }

    /// The next 32-bit field.
    ///
    /// # Errors
    ///
    /// As [`Reader::u8`].
    pub(crate) fn u32(&mut self) -> Result<u32, TpmError> {
        self.array().map(u32::from_be_bytes)
    }

    /// The next `count` bytes.
    ///
    /// # Errors
    ///
    /// As [`Reader::u8`].
    pub(crate) fn bytes(&mut self, count: usize) -> Result<&'a [u8], TpmError> {
        let (taken, rest) = self
            .bytes
            .split_at_checked(count)
            .ok_or(TpmError::Malformed)?;
        self.bytes = rest;
        Ok(taken)
    }

    /// Fails unless every byte has been read.
    ///
    /// # Errors
    ///
    /// [`TpmError::Malformed`] if any is left.
    pub(crate) fn end(&self) -> Result<(), TpmError> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(TpmError::Malformed)
        }
    }

    /// The next `N` bytes.
    fn array<const N: usize>(&mut self) -> Result<[u8; N], TpmError> {
        let (taken, rest) = self
            .bytes
            .split_first_chunk::<N>()
            .ok_or(TpmError::Malformed)?;
        self.bytes = rest;
        Ok(*taken)
    }
}

#[cfg(test)]
mod tests {
    //! The commands, against their bytes as the TPM 2.0 specification lays
    //! them out, and the header checks.

    use super::{Capability, STARTUP_CLEAR, get_capability, parameters};
    use crate::TpmError;

    #[test]
    fn get_capability_is_laid_out_as_specified() {
        assert_eq!(
            get_capability(Capability::Properties, STARTUP_CLEAR, 1),
            [
                0x80, 0x01, 0, 0, 0, 22, 0, 0, 0x01, 0x7A, 0, 0, 0, 6, 0, 0, 0x02, 0x01, 0, 0, 0, 1
            ]
        );
        assert_eq!(get_capability(Capability::Pcrs, 0, 1)[10..14], [0, 0, 0, 5]);
    }

    #[test]
    fn a_successful_response_yields_its_parameters() {
        let response = [0x80, 0x01, 0, 0, 0, 12, 0, 0, 0, 0, 0xAB, 0xCD];
        assert_eq!(parameters(&response), Ok(&[0xAB, 0xCD][..]));
    }

    #[test]
    fn a_refusal_is_reported_by_its_code_whatever_its_tag() {
        // TPM_RC_VALUE + parameter 1, tagged as a command with sessions.
        let response = [0x80, 0x02, 0, 0, 0, 10, 0, 0, 0x01, 0xC4];
        assert_eq!(
            parameters(&response),
            Err(TpmError::Refused { code: 0x1C4 })
        );
    }

    #[test]
    fn a_header_that_is_not_one_is_refused() {
        // Tagged as having sessions, which none of these commands has.
        let sessions = [0x80, 0x02, 0, 0, 0, 10, 0, 0, 0, 0];
        assert_eq!(parameters(&sessions), Err(TpmError::Malformed));
        // Giving a size the response does not have.
        let short = [0x80, 0x01, 0, 0, 0, 12, 0, 0, 0, 0];
        assert_eq!(parameters(&short), Err(TpmError::Malformed));
        // Not even a header.
        assert_eq!(parameters(&[0x80; 9]), Err(TpmError::Malformed));
    }
}
