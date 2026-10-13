//! Addresses as a host controller sees them, and the memory behind them.
//!
//! A controller reaches memory by putting addresses on the bus, and nothing
//! guarantees those are the addresses the processor or the guest would use for
//! the same bytes: an IOMMU in front of the controller translates them. So an
//! address a controller is given or hands back is a type of its own, and
//! converting between it and any other kind of address is this module's
//! business alone.
//!
//! What the hypervisor reads or writes on a controller's behalf — a ring the
//! guest built for it, an event it is owed — it reaches through a
//! [`DmaSpace`]: memory as the controller would reach it, addressed by
//! [`Iova`].
//!
//! # Invariants
//!
//! - A naturally aligned access of one, two, four or eight bytes through a
//!   [`DmaSpace`] is indivisible, so a controller writing the same memory at
//!   the same time is seen either before or after its write, never halfway.
//! - A TRB is read in the order its producer is required to write it in reverse
//!   (xHCI §4.9.2): the half holding its Cycle bit first, the other after. A
//!   TRB whose Cycle bit was seen is therefore seen whole.

use core::{
    fmt,
    sync::atomic::{Ordering, fence},
};

use thiserror::Error;

use crate::layout::Trb;

/// An address as a host controller puts it on the bus.
///
/// It is the only kind of address written into a controller's registers or
/// into a structure a controller reads, and the only kind read out of a
/// structure a guest built for one. The machine has no IOMMU in front of its
/// controllers today, so an `Iova` names the same byte as the system physical
/// address of the same value, which is in turn the guest's physical address;
/// keeping it a type of its own is what leaves one place to change when that
/// stops being true.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct Iova(u64);

impl Iova {
    /// The address `address` on a controller's bus.
    #[must_use]
    pub const fn new(address: u64) -> Self {
        Self(address)
    }

    /// The address as the integer a controller is given.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// The address `bytes` further on, unless that is past the end of the
    /// address space.
    #[must_use]
    pub const fn checked_add(self, bytes: u64) -> Option<Self> {
        match self.0.checked_add(bytes) {
            Some(address) => Some(Self(address)),
            None => None,
        }
    }
}

impl fmt::LowerHex for Iova {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::LowerHex::fmt(&self.0, f)
    }
}

/// Bytes in a TRB.
const TRB_BYTES: usize = size_of::<Trb>();

/// Bytes in each of the two halves a TRB is read in.
const QWORD: usize = size_of::<u64>();

/// Memory as a host controller reaches it.
///
/// Every access names its memory by [`Iova`]. An implementation must make a
/// naturally aligned access of one, two, four or eight bytes indivisible:
/// that is what the TRB accessors are built on.
pub trait DmaSpace {
    /// Copies `into.len()` bytes from `at`.
    ///
    /// # Errors
    ///
    /// [`DmaError::NotRam`] naming the first address of the range that is not
    /// memory a controller may be let reach, or [`DmaError::Range`] if the
    /// range runs off the end of the address space.
    fn read(&self, at: Iova, into: &mut [u8]) -> Result<(), DmaError>;

    /// Copies `from` to `at`, or nothing if any of the range may not be
    /// written.
    ///
    /// # Errors
    ///
    /// As [`DmaSpace::read`], and [`DmaError::Unwritable`] naming the first
    /// address of the range that may not be written.
    fn write(&self, at: Iova, from: &[u8]) -> Result<(), DmaError>;

