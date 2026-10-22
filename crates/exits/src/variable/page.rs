//! Private backing for one bootstrap firmware cache page.
//!
//! Only ordinary identity-backed RAM is copied, while the sole guest processor
//! is stopped. The fresh frame is initialized completely before NPT names it.
//! Once recorded, it remains allocated for the partition's lifetime, even if
//! building the hardware translation or discharging its barrier fails.

use log::warn;
use memory::MemoryError;
use paging::{DirectMap, as_usize, chunk};
use partition::Partition;
use x86_64::{PhysAddr, structures::paging::PhysFrame};

use super::{REPLACEMENT, VariableError};

/// The complete contents of the one source page being detached.
type Page = [u8; as_usize(chunk::FRAME_SIZE)];

/// The guest byte and private machine frame whose publication succeeded.
#[derive(Debug)]
pub(super) struct Shadow {
    source: PhysAddr,
    frame: PhysAddr,
}

impl Shadow {
    /// Checks the backing, source byte and returned byte after firmware
    /// returns.
    pub(super) fn verify(
        &self,
        partition: &Partition,
        buffer: PhysAddr,
    ) -> Result<bool, MemoryError> {
        let page = self.source.align_down(chunk::FRAME_SIZE);
        if partition.backing(page) != Some(self.frame) {
            return Ok(false);
        }
        partition.with_physical(|physical| {
            let mut source = [0];
            let mut output = [0];
            let translation = physical.translate(self.source)?;
            if translation.spa != self.frame + (self.source.as_u64() % chunk::FRAME_SIZE) {
                return Ok(false);
            }
            physical.read(self.source, &mut source)?;
            physical.read(buffer, &mut output)?;
            let verified = source[0] == REPLACEMENT && output[0] == REPLACEMENT;
            if !verified {
                warn!(
                    "exits: EFI variable readback differs (source {:#x}, output {:#x})",
                    source[0], output[0]
                );
            }
            Ok(verified)
        })
    }
}

/// Copies one page, changes only its source byte and publishes private backing.
pub(super) fn replace(partition: &Partition, source: PhysAddr) -> Result<Shadow, VariableError> {
    let page = source.align_down(chunk::FRAME_SIZE);
    if cpu::online_count() != 1 {
        return Err(VariableError::Source { address: source });
    }
    // `own` can demand-fill the source, so it must run before the allocator's
    // address-space lock is held. All subsequent reads use that mapping.
    partition.with_physical(|physical| {
        if physical.region(source).is_some()
            || partition.backing(source).is_some()
            || physical.own(page)? != Some(true)
            || partition
                .composing()
                .map(|composing| composing.leaf(source))
                .transpose()?
                .flatten()
                .is_some_and(|leaf| leaf.tracked)
        {
            return Err(VariableError::Source { address: source });
        }
        Ok(())
    })?;
    let (frame, change) = paging::with(|space| {
        let frame = space.frames().allocate(0)?;
        let address = frame.start_address();
        if let Err(error) = initialize(partition, space.direct_map(), frame, source) {
            space.frames().release(frame, 0)?;
            return Err(error);
        }
        match partition.back(space, page, address) {
            Ok(change) => Ok((address, change)),
            Err(error) => {
                // Recording precedes the table fill. Reusing an already
                // recorded frame would give a later guest access someone
                // else's allocation; retain it and stop instead.
                if partition.backing(page) == Some(address) {
                    return Err(VariableError::Published(error));
                }
                space.frames().release(frame, 0)?;
                Err(error.into())
            }
        }
    })??;
    partition
        .barrier(change)
        .map_err(VariableError::Published)?;
    Ok(Shadow { source, frame })
}

/// Fills an unpublished frame from guest RAM before changing the one byte.
fn initialize(
    partition: &Partition,
    window: DirectMap,
    frame: PhysFrame,
    source: PhysAddr,
) -> Result<(), VariableError> {
    let mut contents = window.ptr::<Page>(frame.start_address())?;
    // SAFETY: the caller just allocated this complete frame and has not
    // published it to NPT or any other owner. The checked direct-map pointer
    // reaches all its bytes. The validated source is identity-backed guest
    // RAM outside the chunk, so the source cannot alias this exclusive frame.
    let contents = unsafe { contents.as_mut() };
    partition
        .with_physical(|physical| physical.read(source.align_down(chunk::FRAME_SIZE), contents))?;
    patch(contents, source);
    Ok(())
}

/// The physical address contributes only its in-page byte offset.
fn patch(contents: &mut Page, source: PhysAddr) {
    let offset = as_usize(source.as_u64() % chunk::FRAME_SIZE);
    contents[offset] = REPLACEMENT;
}

#[cfg(test)]
mod tests {
    //! Byte replacement preserves every neighbor, including page-edge cases.

    use paging::{as_usize, chunk};
    use x86_64::PhysAddr;

    use super::{Page, REPLACEMENT, patch};

    #[test]
    fn only_the_addressed_byte_changes_and_the_original_snapshot_is_untouched() {
        let mut original: Page = [0; as_usize(chunk::FRAME_SIZE)];
        let mut pattern = 0_u8;
        for byte in &mut original {
            *byte = pattern;
            pattern = pattern.wrapping_add(1);
        }
        for offset in [0, 1, chunk::FRAME_SIZE / 2, chunk::FRAME_SIZE - 1] {
            let mut shadow = original;
            let source = PhysAddr::new(chunk::CHUNK_SIZE + offset);
            patch(&mut shadow, source);
            for (index, (&before, &after)) in original.iter().zip(&shadow).enumerate() {
                assert_eq!(
                    after,
                    if index == as_usize(offset) {
                        REPLACEMENT
                    } else {
                        before
                    }
                );
            }
        }
    }
}
