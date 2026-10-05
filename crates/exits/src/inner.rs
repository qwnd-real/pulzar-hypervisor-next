//! Exits of the guest's own guest.
//!
//! While the guest runs a guest of its own, every exit the processor takes is
//! that guest's guest's, and none of it is answered the way an exit of the
//! guest is: nothing of the guest's own bookkeeping — its pending events, its
//! controller's task priority, its firmware's stages, the census of its exits
//! — has anything to do with it. So such an exit takes this path from the
//! start, decided before anything else is done for it: the route the guest's
//! guest's block was built with says whether the exit is the guest's to be
//! told of, this hypervisor's to answer, or one that needs a closer look.

use log::error;
use nested::{Nested, reflect::ExitInfo, route::Routed};
use partition::Partition;
use vcpu::{AuxiliarySlot, Flow, Vcpu};

/// Answers one exit of the guest's guest running in `slot`.
pub(crate) fn exit(
    nested: &mut Nested,
    slot: AuxiliarySlot,
    vcpu: &mut Vcpu,
    partition: &Partition,
) -> Flow {
    // First, as for any exit: a change to the guest's memory waits for every
    // processor inside the guest at any level, and this one has left.
    partition.after_exit();
    let code = vcpu.control().exit_code;
    let routed = nested.route(slot, code);
    match routed {
        Routed::Reflect => {
            let exit = ExitInfo::reported(vcpu.control());
            match nested.reflect(vcpu, partition, slot, exit) {
                // The guest is entered next, as after any exit of its own,
                // and takes whatever it is owed on the way in.
                Ok(()) => Flow::Resume,
                Err(error) => {
                    error!(
                        "exits: the guest's guest's {code:?} could not be handed to the guest: {error}"
                    );
                    Flow::Leave
                }
            }
        }
        Routed::Handle(_) | Routed::Decide(_) => {
            error!("exits: nothing answers the guest's guest's {code:?}, routed {routed:?}");
            Flow::Leave
        }
    }
}