    /// The little-endian Dword at `at`, read with one access.
    ///
    /// # Errors
    ///
    /// As [`DmaSpace::read`], and [`DmaError::Unaligned`] unless `at` is a
    /// multiple of four.
    fn read_u32(&self, at: Iova) -> Result<u32, DmaError> {
        let mut bytes = [0; size_of::<u32>()];
        self.read(aligned(at, bytes.len())?, &mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }

    /// The little-endian Qword at `at`, read with one access.
    ///
    /// # Errors
    ///
    /// As [`DmaSpace::read`], and [`DmaError::Unaligned`] unless `at` is a
    /// multiple of eight.
    fn read_u64(&self, at: Iova) -> Result<u64, DmaError> {
        let mut bytes = [0; QWORD];
        self.read(aligned(at, bytes.len())?, &mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }

    /// The TRB at `at`, as its producer had published it.
    ///
    /// The upper half, holding Dword 3 and so the Cycle bit, is read first,
    /// and the lower half after it. A producer writes Dword 3 last (xHCI
    /// §4.9.2), so whatever Cycle bit this reads, the rest of the TRB it
    /// returns was written no earlier than that bit.
    ///
    /// # Errors
    ///
    /// As [`DmaSpace::read`], and [`DmaError::Unaligned`] unless `at` is a
    /// multiple of sixteen, as every TRB is (xHCI §6.4).
    fn read_trb(&self, at: Iova) -> Result<Trb, DmaError> {
        let at = aligned(at, TRB_BYTES)?;
        let mut bytes = [0; TRB_BYTES];
        let (low, high) = bytes.split_at_mut(QWORD);
        self.read(upper_half(at)?, high)?;
        // The loads themselves are kept in order by the processor; this keeps
        // them in order through the compiler as well.
        fence(Ordering::Acquire);
        self.read(at, low)?;
        Ok(Trb::from_le_bytes(bytes))
    }
}

/// Why memory could not be reached as a controller reaches it.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum DmaError {
    /// The address is not memory a controller may be let reach: a device, a
    /// hole, or the hypervisor's own memory.
    #[error("{iova:#x} is not memory a controller may reach")]
    NotRam {
        /// The first address of the access that is not.
        iova: Iova,
    },
    /// The access runs off the end of the address space, or of the buffer it
    /// was made to.
    #[error("{bytes:#x} bytes from {iova:#x} leave the memory they were made to")]
    Range {
        /// Where the access began.
        iova: Iova,
        /// How long it was.
        bytes: u64,
    },
    /// The address may be read but not written.
    #[error("{iova:#x} may not be written")]
    Unwritable {
        /// The first address of the access that may not be written.
        iova: Iova,
    },
    /// The address is not aligned for the access made to it.
    #[error("{iova:#x} is not aligned for an access of {bytes} bytes")]
    Unaligned {
        /// Where the access began.
        iova: Iova,
        /// The alignment the access needs.
        bytes: u64,
    },
}

/// `at`, if it is a multiple of `bytes`.
fn aligned(at: Iova, bytes: usize) -> Result<Iova, DmaError> {
    let bytes = bytes as u64;
    if at.as_u64().is_multiple_of(bytes) {
        Ok(at)
    } else {
        Err(DmaError::Unaligned { iova: at, bytes })
    }
}

/// Where the upper half of the TRB at `at` begins.
fn upper_half(at: Iova) -> Result<Iova, DmaError> {
    at.checked_add(QWORD as u64).ok_or(DmaError::Range {
        iova: at,
        bytes: TRB_BYTES as u64,
    })
}

#[cfg(test)]
pub(crate) use self::testing::TestMemory;

#[cfg(test)]
mod testing {
    //! Memory for host tests: sparse, made of pages declared one range at a
    //! time, and able to fail on demand.

    extern crate std;

    use alloc::{boxed::Box, collections::BTreeMap};
    use std::sync::Mutex;

    use super::{DmaError, DmaSpace, Iova};

    /// Bytes in a page of test memory.
    const PAGE: usize = 4096;

    /// One page of test memory.
    struct Page {
        /// What it holds.
        bytes: Box<[u8; PAGE]>,
        /// Whether it may be written.
        writable: bool,
    }

    /// Memory standing in for what a controller reaches.
    ///
    /// Only pages declared with [`TestMemory::ram`] exist; every other address
    /// is [`DmaError::NotRam`]. Each access holds the whole memory for its
    /// duration, so every access is indivisible, aligned or not.
    pub(crate) struct TestMemory {
        /// The pages, by the address of their first byte.
        pages: Mutex<BTreeMap<u64, Page>>,
    }

