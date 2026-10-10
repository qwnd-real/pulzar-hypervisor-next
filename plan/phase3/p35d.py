def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (p, old[:200], s.count(old))
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)


# hypercall: the buffer is in whichever guest's memory is running
edit('crates/exits/src/hypercall.rs', [
("""use memory::{Linear, Written};""", """use memory::{Linear, NestedTables, Viewed, Written};"""),
("""/// `None` is the whole of what this module does about an instruction that
/// carries no selector of this interface, and it is not a refusal: it says the
/// exit belongs to somebody else, and the caller goes on to whatever else in
/// the guest issues the instruction.
pub(crate) fn exit(
    vcpu: &mut Vcpu,
    partition: &Partition,
    deliver: &mut impl Deliver,
    completed: Completion,
) -> Option<Flow> {""", """/// `None` is the whole of what this module does about an instruction that
/// carries no selector of this interface, and it is not a refusal: it says the
/// exit belongs to somebody else, and the caller goes on to whatever else in
/// the guest issues the instruction.
///
/// `nested` is the guest's nested tables for its guest where that guest is
/// the caller and runs with nested paging of the guest's, which is what the
/// addresses it names are translated by.
pub(crate) fn exit(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: Option<NestedTables>,
    deliver: &mut impl Deliver,
    completed: Completion,
) -> Option<Flow> {"""),
("""        Decoded::Request(request) => serve(vcpu, partition, request),""", """        Decoded::Request(request) => serve(vcpu, partition, nested, request),"""),
("""fn serve(vcpu: &Vcpu, partition: &Partition, request: Request) -> Status {
    match request.command {
        Command::APIC_DUMP => apic_dump(vcpu, partition, request),""", """fn serve(
    vcpu: &Vcpu,
    partition: &Partition,
    nested: Option<NestedTables>,
    request: Request,
) -> Status {
    match request.command {
        Command::APIC_DUMP => apic_dump(vcpu, partition, nested, request),"""),
("""fn apic_dump(vcpu: &Vcpu, partition: &Partition, request: Request) -> Status {
    let snapshot = vlapic::snapshot().ok();
    let real = real();
    partition.with_memory(Addressing::from_vcpu(vcpu), |guest| {""", """fn apic_dump(
    vcpu: &Vcpu,
    partition: &Partition,
    nested: Option<NestedTables>,
    request: Request,
) -> Status {
    let snapshot = vlapic::snapshot().ok();
    let real = real();
    partition.with_running_memory(nested, Addressing::from_vcpu(vcpu), |guest| {"""),
("""    guest: Linear<'a>,""", """    guest: Linear<'a, Viewed<'a>>,"""),
])

edit('crates/exits/src/instruction.rs', [
("""use emulate::EmulateError;
use log::error;
use partition::{Addressing, Partition};""", """use emulate::EmulateError;
use log::error;
use memory::NestedTables;
use partition::{Addressing, Partition};"""),
("""/// The completion of the instruction the guest that exited is at, out of the
/// exit or a full decode of the instruction through `partition`.
pub(crate) fn completion(vcpu: &Vcpu, partition: &Partition) -> Result<Completion, EmulateError> {
    let addressing = Addressing::from_vcpu(vcpu);
    partition.with_memory(addressing, |guest| {""", """/// The completion of the instruction the guest that exited is at, out of the
/// exit or a full decode of the instruction through `partition` — through the
/// guest's tables `nested`, where the guest that exited is a guest's guest
/// running with nested paging of the guest's.
pub(crate) fn completion(
    vcpu: &Vcpu,
    partition: &Partition,
    nested: Option<NestedTables>,
) -> Result<Completion, EmulateError> {
    let addressing = Addressing::from_vcpu(vcpu);
    partition.with_running_memory(nested, addressing, |guest| {"""),
])

edit('crates/exits/src/lib.rs', [
("""        let completed = match instruction::completion(vcpu, self.partition) {""", """        let completed = match instruction::completion(vcpu, self.partition, None) {"""),
("""                match hypercall::exit(vcpu, self.partition, &mut self.interrupts, completed) {""", """                match hypercall::exit(vcpu, self.partition, None, &mut self.interrupts, completed) {"""),
])

edit('crates/exits/src/extension.rs', [
("""fn bare(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: &mut Nested,
    instruction: Instruction,
    deliver: &mut impl Deliver,
) -> Flow {
    match instruction::completion(vcpu, partition) {""", """fn bare(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: &mut Nested,
    instruction: Instruction,
    deliver: &mut impl Deliver,
) -> Flow {
    match instruction::completion(vcpu, partition, nested.running()) {"""),
("""    let decoded = match decode(vcpu, partition) {
        Ok(decoded) => decoded,
        Err(error) => return instruction::failed(vcpu, error, deliver),
    };""", """    let decoded = match decode(vcpu, partition, nested.running()) {
        Ok(decoded) => decoded,
        Err(error) => return instruction::failed(vcpu, error, deliver),
    };"""),
("""    let decoded = decode(vcpu, partition).ok()??;""", """    let decoded = decode(vcpu, partition, None).ok()??;"""),
("""/// The instruction at the guest's instruction pointer, if it is one of the
/// extension's that names a control block.
fn decode(vcpu: &Vcpu, partition: &Partition) -> Result<Option<Extension>, EmulateError> {
    let addressing = Addressing::from_vcpu(vcpu);
    partition.with_memory(addressing, |guest| emulate::extension(vcpu, guest))
}""", """/// The instruction at the instruction pointer of the guest that exited, if it
/// is one of the extension's that names a control block — read through the
/// guest's tables `nested` where that is a guest's guest run with nested
/// paging of the guest's.
fn decode(
    vcpu: &Vcpu,
    partition: &Partition,
    nested: Option<NestedTables>,
) -> Result<Option<Extension>, EmulateError> {
    let addressing = Addressing::from_vcpu(vcpu);
    partition.with_running_memory(nested, addressing, |guest| emulate::extension(vcpu, guest))
}"""),
("""use emulate::{EmulateError, Extension, Operation};
use log::error;""", """use emulate::{EmulateError, Extension, Operation};
use log::error;
use memory::NestedTables;"""),
])
print('ok')
