//! What the machine's TPM holds that a TPM replacing it has to start from.
//!
//! Three things, read in three kinds of command. The allocation says which
//! banks of registers the TPM has, and which registers of each. The startup
//! property says which hierarchies are enabled. And the registers' values are
//! read by as many reads as it takes: a read answers at most eight digests and
//! says which registers they are, and the next asks for what is left.
//!
//! Each read's parameters are kept as the TPM gave them — the update counter,
//! the registers read, their values — because that is the form the TPM
//! replacing this one takes them in. Each is checked first: the registers it
//! answers must be ones that were asked for, and each value a digest of its
//! bank's size.

use alloc::vec::Vec;

use bitflags::bitflags;

use crate::{
    Crb, TpmError,
    command::{self, Capability, Reader, STARTUP_CLEAR},
    selection::Selection,
};

/// Runs a command on a TPM: the protocol, as the readings see it.
pub(crate) trait Transport {
    /// Runs `command` and returns the TPM's response, header and all.
    ///
    /// # Errors
    ///
    /// Whatever kept the TPM from answering.
    fn execute(&mut self, command: &[u8]) -> Result<Vec<u8>, TpmError>;
}

impl Transport for Crb {
    fn execute(&mut self, command: &[u8]) -> Result<Vec<u8>, TpmError> {
        Self::execute(self, command)
    }
}

bitflags! {
    /// Which hierarchies are enabled: `TPMA_STARTUP_CLEAR`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct StartupClear: u32 {
        /// `phEnable`: the platform hierarchy.
        const PLATFORM = 1 << 0;
        /// `shEnable`: the storage hierarchy.
        const STORAGE = 1 << 1;
        /// `ehEnable`: the endorsement hierarchy.
        const ENDORSEMENT = 1 << 2;
        /// `phEnableNV`: the platform's non-volatile indices.
        const PLATFORM_NV = 1 << 3;
        /// `orderly`: the TPM was last shut down in order.
        const ORDERLY = 1 << 31;
    }
}

/// What the machine's TPM was read as holding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Measurements {
    allocation: Vec<u8>,
    reads: Vec<Vec<u8>>,
    startup: StartupClear,
}

impl Measurements {
    /// The banks of registers the TPM has, as the `TPML_PCR_SELECTION` it
    /// reported them in.
    #[must_use]
    pub fn allocation(&self) -> &[u8] {
        &self.allocation
    }

    /// The parameters of each response to `TPM2_PCR_Read` it took to read
    /// every register, in order: the update counter, the registers the
    /// response holds, and their values. Together they hold every register of
    /// every bank, each once.
    #[must_use]
    pub fn reads(&self) -> &[Vec<u8>] {
        &self.reads
    }

    /// Which hierarchies are enabled.
    #[must_use]
    pub const fn startup(&self) -> StartupClear {
        self.startup
    }
}

/// Reads everything a TPM replacing this one has to start from.
///
/// # Errors
///
/// [`TpmError::UnknownAlgorithm`] if a bank with registers has digests this
/// driver cannot size, [`TpmError::Stalled`] if a read answered nothing,
/// [`TpmError::Refused`] or [`TpmError::Malformed`] for a response that
/// refused its command or does not have its command's shape, and otherwise
/// whatever kept the TPM from answering.
pub(crate) fn measure(tpm: &mut impl Transport) -> Result<Measurements, TpmError> {
    let allocation = allocation(tpm)?;
    if let Some(algorithm) = allocation.unknown() {
        return Err(TpmError::UnknownAlgorithm {
            algorithm: algorithm.id(),
        });
    }
    let startup = startup(tpm)?;
    let reads = read(tpm, &allocation)?;
    Ok(Measurements {
        allocation: allocation.to_bytes(),
        reads,
        startup,
    })
}

