//! Linear window onto physical memory.
//!
//! One contiguous high-half range covers physical `0..size`, so any physical
//! address inside it can be read or written by adding a constant. That is what
//! it is for — quick reads and in-place edits of arbitrary physical memory —
//! and it is deliberately *not* how memory that gets used repeatedly should be
//! reached: those want a real mapping with their own protection and cache type,
//! from `AddressSpace::map_physical`. The direct map starts read-write,
//! no-execute and write-back; selected ranges can later become read-only.
//!
//! It covers RAM and nothing else. Device apertures are excluded on both
//! counts: they can sit terabytes above the last byte of RAM, so reaching them
//! would cost page tables proportional to the gap, and a cached, always-present
//! window is the wrong way to touch device registers in the first place.
//! Nothing here may be used to reach a device: a write-back alias of an
//! aperture is an architecturally conflicting memory type even if nothing ever
//! reads it.
//!
//! It is also load-bearing rather than a convenience. The page tables and the
//! allocator state live in the reserved chunk at whatever low physical address
//! firmware handed out, so once the firmware half of the address space is gone
//! the direct map is the only way left to reach them. This is why it is built
//! before anything else and why it never contains global entries: it has to
//! stay flushable.
//!
//! The same type also describes the *identity* relation firmware set up, which
//! is how the loader reaches page-table frames while it is still running under
//! firmware's address space and building ours.
//!
//! # Numeric reach is not membership
//!
//! [`DirectMap::size`] is how far the window's arithmetic goes, not a claim
//! that every address below it is RAM the window maps. The address space builds
//! the map from the memory ranges firmware described, so the holes between them
//! are absent from the page tables. An address inside a hole is one this type
//! will happily compute a virtual address for and the hardware will fault on,
//! which is the right order for those two things to happen in.
//!
//! # What the checks here do and do not cover
//!
//! Every accessor answers for a whole range rather than for where it starts: a
//! run beginning just below the top of the window ends above it, and a copy
//! that trusted the start alone would run off the end of the mapping into
//! whatever the next region is.
//!
//! Naturally aligned scalar reads and writes of 1, 2, 4, or 8 bytes are
//! indivisible. Misaligned words and doublewords contained in one aligned
//! quadword are also indivisible. Other copies can tear. These accesses use
//! opaque assembly, including the copy fallback: guest RAM can be shared with
//! processors using overlapping access widths, which Rust atomics forbid.
//! Shared guest RAM remains foreign memory, outside Rust allocations; only
//! raw pointers reach it and no ordinary Rust access or reference aliases it.
//! Assembly retains its memory effects so the compiler cannot cache or elide
//! accesses. It does not make races on Rust allocations valid.

use core::{arch::asm, ptr::NonNull};

use x86_64::{
    PhysAddr, VirtAddr,
    structures::paging::{PageSize, PageTable, PhysFrame, Size4KiB, mapper::PageTableFrameMapping},
};

use crate::{PagingError, as_u64, end_of};

/// A linear physical-to-virtual relation: `virt = base + phys`, valid for the
/// first `size` bytes of physical memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectMap {
    base: VirtAddr,
    size: u64,
}

impl DirectMap {
    /// A window at `base` covering physical `0..size`.
    ///
    /// # Errors
    ///
    /// [`PagingError::EmptyRegion`] for a window covering nothing, or
    /// [`PagingError::Arithmetic`] if the whole span `base..base + size` is not
    /// one run of canonical addresses. Only the base is given, so only checking
    /// the base is what would let a window be constructed whose far end is in
    /// the canonical hole — and every accessor below would then be validating
    /// against a top that does not exist.
    pub fn new(base: VirtAddr, size: u64) -> Result<Self, PagingError> {
        if size == 0 {
            return Err(PagingError::EmptyRegion);
        }
        crate::virt_at(base, size - 1, "the far end of a physical-memory window")?;
        Ok(Self { base, size })
    }

    /// The relation firmware's identity map provides, where a physical address
    /// *is* its virtual address.
    ///
    /// The size is the whole lower canonical half rather than a claim about how
    /// much firmware actually mapped: it only has to admit the chunk, and every
    /// address the loader reaches through it is one firmware just handed out.
    #[must_use]
    pub const fn identity() -> Self {
        Self {
            base: VirtAddr::zero(),
            size: 1 << 47,
        }
    }

