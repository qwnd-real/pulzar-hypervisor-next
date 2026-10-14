//! What a driver observed of its controller, and when two runs observed the
//! same.
//!
//! [`Recorded`] wraps a [`DriverApi`] and notes what crosses it. A
//! [`Recording`] holds, for one run:
//!
//! 1. per Event Ring, the events in order, Cycle bits and every field;
//! 2. the Output Device Contexts as they stood when the driver took each event
//!    off a ring, a context noted when it changes, with the contexts each
//!    Command Completion Event's command settled and the doorbells rung;
//! 3. every register read, but for the bits that are not stable: `MFINDEX` and
//!    `IMODC`;
//! 4. the guest buffers the driver submitted, as it read them back;
//! 5. the interrupts that reached the guest, by interrupter, when, and after
//!    how many events, with the writes that bound how far apart they come;
//!
//! and the order in which the driver made these observations.
//!
//! [`equivalent`] compares two recordings rule by rule and names the first
//! difference with the rule it breaks; each deviation of the shadow engine's
//! design is a [`Relaxation`] that loosens the rules it names.
//! [`Recording::leaks`] checks the sixth rule: that no value the guest
//! observed equals an address of the arena the layer keeps its shadow in.

mod compare;

use alloc::{collections::BTreeMap, vec::Vec};
use core::ops::Range;

pub(crate) use self::compare::{Difference, Relaxation, Rule, describe, equivalent};
use super::{
    Nanos, Width,
    context::load,
    driver::{DriverApi, Layout},
    map::{Half, Part, high, low, merge},
    signal::{Delivery, Signal},
};
use crate::{
    DmaSpace, Iova,
    iova::TestMemory,
    layout::{
        CapabilityParameters1, CommandCompletionEventTrb, ConfigureEndpointCommandTrb,
        ContextStride, Doorbell as DoorbellRegister, EndpointId, InputControlContext,
        InterrupterModeration, ResetEndpointCommandTrb, SetTrDequeuePointerCommandTrb,
        StopEndpointCommandTrb, Trb, TrbType, TrbView, UsbCommand,
    },
};

/// An Output Device Context as it stood at a moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    /// Events taken from rings before it was noted.
    pub(crate) after: usize,
    /// The slot.
    pub(crate) slot: u8,
    /// The context.
    pub(crate) bytes: Vec<u8>,
}

/// The contexts of a slot a command wrote, which are current once its Command
/// Completion Event is: the controller writes them before it posts the event
/// (xHCI §4.8.3), and the shadow layer publishes them with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Settled {
    /// Events taken from rings, the completion among them.
    pub(crate) after: usize,
    /// The slot.
    pub(crate) slot: u8,
    /// Each context of the slot the command wrote: the Slot Context at index
    /// 0, the Endpoint Context of DCI `n` at `n`.
    pub(crate) units: [bool; 32],
}

/// A doorbell of a slot that the driver rang.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Doorbell {
    /// Events taken from rings before it was rung.
    pub(crate) after: usize,
    /// The slot.
    pub(crate) slot: u8,
    /// The Device Context Index it named.
    pub(crate) target: u8,
}

/// A register read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Read {
    /// Where, in the BAR.
    pub(crate) offset: u64,
    /// Bytes read.
    pub(crate) bytes: u64,
    /// The value, but for the bits that are not stable.
    pub(crate) value: u64,
}

/// An interrupt that reached the guest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Interrupt {
    /// The interrupter that asserted it; the pin is Interrupter 0's.
    pub(crate) interrupter: u16,
    /// Whether it was a message rather than the pin.
    pub(crate) message: bool,
    /// When it reached the guest.
    pub(crate) at: Nanos,
    /// Events taken from rings before the driver saw it.
    pub(crate) taken: usize,
}

/// A write after which an interrupter's next interrupt may come sooner than
/// the last one's interval: of its IMAN or IMOD (xHCI Figure 4-22, Table
/// 5-39), or a reset of the controller, which is every interrupter's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Moderation {
    /// When.
    pub(crate) at: Nanos,
    /// The interrupter, or `None` for a reset.
    pub(crate) interrupter: Option<u16>,
    /// IMODI after the write.
    pub(crate) interval: u16,
}

/// One observation, in the order the driver made them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    /// An event taken off the ring of the interrupter named.
    Event(u16),
    /// A register read.
    Register,
    /// A buffer read.
    Buffer,
    /// An interrupt seen.
    Interrupt,
}

