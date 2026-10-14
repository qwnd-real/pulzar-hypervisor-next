//! What a driver observed of its controller, and when two runs observed the
//! same.
//!
//! [`Recorded`] wraps a [`DriverApi`] and notes what crosses it. A
//! [`Recording`] holds, for one run:
//!
//! 1. per Event Ring, the events in order, Cycle bits and every field;
//! 2. the Output Device Contexts as they stood when the driver took each event
//!    off a ring, a context noted when it changes;
//! 3. every register read, but for the bits that are not stable: `MFINDEX` and
//!    `IMODC`;
//! 4. the guest buffers the driver submitted, as it read them back;
//! 5. the interrupts that reached the guest, by interrupter, in order.
//!
//! [`equivalent`] compares two recordings rule by rule and names the first
//! difference with the rule it breaks. [`Recording::leaks`] checks the sixth
//! rule: that no value the guest observed equals an address of the arena the
//! layer keeps its shadow in.

use alloc::{collections::BTreeMap, string::String, vec::Vec};
use core::{fmt::Write as _, ops::Range};

use super::{
    Nanos, Width,
    driver::{DriverApi, Layout},
    signal::{Delivery, Signal},
};
use crate::{
    DmaSpace, Iova,
    iova::TestMemory,
    layout::{CapabilityParameters1, ContextStride, Trb},
};

/// The deviations of the shadow engine's design (`shadow-engine.md` §11) that a
/// comparison may be told to allow, each named for the rule it relaxes. They
/// are not applied yet: [`equivalent`] holds to equality whatever it is
/// given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Relaxation {
    /// D1: Event Ring Full pauses the controller later than bare metal.
    EventRingFullPause,
    /// D2: synthetic reports on a 1 ms grid.
    SyntheticReportGrid,
    /// D3: hidden events load the moderation counter.
    HiddenEventModeration,
    /// D4: spurious interrupts on unconfirmed routes.
    SpuriousInterrupts,
    /// D5: output contexts updated at event boundaries.
    ContextAtEventBoundary,
    /// D6: guest commands wait behind hidden ones.
    CommandsWaitBehindHidden,
    /// D7: physical errors with no guest TD.
    ErrorsWithoutTd,
    /// D8: emulated Stop event code follows the observed style.
    EmulatedStopStyle,
    /// D9: a zero-length packet after an exact multiple of MPS.
    ExactMultipleZlp,
    /// D10: `GET_REPORT(Input)` returns the device's true state.
    GetReportState,
    /// D11: save and restore unsupported.
    SaveRestore,
    /// D12: a layer-detected inconsistency shows as HCE.
    LayerInconsistency,
    /// D13: emulated commands complete with their placeholder.
    EmulatedCommandTiming,
    /// D14: a capped shadow event ring pauses the controller earlier.
    CappedShadowRing,
    /// D15: an endpoint with no guest TD is still polled.
    PollingWithoutTd,
}

impl Relaxation {
    /// Every deviation.
    pub(crate) const ALL: [Self; 15] = [
        Self::EventRingFullPause,
        Self::SyntheticReportGrid,
        Self::HiddenEventModeration,
        Self::SpuriousInterrupts,
        Self::ContextAtEventBoundary,
        Self::CommandsWaitBehindHidden,
        Self::ErrorsWithoutTd,
        Self::EmulatedStopStyle,
        Self::ExactMultipleZlp,
        Self::GetReportState,
        Self::SaveRestore,
        Self::LayerInconsistency,
        Self::EmulatedCommandTiming,
        Self::CappedShadowRing,
        Self::PollingWithoutTd,
    ];
}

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

/// What one run observed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Recording {
    /// The events of each interrupter's ring, in order.
    pub(crate) events: BTreeMap<u16, Vec<Trb>>,
    /// The Output Device Contexts, each noted when it changed.
    pub(crate) contexts: Vec<Snapshot>,
    /// The registers read, as offset, width in bytes and value.
    pub(crate) registers: Vec<(u64, u64, u64)>,
    /// The buffers the driver read, as address and contents.
    pub(crate) buffers: Vec<(u64, Vec<u8>)>,
    /// The interrupter of each interrupt that reached the guest, in order.
    pub(crate) interrupts: Vec<u16>,
}

/// The rules an equivalence is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rule {
    /// The events of a ring.
    Events,
    /// The Output Device Contexts.
    Contexts,
    /// The registers read.
    Registers,
    /// The buffers read.
    Buffers,
    /// The interrupts delivered.
    Interrupts,
}

/// The first thing two recordings disagree on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Difference {
    /// The rule it breaks.
    pub(crate) rule: Rule,
    /// Where in the sequence for that rule.
    pub(crate) index: usize,
    /// What the first run observed.
    pub(crate) first: String,
    /// What the second run observed.
    pub(crate) second: String,
}

