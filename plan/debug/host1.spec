<<<OLD
use core::mem::offset_of;

use apic::{LocalApic, Source};
use descriptors::Vector;
use hypercall::{
    ABSENT, ApicDump, Avic, AvicFlags, BANK_SLOTS, Command, DebtKind, Decoded, Emulated,
    EmulatedFlags, Header, LOGICAL_ENTRIES, LVT_ENTRIES, Mode, PAGE_BYTES, PHYSICAL_ENTRIES,
    Present, Real, RealFlags, Request, SOURCES, SourceState, Startup, Status, TimerMode, Wire,
};
use log::trace;
use memory::{Linear, NestedTables, Viewed, Written};
use partition::{Addressing, Partition};
use vcpu::{Flow, Vcpu};
use vlapic::{Acceleration, Face, Ledger, Snapshot, StartupPhase, State, Timing};
===
use core::mem::offset_of;

use apic::{LocalApic, Source};
use descriptors::Vector;
use hypercall::{
    ABSENT, ApicDump, Avic, AvicFlags, BANK_SLOTS, Command, DebtKind, Decoded, Dump, DumpHeader,
    Emulated, EmulatedFlags, GuestFlags, Header, LOGICAL_ENTRIES, LVT_ENTRIES, Mode, NESTED_CODES,
    NestedBlock, NestedCounts, NestedDump, NestedFormat, NestedGuest, NestedPresent, NestedSlot,
    PAGE_BYTES, PHYSICAL_ENTRIES, Present, Real, RealFlags, Request, SOURCES, SlotFlags,
    SourceState, Startup, Status, TimerMode, UNKNOWN, Wire,
};
use log::trace;
use memory::{Linear, NestedTables, Viewed, Written};
use nested::{Nested, census::INTERCEPTED_CODES};
use npt::nested::NptFormat;
use partition::{Addressing, Partition};
use svm::ControlArea;
use vcpu::{AuxiliarySlot, Flow, Vcpu};
use vlapic::{Acceleration, Face, Ledger, Snapshot, StartupPhase, State, Timing};
>>>
<<<OLD
/// `nested` is the guest's nested tables for its guest where that guest is
/// the caller and runs with nested paging of the guest's, which is what the
/// addresses it names are translated by.
pub(crate) fn exit(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: Option<NestedTables>,
    deliver: &mut impl Deliver,
    completed: Completion,
) -> Option<Flow> {
    let (command, first, second) = (vcpu.save().rax, vcpu.registers().rdi, vcpu.registers().rsi);
    let status = match hypercall::decode(command, first, second) {
        Decoded::Foreign => return None,
        Decoded::Refused(status) => status,
        Decoded::Request(request) => serve(vcpu, partition, nested, request),
    };
===
/// `tables` is the guest's nested tables for its guest where that guest is
/// the caller and runs with nested paging of the guest's, which is what the
/// addresses it names are translated by. `sources` is what the dumps beyond
/// the interrupt controllers' are read out of.
pub(crate) fn exit(
    vcpu: &mut Vcpu,
    partition: &Partition,
    tables: Option<NestedTables>,
    sources: Sources<'_>,
    deliver: &mut impl Deliver,
    completed: Completion,
) -> Option<Flow> {
    let (command, first, second) = (vcpu.save().rax, vcpu.registers().rdi, vcpu.registers().rsi);
    let status = match hypercall::decode(command, first, second) {
        Decoded::Foreign => return None,
        Decoded::Refused(status) => status,
        Decoded::Request(request) => serve(vcpu, partition, tables, sources, request),
    };
>>>
<<<OLD
/// Serves one validated request.
fn serve(
    vcpu: &Vcpu,
    partition: &Partition,
    nested: Option<NestedTables>,
    request: Request,
) -> Status {
    match request.command {
        Command::APIC_DUMP => apic_dump(vcpu, partition, nested, request),
===
/// What the dumps beyond the interrupt controllers' are read out of: the
/// calling processor's own records, which only its exit path holds.
pub(crate) struct Sources<'a> {
    /// This processor's share of the guest's own guests, where the guest may
    /// run any.
    pub(crate) nested: Option<&'a Nested>,
}

/// Serves one validated request.
fn serve(
    vcpu: &Vcpu,
    partition: &Partition,
    tables: Option<NestedTables>,
    sources: Sources<'_>,
    request: Request,
) -> Status {
    match request.command {
        Command::APIC_DUMP => apic_dump(vcpu, partition, tables, request),
        Command::NESTED_DUMP => nested_dump(vcpu, partition, tables, sources.nested, request),
>>>
<<<OLD
fn apic_dump(
    vcpu: &Vcpu,
    partition: &Partition,
    nested: Option<NestedTables>,
    request: Request,
) -> Status {
    let snapshot = vlapic::snapshot().ok();
    let real = real();
    partition.with_running_memory(nested, Addressing::from_vcpu(vcpu), |guest| {
        let buffer = Buffer {
            guest,
            at: request.buffer,
        };
        match fill(&buffer, vcpu, snapshot.as_ref(), real.as_ref()) {
            Ok(()) => Status::Ok,
            Err(status) => status,
        }
    })
}

/// Fills the buffer in the order that makes a partly written one unreadable.
///
/// The whole of it is checked first, every section that could be read is
/// written next, and the header — which says which of them landed — is written
/// last. So a reader that finds the magic knows the sections the header claims
/// are really there, and one that finds a refusal knows nothing was written at
/// all.
///
/// # Errors
///
/// The [`Status`] the guest is owed: [`Status::Unwritable`] or
/// [`Status::Unreachable`] for a buffer that is not the guest's to write, and
/// [`Status::Faulted`] where it stopped being so while it was being written.
fn fill(
    buffer: &Buffer<'_>,
    vcpu: &Vcpu,
    snapshot: Option<&Snapshot>,
    real: Option<&Real>,
) -> Result<(), Status> {
    buffer.reserved()?;
    let mut present
===
fn apic_dump(
    vcpu: &Vcpu,
    partition: &Partition,
    tables: Option<NestedTables>,
    request: Request,
) -> Status {
    let snapshot = vlapic::snapshot().ok();
    let real = real();
    copy_out(vcpu, partition, tables, request, size_of::<ApicDump>(), |buffer| {
        fill(buffer, vcpu, snapshot.as_ref(), real.as_ref())
    })
}

/// Writes a dump of `bytes` into the buffer `request` names, through `fill`,
/// and
/// answers with what the guest is owed.
///
/// The order is what makes a partly written dump unreadable. The whole of the
/// buffer is checked first, `fill` writes every section that could be read
/// next, and the header — which says which of them landed — last. So a reader
/// that finds the magic knows the sections the header claims are really there,
/// and one that finds a refusal knows nothing was written at all.
///
/// The buffer is the caller's own linear address at whichever level the caller
/// runs: the guest's, through its own page tables; or its guest's, through
/// that guest's page tables and then the guest's nested tables `tables`. So
/// what a refusal means is the same at both levels: [`Status::Unreachable`]
/// where some page of the buffer is not translated by the tables on the way —
/// the guest's guest's own, or the guest's nested tables for it not mapping it
/// or not letting it be written — or where the guest's memory it lands in has
/// not been described yet; [`Status::Unwritable`] where it lands in memory that
/// is not the guest's to write; and [`Status::Faulted`] where that changed
/// while it was being written.
fn copy_out(
    vcpu: &Vcpu,
    partition: &Partition,
    tables: Option<NestedTables>,
    request: Request,
    bytes: usize,
    fill: impl FnOnce(&Buffer<'_>) -> Result<(), Status>,
) -> Status {
    partition.with_running_memory(tables, Addressing::from_vcpu(vcpu), |guest| {
        let buffer = Buffer {
            guest,
            at: request.buffer,
        };
        match buffer.reserved(bytes).and_then(|()| fill(&buffer)) {
            Ok(()) => Status::Ok,
            Err(status) => status,
        }
    })
}

/// Fills an interrupt-controller dump into a buffer already checked whole.
///
/// # Errors
///
/// [`Status::Faulted`] where the buffer stopped being the guest's to write
/// while it was being written.
fn fill(
    buffer: &Buffer<'_>,
    vcpu: &Vcpu,
    snapshot: Option<&Snapshot>,
    real: Option<&Real>,
) -> Result<(), Status> {
    let mut present
>>>
<<<OLD
    /// Whether the whole of the dump is the guest's own memory to write.
===
    /// Whether `bytes` of the buffer, the whole of a dump, are the guest's own
    /// memory to write.
>>>
<<<OLD
    fn reserved(&self) -> Result<(), Status> {
        match self.guest.writable(self.at, size_of::<ApicDump>()) {
===
    fn reserved(&self, bytes: usize) -> Result<(), Status> {
        match self.guest.writable(self.at, bytes) {
>>>