    /// Virtual base of the window.
    #[must_use]
    pub const fn base(&self) -> VirtAddr {
        self.base
    }

    /// Bytes of physical memory the window covers.
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.size
    }

    /// Where `phys` is readable, or `None` if the window does not reach it.
    ///
    /// One address only. Anything with a length behind it wants
    /// [`DirectMap::reach`], which answers for the whole of it.
    #[must_use]
    pub fn virt(&self, phys: PhysAddr) -> Option<VirtAddr> {
        // Inside the window, which its construction proved one run of
        // canonical addresses: the sum neither wraps nor leaves the run, so
        // neither check an address's own addition makes could fail — and
        // neither is paid for, or left as a panic, on every access.
        (phys.as_u64() < self.size)
            .then(|| VirtAddr::new_truncate(self.base.as_u64().wrapping_add(phys.as_u64())))
    }

    /// Where a run of `len` bytes from `phys` begins, provided every byte of it
    /// is inside the window.
    ///
    /// # Errors
    ///
    /// [`PagingError::Unreachable`] if any byte of the range falls outside the
    /// window, including the case where the range's end is not a representable
    /// physical address.
    pub fn reach(&self, phys: PhysAddr, len: u64) -> Result<VirtAddr, PagingError> {
        let unreachable = PagingError::Unreachable {
            phys: phys.as_u64(),
            len,
        };
        // A zero-length run is inside any window that reaches its start, and is
        // the only case where the last byte is not a byte of the run.
        let end =
            end_of(phys.as_u64(), len, "the end of a physical range").map_err(|_| unreachable)?;
        if end > self.size {
            return Err(unreachable);
        }
        self.virt(phys).ok_or(unreachable)
    }

    /// Where `phys` is readable, as a pointer to `T`.
    ///
    /// Valid for a whole `T`, not merely for its first byte: a structure
    /// starting inside the window can end outside it, and a reference formed
    /// from such a pointer is invalid however it is used.
    ///
    /// # Errors
    ///
    /// [`PagingError::Unreachable`] if the window does not reach all of the
    /// value, or [`PagingError::BadPointer`] if `phys` is not aligned for `T`
    /// — an unaligned pointer into physical memory is always a mistake in the
    /// caller rather than something to paper over — or if `T` has no size, for
    /// which no address in physical memory means anything.
    pub fn ptr<T>(&self, phys: PhysAddr) -> Result<NonNull<T>, PagingError> {
        self.bytes_ptr::<T>(phys, size_of::<T>())
    }

    /// Where `phys` is readable, as a pointer aligned for `T` and valid for
    /// `bytes` bytes.
    ///
    /// What [`DirectMap::ptr`] is for a run whose length is not a type's size:
    /// an allocator's state region, a frame run, a copy destination.
    ///
    /// # Errors
    ///
    /// As [`DirectMap::ptr`], with `bytes` in place of the size of `T`. A zero
    /// `bytes` is refused for the same reason a zero-sized `T` is.
    pub fn bytes_ptr<T>(&self, phys: PhysAddr, bytes: usize) -> Result<NonNull<T>, PagingError> {
        let bad = PagingError::BadPointer {
            phys: phys.as_u64(),
            bytes,
        };
        if bytes == 0 || !phys.as_u64().is_multiple_of(align_of::<T>() as u64) {
            return Err(bad);
        }
        let virt = self.reach(phys, as_u64(bytes))?;
        NonNull::new(virt.as_mut_ptr::<T>()).ok_or(bad)
    }

    /// Copies `into.len()` bytes of physical memory out of the window.
    ///
    /// # Errors
    ///
    /// [`PagingError::Unreachable`] if any byte of the range falls outside the
    /// window. The whole range is checked, not just where it starts.
    ///
    /// # Safety
    ///
    /// The range must be RAM the caller is entitled to read — never a device
    /// aperture, which this window's write-back type would be a conflicting
    /// alias of — and none of it may overlap an incompatible live Rust
    /// reference. Concurrent writes are permitted only for foreign RAM outside
    /// Rust allocations, accessed exclusively through this opaque boundary or
    /// equivalent foreign-memory operations. These calls do not permit races
    /// on a Rust allocation, even after its references have expired.
    ///
    /// Naturally aligned scalar accesses of 1, 2, 4, or 8 bytes are
    /// indivisible, as are misaligned words and doublewords wholly within
    /// one aligned quadword. Other ranges may tear. Accesses preserve
    /// compiler-visible memory effects; hardware ordering follows cacheable
    /// x86 memory.
    pub unsafe fn read(&self, phys: PhysAddr, into: &mut [u8]) -> Result<(), PagingError> {
        if into.is_empty() {
            return Ok(());
        }
        let from = self.reach(phys, as_u64(into.len()))?;
        // A single MOV preserves every architectural scalar atomicity case.
        // Scalar operands contained in an aligned quadword cross no page, so
        // the memory views above preserve their full width in this slice.
        let scalar = match into.len() {
            BYTE_BYTES => {
                let value: u8;
                // SAFETY: `reach` covers this readable RAM byte and the caller
                // excludes incompatible Rust references. One byte MOV is atomic and
                // requires no write permission or typed reference to the RAM.
                unsafe {
                    asm!("mov {value}, byte ptr [{address}]", value = out(reg_byte) value,
                    address = in(reg) from.as_ptr::<u8>(), options(nostack, preserves_flags));
                }
                Some(u64::from(value))
            }
            WORD_BYTES => {
                let value: u16;
                // SAFETY: `reach` covers exactly these readable RAM bytes;
                // the caller excludes incompatible references and ordinary
                // racing accesses. MOV needs no writable or aligned reference.
                unsafe {
                    asm!("mov {value:x}, word ptr [{address}]", value = out(reg) value,
                    address = in(reg) from.as_ptr::<u8>(), options(nostack, preserves_flags));
                }
                Some(u64::from(value))
            }
            DWORD_BYTES => {
                let value: u32;
                // SAFETY: the caller permits reads of this complete RAM range
                // and excludes incompatible references and ordinary racing
                // accesses. The MOV reads no bytes outside the checked range.
                unsafe {
                    asm!("mov {value:e}, dword ptr [{address}]", value = out(reg) value,
                    address = in(reg) from.as_ptr::<u8>(), options(nostack, preserves_flags));
                }
                Some(u64::from(value))
            }
            QWORD_BYTES => {
                let value: u64;
                // SAFETY: `reach` covers exactly this readable RAM quadword;
                // the caller excludes incompatible references and ordinary
                // racing accesses. MOV needs no write permission or alignment.
                unsafe {
                    asm!("mov {value}, qword ptr [{address}]", value = out(reg) value,
                    address = in(reg) from.as_ptr::<u8>(), options(nostack, preserves_flags));
                }
                Some(value)
            }
            _ => None,
        };
        if let Some(value) = scalar {
            into.copy_from_slice(&value.to_le_bytes()[..into.len()]);
            return Ok(());
        }
        // SAFETY: `reach` proved every byte of the source lies inside the window,
        // so it is valid for `into.len()` bytes. The caller guarantees the range
        // is theirs to read and aliases no incompatible reference, which is what rules
        // out the destination overlapping it.
        unsafe { copy_foreign(from.as_ptr::<u8>(), into.as_mut_ptr(), into.len()) };
        Ok(())
    }

    /// Copies `from.len()` bytes of physical memory into the window.
    ///
    /// # Errors
    ///
    /// [`PagingError::Unreachable`] if any byte of the range falls outside the
    /// window.
    ///
    /// # Safety
    ///
    /// As [`DirectMap::read`], and the range must be memory the caller owns or
    /// is entitled to overwrite.
    pub unsafe fn write(&self, phys: PhysAddr, from: &[u8]) -> Result<(), PagingError> {
        if from.is_empty() {
            return Ok(());
        }
        let into = self.reach(phys, as_u64(from.len()))?;
        match from {
            [byte0] => {
                // SAFETY: the caller permits writes to this RAM byte and
                // excludes incompatible references and ordinary racing access.
                unsafe {
                    asm!("mov byte ptr [{address}], {value}",
                        address = in(reg) into.as_mut_ptr::<u8>(), value = in(reg_byte) *byte0,
                        options(nostack, preserves_flags));
                }
            }
            [byte0, byte1] => {
                let value = u16::from_le_bytes([*byte0, *byte1]);
                // SAFETY: `reach` covers these writable RAM bytes and the
                // caller excludes incompatible aliases. MOV forms no reference
                // and neither widens the access nor requires alignment.
                unsafe {
                    asm!("mov word ptr [{address}], {value:x}",
                        address = in(reg) into.as_mut_ptr::<u8>(), value = in(reg) value,
                        options(nostack, preserves_flags));
                }
            }
            [byte0, byte1, byte2, byte3] => {
                let value = u32::from_le_bytes([*byte0, *byte1, *byte2, *byte3]);
                // SAFETY: the caller permits writes to these four RAM bytes
                // and excludes incompatible aliases and ordinary racing access.
                // One MOV writes exactly the checked range.
                unsafe {
                    asm!("mov dword ptr [{address}], {value:e}",
                        address = in(reg) into.as_mut_ptr::<u8>(), value = in(reg) value,
                        options(nostack, preserves_flags));
                }
            }
            [byte0, byte1, byte2, byte3, byte4, byte5, byte6, byte7] => {
                let value = u64::from_le_bytes([
                    *byte0, *byte1, *byte2, *byte3, *byte4, *byte5, *byte6, *byte7,
                ]);
                // SAFETY: the caller permits writes to this RAM quadword and
                // excludes incompatible aliases and ordinary racing access.
                // The single MOV accesses exactly the range checked by `reach`.
                unsafe {
                    asm!("mov qword ptr [{address}], {value}",
                        address = in(reg) into.as_mut_ptr::<u8>(), value = in(reg) value,
                        options(nostack, preserves_flags));
                }
            }
            _ => {
                // SAFETY: both buffers are valid for the complete length,
                // `reach` checked the destination, and the caller excludes
                // overlapping buffers or incompatible Rust references.
                unsafe { copy_foreign(from.as_ptr(), into.as_mut_ptr::<u8>(), from.len()) };
            }
        }
        Ok(())
    }

    /// Replaces one aligned doubleword only if it still equals `old`.
    ///
    /// The comparison and optional write are a single locked operation, even
    /// when foreign processors access overlapping bytes with other widths.
    ///
    /// # Errors
    ///
    /// [`PagingError::Unreachable`] if the range leaves the window, or
    /// [`PagingError::BadPointer`] if the resulting address is not aligned.
    ///
    /// # Safety
    ///
    /// The whole doubleword must satisfy the RAM, writability and aliasing
    /// requirements of [`DirectMap::write`], including on comparison failure.
    pub unsafe fn replace32(
        &self,
        phys: PhysAddr,
        old: u32,
        new: u32,
    ) -> Result<bool, PagingError> {
        let into = self.aligned(phys, DWORD_BYTES)?;
        let observed: u32;
        // SAFETY: the caller permits reads and writes of this RAM doubleword;
        // `aligned` covers and aligns its complete range. No Rust reference is
        // formed, and the locked instruction preserves concurrent replacements.
        unsafe {
            asm!("lock cmpxchg dword ptr [{address}], {new:e}",
                address = in(reg) into.as_mut_ptr::<u8>(), new = in(reg) new,
                inout("eax") old => observed, options(nostack));
        }
        Ok(observed == old)
    }

    /// Replaces one aligned quadword only if it still equals `old`.
    ///
    /// # Errors
    ///
    /// As [`DirectMap::replace32`], for one quadword.
    ///
    /// # Safety
    ///
    /// As [`DirectMap::replace32`], for the entire quadword.
    pub unsafe fn replace64(
        &self,
        phys: PhysAddr,
        old: u64,
        new: u64,
    ) -> Result<bool, PagingError> {
        let into = self.aligned(phys, QWORD_BYTES)?;
        let observed: u64;
        // SAFETY: the caller permits reads and writes of this RAM quadword;
        // `aligned` covers and aligns its complete range. The locked operation
        // accesses no adjacent memory and introduces no Rust reference.
        unsafe {
            asm!("lock cmpxchg qword ptr [{address}], {new}",
                address = in(reg) into.as_mut_ptr::<u8>(), new = in(reg) new,
                inout("rax") old => observed, options(nostack));
        }
        Ok(observed == old)
    }

    fn aligned(&self, phys: PhysAddr, bytes: usize) -> Result<VirtAddr, PagingError> {
        let address = self.reach(phys, as_u64(bytes))?;
        if !address.as_u64().is_multiple_of(as_u64(bytes)) {
            return Err(PagingError::BadPointer {
                phys: phys.as_u64(),
                bytes,
            });
        }
        Ok(address)
    }
}

