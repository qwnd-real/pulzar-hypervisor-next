//! Stopping the machine from the exit loop, with what the loop knows of where
//! its guest was.
//!
//! The report a stop draws can say far more with the virtual processor in
//! hand: the block it ran last, and the memory of whichever guest that block
//! ran — its interrupt gates, its task state's stacks, the top of its stack and
//! the code it was at. So every stop this crate makes, and the one the caller
//! of [`Exits::run`] makes when the loop gives up, goes through here.

use core::convert::Infallible;

use crash::{Cause, Context};
use nested::Nested;
use partition::{Addressing, Partition};
use vcpu::Vcpu;

use crate::Exits;

impl Exits {
    /// Stops the machine for `cause`, reporting `vcpu` as it stands and the
    /// memory of the guest it ran last.
    ///
    /// For the caller of [`Exits::run`] once it has returned, and for every
    /// exit here that nothing can come back from.
    #[cold]
    #[inline(never)]
    pub fn stop(&self, vcpu: &Vcpu, cause: Cause<'_>) -> ! {
        stop(self.partition, self.nested.as_ref(), vcpu, cause)
    }
}

/// Stops the machine for `cause`, reporting `vcpu` and the memory of the guest
/// it ran last: the guest's own, or where `nested` says one of the guest's
/// guests ran, that guest's through the guest's tables.
#[cold]
#[inline(never)]
pub(crate) fn stop(
    partition: &Partition,
    nested: Option<&Nested>,
    vcpu: &Vcpu,
    cause: Cause<'_>,
) -> ! {
    let running = nested.and_then(Nested::running);
    match partition.with_running_memory(
        running,
        Addressing::from_vcpu(vcpu),
        |guest| -> Infallible {
            // Nothing in the view takes a lock, so it can be read with every
            // other processor frozen wherever it was.
            let inspect = |address: u64, into: &mut [u8]| guest.inspect(address, into).is_ok();
            crash::stop(
                cause,
                Context {
                    vcpu: Some(vcpu),
                    inspect: Some(&inspect),
                },
            )
        },
    ) {}
}