/// The banks of registers the TPM has.
fn allocation(tpm: &mut impl Transport) -> Result<Selection, TpmError> {
    let response = tpm.execute(&command::get_capability(Capability::Pcrs, 0, 1))?;
    let (more, mut reader) =
        command::capability_data(command::parameters(&response)?, Capability::Pcrs)?;
    // Every bank fits one response; a TPM that says it has more is one whose
    // allocation cannot be read whole.
    if more {
        return Err(TpmError::Malformed);
    }
    let allocation = Selection::unmarshal(&mut reader)?;
    reader.end()?;
    Ok(allocation)
}

/// Which hierarchies are enabled.
fn startup(tpm: &mut impl Transport) -> Result<StartupClear, TpmError> {
    let response = tpm.execute(&command::get_capability(
        Capability::Properties,
        STARTUP_CLEAR,
        1,
    ))?;
    // Whether the TPM has properties after this one is nothing to this read.
    let (_, mut reader) =
        command::capability_data(command::parameters(&response)?, Capability::Properties)?;
    let count = reader.u32()?;
    let property = reader.u32()?;
    let value = reader.u32()?;
    // A TPM answers the first property it has from the one asked for on, so a
    // TPM without this one would answer another.
    if count != 1 || property != STARTUP_CLEAR {
        return Err(TpmError::Malformed);
    }
    reader.end()?;
    Ok(StartupClear::from_bits_retain(value))
}

/// The parameters of every read it takes to read every register `allocation`
/// selects.
///
/// Each read asks for every register not yet read and must answer at least
/// one of them, so the reads end.
fn read(tpm: &mut impl Transport, allocation: &Selection) -> Result<Vec<Vec<u8>>, TpmError> {
    let mut left = allocation.clone();
    let mut reads = Vec::new();
    while !left.is_empty() {
        let response = tpm.execute(&command::pcr_read(&left))?;
        let values = command::parameters(&response)?;
        let read = registers(values)?;
        if read.is_empty() {
            return Err(TpmError::Stalled);
        }
        if !left.contains(&read) {
            return Err(TpmError::Malformed);
        }
        left.remove(&read);
        reads.push(values.to_vec());
    }
    Ok(reads)
}

/// The registers the parameters of a response to `TPM2_PCR_Read` hold values
/// of, once there is one value per register, of the size of a digest of its
/// bank, and nothing after them.
fn registers(values: &[u8]) -> Result<Selection, TpmError> {
    let mut reader = Reader::new(values);
    // The update counter, which nothing between these reads can change: the
    // reads are made with every other processor stopped and firmware stopped
    // inside its last call.
    reader.u32()?;
    let read = Selection::unmarshal(&mut reader)?;
    let count = reader.u32()?;
    if usize::try_from(count).ok() != Some(read.registers().count()) {
        return Err(TpmError::Malformed);
    }
    for (hash, _) in read.registers() {
        let size = reader.u16()?;
        if hash.digest_bytes() != Some(size) {
            return Err(TpmError::Malformed);
        }
        reader.bytes(usize::from(size))?;
    }
    reader.end()?;
    Ok(read)
}

#[cfg(test)]
mod tests {
    //! The readings, against a TPM that answers as real ones do, and against
    //! ways one could answer wrongly.

    use alloc::{vec, vec::Vec};

    use super::{Measurements, StartupClear, Transport, measure, registers};
    use crate::{
        TpmError,
        command::{Reader, Writer},
    };

    /// `TPM_CC_GetCapability`.
    const GET_CAPABILITY: u32 = 0x17A;

    /// `TPM_CC_PCR_Read`.
    const PCR_READ: u32 = 0x17E;

    /// SHA-1.
    const SHA1: u16 = 0x0004;

    /// SHA-256.
    const SHA256: u16 = 0x000B;