/// Copies foreign memory without exposing its bytes to Rust's access model.
///
/// # Safety
///
/// Both ranges must be accessible and nonoverlapping for `bytes` bytes, with
/// `into` writable. Neither may have incompatible Rust aliases; concurrently
/// accessed bytes must be foreign memory as required by `DirectMap::read`.
unsafe fn copy_foreign(from: *const u8, into: *mut u8, bytes: usize) {
    // SAFETY: the caller provides the complete nonoverlapping ranges and owns
    // the Rust-aliasing boundary. DF is clear on entry by Rust's x86 assembly
    // contract; MOVSB leaves it and every status flag unchanged. No vector
    // register or bytes outside the given ranges are touched.
    unsafe {
        asm!("rep movsb", inout("rsi") from => _, inout("rdi") into => _,
            inout("rcx") bytes => _, options(nostack, preserves_flags));
    }
}

/// Scalar sizes with an architectural aligned-access atomicity guarantee.
const BYTE_BYTES: usize = size_of::<u8>();
/// Bytes in an atomic word.
const WORD_BYTES: usize = size_of::<u16>();
/// Bytes in an atomic doubleword.
const DWORD_BYTES: usize = size_of::<u32>();
/// Bytes in an atomic quadword.
const QWORD_BYTES: usize = size_of::<u64>();