/// Compares `first` and `second` rule by rule, returning the first difference.
/// `relaxations` names the deviations allowed; none is applied yet.
pub(crate) fn equivalent(
    first: &Recording,
    second: &Recording,
    relaxations: &[Relaxation],
) -> Result<(), Difference> {
    let _ = relaxations;
    let rings = first.events.keys().chain(second.events.keys());
    for ring in rings {
        let empty = Vec::new();
        let (a, b) = (
            first.events.get(ring).unwrap_or(&empty),
            second.events.get(ring).unwrap_or(&empty),
        );
        compare(Rule::Events, a, b)?;
    }
    compare(Rule::Contexts, &first.contexts, &second.contexts)?;
    compare(Rule::Registers, &first.registers, &second.registers)?;
    compare(Rule::Buffers, &first.buffers, &second.buffers)?;
    compare(Rule::Interrupts, &first.interrupts, &second.interrupts)
}

/// Finds the first place `a` and `b` differ.
fn compare<T: PartialEq + core::fmt::Debug>(
    rule: Rule,
    a: &[T],
    b: &[T],
) -> Result<(), Difference> {
    let shown = |item: Option<&T>| {
        item.map_or_else(
            || String::from("nothing"),
            |item| alloc::format!("{item:?}"),
        )
    };
    for index in 0..a.len().max(b.len()) {
        if a.get(index) != b.get(index) {
            return Err(Difference {
                rule,
                index,
                first: shown(a.get(index)),
                second: shown(b.get(index)),
            });
        }
    }
    Ok(())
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

/// Every value `bytes` could hold: each aligned Dword and Qword.
fn values(bytes: &[u8]) -> impl Iterator<Item = u64> + '_ {
    let dwords = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u64::from(u32::from_le_bytes(*chunk)));
    let qwords = bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| u64::from_le_bytes(*chunk));
    dwords.chain(qwords)
}

impl Recording {
    /// The observations with a value inside one of the `arena` ranges: the
    /// guest must never see an address of the memory the layer keeps for
    /// itself.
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
                check(Rule::Events, index, &mut values(&event.to_le_bytes()));
            }
        }
        for (index, snapshot) in self.contexts.iter().enumerate() {
            check(Rule::Contexts, index, &mut values(&snapshot.bytes));
        }
        for (index, (_, _, value)) in self.registers.iter().enumerate() {
            check(Rule::Registers, index, &mut core::iter::once(*value));
        }
        for (index, (_, bytes)) in self.buffers.iter().enumerate() {
            check(Rule::Buffers, index, &mut values(bytes));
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
}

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