    /// How a [`Fake`] answers its reads.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Reads {
        /// As a TPM does: the first registers asked for, eight at most.
        Faithfully,
        /// With no register at all.
        Nothing,
        /// With register 0 of the first bank every time, asked for or not.
        Repeating,
        /// With digests a byte short.
        Short,
        /// With `TPM_RC_FAILURE`.
        Refusing,
    }

    /// A TPM with `banks`, each an algorithm and how many registers it has,
    /// of 24.
    struct Fake {
        banks: Vec<(u16, usize)>,
        startup: u32,
        property: u32,
        reads: Reads,
    }

    impl Fake {
        /// A TPM with `banks` that reads faithfully.
        fn new(banks: &[(u16, usize)]) -> Self {
            Self {
                banks: banks.to_vec(),
                startup: 0x8000_0007,
                property: 0x201,
                reads: Reads::Faithfully,
            }
        }

        /// The bytes a digest of `algorithm` has.
        fn digest_bytes(algorithm: u16) -> usize {
            if algorithm == SHA1 { 20 } else { 32 }
        }

        /// The parameters of a response to `TPM2_PCR_Read` asking for
        /// `asked`.
        fn read(&self, asked: &[(u16, usize)]) -> Vec<u8> {
            let taken: Vec<_> = match self.reads {
                Reads::Nothing => Vec::new(),
                Reads::Repeating => vec![(self.banks[0].0, 0)],
                _ => asked.iter().copied().take(8).collect(),
            };
            let mut values = Writer::new();
            values.u32(7);
            values.u32(u32::try_from(self.banks.len()).expect("fits"));
            for (algorithm, _) in &self.banks {
                let mut select = [0_u8; 3];
                for (_, register) in taken.iter().filter(|(hash, _)| hash == algorithm) {
                    select[register / 8] |= 1 << (register % 8);
                }
                values.u16(*algorithm);
                values.u8(3);
                values.bytes(&select);
            }
            values.u32(u32::try_from(taken.len()).expect("fits"));
            for (algorithm, register) in &taken {
                let mut size = Self::digest_bytes(*algorithm);
                if self.reads == Reads::Short {
                    size -= 1;
                }
                values.u16(u16::try_from(size).expect("fits"));
                let mut digest = vec![0; size];
                digest[0] = u8::try_from(*register).expect("fits");
                values.bytes(&digest);
            }
            values.into_bytes()
        }
    }

    impl Transport for Fake {
        fn execute(&mut self, command: &[u8]) -> Result<Vec<u8>, TpmError> {
            let mut command = Reader::new(command);
            command.u16()?;
            command.u32()?;
            let code = command.u32()?;
            let mut parameters = Writer::new();
            match code {
                GET_CAPABILITY if command.u32()? == 5 => {
                    parameters.u8(0);
                    parameters.u32(5);
                    parameters.u32(u32::try_from(self.banks.len()).expect("fits"));
                    for (algorithm, count) in &self.banks {
                        let mask = (1_u32 << count) - 1;
                        parameters.u16(*algorithm);
                        parameters.u8(3);
                        parameters.bytes(&mask.to_le_bytes()[..3]);
                    }
                }
                GET_CAPABILITY => {
                    parameters.u8(1);
                    parameters.u32(6);
                    parameters.u32(1);
                    parameters.u32(self.property);
                    parameters.u32(self.startup);
                }
                PCR_READ if self.reads == Reads::Refusing => {
                    return Ok(vec![0x80, 0x01, 0, 0, 0, 10, 0, 0, 0x01, 0x01]);
                }
                PCR_READ => {
                    let mut asked = Vec::new();
                    for _ in 0..command.u32()? {
                        let algorithm = command.u16()?;
                        let size = command.u8()?;
                        let select = command.bytes(usize::from(size))?;
                        for register in 0..usize::from(size) * 8 {
                            if select[register / 8] & (1 << (register % 8)) != 0 {
                                asked.push((algorithm, register));
                            }
                        }
                    }
                    parameters.bytes(&self.read(&asked));
                }
                _ => return Err(TpmError::Malformed),
            }
            let parameters = parameters.into_bytes();
            let mut response = Writer::new();
            response.u16(0x8001);
            response.u32(u32::try_from(10 + parameters.len()).expect("fits"));
            response.u32(0);
            response.bytes(&parameters);
            Ok(response.into_bytes())
        }
    }

    /// Every register the reads hold, as its bank and index, in order.
    fn read_registers(measurements: &Measurements) -> Vec<(u16, usize)> {
        measurements
            .reads()
            .iter()
            .flat_map(|values| {
                registers(values)
                    .expect("reads were checked")
                    .registers()
                    .map(|(hash, register)| (hash.id(), register))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    #[test]
    fn every_register_is_read_once_eight_at_a_time() {
        let measurements = measure(&mut Fake::new(&[(SHA1, 24), (SHA256, 24)])).expect("reads");
        assert_eq!(
            measurements.allocation(),
            [
                0, 0, 0, 2, 0, 0x04, 3, 0xFF, 0xFF, 0xFF, 0, 0x0B, 3, 0xFF, 0xFF, 0xFF
            ]
        );
        assert_eq!(measurements.reads().len(), 6);
        let expected: Vec<_> = [SHA1, SHA256]
            .into_iter()
            .flat_map(|hash| (0..24).map(move |register| (hash, register)))
            .collect();
        assert_eq!(read_registers(&measurements), expected);
        assert_eq!(
            measurements.startup(),
            StartupClear::PLATFORM
                | StartupClear::STORAGE
                | StartupClear::ENDORSEMENT
                | StartupClear::ORDERLY
        );
    }

    #[test]
    fn a_bank_without_registers_is_kept_and_not_read() {
        let measurements = measure(&mut Fake::new(&[(SHA1, 0), (SHA256, 24)])).expect("reads");
        assert_eq!(&measurements.allocation()[4..10], [0, 0x04, 3, 0, 0, 0]);
        assert_eq!(measurements.reads().len(), 3);
        assert!(
            read_registers(&measurements)
                .iter()
                .all(|(hash, _)| *hash == SHA256)
        );
    }

    #[test]
    fn a_tpm_whose_read_answers_nothing_has_stalled() {
        let mut tpm = Fake::new(&[(SHA256, 24)]);
        tpm.reads = Reads::Nothing;
        assert_eq!(measure(&mut tpm), Err(TpmError::Stalled));
    }

    #[test]
    fn a_register_not_asked_for_is_refused() {
        // The first read answers register 0 as asked; the second answers it
        // again, which was no longer asked for.
        let mut tpm = Fake::new(&[(SHA256, 24)]);
        tpm.reads = Reads::Repeating;
        assert_eq!(measure(&mut tpm), Err(TpmError::Malformed));
    }

    #[test]
    fn a_value_that_is_not_a_digest_of_its_bank_is_refused() {
        let mut tpm = Fake::new(&[(SHA256, 24)]);
        tpm.reads = Reads::Short;
        assert_eq!(measure(&mut tpm), Err(TpmError::Malformed));
    }

    #[test]
    fn a_refused_read_is_reported_with_its_code() {
        let mut tpm = Fake::new(&[(SHA256, 24)]);
        tpm.reads = Reads::Refusing;
        assert_eq!(measure(&mut tpm), Err(TpmError::Refused { code: 0x101 }));
    }

    #[test]
    fn a_bank_of_digests_that_cannot_be_sized_is_refused() {
        assert_eq!(
            measure(&mut Fake::new(&[(SHA256, 24), (0x001B, 24)])),
            Err(TpmError::UnknownAlgorithm { algorithm: 0x001B })
        );
    }

    #[test]
    fn another_property_in_place_of_the_startup_one_is_refused() {
        let mut tpm = Fake::new(&[(SHA256, 24)]);
        tpm.property = 0x202;
        assert_eq!(measure(&mut tpm), Err(TpmError::Malformed));
    }
}