/// The capability to walk a page-table hierarchy through a window onto physical
/// memory.
///
/// Separate from [`DirectMap`], which is a description and nothing more.
/// `x86_64`'s mapper takes a [`PageTableFrameMapping`] and forms `&PageTable`
/// and `&mut PageTable` from whatever pointer it is handed, for every frame any
/// entry of the hierarchy names, without checking it. Implementing that trait
/// is therefore a promise about a live address space and about every frame
/// reachable from its root — not about a base and a length — and it cannot be
/// made by a value anybody can construct with two numbers.
///
/// So the promise is made once, at an unsafe boundary, and the type that
/// carries it exists only to hold it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageTables {
    window: DirectMap,
}

impl PageTables {
    /// Promises that `window` may be walked as a page-table hierarchy.
    ///
    /// # Safety
    ///
    /// `window` must be a mapping that is active on the calling processor,
    /// read-write, and must cover every frame that the hierarchy this
    /// capability will be used on can name — which for this crate means the
    /// whole of the reserved chunk, since every table frame is allocated from
    /// it. The caller must also hold exclusive access to that hierarchy for as
    /// long as the capability is used, because the mapper it is handed to forms
    /// `&mut PageTable` from it.
    pub(crate) const unsafe fn new(window: DirectMap) -> Self {
        Self { window }
    }
}

