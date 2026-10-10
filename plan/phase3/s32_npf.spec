        Ok(Outcome::Unaddressable) => {
            unreached(vcpu, partition, nested, deliver).unwrap_or_else(|| unaddressable(reported))
        }
        Err(error) => {
@@@@
        Ok(Outcome::Unaddressable) => {
            unreached(vcpu, partition, nested, deliver).unwrap_or_else(|| unaddressable(reported))
        }
        Ok(Outcome::Tracked { page }) => unwatched(partition, page),
        Err(error) => {
@@@@
/// Completes the guest's `VMLOAD` or `VMSAVE` whose operand is not ordinary
/// memory, or answers `None` where the guest was not executing one.
@@@@
/// Lets the guest's write to a page whose writes are watched through, by
/// watching it no longer.
///
/// The write was not performed and nothing here performs it: the page is
/// described as the guest's memory again, and the guest retrying the
/// instruction is what writes it. Giving the writes back grants permission,
/// so the barrier the change is handed to costs nothing.
fn unwatched(partition: &Partition, page: PhysAddr) -> Flow {
    match partition
        .untrack(page)
        .and_then(|change| partition.barrier(change))
    {
        Ok(()) => Flow::Resume,
        Err(error) => {
            error!("exits: the watched page at {page:#x} could not be given back: {error}");
            Flow::Leave
        }
    }
}

/// Completes the guest's `VMLOAD` or `VMSAVE` whose operand is not ordinary
/// memory, or answers `None` where the guest was not executing one.
