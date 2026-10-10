def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (p, old[:200], s.count(old))
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)


edit('crates/exits/src/npf.rs', [
("""use emulate::{EmulateError, Fault, Outcome as Performed};
use log::error;
use nested::Nested;""", """use emulate::{EmulateError, Fault, Outcome as Performed};
use log::error;
use memory::NestedTables;
use nested::Nested;"""),
("""    match partition.resolve(gpa, cause) {
        Ok(Outcome::Filled) => Flow::Resume,
        Ok(Outcome::Refused) => step_over(vcpu, partition, deliver),
        Ok(Outcome::WalkRefused) => walk_refused(vcpu, gpa, deliver),
        Ok(Outcome::Interposed { tag }) => unreached(vcpu, partition, nested, deliver)
            .unwrap_or_else(|| interposed(vcpu, partition, tag, gpa, cause, deliver)),""", """    match partition.resolve(gpa, cause) {
        Ok(Outcome::Filled) => Flow::Resume,
        Ok(Outcome::Refused) => step_over(vcpu, partition, None, deliver),
        Ok(Outcome::WalkRefused) => walk_refused(vcpu, gpa, deliver),
        Ok(Outcome::Interposed { tag }) => unreached(vcpu, partition, nested, deliver)
            .unwrap_or_else(|| interposed(vcpu, partition, tag, gpa, cause, None, deliver)),"""),
("""/// Lets the guest's write to a page whose writes are watched through, by
/// watching it no longer.""", """/// Answers a nested page fault of a guest's guest the guest runs with nested
/// paging of its own, at an address the guest's tables `running` send to a
/// place this hypervisor answers for itself, as `outcome` says it answers
/// the guest's own access there.
///
/// The guest's guest is stepped past an access to the hypervisor's memory,
/// and its access to a device is performed against the device — its
/// instruction read and performed through the guest's tables, at the
/// address it faulted on. A walk of its own page tables that has to write
/// the hypervisor's memory raises the page fault its architecture gives it,
/// and an address the composed tables could not hold is one no machine has.
pub(crate) fn served(
    vcpu: &mut Vcpu,
    partition: &Partition,
    outcome: Outcome,
    running: Option<NestedTables>,
    deliver: &mut impl Deliver,
) -> Flow {
    let cause = NestedPageFault::from_bits(vcpu.control().exit_info_1);
    let reported = vcpu.control().exit_info_2;
    let gpa = PhysAddr::new_truncate(reported);
    match outcome {
        Outcome::Filled | Outcome::Tracked { .. } => Flow::Resume,
        Outcome::Refused => step_over(vcpu, partition, running, deliver),
        Outcome::WalkRefused => walk_refused(vcpu, gpa, deliver),
        Outcome::Interposed { tag } => {
            interposed(vcpu, partition, tag, gpa, cause, running, deliver)
        }
        Outcome::Unaddressable => unaddressable(reported),
    }
}

/// Lets the guest's write to a page whose writes are watched through, by
/// watching it no longer."""),
("""/// `tag` is the name the tables gave the region, out of the fault itself: the
/// same answer that said the address is not the hardware's to serve said which
/// region it is in, so nothing here asks a second time and no window exists in
/// which the two answers could differ.
fn interposed(
    vcpu: &mut Vcpu,
    partition: &Partition,
    tag: RegionTag,
    gpa: PhysAddr,
    cause: NestedPageFault,
    deliver: &mut impl Deliver,
) -> Flow {
    match partition.dispatch(vcpu, tag, gpa, cause, None) {""", """/// `tag` is the name the tables gave the region, out of the fault itself: the
/// same answer that said the address is not the hardware's to serve said which
/// region it is in, so nothing here asks a second time and no window exists in
/// which the two answers could differ.
///
/// `running` is the guest's tables for its guest where the access is that
/// guest's, run with nested paging of the guest's: `gpa` is then the guest's
/// guest's, and so is the instruction performed.
fn interposed(
    vcpu: &mut Vcpu,
    partition: &Partition,
    tag: RegionTag,
    gpa: PhysAddr,
    cause: NestedPageFault,
    running: Option<NestedTables>,
    deliver: &mut impl Deliver,
) -> Flow {
    match partition.dispatch(vcpu, tag, gpa, cause, running) {"""),
("""        Err(error) => unserviceable(vcpu, partition, gpa, error, deliver),
    }
}""", """        Err(error) => unserviceable(vcpu, partition, gpa, error, running, deliver),
    }
}"""),
("""pub(crate) fn unserviceable(
    vcpu: &mut Vcpu,
    partition: &Partition,
    gpa: PhysAddr,
    error: EmulateError,
    deliver: &mut impl Deliver,
) -> Flow {""", """pub(crate) fn unserviceable(
    vcpu: &mut Vcpu,
    partition: &Partition,
    gpa: PhysAddr,
    error: EmulateError,
    running: Option<NestedTables>,
    deliver: &mut impl Deliver,
) -> Flow {"""),
("""    step_over(vcpu, partition, deliver)
}

/// How many accesses to a region this hypervisor answers for it has dropped""", """    step_over(vcpu, partition, running, deliver)
}

/// How many accesses to a region this hypervisor answers for it has dropped"""),
("""/// alone, whatever it moved is dropped, and the guest carries on after it.
fn step_over(vcpu: &mut Vcpu, partition: &Partition, deliver: &mut impl Deliver) -> Flow {
    let addressing = Addressing::from_vcpu(vcpu);
    match partition.with_memory(addressing, |guest| emulate::next_rip(vcpu, guest)) {""", """/// alone, whatever it moved is dropped, and the guest carries on after it —
/// read through the guest's tables `running` where the guest that exited is a
/// guest's guest the guest runs with nested paging of its own.
fn step_over(
    vcpu: &mut Vcpu,
    partition: &Partition,
    running: Option<NestedTables>,
    deliver: &mut impl Deliver,
) -> Flow {
    let addressing = Addressing::from_vcpu(vcpu);
    match partition.with_running_memory(running, addressing, |guest| emulate::next_rip(vcpu, guest)) {"""),
])
print('ok')
