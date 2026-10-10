//! A selection of platform configuration registers, one bank at a time:
//! `TPML_PCR_SELECTION`.
//!
//! The same structure says which registers a TPM has, which a read asks for,
//! and which a read answered; this driver reads the first, writes the second
//! and checks the third against it.

use alloc::vec::Vec;

use crate::{
    TpmError,
    command::{Reader, Writer},
};

/// A hash algorithm, as the TPM names it: `TPM_ALG_ID`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Algorithm(u16);

impl Algorithm {
    /// Bytes of a digest of this algorithm, or `None` for an algorithm this
    /// driver does not know.
    pub(crate) const fn digest_bytes(self) -> Option<u16> {
        match self.0 {
            // SHA-1.
            0x0004 => Some(20),
            // SHA-256, SM3-256 and SHA3-256.
            0x000B | 0x0012 | 0x0027 => Some(32),
            // SHA-384 and SHA3-384.
            0x000C | 0x0028 => Some(48),
            // SHA-512 and SHA3-512.
            0x000D | 0x0029 => Some(64),
            _ => None,
        }
    }

    /// The algorithm's identifier.
    pub(crate) const fn id(self) -> u16 {
        self.0
    }
}

/// One bank's registers: `TPMS_PCR_SELECTION`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Bank {
    /// The bank's hash algorithm.
    hash: Algorithm,
    /// A bit per register, register 0 the lowest bit of the first byte.
    select: Vec<u8>,
}

impl Bank {
    /// The registers selected, lowest first.
    fn registers(&self) -> impl Iterator<Item = usize> + '_ {
        self.select.iter().enumerate().flat_map(|(index, byte)| {
            (0..8)
                .filter(move |bit| byte & (1 << bit) != 0)
                .map(move |bit| index * 8 + bit)
        })
    }
}

/// Registers of every bank.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Selection {
    banks: Vec<Bank>,
}

impl Selection {
    /// Reads a selection.
    ///
    /// # Errors
    ///
    /// [`TpmError::Malformed`] if the response ends inside it.
    pub(crate) fn unmarshal(reader: &mut Reader<'_>) -> Result<Self, TpmError> {
        let count = reader.u32()?;
        let banks = (0..count)
            .map(|_| {
                let hash = Algorithm(reader.u16()?);
                let size = reader.u8()?;
                let select = reader.bytes(usize::from(size))?.to_vec();
                Ok(Bank { hash, select })
            })
            .collect::<Result<_, TpmError>>()?;
        Ok(Self { banks })
    }

    /// Writes the selection.
    pub(crate) fn marshal(&self, writer: &mut Writer) {
        // Every selection was read with a 32-bit count of banks and an 8-bit
        // size for each, and none is ever grown, so both fit again.
        writer.u32(u32::try_from(self.banks.len()).unwrap_or(u32::MAX));
        for bank in &self.banks {
            writer.u16(bank.hash.0);
            writer.u8(u8::try_from(bank.select.len()).unwrap_or(u8::MAX));
            writer.bytes(&bank.select);
        }
    }

    /// The selection, marshalled on its own.
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        self.marshal(&mut writer);
        writer.into_bytes()
    }

    /// Each register selected, as its bank's algorithm and its index, in the
    /// order a read answers them: bank by bank as listed, lowest register
    /// first.
    pub(crate) fn registers(&self) -> impl Iterator<Item = (Algorithm, usize)> + '_ {
        self.banks
            .iter()
            .flat_map(|bank| bank.registers().map(move |register| (bank.hash, register)))
    }

    /// Whether no register is selected.
    pub(crate) fn is_empty(&self) -> bool {
        self.registers().next().is_none()
    }

    /// Whether every register `other` selects is selected here too.
    pub(crate) fn contains(&self, other: &Self) -> bool {
        other
            .registers()
            .all(|(hash, register)| self.selects(hash, register))
    }

    /// Unselects every register `other` selects.
    pub(crate) fn remove(&mut self, other: &Self) {
        for (hash, register) in other.registers() {
            for bank in self.banks.iter_mut().filter(|bank| bank.hash == hash) {
                if let Some(byte) = bank.select.get_mut(register / 8) {
                    *byte &= !(1 << (register % 8));
                }
            }
        }
    }

    /// The first algorithm with registers selected whose digests this driver
    /// cannot size, if there is one.
    pub(crate) fn unknown(&self) -> Option<Algorithm> {
        self.banks
            .iter()
            .find(|bank| bank.hash.digest_bytes().is_none() && bank.registers().next().is_some())
            .map(|bank| bank.hash)
    }

    /// Whether `register` of the bank of `hash` is selected.
    fn selects(&self, hash: Algorithm, register: usize) -> bool {
        self.banks.iter().any(|bank| {
            bank.hash == hash
                && bank
                    .select
                    .get(register / 8)
                    .is_some_and(|byte| byte & (1 << (register % 8)) != 0)
        })
    }
}