/// What one run observed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Recording {
    /// Where the register sets are.
    pub(crate) layout: Layout,
    /// The events of each interrupter's ring, in order.
    pub(crate) events: BTreeMap<u16, Vec<Trb>>,
    /// The Output Device Contexts, each noted when it changed.
    pub(crate) contexts: Vec<Snapshot>,
    /// The contexts each Command Completion Event's command settled.
    pub(crate) settled: Vec<Settled>,
    /// The doorbells of slots rung.
    pub(crate) doorbells: Vec<Doorbell>,
    /// The registers read.
    pub(crate) registers: Vec<Read>,
    /// The buffers the driver read, as address and contents.
    pub(crate) buffers: Vec<(u64, Vec<u8>)>,
    /// The interrupts that reached the guest, in order.
    pub(crate) interrupts: Vec<Interrupt>,
    /// The writes that bound how far apart interrupts come.
    pub(crate) moderation: Vec<Moderation>,
    /// Every observation of the other kinds, in order.
    pub(crate) order: Vec<Mark>,
}

/// A value the guest observed that equals an arena address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Leak {
    /// The kind of observation.
    pub(crate) rule: Rule,
    /// Where in that kind's sequence.
    pub(crate) index: usize,
    /// The value.
    pub(crate) value: u64,
}

/// Every aligned Dword of `bytes`.
fn dwords(bytes: &[u8]) -> impl Iterator<Item = u64> + '_ {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u64::from(u32::from_le_bytes(*chunk)))
}

/// Every aligned Qword of `bytes`.
fn qwords(bytes: &[u8]) -> impl Iterator<Item = u64> + '_ {
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| u64::from_le_bytes(*chunk))
}

impl Recording {
    /// The events in the order the driver took them, with the ring of each.
    pub(crate) fn taken(&self) -> Vec<(u16, Trb)> {
        let mut next: BTreeMap<u16, usize> = BTreeMap::new();
        self.order
            .iter()
            .filter_map(|mark| {
                let Mark::Event(ring) = *mark else {
                    return None;
                };
                let index = next.entry(ring).or_default();
                let event = self.events.get(&ring)?.get(*index).copied()?;
                *index += 1;
                Some((ring, event))
            })
            .collect()
    }

    /// The run up to its `marks`th observation: what came after is dropped.
    pub(crate) fn prefix(&self, marks: usize) -> Self {
        let order: Vec<Mark> = self.order.iter().take(marks).copied().collect();
        let count = |kind: Mark| order.iter().filter(|mark| **mark == kind).count();
        let mut events = BTreeMap::new();
        for (ring, all) in &self.events {
            let kept = count(Mark::Event(*ring));
            events.insert(*ring, all.iter().take(kept).copied().collect());
        }
        let taken = order
            .iter()
            .filter(|mark| matches!(mark, Mark::Event(_)))
            .count();
        Self {
            layout: self.layout,
            events,
            contexts: self
                .contexts
                .iter()
                .filter(|snapshot| snapshot.after <= taken)
                .cloned()
                .collect(),
            settled: self
                .settled
                .iter()
                .filter(|settled| settled.after <= taken)
                .cloned()
                .collect(),
            doorbells: self
                .doorbells
                .iter()
                .filter(|doorbell| doorbell.after <= taken)
                .copied()
                .collect(),
            registers: self
                .registers
                .iter()
                .take(count(Mark::Register))
                .copied()
                .collect(),
            buffers: self
                .buffers
                .iter()
                .take(count(Mark::Buffer))
                .cloned()
                .collect(),
            interrupts: self
                .interrupts
                .iter()
                .take(count(Mark::Interrupt))
                .copied()
                .collect(),
            moderation: self.moderation.clone(),
            order,
        }
    }