impl<A: DriverApi> Recorded<A> {
    /// Notes what crosses `inner`.
    pub(crate) fn new(mut inner: A) -> Self {
        let parameters = u32::try_from(inner.read(HCCPARAMS1, Width::Dword)).expect("a Dword");
        let stride = if CapabilityParameters1::from_bits(parameters).context_size() {
            ContextStride::Bytes64
        } else {
            ContextStride::Bytes32
        };
        Self {
            inner,
            recording: Recording::default(),
            dcbaa: 0,
            slots: 0,
            stride,
            taken: 0,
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
}

impl<A: DriverApi> DriverApi for Recorded<A> {
    fn layout(&self) -> Layout {
        self.inner.layout()
    }

    fn read(&mut self, offset: u64, width: Width) -> u64 {
        let value = self.inner.read(offset, width);
        let layout = self.inner.layout();
        let interrupters = layout.runtime + INTERRUPTERS;
        let relative = offset.checked_sub(interrupters);
        let moderation = relative.is_some_and(|relative| {
            relative % INTERRUPTER_BYTES == 4 && offset < interrupters + 1024 * INTERRUPTER_BYTES
        });
        if offset == layout.runtime {
            // MFINDEX counts while the controller runs.
        } else if moderation {
            // IMODC counts down in the upper half.
            self.recording
                .registers
                .push((offset, width.bytes(), value % 0x1_0000));
        } else {
            self.recording
                .registers
                .push((offset, width.bytes(), value));
        }
        value
    }

    fn write(&mut self, offset: u64, width: Width, value: u64) {
        let operational = self.inner.layout().operational;
        if offset == operational + DCBAAP {
            self.dcbaa = value;
        } else if offset == operational + CONFIG {
            self.slots = u8::try_from(value % 0x100).expect("a byte");
        }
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

    fn interrupts(&mut self) -> Vec<Delivery> {
        let deliveries = self.inner.interrupts();
        for delivery in &deliveries {
            if let Signal::Message { interrupter, .. } = delivery.signal {
                self.recording.interrupts.push(interrupter);
            } else {
                self.recording.interrupts.push(0);
            }
        }
        deliveries
    }

    fn took_event(&mut self, interrupter: u16, event: Trb) {
        self.recording
            .events
            .entry(interrupter)
            .or_default()
            .push(event);
        self.taken += 1;
        self.snapshot();
        self.inner.took_event(interrupter, event);
    }

    fn read_buffer(&mut self, at: Iova, bytes: &[u8]) {
        self.recording.buffers.push((at.as_u64(), bytes.to_vec()));
        self.inner.read_buffer(at, bytes);
    }
}

/// Describes `difference` for a failed assertion.
pub(crate) fn describe(difference: &Difference) -> String {
    let mut text = String::new();
    write!(
        text,
        "{:?} differs at {}: {} against {}",
        difference.rule, difference.index, difference.first, difference.second
    )
    .expect("a string");
    text
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use usb::Speed;

    use super::{Recorded, Recording, Relaxation, Rule, Snapshot, describe, equivalent};
    use crate::{
        DmaSpace, Iova,
        layout::Trb,
        sim::{
            SimConfig, Width,
            bench::{CONFIG, DCBAAP, USBSTS, stub},
            driver::{Bare, DriverApi},
        },
    };

    /// A recording host over a controller that is ready.
    fn host() -> Recorded<Bare> {
        Recorded::new(Bare::new(&SimConfig::default()))
    }

    #[test]
    fn registers_are_noted_but_for_the_bits_that_count() {
        let mut host = host();
        let layout = host.layout();
        // MFINDEX is not noted at all.
        host.wait(1_000);
        host.read(layout.runtime, Width::Dword);
        host.read(layout.operational + USBSTS, Width::Dword);
        // IMODC is not noted: only IMODI is.
        host.write(layout.runtime + 0x24, Width::Dword, 0x0007_0064);
        host.read(layout.runtime + 0x24, Width::Dword);
        let noted = &host.recording().registers;
        assert_eq!(noted.len(), 2);
        assert_eq!(noted[0].0, layout.operational + USBSTS);
        assert_eq!(noted[1], (layout.runtime + 0x24, 4, 0x64));
        // A device can be plugged in underneath, and the controller kept the
        // rules.
        let (device, _) = stub(Speed::Full);
        host.inner().attach(1, device).expect("a free port");
        assert!(host.inner().hc().violations().is_empty());
    }

    #[test]
    fn events_buffers_and_interrupts_are_noted_in_order() {
        let mut host = host();
        let first = Trb::new().with_parameter(1);
        let second = Trb::new().with_parameter(2);
        host.took_event(0, first);
        host.took_event(1, second);
        host.read_buffer(Iova::new(0x1000), &[1, 2, 3]);
        assert!(host.interrupts().is_empty());
        let recording = host.recording();
        assert_eq!(recording.events[&0], [first]);
        assert_eq!(recording.events[&1], [second]);
        assert_eq!(recording.buffers, [(0x1000, alloc::vec![1, 2, 3])]);
    }

    #[test]
    fn an_output_context_is_noted_when_it_changes() {
        let mut host = host();
        let layout = host.layout();
        let dcbaa = host.allocate(16, 64);
        let output = host.allocate(32 * 32, 64);
        host.memory()
            .write(
                Iova::new(dcbaa.as_u64() + 8),
                &output.as_u64().to_le_bytes(),
            )
            .expect("guest memory");
        host.write(layout.operational + DCBAAP, Width::Qword, dcbaa.as_u64());
        host.write(layout.operational + CONFIG, Width::Dword, 1);
        let event = Trb::new();
        host.took_event(0, event);
        host.took_event(0, event);
        assert_eq!(host.recording().contexts.len(), 1);
        host.memory().write(output, &[9]).expect("guest memory");
        host.took_event(0, event);
        let contexts: Vec<&Snapshot> = host.recording().contexts.iter().collect();
        assert_eq!(contexts.len(), 2);
        assert_eq!((contexts[1].after, contexts[1].slot), (3, 1));
        assert_eq!(contexts[1].bytes[0], 9);
    }

    #[test]
    fn the_first_difference_names_its_rule_and_a_value_in_the_arena_is_a_leak() {
        let mut first = Recording::default();
        first.registers.push((4, 4, 1));
        first.buffers.push((0x1000, alloc::vec![1]));
        let mut second = first.clone();
        equivalent(&first, &second, &[]).expect("equal recordings");
        equivalent(&first, &second, &Relaxation::ALL).expect("relaxations are not applied yet");
        second.buffers[0].1.push(2);
        let difference = equivalent(&first, &second, &[]).expect_err("a changed buffer");
        assert_eq!((difference.rule, difference.index), (Rule::Buffers, 0));
        assert!(describe(&difference).contains("Buffers differs at 0"));
        first.registers.push((8, 8, 0xDEAD_0000_0010));
        let arena = 0xDEAD_0000_0000..0xDEAD_0001_0000;
        let leaks = first.leaks(core::slice::from_ref(&arena));
        assert_eq!(leaks.len(), 1);
        assert_eq!((leaks[0].rule, leaks[0].index), (Rule::Registers, 1));
    }
}