// SAFETY: `frame_to_pointer` returns the window's address of the whole frame,
// having proved that all `Size4KiB::SIZE` bytes of it lie inside the window and
// that the result is aligned as `PageTable` requires — which is automatic,
// since the window's base is 1 GiB aligned and frames are frame-aligned. The
// constructor's contract carries the rest: the window is active and read-write,
// and the caller has exclusive access to the hierarchy.
unsafe impl PageTableFrameMapping for PageTables {
    /// A page-table entry naming a frame this window does not cover is not a
    /// recoverable condition and cannot be reported: the signature has no way
    /// to say so, and the caller has already committed to the walk.
    ///
    /// Returning null would not contain it either. `x86_64` forms `&*pointer`
    /// from whatever comes back, and a reference to null is undefined behaviour
    /// before any hardware fault can occur — the fault at address zero that
    /// looks like containment happens strictly after the language has already
    /// been lied to.
    ///
    /// Every frame in this crate's hierarchies comes from the reserved chunk,
    /// which the constructor's contract requires the window to cover, so
    /// reaching this is a page table that has been corrupted underneath us.
    /// Stopping is the only honest response, and it happens with the offending
    /// frame on the record.
    fn frame_to_pointer(&self, frame: PhysFrame) -> *mut PageTable {
        let phys = frame.start_address();
        match self.window.reach(phys, Size4KiB::SIZE) {
            Ok(virt) => virt.as_mut_ptr(),
            Err(error) => panic!(
                "paging: a page table entry names frame {:#x}, which the physical-memory \
                 window does not cover ({error}); the hierarchy is corrupt",
                phys.as_u64()
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    //! Host concurrency checks for the ordinary-RAM scalar primitive.

    extern crate std;

    #[cfg(windows)]
    use core::sync::atomic::{AtomicBool, Ordering};

    #[cfg(windows)]
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
    };
    use x86_64::{PhysAddr, VirtAddr};

    use self::std::boxed::Box;
    #[cfg(windows)]
    use self::std::{sync::Barrier, thread};
    use super::DirectMap;

    #[test]
    fn scalar_loads_accept_immutable_storage_without_a_writable_reference() {
        static SOURCE: u64 = 0x8877_6655_4433_2211;
        let window = DirectMap::new(VirtAddr::from_ptr(core::ptr::addr_of!(SOURCE)), 8)
            .expect("immutable scalar");
        for length in [1, 2, 4, 8] {
            let mut bytes = [0; 8];
            // SAFETY: the immutable static is live, aligned and readable for
            // the complete range. The output is disjoint stack storage; all
            // accesses to the static are compatible reads.
            unsafe { window.read(PhysAddr::zero(), &mut bytes[..length]) }
                .expect("readable storage needs no write permission");
            assert_eq!(&bytes[..length], &SOURCE.to_le_bytes()[..length]);
        }
    }

    #[test]
    fn aligned_scalar_copies_preserve_width_and_surrounding_bytes() {
        let allocation = Box::into_raw(Box::new([0_u64; 2]));
        let window = DirectMap::new(VirtAddr::from_ptr(allocation), 16).expect("test allocation");
        for length in [1, 2, 4, 8] {
            let pattern = [0xA5; 8];
            // SAFETY: the live allocation is unaliased and the reset covers
            // exactly its full size before any scalar access.
            unsafe { window.write(PhysAddr::zero(), &[0xCC; 16]) }.expect("reset allocation");
            // SAFETY: the allocation is live, aligned, unaliased RAM. Both
            // buffers are separate stack storage, and the checked range fits.
            unsafe { window.write(PhysAddr::zero(), &pattern[..length]) }.expect("scalar store");
            let mut read = [0; 8];
            // SAFETY: the same allocation remains live and has no live Rust
            // reference, and the destination is disjoint stack storage.
            unsafe { window.read(PhysAddr::zero(), &mut read[..length]) }.expect("scalar load");
            assert_eq!(&read[..length], &pattern[..length]);
            let mut whole = [0; 16];
            // SAFETY: the whole allocation remains live and is disjoint from
            // the independent output buffer.
            unsafe { window.read(PhysAddr::zero(), &mut whole) }.expect("surrounding bytes");
            assert_eq!(&whole[..length], &pattern[..length]);
            assert!(whole[length..].iter().all(|byte| *byte == 0xCC));
        }
        // SAFETY: all window accesses have ended and ownership is reclaimed once.
        drop(unsafe { Box::from_raw(allocation) });
    }

    #[cfg(windows)]
    #[test]
    fn concurrent_aligned_quadword_loads_never_observe_a_torn_store() {
        let allocation = Foreign::new(8);
        let window = allocation.0;
        let start = Barrier::new(2);
        let finished = AtomicBool::new(false);
        let patterns = [0xAAAA_AAAA_AAAA_AAAA_u64, 0x5555_5555_5555_5555_u64];
        thread::scope(|scope| {
            scope.spawn(|| {
                start.wait();
                for index in 0..100_000 {
                    let bytes = patterns[index % patterns.len()].to_le_bytes();
                    // SAFETY: this OS mapping has never been a Rust allocation;
                    // both threads access it only through the foreign-memory
                    // boundary, with separate stack buffers.
                    unsafe { window.write(PhysAddr::zero(), &bytes) }.expect("atomic store");
                }
                finished.store(true, Ordering::Release);
            });
            start.wait();
            loop {
                let mut bytes = [0; 8];
                // SAFETY: the allocation outlives both threads and their only
                // shared accesses are aligned atomic quadwords.
                unsafe { window.read(PhysAddr::zero(), &mut bytes) }.expect("atomic load");
                let value = u64::from_le_bytes(bytes);
                assert!(
                    value == 0 || patterns.contains(&value),
                    "torn value {value:#x}"
                );
                if finished.load(Ordering::Acquire) {
                    break;
                }
            }
        });
        drop(allocation);
    }
    #[test]
    fn misaligned_scalar_accesses_preserve_their_exact_memory_ranges() {
        let allocation = Box::into_raw(Box::new([0_u64; 2]));
        let window = DirectMap::new(VirtAddr::from_ptr(allocation), 16).expect("test allocation");
        for length in [2, 4] {
            for offset in 0..=8 - length {
                let address = PhysAddr::new(offset as u64);
                // SAFETY: all accesses fit this live allocation, no Rust
                // reference aliases it, and the stack buffers are disjoint.
                unsafe { window.write(PhysAddr::zero(), &[0xCC; 16]) }.expect("reset allocation");
                // SAFETY: the requested scalar lies entirely within the first
                // quadword of the same live, exclusively accessed allocation.
                unsafe { window.write(address, &[0xA5; 4][..length]) }.expect("scalar store");
                let mut value = [0; 4];
                // SAFETY: the same checked scalar range is readable and the
                // output is independent stack storage.
                unsafe { window.read(address, &mut value[..length]) }.expect("scalar load");
                assert_eq!(&value[..length], &[0xA5; 4][..length]);
                let mut whole = [0; 16];
                // SAFETY: the entire live allocation is readable into this
                // separate stack buffer and no concurrent access is present.
                unsafe { window.read(PhysAddr::zero(), &mut whole) }.expect("whole allocation");
                assert!(whole[..offset].iter().all(|byte| *byte == 0xCC));
                assert!(
                    whole[offset..offset + length]
                        .iter()
                        .all(|byte| *byte == 0xA5)
                );
                assert!(whole[offset + length..].iter().all(|byte| *byte == 0xCC));
            }
        }
        // SAFETY: every window access ended and ownership is reclaimed once.
        drop(unsafe { Box::from_raw(allocation) });
    }

    #[cfg(windows)]
    #[test]
    fn contained_misaligned_scalar_stores_do_not_tear_under_concurrent_loads() {
        for (offset, length) in [(1_u64, 2), (3, 2), (5, 2), (1, 4), (3, 4)] {
            let allocation = Foreign::new(8);
            let window = allocation.0;
            let address = PhysAddr::new(offset);
            let start = Barrier::new(2);
            let finished = AtomicBool::new(false);
            thread::scope(|scope| {
                scope.spawn(|| {
                    start.wait();
                    for index in 0..100_000 {
                        let bytes = [if index % 2 == 0 { 0xAA } else { 0x55 }; 4];
                        // SAFETY: this OS mapping has never been a Rust
                        // allocation; both threads use only foreign-memory
                        // operations, with disjoint stack buffers.
                        unsafe { window.write(address, &bytes[..length]) }.expect("atomic store");
                    }
                    finished.store(true, Ordering::Release);
                });
                start.wait();
                loop {
                    let mut bytes = [0; 4];
                    // SAFETY: the allocation outlives both threads and the
                    // only shared accesses use the same scalar range and width.
                    unsafe { window.read(address, &mut bytes[..length]) }.expect("atomic load");
                    let value = &bytes[..length];
                    assert!(
                        value == &[0; 4][..length]
                            || value == &[0xAA; 4][..length]
                            || value == &[0x55; 4][..length],
                        "torn value {value:?}"
                    );
                    if finished.load(Ordering::Acquire) {
                        break;
                    }
                }
            });
            drop(allocation);
        }
    }

    #[test]
    fn compare_exchange_preserves_replacements_and_neighboring_bytes() {
        let allocation = Box::into_raw(Box::new([0_u64; 2]));
        let window = DirectMap::new(VirtAddr::from_ptr(allocation), 16).expect("test allocation");
        // SAFETY: this unaliased allocation is accessed only on this thread;
        // all checked operations stay inside its two aligned quadwords.
        unsafe {
            window.write(PhysAddr::zero(), &[0xCC; 16]).expect("reset");
            assert!(
                window
                    .replace64(PhysAddr::zero(), 0xCCCC_CCCC_CCCC_CCCC, 1)
                    .expect("replace")
            );
            assert!(!window.replace64(PhysAddr::zero(), 0, 2).expect("mismatch"));
            assert!(
                window
                    .replace32(PhysAddr::new(4), 0, 0xAABB_CCDD)
                    .expect("replace upper")
            );
            assert!(
                !window
                    .replace32(PhysAddr::new(4), 0, 0)
                    .expect("mismatch upper")
            );
            let mut bytes = [0; 16];
            window
                .read(PhysAddr::zero(), &mut bytes)
                .expect("read result");
            assert_eq!(&bytes[..8], &0xAABB_CCDD_0000_0001_u64.to_le_bytes());
            assert_eq!(&bytes[8..], &[0xCC; 8]);
        }
        // SAFETY: every access has ended; ownership is reclaimed once.
        drop(unsafe { Box::from_raw(allocation) });
    }

    #[test]
    fn compare_exchange_rejects_misaligned_and_incomplete_ranges() {
        let allocation = Box::into_raw(Box::new([0_u64; 4]));
        let window = DirectMap::new(VirtAddr::from_ptr(allocation), 16).expect("test allocation");
        // SAFETY: the live unaliased allocation covers even the range beyond
        // this smaller window. Invalid window ranges and alignment are checked
        // before the first memory instruction executes.
        unsafe {
            assert!(window.replace32(PhysAddr::new(1), 0, 1).is_err());
            assert!(window.replace64(PhysAddr::new(4), 0, 1).is_err());
            assert!(window.replace64(PhysAddr::new(12), 0, 1).is_err());
        }
        // SAFETY: no operation remains in flight and ownership returns once.
        drop(unsafe { Box::from_raw(allocation) });
    }

    #[cfg(windows)]
    #[test]
    fn overlapping_access_widths_keep_contained_loads_indivisible() {
        let allocation = Foreign::new(8);
        let window = allocation.0;
        let start = Barrier::new(2);
        let finished = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                start.wait();
                for index in 0..100_000 {
                    let bytes = [if index % 2 == 0 { 0xAA } else { 0x55 }; 8];
                    // SAFETY: this OS mapping is outside Rust allocations;
                    // every participant uses the opaque foreign-memory boundary.
                    unsafe { window.write(PhysAddr::zero(), &bytes) }.expect("quadword store");
                }
                finished.store(true, Ordering::Release);
            });
            start.wait();
            loop {
                for (offset, length) in [(1, 2), (3, 4)] {
                    let mut bytes = [0; 4];
                    // SAFETY: the foreign mapping is live; this contained
                    // scalar intentionally overlaps the wider foreign stores.
                    unsafe { window.read(PhysAddr::new(offset), &mut bytes[..length]) }
                        .expect("contained scalar load");
                    assert!(bytes[..length].iter().all(|byte| *byte == bytes[0]));
                    assert!([0, 0xAA, 0x55].contains(&bytes[0]));
                }
                if finished.load(Ordering::Acquire) {
                    break;
                }
            }
        });
    }

    /// OS-owned pages never exposed through Rust references or ordinary loads.
    #[cfg(windows)]
    struct Foreign(DirectMap);

    #[cfg(windows)]
    impl Foreign {
        fn new(bytes: usize) -> Self {
            // SAFETY: a null hint requests fresh OS pages of this nonzero size;
            // the flags request committed, zeroed, readable and writable RAM.
            let pointer = unsafe {
                VirtualAlloc(
                    core::ptr::null_mut(),
                    bytes,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                )
            };
            assert!(!pointer.is_null(), "allocate foreign RAM");
            Self(DirectMap::new(VirtAddr::from_ptr(pointer), bytes as u64).expect("foreign window"))
        }
    }

    #[cfg(windows)]
    impl Drop for Foreign {
        fn drop(&mut self) {
            // SAFETY: the original reservation is released once after every
            // scoped access has ended, with the zero size required by Windows.
            let released = unsafe { VirtualFree(self.0.base().as_mut_ptr(), 0, MEM_RELEASE) };
            assert_ne!(released, 0);
        }
    }
}
