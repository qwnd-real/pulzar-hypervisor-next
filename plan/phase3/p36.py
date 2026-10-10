def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (p, old[:200], s.count(old))
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)


edit('crates/exits/src/npf.rs', [
("""use emulate::{EmulateError, Fault, Outcome as Performed};
use log::error;""", """use emulate::{EmulateError, Fault, Outcome as Performed, Watched};
use log::{error, trace};"""),
("""        Ok(Outcome::Tracked { page }) => unwatched(partition, page),""",
 """        Ok(Outcome::Tracked { page }) => watched(vcpu, partition, page, gpa, cause, deliver),"""),
("""/// Lets the guest's write to a page whose writes are watched through, by
/// watching it no longer.
///
/// The write was not performed and nothing here performs it: the page is
/// described as the guest's memory again, and the guest retrying the
/// instruction is what writes it. Giving the writes back grants permission,
/// so the barrier the change is handed to costs nothing.
fn unwatched(partition: &Partition, page: PhysAddr) -> Flow {""", """/// Performs the guest's write at `gpa` to a page whose writes are watched,
/// and tells what watches the page which of its bytes the write changed —
/// which the nested tables composed for the guest's guests are, the page
/// holding nested tables of the guest's.
///
/// A write that cannot be performed exactly is let through instead: the
/// tables composed from the page stop relying on its being watched, its
/// writes are given back, and the guest makes the write itself when it
/// executes the instruction again. Nothing is lost by that but the watching
/// — the trees composed from the page are emptied at every point the guest
/// flushes its guest's translations instead — so it is reported only as a
/// trace.
fn watched(
    vcpu: &mut Vcpu,
    partition: &Partition,
    page: PhysAddr,
    gpa: PhysAddr,
    cause: NestedPageFault,
    deliver: &mut impl Deliver,
) -> Flow {
    let Some(composing) = partition.composing() else {
        return unwatched(partition, page);
    };
    let addressing = Addressing::from_vcpu(vcpu);
    let performed =
        partition.with_memory(addressing, |guest| emulate::watched(vcpu, guest, gpa, cause));
    match performed {
        Ok(Watched::Written {
            offset,
            width,
            outcome,
        }) => {
            // Within one page, so the end is too.
            let end = offset.saturating_add(u16::try_from(width.bytes()).unwrap_or(u16::MAX));
            if composing.written(page, offset..end).flooded {
                trace!("exits: the guest's nested table at {page:#x} is written too often to watch");
            }
            match outcome {
                Performed::DebugTrap { .. } => crate::instruction::debug_trap(vcpu, deliver),
                Performed::Stepped | Performed::Repeating | Performed::Faulted(_) => Flow::Resume,
            }
        }
        Ok(Watched::Faulted(fault)) => raise(vcpu, fault, deliver),
        Err(error) => {
            trace!(
                "exits: the guest's write to its nested table at {page:#x} is let through \\
                 rather than performed: {error}"
            );
            composing.forsake(page);
            Flow::Resume
        }
    }
}

/// Lets the guest's write to a page whose writes are watched through, by
/// watching it no longer — for a guest nothing composes tables for, which
/// has no page watched for it.
///
/// The write was not performed and nothing here performs it: the page is
/// described as the guest's memory again, and the guest retrying the
/// instruction is what writes it. Giving the writes back grants permission,
/// so the barrier the change is handed to costs nothing.
fn unwatched(partition: &Partition, page: PhysAddr) -> Flow {"""),
])

edit('crates/partition/src/lib.rs', [
("""    /// Stops relying on the guest's page `page` being watched: every tree""", """    /// Takes away every composed entry derived from what the guest's write of
    /// the bytes `bytes` of its watched page `page` overwrote, now that the
    /// write has been performed.
    pub fn written(&self, page: PhysAddr, bytes: Range<u16>) -> Written {
        self.composer.written(self.npt, page, bytes)
    }

    /// Stops relying on the guest's page `page` being watched: every tree"""),
("""    nested::{Chain, ComposedLeaf, Composer, Fill, Installed, RootKey, RootRef, Shadowed},""",
 """    nested::{
        Chain, ComposedLeaf, Composer, Fill, Installed, RootKey, RootRef, Shadowed, Written,
    },"""),
("""#![no_std]

extern crate alloc;
""", """#![no_std]

extern crate alloc;

use core::ops::Range;
"""),
])
print('ok')