    /// The observations with a value inside one of the `arena` ranges: the
    /// guest must never see an address of the memory the layer keeps for
    /// itself.
    ///
    /// Events and contexts are searched by aligned Dword and Qword. A register
    /// is searched by the value read, and a Dword read followed by one of the
    /// Dword above it by the Qword the two make. A buffer is searched by
    /// aligned Qword only: the guest's own data is arbitrary, and a Dword of it
    /// falls into a small arena too often to mean anything.
    pub(crate) fn leaks(&self, arena: &[Range<u64>]) -> Vec<Leak> {
        let inside = |value: u64| arena.iter().any(|range| range.contains(&value));
        let mut leaks = Vec::new();
        let mut check = |rule, index, found: &mut dyn Iterator<Item = u64>| {
            leaks.extend(found.filter(|value| inside(*value)).map(|value| Leak {
                rule,
                index,
                value,
            }));
        };
        for events in self.events.values() {
            for (index, event) in events.iter().enumerate() {
                let bytes = event.to_le_bytes();
                check(
                    Rule::Events,
                    index,
                    &mut dwords(&bytes).chain(qwords(&bytes)),
                );
            }
        }
        for (index, snapshot) in self.contexts.iter().enumerate() {
            let bytes = &snapshot.bytes;
            check(
                Rule::Contexts,
                index,
                &mut dwords(bytes).chain(qwords(bytes)),
            );
        }
        for (index, read) in self.registers.iter().enumerate() {
            let next = self.registers.get(index + 1);
            let pair = next
                .filter(|high| read.bytes == 4 && high.bytes == 4 && high.offset == read.offset + 4)
                .map(|high| merge(read.value, high.value, Part::Half(Half::High), true));
            check(
                Rule::Registers,
                index,
                &mut core::iter::once(read.value).chain(pair),
            );
        }
        for (index, (_, bytes)) in self.buffers.iter().enumerate() {
            check(Rule::Buffers, index, &mut qwords(bytes));
        }
        leaks
    }
}

/// A [`DriverApi`] that notes what crosses it.
pub(crate) struct Recorded<A> {
    /// The host underneath.
    inner: A,
    /// What was noted.
    recording: Recording,
    /// The Device Context Base Address Array, once the driver wrote it.
    dcbaa: u64,
    /// The slots enabled, once the driver wrote CONFIG.
    slots: u8,
    /// How far apart contexts are laid.
    stride: ContextStride,
    /// Events taken so far, on all rings.
    taken: usize,
    /// IMODI of each interrupter whose IMOD was written since the last reset.
    intervals: BTreeMap<u16, u16>,
}

/// Offset of USBCMD in the operational registers.
const USBCMD: u64 = 0x00;

/// Offset of CONFIG in the operational registers.
const CONFIG: u64 = 0x38;

/// Offset of DCBAAP in the operational registers.
const DCBAAP: u64 = 0x30;

/// Offset of HCCPARAMS1 in the capability registers.
const HCCPARAMS1: u64 = 0x10;

/// Bytes between the runtime registers and the interrupter register sets.
const INTERRUPTERS: u64 = 0x20;

/// Bytes of an interrupter register set.
const INTERRUPTER_BYTES: u64 = 0x20;

/// Interrupter register sets the runtime registers have room for (xHCI
/// §5.5.2).
const INTERRUPTER_SETS: u64 = 1024;

/// Offset of IMOD in an interrupter register set.
const IMOD: u64 = 0x04;

/// IMODI after a reset: 4000 intervals of 250 ns (xHCI Table 5-39).
pub(crate) const DEFAULT_INTERVAL: u16 = 4000;

/// Device slots a doorbell array has besides the Host Controller's (xHCI
/// §5.6).
const SLOT_DOORBELLS: u64 = 255;

impl<A: DriverApi> Recorded<A> {
    /// Notes what crosses `inner`.
    pub(crate) fn new(mut inner: A) -> Self {
        let parameters = u32::try_from(inner.read(HCCPARAMS1, Width::Dword)).expect("a Dword");
        let stride = if CapabilityParameters1::from_bits(parameters).context_size() {
            ContextStride::Bytes64
        } else {
            ContextStride::Bytes32
        };
        let recording = Recording {
            layout: inner.layout(),
            ..Recording::default()
        };
        Self {
            inner,
            recording,
            dcbaa: 0,
            slots: 0,
            stride,
            taken: 0,
            intervals: BTreeMap::new(),
        }
    }

    /// What was noted.
    pub(crate) fn recording(&self) -> &Recording {
        &self.recording
    }

    /// The host underneath.
    pub(crate) fn inner(&self) -> &A {
        &self.inner
    }

    /// The host underneath, no longer recorded.
    pub(crate) fn into_inner(self) -> A {
        self.inner
    }