    impl TestMemory {
        /// Memory with nothing in it.
        pub(crate) fn new() -> Self {
            Self {
                pages: Mutex::new(BTreeMap::new()),
            }
        }

        /// Makes every page of a range writable memory, zeroing the pages that
        /// were not memory before.
        pub(crate) fn ram(&self, at: Iova, bytes: u64) {
            let mut pages = self.pages.lock().expect("test memory");
            for page in pages_of(at, bytes) {
                pages
                    .entry(page)
                    .or_insert_with(|| Page {
                        bytes: Box::new([0; PAGE]),
                        writable: true,
                    })
                    .writable = true;
            }
        }

        /// Makes every page of a range that is memory read-only.
        pub(crate) fn read_only(&self, at: Iova, bytes: u64) {
            let mut pages = self.pages.lock().expect("test memory");
            for page in pages_of(at, bytes) {
                if let Some(page) = pages.get_mut(&page) {
                    page.writable = false;
                }
            }
        }

        /// Makes every page of a range something other than memory.
        pub(crate) fn remove(&self, at: Iova, bytes: u64) {
            let mut pages = self.pages.lock().expect("test memory");
            for page in pages_of(at, bytes) {
                pages.remove(&page);
            }
        }

        /// Runs `access` over each piece of a range that one page holds,
        /// after checking that every page of it exists and, for a write, may
        /// be written.
        fn each(
            &self,
            at: Iova,
            bytes: usize,
            write: bool,
            mut access: impl FnMut(&mut [u8; PAGE], usize, core::ops::Range<usize>),
        ) -> Result<(), DmaError> {
            let length = bytes as u64;
            let end = at.as_u64().checked_add(length).ok_or(DmaError::Range {
                iova: at,
                bytes: length,
            })?;
            let mut pages = self.pages.lock().expect("test memory");
            for page in pages_of(at, length) {
                let first = Iova::new(page.max(at.as_u64()));
                match pages.get(&page) {
                    None => return Err(DmaError::NotRam { iova: first }),
                    Some(page) if write && !page.writable => {
                        return Err(DmaError::Unwritable { iova: first });
                    }
                    Some(_) => {}
                }
            }
            for page in pages_of(at, length) {
                let start = page.max(at.as_u64());
                let stop = (page + PAGE as u64).min(end);
                let done = usize::try_from(start - at.as_u64()).expect("a host length");
                let within = usize::try_from(start - page).expect("a page offset")
                    ..usize::try_from(stop - page).expect("a page offset");
                let page = pages.get_mut(&page).expect("checked above");
                access(&mut page.bytes, done, within);
            }
            Ok(())
        }
    }

    impl DmaSpace for TestMemory {
        fn read(&self, at: Iova, into: &mut [u8]) -> Result<(), DmaError> {
            self.each(at, into.len(), false, |page, done, within| {
                let piece = &page[within];
                into[done..done + piece.len()].copy_from_slice(piece);
            })
        }

        fn write(&self, at: Iova, from: &[u8]) -> Result<(), DmaError> {
            self.each(at, from.len(), true, |page, done, within| {
                let piece = &mut page[within];
                let length = piece.len();
                piece.copy_from_slice(&from[done..done + length]);
            })
        }
    }

    /// The first byte of every page a range touches.
    fn pages_of(at: Iova, bytes: u64) -> impl Iterator<Item = u64> {
        let page = PAGE as u64;
        let first = at.as_u64() / page * page;
        let end = at.as_u64().saturating_add(bytes);
        (first..end).step_by(PAGE)
    }
}

#[cfg(test)]
mod tests {
    //! The accessors every [`DmaSpace`] has, over [`TestMemory`].

    use super::{DmaError, DmaSpace, Iova, TestMemory};
    use crate::layout::{Trb, TrbType};