#[cfg(test)]
mod tests {
    //! Selections built by hand, against their bytes and each other.

    use alloc::{vec, vec::Vec};

    use super::{Algorithm, Bank, Selection};
    use crate::command::Reader;

    /// SHA-1.
    const SHA1: Algorithm = Algorithm(0x0004);

    /// SHA-256.
    const SHA256: Algorithm = Algorithm(0x000B);

    /// A selection of `banks`.
    fn selection(banks: &[(Algorithm, &[u8])]) -> Selection {
        Selection {
            banks: banks
                .iter()
                .map(|(hash, select)| Bank {
                    hash: *hash,
                    select: select.to_vec(),
                })
                .collect(),
        }
    }

    #[test]
    fn a_selection_reads_back_what_it_writes() {
        let both = selection(&[(SHA1, &[0xFF, 0xFF, 0xFF]), (SHA256, &[0x01, 0, 0x80])]);
        let bytes = both.to_bytes();
        assert_eq!(
            bytes,
            [
                0, 0, 0, 2, 0, 0x04, 3, 0xFF, 0xFF, 0xFF, 0, 0x0B, 3, 0x01, 0, 0x80
            ]
        );
        let mut reader = Reader::new(&bytes);
        assert_eq!(Selection::unmarshal(&mut reader), Ok(both));
        assert_eq!(reader.end(), Ok(()));
    }

    #[test]
    fn registers_come_bank_by_bank_lowest_first() {
        let both = selection(&[(SHA256, &[0x81, 0x02]), (SHA1, &[0x10])]);
        assert_eq!(
            both.registers().collect::<Vec<_>>(),
            vec![(SHA256, 0), (SHA256, 7), (SHA256, 9), (SHA1, 4)]
        );
    }

    #[test]
    fn removing_what_was_read_leaves_the_rest() {
        let mut left = selection(&[(SHA1, &[0xFF, 0x01]), (SHA256, &[0x0F])]);
        let read = selection(&[(SHA1, &[0xF0, 0x01])]);
        assert!(left.contains(&read));
        left.remove(&read);
        assert_eq!(left, selection(&[(SHA1, &[0x0F, 0]), (SHA256, &[0x0F])]));
        assert!(!left.contains(&read));
        left.remove(&selection(&[(SHA1, &[0x0F]), (SHA256, &[0x0F])]));
        assert!(left.is_empty());
    }

    #[test]
    fn a_register_of_another_bank_is_not_contained() {
        let sha1 = selection(&[(SHA1, &[0x01])]);
        assert!(!sha1.contains(&selection(&[(SHA256, &[0x01])])));
        assert!(!sha1.contains(&selection(&[(SHA1, &[0, 0x01])])));
        assert!(sha1.contains(&Selection::default()));
    }

    #[test]
    fn only_an_unknown_bank_with_registers_is_unknown() {
        let sm2 = Algorithm(0x001B);
        assert_eq!(
            selection(&[(SHA1, &[1]), (sm2, &[0, 0, 0])]).unknown(),
            None
        );
        assert_eq!(
            selection(&[(SHA1, &[1]), (sm2, &[0, 1, 0])]).unknown(),
            Some(sm2)
        );
    }
}
