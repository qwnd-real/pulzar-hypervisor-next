//! Partition-owned port permissions prepared before its processors attach.
//!
//! The allocator reserves four contiguous frames for the three-page hardware
//! map. The partition owns that allocation for the lifetime of its processors;
//! no guest or auxiliary service guest may modify it.

use paging::{DirectMap, Frames};
use svm::permissions::{IOPM_BYTES, IoMap, IoRange, MAP_ALIGN};
use vcpu::{Invalid, VcpuError};
use x86_64::PhysAddr;

/// The shared map and the generation prepared for every primary processor.
#[derive(Debug)]
pub(crate) struct Permissions {
    physical: PhysAddr,
    map: &'static mut IoMap,
    generation: u64,
}

impl Permissions {
    /// Allocates a clear map, returning a failed preparation's run at exactly
    /// the order it was allocated.
    pub(crate) fn create(frames: &mut Frames, window: DirectMap) -> Result<Self, VcpuError> {
        let frame = frames.allocate(ORDER)?;
        let physical = frame.start_address();
        let prepared = (|| {
            let bits = processor::physical_address_bits();
            let last = physical.as_u64() + IOPM_BYTES as u64 - 1;
            if last
                .checked_shr(u32::from(bits))
                .is_some_and(|above| above != 0)
            {
                return Err(Invalid::IoMapTooHigh { bits }.into());
            }
            let mut map = window.ptr::<IoMap>(physical)?;
            // SAFETY: this run was allocated exclusively to the partition,
            // is zeroed, and the checked direct-map pointer spans the complete
            // map. It stays allocated for the partition's lifetime, and this
            // is its sole mutable reference.
            let map = unsafe { map.as_mut() };
            Ok(Self {
                physical,
                map,
                generation: 0,
            })
        })();
        if prepared.is_err() {
            frames.release(frame, ORDER)?;
        }
        prepared
    }

    /// Adds a range before any processor borrows the published partition.
    pub(crate) fn intercept(&mut self, range: IoRange) {
        if self.map.intercept(range) {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// The address supplied to primary VMCBs when the map protects any port.
    pub(crate) fn provision(&self) -> Option<PhysAddr> {
        self.intercepted().then_some(self.physical)
    }

    /// Whether any range was protected during preparation.
    pub(crate) const fn intercepted(&self) -> bool {
        self.generation != 0
    }

    /// The generation every primary and nested entry must agree with.
    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    /// The map used to compose an inner guest's permissions.
    pub(crate) fn map(&self) -> &IoMap {
        self.map
    }
}

/// Four frames are the smallest power-of-two allocation holding three pages.
const ORDER: usize = 2;

const _: () = assert!(MAP_ALIGN << ORDER >= IOPM_BYTES);