    /// A page of test memory, at 10000h.
    fn memory() -> TestMemory {
        let memory = TestMemory::new();
        memory.ram(Iova::new(0x1_0000), 0x1000);
        memory
    }

    /// A TRB with a distinct value in every field.
    fn trb() -> Trb {
        Trb::new()
            .with_parameter(0x0123_4567_89AB_CDEF)
            .with_status(0xFEDC_BA98)
            .with_cycle_bit(true)
            .with_trb_type(TrbType::Normal.into())
    }

    #[test]
    fn a_trb_reads_back_as_written() {
        let memory = memory();
        let at = Iova::new(0x1_0010);
        memory.write(at, &trb().to_le_bytes()).expect("write");
        assert_eq!(memory.read_trb(at), Ok(trb()));
    }

    #[test]
    fn dwords_and_qwords_read_little_endian() {
        let memory = memory();
        let at = Iova::new(0x1_0008);
        memory.write(at, &[1, 2, 3, 4, 5, 6, 7, 8]).expect("write");
        assert_eq!(memory.read_u32(at), Ok(0x0403_0201));
        assert_eq!(memory.read_u64(at), Ok(0x0807_0605_0403_0201));
    }

    #[test]
    fn a_misaligned_access_is_refused() {
        let memory = memory();
        let unaligned = |at, bytes| DmaError::Unaligned {
            iova: Iova::new(at),
            bytes,
        };
        assert_eq!(
            memory.read_u32(Iova::new(0x1_0002)),
            Err(unaligned(0x1_0002, 4))
        );
        assert_eq!(
            memory.read_u64(Iova::new(0x1_0004)),
            Err(unaligned(0x1_0004, 8))
        );
        assert_eq!(
            memory.read_trb(Iova::new(0x1_0008)),
            Err(unaligned(0x1_0008, 16))
        );
    }

    #[test]
    fn memory_vanishing_under_a_walk_is_reported_where_it_vanished() {
        let memory = TestMemory::new();
        memory.ram(Iova::new(0x2_0000), 0x2000);
        let mut trbs = (0..0x200).map(|index| Iova::new(0x2_0000 + index * 16));
        for at in trbs.clone() {
            memory.write(at, &trb().to_le_bytes()).expect("write");
        }
        memory.remove(Iova::new(0x2_1000), 0x1000);
        let walked: Result<usize, DmaError> = trbs.try_fold(0, |read, at| {
            memory.read_trb(at)?;
            Ok(read + 1)
        });
        // The first TRB past the hole is refused at its upper half, which is
        // read first.
        assert_eq!(
            walked,
            Err(DmaError::NotRam {
                iova: Iova::new(0x2_1008)
            })
        );
    }

    #[test]
    fn an_access_straddling_into_a_hole_names_the_hole() {
        let memory = memory();
        let mut into = [0; 8];
        assert_eq!(
            memory.read(Iova::new(0x1_0FFC), &mut into),
            Err(DmaError::NotRam {
                iova: Iova::new(0x1_1000)
            })
        );
    }

    #[test]
    fn a_refused_write_writes_nothing() {
        let memory = TestMemory::new();
        memory.ram(Iova::new(0x1_0000), 0x2000);
        memory.read_only(Iova::new(0x1_1000), 0x1000);
        assert_eq!(
            memory.write(Iova::new(0x1_0FF8), &[0xFF; 16]),
            Err(DmaError::Unwritable {
                iova: Iova::new(0x1_1000)
            })
        );
        assert_eq!(memory.read_u64(Iova::new(0x1_0FF8)), Ok(0));
    }

    #[test]
    fn an_access_past_the_end_of_the_address_space_is_a_range_error() {
        let memory = memory();
        let at = Iova::new(u64::MAX - 7);
        assert_eq!(
            memory.read(at, &mut [0; 16]),
            Err(DmaError::Range {
                iova: at,
                bytes: 16
            })
        );
    }
}