    /// Notes the Output Device Contexts that changed.
    fn snapshot(&mut self) {
        if self.dcbaa == 0 {
            return;
        }
        for slot in 1..=self.slots {
            let mut entry = [0; 8];
            let at = Iova::new(self.dcbaa + 8 * u64::from(slot));
            if self.inner.memory().read(at, &mut entry).is_err() {
                continue;
            }
            let output = u64::from_le_bytes(entry);
            if output == 0 {
                continue;
            }
            let mut bytes =
                alloc::vec![0; 32 * usize::try_from(self.stride.bytes()).expect("a size")];
            if self
                .inner
                .memory()
                .read(Iova::new(output), &mut bytes)
                .is_err()
            {
                continue;
            }
            let last = self
                .recording
                .contexts
                .iter()
                .rev()
                .find(|snapshot| snapshot.slot == slot);
            if last.is_none_or(|last| last.bytes != bytes) {
                self.recording.contexts.push(Snapshot {
                    after: self.taken,
                    slot,
                    bytes,
                });
            }
        }
    }

    /// The contexts the command that `event` completes wrote, read from the
    /// command and, for a Configure Endpoint Command, its Input Control
    /// Context: the slot and the default control endpoint for Address Device
    /// and Evaluate Context, the slot and each context added or dropped for
    /// Configure Endpoint (all of them to deconfigure), the endpoint named by
    /// Stop Endpoint, Reset Endpoint and Set TR Dequeue Pointer, all of them
    /// for Reset Device, and the slot for Disable Slot.
    fn settled(&self, event: CommandCompletionEventTrb) -> Option<Settled> {
        let mut bytes = [0; 16];
        let at = event.command_trb_pointer().iova();
        self.inner.memory().read(at, &mut bytes).ok()?;
        let command = Trb::from_le_bytes(bytes);
        let mut units = [false; 32];
        let mut endpoint = |id: EndpointId| {
            if let Some(unit) = units.get_mut(usize::from(id.get())) {
                *unit = true;
            }
        };
        match command.trb_type().known()? {
            TrbType::AddressDeviceCommand | TrbType::EvaluateContextCommand => {
                units[0] = true;
                units[1] = true;
            }
            TrbType::ConfigureEndpointCommand => {
                let configure = ConfigureEndpointCommandTrb::from_trb(command);
                if configure.deconfigure() {
                    units = [true; 32];
                } else {
                    let input = configure.input_context_pointer().iova();
                    let control: InputControlContext = load(self.inner.memory(), input).ok()?;
                    units[0] = true;
                    for index in 1..32 {
                        let id = EndpointId::new(index).expect("below 32");
                        if control.dword0.drop_context_flags().contains(id)
                            || control.dword1.add_context_flags().contains(id)
                        {
                            units[usize::from(index)] = true;
                        }
                    }
                }
            }
            TrbType::StopEndpointCommand => {
                endpoint(StopEndpointCommandTrb::from_trb(command).endpoint_id());
            }
            TrbType::ResetEndpointCommand => {
                endpoint(ResetEndpointCommandTrb::from_trb(command).endpoint_id());
            }
            TrbType::SetTrDequeuePointerCommand => {
                endpoint(SetTrDequeuePointerCommandTrb::from_trb(command).endpoint_id());
            }
            TrbType::ResetDeviceCommand => units = [true; 32],
            TrbType::DisableSlotCommand => units[0] = true,
            _ => return None,
        }
        Some(Settled {
            after: self.taken,
            slot: event.slot_id(),
            units,
        })
    }

