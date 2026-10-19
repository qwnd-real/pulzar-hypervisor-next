//! The guest's memory, read and written through the hypervisor.
//!
//! Each call moves at most [`MAX_TRANSFER`] bytes and may stop short at a hole
//! in the memory it was asked to move, so a request for more is made in as many
//! calls as it takes, and a request that reaches a hole is answered with what
//! came before it and the reason it ended.

use std::fmt::Write as _;

use anyhow::{Result, bail};
use hypercall::{Answer, MAX_TRANSFER, MemorySpace, Status};

/// What kind of address a transfer names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Address {
    /// A physical address in the space asked for.
    Physical,
    /// A linear address, walked through the page tables `root` names, or the
    /// caller's own where it is zero.
    Linear {
        /// The page tables, as `CR3` holds them.
        root: u64,
    },
}

/// What a read came back with.
#[derive(Debug)]
pub(crate) struct Fetched {
    /// The bytes read, from the start of the range.
    pub(crate) bytes: Vec<u8>,
    /// Why the range was not read to its end, where it was not.
    pub(crate) stopped: Option<Status>,
}

/// Reads `length` bytes at `address`.
///
/// # Errors
///
/// Where the first byte could not be read, or something that is not the
/// hypervisor answered.
pub(crate) fn fetch(
    space: MemorySpace,
    kind: Address,
    address: u64,
    length: u64,
) -> Result<Fetched> {
    let mut bytes = Vec::new();
    let mut stopped = None;
    while (bytes.len() as u64) < length {
        let at = address.wrapping_add(bytes.len() as u64);
        let wanted = (length - bytes.len() as u64).min(MAX_TRANSFER);
        let mut chunk = vec![0; usize::try_from(wanted)?];
        let moved = match kind {
            Address::Physical => hypercall::read_gpa(space, at, &mut chunk),
            Address::Linear { root } => hypercall::read_gva(space, root, at, &mut chunk),
        };
        match moved.answer {
            Answer::Status(Status::Ok) if moved.bytes > 0 => {
                bytes.extend_from_slice(&chunk[..usize::try_from(moved.bytes)?]);
            }
            Answer::Status(status) if !bytes.is_empty() => {
                stopped = Some(status);
                break;
            }
            answer => return refused("read", at, answer),
        }
    }
    Ok(Fetched { bytes, stopped })
}

/// Writes `bytes` at `address`.
///
/// # Errors
///
/// Where the first byte could not be written, or something that is not the
/// hypervisor answered; and where a later one could not, with how many were.
pub(crate) fn store(space: MemorySpace, kind: Address, address: u64, bytes: &[u8]) -> Result<()> {
    let mut written = 0;
    while written < bytes.len() {
        let at = address.wrapping_add(written as u64);
        let end = bytes.len().min(written + usize::try_from(MAX_TRANSFER)?);
        let chunk = &bytes[written..end];
        let moved = match kind {
            Address::Physical => hypercall::write_gpa(space, at, chunk),
            Address::Linear { root } => hypercall::write_gva(space, root, at, chunk),
        };
        match moved.answer {
            Answer::Status(Status::Ok) if moved.bytes > 0 => {
                written += usize::try_from(moved.bytes)?;
            }
            Answer::Status(status) if written > 0 => {
                bail!("stopped after {written} of {} bytes: {status}", bytes.len());
            }
            answer => return refused("write", at, answer),
        }
    }
    Ok(())
}

/// Reads one byte of physical memory.
///
/// # Errors
///
/// As [`fetch`].
pub(crate) fn byte(space: MemorySpace, address: u64) -> Result<u8> {
    fetch(space, Address::Physical, address, 1)?
        .bytes
        .first()
        .copied()
        .ok_or_else(|| anyhow::anyhow!("the byte at {address:#x} could not be read"))
}

/// Where a linear address is, and how far the same mapping goes on.
///
/// # Errors
///
/// Where the address is not mapped, or something that is not the hypervisor
/// answered.
pub(crate) fn translate(space: MemorySpace, root: u64, address: u64) -> Result<(u64, u64)> {
    let translated = hypercall::translate_gva(space, root, address);
    match translated.answer {
        Answer::Status(Status::Ok) => Ok((translated.address, translated.contiguous)),
        answer => refused("translate", address, answer),
    }
}

/// The error a refused call is.
fn refused<T>(what: &str, address: u64, answer: Answer) -> Result<T> {
    match answer {
        Answer::Status(Status::Denied) => bail!(
            "the hypervisor will not {what} {address:#x} there: its image is not built with \
             trusted-guest"
        ),
        Answer::Status(status) => bail!("the hypervisor refused to {what} {address:#x}: {status}"),
        Answer::Unknown(word) => bail!(
            "something intercepted the call and answered {word:#018x}, which is not a status \
             this interface defines — this is probably not a pulzar guest"
        ),
    }
}

/// Bytes as rows of sixteen: the address, the bytes in hex, and the bytes as
/// text where they are.
pub(crate) fn hexdump(base: u64, bytes: &[u8]) -> String {
    let mut dump = String::new();
    for (row, chunk) in bytes.chunks(16).enumerate() {
        let at = base.wrapping_add(row as u64 * 16);
        let _ = write!(dump, "{at:016x} ");
        for column in 0..16 {
            match chunk.get(column) {
                Some(byte) => {
                    let _ = write!(dump, " {byte:02x}");
                }
                None => dump.push_str("   "),
            }
            if column == 7 {
                dump.push(' ');
            }
        }
        dump.push_str("  |");
        dump.extend(chunk.iter().map(|&byte| {
            if byte.is_ascii_graphic() || byte == b' ' {
                char::from(byte)
            } else {
                '.'
            }
        }));
        dump.push_str("|\n");
    }
    dump
}

#[cfg(test)]
mod tests {
    //! How bytes are shown.

    use super::hexdump;

    #[test]
    fn rows_of_sixteen_with_the_address_the_row_begins_at() {
        let bytes: Vec<u8> = (0x40..0x55).collect();
        let dump = hexdump(0x1000, &bytes);
        let rows: Vec<&str> = dump.lines().collect();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].starts_with("0000000000001000  40 41 42 43 44 45 46 47  48"));
        assert!(rows[0].ends_with("|@ABCDEFGHIJKLMNO|"));
        assert!(rows[1].starts_with("0000000000001010  50 51 52 53 54"));
        assert!(rows[1].ends_with("|PQRST|"));
    }

    #[test]
    fn bytes_that_are_not_text_are_dots() {
        assert!(hexdump(0, &[0, 0x7F, 0xFF, b'a']).ends_with("|...a|\n"));
    }

    #[test]
    fn nothing_is_nothing() {
        assert_eq!(hexdump(0, &[]), "");
    }
}
