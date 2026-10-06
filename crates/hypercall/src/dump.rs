//! What every debugging dump after the first has in common: a header that says
//! what the buffer holds and which of its sections the host filled in, and the
//! one question a reader asks of it before reading anything else.
//!
//! The header comes first in every dump and is written *last* by the host, so
//! a reader that finds the magic knows every section the header claims is
//! really there — and one that does not knows the call wrote nothing, which a
//! refused call never does.

use crate::{Mismatch, VERSION};

/// A dump this interface answers a command with.
///
/// Implemented for the `#[repr(C)]` structures a command writes whole into the
/// caller's buffer, each of which begins with a [`DumpHeader`] and is a
/// padding-free run of unsigned integers, so that every bit pattern of one is a
/// value of it.
pub trait Dump: Sized {
    /// The flag word naming which of this dump's sections hold anything.
    type Present: Copy;

    /// Identifies a written dump of this kind, legible in a hex dump of the
    /// buffer.
    const MAGIC: u64;

    /// The dump's header.
    fn header(&self) -> &DumpHeader<Self::Present>;

    /// Whether this holds a dump this build of the ABI can read.
    ///
    /// Asked after a served call and before anything else is read out of the
    /// buffer, for the same three reasons a buffer can hold something that is
    /// not this: nothing at all, a dump from a host built against another
    /// version, and one of a different size than this reader compiled against.
    ///
    /// # Errors
    ///
    /// [`Mismatch::Magic`] for a buffer no host wrote this dump into,
    /// [`Mismatch::Version`] for a version this build does not read, or
    /// [`Mismatch::Size`] for the same version at a different size.
    fn validate(&self) -> Result<(), Mismatch> {
        let header = self.header();
        if header.magic != Self::MAGIC {
            return Err(Mismatch::Magic {
                magic: header.magic,
            });
        }
        if header.version != u32::from(VERSION) {
            return Err(Mismatch::Version {
                found: header.version,
            });
        }
        let expected = bytes::<Self>();
        if header.bytes != expected {
            return Err(Mismatch::Size {
                found: header.bytes,
                expected,
            });
        }
        Ok(())
    }
}

/// What a dump is, which processor answered it, and which of its sections the
/// host filled in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct DumpHeader<P> {
    /// The dump's own [`Dump::MAGIC`]. First, so that a reader can tell a
    /// written buffer from its own zeroes before trusting anything else in it.
    pub magic: u64,
    /// Which of the dump's sections the host filled in. A clear bit is not a
    /// section of zeroes: it says the host could not read that part of the
    /// machine, and a reader must say so rather than report the zeroes.
    pub present: P,
    /// The [`VERSION`] of the interface the host that wrote this implements.
    pub version: u32,
    /// `size_of` the dump as the host saw it.
    pub bytes: u32,
    /// Where the processor that answered sits in the roster firmware
    /// published, or [`UNKNOWN`].
    pub cpu_index: u32,
    /// The identifier its interrupt controller answers to, or [`UNKNOWN`].
    pub apic_id: u32,
    /// The privilege level the caller made the call at, at whichever level of
    /// guest the caller runs.
    pub cpl: u32,
    /// How many processors the machine's roster describes, or [`UNKNOWN`].
    pub processors: u32,
}

impl<P> DumpHeader<P> {
    /// The header for a dump `D` naming the sections in `present`, answered on
    /// the processor at `cpu_index` with controller `apic_id` of `processors`,
    /// for a caller at `cpl`.
    #[must_use]
    pub fn new<D: Dump<Present = P>>(
        present: P,
        cpu_index: u32,
        apic_id: u32,
        cpl: u32,
        processors: u32,
    ) -> Self {
        Self {
            magic: D::MAGIC,
            present,
            version: u32::from(VERSION),
            bytes: bytes::<D>(),
            cpu_index,
            apic_id,
            cpl,
            processors,
        }
    }
}

/// What a header field that names a processor or a count holds where the host
/// could not read it.
///
/// No machine has this many processors, and no count a header carries comes
/// near it, so it cannot be mistaken for a value — where zero would be the
/// first processor.
pub const UNKNOWN: u32 = u32::MAX;

/// `size_of::<D>()` as a header carries it.
fn bytes<D>() -> u32 {
    // Saturating rather than truncating: every dump is held to a few kilobytes
    // by the assertions beside it, so the saturation is unreachable, and a
    // size that did not fit would then be refused as a mismatch rather than
    // read as a different size.
    u32::try_from(size_of::<D>()).unwrap_or(u32::MAX)
}