    /// Notes a write that bounds how far apart interrupts come, or a doorbell.
    fn note_write(&mut self, offset: u64, width: Width, value: u64) {
        let layout = self.inner.layout();
        let now = self.inner.now();
        if offset == layout.operational + USBCMD {
            let written = UsbCommand::from_bits(low(value));
            if written.host_controller_reset() || written.light_host_controller_reset() {
                self.intervals.clear();
                self.recording.moderation.push(Moderation {
                    at: now,
                    interrupter: None,
                    interval: DEFAULT_INTERVAL,
                });
            }
            return;
        }
        let doorbell = offset
            .checked_sub(layout.doorbells)
            .filter(|relative| relative.is_multiple_of(4))
            .map(|relative| relative / 4)
            .filter(|slot| (1..=SLOT_DOORBELLS).contains(slot));
        if let Some(slot) = doorbell {
            self.recording.doorbells.push(Doorbell {
                after: self.taken,
                slot: u8::try_from(slot).expect("a slot"),
                target: DoorbellRegister::from_bits(low(value)).db_target(),
            });
            return;
        }
        let Some(relative) = offset
            .checked_sub(layout.runtime + INTERRUPTERS)
            .filter(|relative| *relative < INTERRUPTER_SETS * INTERRUPTER_BYTES)
        else {
            return;
        };
        let index = u16::try_from(relative / INTERRUPTER_BYTES).expect("below 1024");
        let field = relative % INTERRUPTER_BYTES;
        let moderation = match (field, width) {
            // IMAN, which may clear IE and so the counter.
            (0, Width::Dword) => None,
            (IMOD, Width::Dword) => Some(low(value)),
            // IMAN and IMOD at once.
            (0, Width::Qword) => Some(high(value)),
            _ => return,
        };
        if let Some(moderation) = moderation {
            let written = InterrupterModeration::from_bits(moderation);
            self.intervals
                .insert(index, written.interrupt_moderation_interval());
        }
        let interval = self
            .intervals
            .get(&index)
            .copied()
            .unwrap_or(DEFAULT_INTERVAL);
        self.recording.moderation.push(Moderation {
            at: now,
            interrupter: Some(index),
            interval,
        });
    }
}

impl<A: DriverApi> DriverApi for Recorded<A> {
    fn layout(&self) -> Layout {
        self.inner.layout()
    }

    fn read(&mut self, offset: u64, width: Width) -> u64 {
        let raw = self.inner.read(offset, width);
        let layout = self.inner.layout();
        // MFINDEX counts while the controller runs.
        if offset == layout.runtime {
            return raw;
        }
        let relative = offset.checked_sub(layout.runtime + INTERRUPTERS);
        let moderation = relative.is_some_and(|relative| {
            relative % INTERRUPTER_BYTES == IMOD && relative < INTERRUPTER_SETS * INTERRUPTER_BYTES
        });
        // IMODC counts down in the upper half of IMOD.
        let value = if moderation { raw % 0x1_0000 } else { raw };
        self.recording.registers.push(Read {
            offset,
            bytes: width.bytes(),
            value,
        });
        self.recording.order.push(Mark::Register);
        raw
    }

    fn write(&mut self, offset: u64, width: Width, value: u64) {
        let operational = self.inner.layout().operational;
        if offset == operational + DCBAAP {
            self.dcbaa = value;
        } else if offset == operational + CONFIG {
            self.slots = u8::try_from(value % 0x100).expect("a byte");
        }
        self.note_write(offset, width, value);
        self.inner.write(offset, width, value);
    }

    fn memory(&self) -> &TestMemory {
        self.inner.memory()
    }

    fn allocate(&mut self, bytes: u64, align: u64) -> Iova {
        self.inner.allocate(bytes, align)
    }

    fn wait(&mut self, nanos: Nanos) {
        self.inner.wait(nanos);
    }

    fn now(&self) -> Nanos {
        self.inner.now()
    }

    fn interrupts(&mut self) -> Vec<Delivery> {
        let deliveries = self.inner.interrupts();
        for delivery in &deliveries {
            let (interrupter, message) = match delivery.signal {
                Signal::Message { interrupter, .. } => (interrupter, true),
                Signal::Pin { asserted: true } => (0, false),
                // The pin falling is not an interrupt.
                Signal::Pin { asserted: false } => continue,
            };
            self.recording.interrupts.push(Interrupt {
                interrupter,
                message,
                at: delivery.at,
                taken: self.taken,
            });
            self.recording.order.push(Mark::Interrupt);
        }
        deliveries
    }

    fn took_event(&mut self, interrupter: u16, event: Trb) {
        self.recording
            .events
            .entry(interrupter)
            .or_default()
            .push(event);
        self.recording.order.push(Mark::Event(interrupter));
        self.taken += 1;
        if let Some(settled) = event
            .view::<CommandCompletionEventTrb>()
            .and_then(|completion| self.settled(completion))
        {
            self.recording.settled.push(settled);
        }
        self.snapshot();
        self.inner.took_event(interrupter, event);
    }

    fn read_buffer(&mut self, at: Iova, bytes: &[u8]) {
        self.recording.buffers.push((at.as_u64(), bytes.to_vec()));
        self.recording.order.push(Mark::Buffer);
        self.inner.read_buffer(at, bytes);
    }
}

#[cfg(test)]
mod tests;
