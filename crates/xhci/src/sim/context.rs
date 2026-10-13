//! Reading and writing the contexts software keeps in guest memory (xHCI
//! §6.2): the Device Context Base Address Array, Device Contexts and Input
//! Contexts.

use zerocopy::{FromBytes, Immutable, IntoBytes};

use super::events::Fault;
use crate::{DmaSpace, Iova, layout::DcbaaEntry};

/// Reads a `T` from `at`.
///
/// # Errors
///
/// [`Fault`] if the memory cannot be reached.
pub(super) fn load<T: FromBytes + IntoBytes>(memory: &impl DmaSpace, at: Iova) -> Result<T, Fault> {
    let mut value = T::new_zeroed();
    memory.read(at, value.as_mut_bytes())?;
    Ok(value)
}

/// Writes `value` to `at`.
///
/// # Errors
///
/// [`Fault`] if the memory cannot be reached.
pub(super) fn store<T: IntoBytes + Immutable>(
    memory: &impl DmaSpace,
    at: Iova,
    value: &T,
) -> Result<(), Fault> {
    memory.write(at, value.as_bytes())?;
    Ok(())
}

/// The Output Device Context of slot `slot`, found in the Device Context Base
/// Address Array at `base` (xHCI §6.1). It is `None` while the entry is clear.
///
/// # Errors
///
/// [`Fault`] if the memory cannot be reached.
pub(super) fn output_context(
    memory: &impl DmaSpace,
    base: u64,
    slot: u8,
) -> Result<Option<Iova>, Fault> {
    let entry: DcbaaEntry = load(memory, Iova::new(base + 8 * u64::from(slot)))?;
    let context = entry.device_context_base_address().iova();
    Ok((context.as_u64() != 0).then_some(context))
}
