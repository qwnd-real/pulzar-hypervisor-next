//! The event shadow, one per interrupter: the Event Ring the controller
//! writes, the guest's Event Ring the layer writes in its place, and the
//! interrupter as the guest sees it (xHCI §4.9.4, §4.17, Figure 4-22).
//!
//! The layer is the controller as far as the guest's ring is concerned: it
//! runs the producer side of Figure 4-12 on it, and moves each event the
//! guest is to see there from the shadow ring, in order. The interrupter's
//! moderation, its pending and busy flags and the interrupt they let through
//! are modelled from what was pushed to the guest's ring, not from what the
//! controller did.

use zerocopy::FromBytes;

#[cfg(test)]
mod tests;

use super::{Census, Cx, Nanos, State, Virtual, journal::Kind, mice::ENDPOINTS};
use crate::{
    DmaSpace, Iova,
    arena::{Class, Quiescence},
    backend::Arena,
    config::Signalling,
    layout::{
        CommandCompletionEventTrb, CompletionCode, EventRingDequeuePointer,
        EventRingDequeuePointerWrite, EventRingSegmentTableBaseAddress, EventRingSegmentTableEntry,
        EventRingSegmentTableSize, HostControllerEventTrb, InterrupterManagement,
        InterrupterManagementWrite, InterrupterModeration, InterrupterTarget, IsochTrb, NormalTrb,
        Ptr16, Ptr64, TransferEventTrb, Trb, TrbType, TrbView,
    },
    mmio::{Half, InterrupterRegister, Pair, low, part},
    mouse::physical::PHYSICAL_TDS,
    ring::{
        GuestEventRing, Pushed, QUEUED_COMMANDS, RingMemory, Room, SHADOW_SEGMENTS, ShadowEventRing,
    },
};

/// Nanoseconds in a moderation interval (xHCI Table 5-39).
const MODERATION_TICK: Nanos = 250;

/// IMODI after a reset: 4000 intervals, one millisecond (xHCI Table 5-39).
const DEFAULT_INTERVAL: u16 = 4000;

/// Events one pump moves at most, so that the time it takes is bounded.
const PUMP_BUDGET: usize = 128;

/// Space beyond the guest's ring for hidden commands, each private TD and
/// each endpoint's Stop event, plus the ring's full-error slot.
const HIDDEN_MARGIN: u64 =
    QUEUED_COMMANDS as u64 + ENDPOINTS as u64 * (PHYSICAL_TDS as u64 + 1) + 1;

/// TRBs of the largest Event Ring segment (xHCI Table 6-95).
const SEGMENT_TRBS: u64 = 4096;

/// Bytes of a TRB.
const TRB_BYTES: u64 = 16;

/// Bytes of an Event Ring Segment Table entry (xHCI §6.5).
const ENTRY_BYTES: u64 = 16;

/// Forwarded or synthesized events a controller defers at most before the
/// guest's rings take them.
pub(crate) const MADE: usize = 32;

/// A guest Stop Endpoint can produce a Transfer Event and its command reply.
pub(super) const COMMAND_EVENTS: usize = 2;

/// An interrupter's registers as a halted controller holds them.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Registers {
    /// IMAN.
    pub(crate) iman: u32,
    /// IMOD.
    pub(crate) imod: u32,
    /// ERSTSZ.
    pub(crate) erstsz: u32,
    /// ERSTBA.
    pub(crate) erstba: u64,
    /// ERDP.
    pub(crate) erdp: u64,
}

impl Registers {
    /// What interrupter `index` of the controller `hc` holds.
    pub(crate) fn read(hc: &dyn crate::backend::Registers, index: InterrupterTarget) -> Self {
        Self {
            iman: hc.iman(index).map_or(0, InterrupterManagement::into_bits),
            imod: hc.imod(index).map_or(
                InterrupterModeration::new()
                    .with_interrupt_moderation_interval(DEFAULT_INTERVAL)
                    .into_bits(),
                InterrupterModeration::into_bits,
            ),
            erstsz: hc
                .erstsz(index)
                .map_or(0, EventRingSegmentTableSize::into_bits),
            erstba: hc
                .erstba(index)
                .map_or(0, EventRingSegmentTableBaseAddress::into_bits),
            erdp: hc.erdp(index).map_or(0, EventRingDequeuePointer::into_bits),
        }
    }
}

bitflags::bitflags! {
    /// An interrupter's flags as Figure 4-22 has them, and the pump's own.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Flags: u8 {
        /// IMAN.IE.
        const IE = 1;
        /// IMAN.IP.
        const IP = 2;
        /// The Interrupt Pending Enable flag of Figure 4-22: an event that
        /// may raise an interrupt was pushed and the ring has not been seen
        /// empty.
        const IPE = 4;
        /// ERDP.EHB.
        const EHB = 8;
        /// The guest's ring was full when an event was due on it: the shadow
        /// ring is not read until the guest makes room.
        const STALLED = 16;
        /// The ring this one replaced waits for the controller to write to
        /// this one before it is handed out again.
        const REPLACING = 32;
    }
}

/// `flags` if `set`, else none.
fn flag(flags: Flags, set: bool) -> Flags {
    if set { flags } else { Flags::empty() }
}

/// One interrupter, its two rings and its state as the guest sees it.
pub(crate) struct Interrupter<M> {
    /// IE, IP, IPE and EHB, and the pump's own flags.
    flags: Flags,
    /// IMOD.IMODI.
    interval: u16,
    /// When the moderation counter reaches 0.
    expiry: Nanos,
    /// ERSTSZ, as written.
    erstsz: u32,
    /// ERSTBA, as written.
    erstba: u64,
    /// ERSTBA's halves.
    erstba_pair: Pair,
    /// ERDP, as written, but for EHB.
    erdp: u64,
    /// ERDP's halves.
    erdp_pair: Pair,
    /// The guest's ring, once it was given one that can be used.
    guest: Option<GuestEventRing>,
    /// The ring the controller writes in its place.
    shadow: Option<ShadowEventRing<M>>,
    /// TRBs the shadow ring holds in all.
    capacity: u64,
}

impl<M> Interrupter<M> {
    /// An interrupter whose registers read as `registers`.
    pub(crate) fn new(registers: Registers) -> Self {
        let management = InterrupterManagementWrite::from_bits(registers.iman);
        let moderation = InterrupterModeration::from_bits(registers.imod);
        Self {
            flags: Flags::empty()
                .union(flag(Flags::IE, management.interrupt_enable()))
                .union(flag(Flags::IP, management.interrupt_pending()))
                .union(flag(
                    Flags::EHB,
                    EventRingDequeuePointerWrite::from_bits(registers.erdp).event_handler_busy(),
                )),
            interval: moderation.interrupt_moderation_interval(),
            expiry: 0,
            erstsz: registers.erstsz,
            erstba: registers.erstba,
            erstba_pair: Pair::default(),
            erdp: EventRingDequeuePointerWrite::from_bits(registers.erdp)
                .with_event_handler_busy(false)
                .into_bits(),
            erdp_pair: Pair::default(),
            guest: None,
            shadow: None,
            capacity: 0,
        }
    }

    /// An interrupter as a reset leaves it (xHCI Tables 5-38 to 5-42).
    pub(crate) fn reset() -> Self {
        Self::new(Registers {
            imod: InterrupterModeration::new()
                .with_interrupt_moderation_interval(DEFAULT_INTERVAL)
                .into_bits(),
            ..Registers::default()
        })
    }

    /// The ring the controller writes, to be retired.
    pub(crate) fn take_shadow(&mut self) -> Option<ShadowEventRing<M>> {
        self.guest = None;
        self.capacity = 0;
        self.shadow.take()
    }

    /// Whether the controller writes events to a ring of the layer's for this
    /// interrupter.
    pub(crate) const fn has_shadow(&self) -> bool {
        self.shadow.is_some()
    }

    /// IMAN.IE as the guest sees it.
    pub(crate) fn interrupts_enabled(&self) -> bool {
        self.flags.contains(Flags::IE)
    }

    /// Whether the guest gave this interrupter a ring: ERSTSZ is not 0 and
    /// ERSTBA is set.
    fn programmed(&self) -> bool {
        self.size() != 0 && self.erstba != 0
    }

    /// ERSTSZ's size.
    fn size(&self) -> u16 {
        EventRingSegmentTableSize::from_bits(self.erstsz).event_ring_segment_table_size()
    }

    /// The moderation counter at `now`, in intervals.
    fn counter(&self, now: Nanos) -> u16 {
        let left = self.expiry.saturating_sub(now).div_ceil(MODERATION_TICK);
        u16::try_from(left).unwrap_or(u16::MAX)
    }

    /// The guest's interval and remaining counter at `now`.
    fn moderation(&self, now: Nanos) -> InterrupterModeration {
        InterrupterModeration::new()
            .with_interrupt_moderation_interval(self.interval)
            .with_interrupt_moderation_counter(self.counter(now))
    }

    /// When an interrupt this interrupter owed from an earlier moment is to
    /// be raised, whether or not that moment has passed.
    ///
    /// Figure 4-22 raises the interrupt as soon as the moderation counter
    /// reaches 0 with an event pending, the handler not busy and interrupts
    /// enabled; a counter that ran out while nothing looked leaves a moment
    /// that is due now, and one the tick serves. Nothing else raises it: the
    /// controller's own interrupt for those events was consumed when the
    /// events were moved (xHCI §4.17.2).
    pub(crate) fn deadline(&self, virt: &Virtual) -> Option<Nanos> {
        let waiting = self.flags.contains(Flags::IPE)
            && !self.flags.contains(Flags::EHB)
            && self.flags.contains(Flags::IE)
            && virt.usbcmd.interrupter_enable();
        waiting.then_some(self.expiry)
    }

    /// What the guest's ERDP and ERSTBA say, for the guest's ring.
    fn table(&self) -> Option<(Ptr64, Ptr16)> {
        let table = EventRingSegmentTableBaseAddress::from_bits(self.erstba)
            .event_ring_segment_table_base_address();
        let dequeue =
            EventRingDequeuePointerWrite::from_bits(self.erdp).event_ring_dequeue_pointer();
        (self.erstba != 0).then_some((table, dequeue))
    }
}

/// What becomes of an event the controller wrote.
pub(crate) enum Fate {
    /// The guest sees it, as given.
    Forward(Trb),
    /// The guest never sees it.
    Hide,
}

impl<A: Arena> State<A> {
    /// The guest reads `register` of interrupter `index`.
    pub(super) fn read_interrupter<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        index: InterrupterTarget,
        register: InterrupterRegister,
    ) -> u64 {
        let slot = usize::from(index.get());
        self.pump(cx, slot);
        let Some(interrupter) = self.interrupters.get(slot) else {
            return 0;
        };
        match register {
            InterrupterRegister::Management => {
                let read = cx.hc.iman(index).ok();
                let base = read.map_or(
                    InterrupterManagementWrite::new(),
                    InterrupterManagementWrite::from_read,
                );
                u64::from(
                    base.with_interrupt_pending(interrupter.flags.contains(Flags::IP))
                        .with_interrupt_enable(interrupter.flags.contains(Flags::IE))
                        .into_bits(),
                )
            }
            InterrupterRegister::Moderation => {
                u64::from(interrupter.moderation(cx.now).into_bits())
            }
            InterrupterRegister::TableSize => u64::from(interrupter.erstsz),
            InterrupterRegister::TableBase(half) => part(interrupter.erstba, half),
            InterrupterRegister::Dequeue(half) => part(
                EventRingDequeuePointerWrite::from_bits(interrupter.erdp)
                    .with_event_handler_busy(interrupter.flags.contains(Flags::EHB))
                    .into_bits(),
                half,
            ),
        }
    }

    /// The guest writes `value` to `register` of interrupter `index`.
    pub(super) fn write_interrupter<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        index: InterrupterTarget,
        register: InterrupterRegister,
        value: u64,
    ) {
        let slot = usize::from(index.get());
        let addressing_64 = self.geometry.addressing_64;
        let pin = self.signalling == Signalling::Pin;
        let Some(interrupter) = self.interrupters.get_mut(slot) else {
            return;
        };
        match register {
            InterrupterRegister::Management => {
                let written = InterrupterManagementWrite::from_bits(low(value));
                let enabled = interrupter.flags.contains(Flags::IE);
                if written.interrupt_pending() {
                    interrupter.flags.remove(Flags::IP);
                    if pin {
                        // The moderation counter loads as the guest clears IP
                        // (xHCI Table 5-39).
                        interrupter.expiry =
                            cx.now + Nanos::from(interrupter.interval) * MODERATION_TICK;
                    }
                }
                interrupter.flags.set(Flags::IE, written.interrupt_enable());
                if !interrupter.flags.contains(Flags::IE) {
                    // Figure 4-22: clearing IE writes the counter to 0.
                    interrupter.expiry = cx.now;
                }
                let controller = InterrupterManagementWrite::new()
                    .with_rsvdp(written.rsvdp())
                    .with_interrupt_enable(interrupter.flags.contains(Flags::IE))
                    .with_interrupt_pending(pin && written.interrupt_pending());
                let _ = cx.hc.set_iman(index, controller);
                if interrupter.flags.contains(Flags::IE) && !enabled {
                    self.maybe_interrupt(cx, slot);
                }
                self.check_config(cx);
            }
            InterrupterRegister::Moderation => {
                let written = InterrupterModeration::from_bits(low(value));
                interrupter.interval = written.interrupt_moderation_interval();
                interrupter.expiry = if interrupter.flags.contains(Flags::IE) {
                    cx.now + Nanos::from(written.interrupt_moderation_counter()) * MODERATION_TICK
                } else {
                    cx.now
                };
                let _ = cx.hc.set_imod(index, interrupter.moderation(cx.now));
                self.maybe_interrupt(cx, slot);
            }
            InterrupterRegister::TableSize => {
                interrupter.erstsz = low(value);
                let size = interrupter.size();
                if let Some(guest) = &mut interrupter.guest {
                    guest.set_size(size);
                    self.grow_shadow(cx, slot);
                }
            }
            InterrupterRegister::TableBase(half) => {
                let old = interrupter.erstba;
                if let Some(written) =
                    interrupter
                        .erstba_pair
                        .write(old, half, value, addressing_64)
                {
                    interrupter.erstba = written;
                    self.build_shadow(cx, slot);
                    self.check_config(cx);
                }
            }
            InterrupterRegister::Dequeue(half) => self.write_erdp(cx, slot, half, value),
        }
    }

    /// The guest writes `value` to `half` of interrupter `slot`'s ERDP
    /// (xHCI §5.5.2.3.3): a 1 in EHB clears it, and the pointer says how far
    /// the guest has read.
    fn write_erdp<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        slot: usize,
        half: Option<Half>,
        value: u64,
    ) {
        let addressing_64 = self.geometry.addressing_64;
        let Some(interrupter) = self.interrupters.get_mut(slot) else {
            return;
        };
        let mut cleared = false;
        // EHB lies in the low half, which acts whatever the controller
        // addresses.
        if half != Some(Half::High)
            && EventRingDequeuePointerWrite::from_bits(value).event_handler_busy()
            && interrupter.flags.contains(Flags::EHB)
        {
            interrupter.flags.remove(Flags::EHB);
            cleared = true;
        }
        let old = interrupter.erdp;
        let Some(written) = interrupter.erdp_pair.write(old, half, value, addressing_64) else {
            if cleared {
                self.maybe_interrupt(cx, slot);
            }
            return;
        };
        let written =
            EventRingDequeuePointerWrite::from_bits(written).with_event_handler_busy(false);
        let pointer = written.event_ring_dequeue_pointer();
        if !self.inside_guest_ring(cx, slot, pointer.iova()) {
            // A pointer outside the guest's segments is one the specification
            // does not define: it is ignored.
            Census::count(&cx.shared.census().ignored);
            if cleared {
                self.maybe_interrupt(cx, slot);
            }
            return;
        }
        let Some(interrupter) = self.interrupters.get_mut(slot) else {
            return;
        };
        interrupter.erdp = written.into_bits();
        if let Some(guest) = &mut interrupter.guest {
            guest.set_dequeue(pointer);
            if guest.is_empty() {
                interrupter.flags.remove(Flags::IPE);
            }
        }
        if interrupter.flags.contains(Flags::STALLED) {
            interrupter.flags.remove(Flags::STALLED);
        }
        self.pump(cx, slot);
        self.maybe_interrupt(cx, slot);
    }

    /// Whether `at` lies in a segment of interrupter `slot`'s guest ring.
    fn inside_guest_ring<G: DmaSpace>(&self, cx: &Cx<'_, G>, slot: usize, at: Iova) -> bool {
        let Some(interrupter) = self.interrupters.get(slot) else {
            return false;
        };
        let Some((table, _)) = interrupter.table() else {
            return true;
        };
        if interrupter.guest.is_none() {
            return true;
        }
        (0..u64::from(interrupter.size())).any(|entry| {
            guest_segment(cx.guest, table, entry).is_some_and(|(base, trbs)| {
                at.as_u64() >= base.as_u64()
                    && at.as_u64() < base.as_u64() + u64::from(trbs) * TRB_BYTES
            })
        })
    }

    /// Builds interrupter `slot`'s shadow ring for the guest ring its ERSTBA
    /// names, retiring the one it had, and gives the controller the new one.
    pub(crate) fn build_shadow<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, slot: usize) {
        let Some(index) = u16::try_from(slot).ok().and_then(InterrupterTarget::new) else {
            return;
        };
        self.retire_shadow(slot, Quiescence::Switched(index));
        let Some(interrupter) = self.interrupters.get_mut(slot) else {
            return;
        };
        interrupter.flags.remove(Flags::IPE);
        interrupter.flags.remove(Flags::EHB);
        interrupter.flags.remove(Flags::IP);
        interrupter.flags.remove(Flags::STALLED);
        if !interrupter.programmed() {
            // ERSTSZ 0 disables a Secondary Event Ring (xHCI §5.5.2.3.1).
            let _ = cx.hc.set_erstsz(index, EventRingSegmentTableSize::new());
            return;
        }
        let Some((table, dequeue)) = interrupter.table() else {
            return;
        };
        // A table larger than the controller takes is one the specification
        // does not define: the entries it can take are used.
        let limit = 2_u16
            .checked_pow(u32::from(self.erst_max))
            .unwrap_or(u16::MAX);
        let size = interrupter.size();
        if size > limit {
            Census::count(&cx.shared.census().ignored);
        }
        let size = size.min(limit);
        let guest = match GuestEventRing::start(cx.guest, table, size, dequeue) {
            Ok(guest) => guest,
            Err(error) => {
                log::warn!("xhci: interrupter {slot}'s event ring cannot be used: {error}");
                Census::count(&cx.shared.census().ignored);
                if slot == 0 {
                    self.fail_stop(cx);
                } else {
                    let _ = cx.hc.set_erstsz(index, EventRingSegmentTableSize::new());
                }
                return;
            }
        };
        let capacity = guest_capacity(cx.guest, table, size);
        let Some((shadow, held)) = self.new_shadow(capacity + HIDDEN_MARGIN) else {
            log::warn!("xhci: no memory is left for interrupter {slot}'s event ring");
            self.fail_stop(cx);
            return;
        };
        let (dequeue, segment) = shadow.dequeue();
        let _ = cx.hc.set_erstsz(
            index,
            EventRingSegmentTableSize::new().with_event_ring_segment_table_size(shadow.size()),
        );
        let _ = cx.hc.set_erdp(
            index,
            EventRingDequeuePointerWrite::new()
                .with_event_ring_dequeue_pointer(dequeue)
                .with_dequeue_erst_segment_index(segment),
        );
        let _ = cx.hc.set_erstba(
            index,
            EventRingSegmentTableBaseAddress::new()
                .with_event_ring_segment_table_base_address(shadow.table()),
        );
        if let Some(interrupter) = self.interrupters.get_mut(slot) {
            interrupter.guest = Some(guest);
            interrupter.shadow = Some(shadow);
            interrupter.capacity = held;
            // Shared vectors or uncertain attribution may require forwarding
            // a raw arrival, so hardware keeps the guest's moderation too.
            let _ = cx.hc.set_imod(index, interrupter.moderation(cx.now));
        }
    }

    /// A shadow ring for `trbs` TRBs within the controller's segment limit,
    /// and how many it holds, from the arena.
    fn new_shadow(&mut self, trbs: u64) -> Option<(ShadowEventRing<A::Memory>, u64)> {
        let limit = self.shadow_segment_limit();
        let table = self
            .arena
            .alloc(Class::EventRing, ENTRY_BYTES * SHADOW_SEGMENTS as u64)
            .ok()?;
        let mut segments: heapless::Vec<A::Memory, SHADOW_SEGMENTS> = heapless::Vec::new();
        let mut held = 0;
        while held < trbs && segments.len() < limit {
            let bytes = (trbs - held).min(SEGMENT_TRBS) * TRB_BYTES;
            let Ok(segment) = self.arena.alloc(Class::EventRing, bytes) else {
                break;
            };
            held += (segment.bytes() / TRB_BYTES).min(SEGMENT_TRBS);
            if let Err(segment) = segments.push(segment) {
                self.arena.retire(segment, Quiescence::Reset);
                break;
            }
        }
        if held == 0 {
            // No table pointer reached hardware. Returning only this run
            // must not release memory retired for earlier DMA operations.
            self.discard(table);
            return None;
        }
        // A ring smaller than the guest's plus the margin pauses the
        // controller before the guest's would fill; it is still correct.
        match ShadowEventRing::new(table, segments) {
            Ok(shadow) => Some((shadow, held)),
            Err(_) => None,
        }
    }

    /// Adds segments to interrupter `slot`'s shadow ring if the guest's ring
    /// grew past it.
    fn grow_shadow<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, slot: usize) {
        let limit = self.shadow_segment_limit();
        let Some(index) = u16::try_from(slot).ok().and_then(InterrupterTarget::new) else {
            return;
        };
        let Some(interrupter) = self.interrupters.get(slot) else {
            return;
        };
        let Some((table, _)) = interrupter.table() else {
            return;
        };
        let Some(shadow) = &interrupter.shadow else {
            return;
        };
        let mut segments = usize::from(shadow.size());
        let needed = guest_capacity(cx.guest, table, interrupter.size()) + HIDDEN_MARGIN;
        let mut held = interrupter.capacity;
        while held < needed && segments < limit {
            let bytes = (needed - held).min(SEGMENT_TRBS) * TRB_BYTES;
            let Ok(segment) = self.arena.alloc(Class::EventRing, bytes) else {
                return;
            };
            let trbs = (segment.bytes() / TRB_BYTES).min(SEGMENT_TRBS);
            let Some(shadow) = self
                .interrupters
                .get_mut(slot)
                .and_then(|interrupter| interrupter.shadow.as_mut())
            else {
                self.arena.retire(segment, Quiescence::Reset);
                return;
            };
            match shadow.append(segment) {
                Ok(size) => {
                    segments = usize::from(size);
                    held += trbs;
                    let _ = cx.hc.set_erstsz(
                        index,
                        EventRingSegmentTableSize::new().with_event_ring_segment_table_size(size),
                    );
                }
                Err(_) => break,
            }
        }
        if let Some(interrupter) = self.interrupters.get_mut(slot) {
            interrupter.capacity = held;
        }
    }

    /// Physical ERST entries both the controller and the layer can address.
    fn shadow_segment_limit(&self) -> usize {
        2_usize
            .checked_pow(u32::from(self.erst_max))
            .unwrap_or(SHADOW_SEGMENTS)
            .min(SHADOW_SEGMENTS)
    }

    /// Retires interrupter `slot`'s shadow ring, to be handed out again once
    /// `until` has happened.
    pub(crate) fn retire_shadow(&mut self, slot: usize, until: Quiescence) {
        let Some(interrupter) = self.interrupters.get_mut(slot) else {
            return;
        };
        let Some(shadow) = interrupter.take_shadow() else {
            return;
        };
        interrupter
            .flags
            .set(Flags::REPLACING, matches!(until, Quiescence::Switched(_)));
        let (table, segments) = shadow.into_memory();
        self.arena.retire(table, until);
        for segment in segments {
            self.arena.retire(segment, until);
        }
    }

    /// Moves the events every shadow ring holds.
    pub(crate) fn pump_all<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) {
        for slot in 0..self.interrupters.len() {
            self.pump(cx, slot);
        }
    }

    /// Moves the events of the shadow rings an interrupt signalled: one bit
    /// per interrupter, bit 63 for all from 63 on.
    pub(crate) fn pump_signalled<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, bits: u64) {
        for slot in 0..self.interrupters.len() {
            let bit = u32::try_from(slot.min(63)).unwrap_or(63);
            if bits / 1_u64.checked_shl(bit).unwrap_or(1) % 2 == 1 {
                self.pump(cx, slot);
            }
        }
    }

    /// Moves the events interrupter `slot`'s shadow ring holds to its guest
    /// ring, retaining guest events that wait for room. Hidden events need
    /// no guest-ring space; the pump and deferred queue both stay bounded.
    ///
    /// The controller's ERDP is written once per pump, with EHB, whenever the
    /// controller raised an interrupt and the deferred queue can accept work.
    /// Writing EHB clears it (xHCI §4.9.4, Figure 4-22): a delayed arrival
    /// whose events were already moved must release it even if the shadow is
    /// empty. Exhausted deferred space keeps EHB set while an event waits,
    /// so the same blocked events cannot repeatedly raise interrupts.
    pub(crate) fn pump<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, slot: usize) {
        if !self.shadowing() {
            return;
        }
        let Some(index) = u16::try_from(slot).ok().and_then(InterrupterTarget::new) else {
            return;
        };
        // Read before the work below, which is where the events go.
        let asserted = self
            .interrupters
            .get(slot)
            .is_some_and(|interrupter| interrupter.shadow.is_some())
            && cx
                .hc
                .erdp(index)
                .is_ok_and(|erdp| erdp.event_handler_busy());
        let mut moved = 0;
        let mut blocked = false;
        while moved < PUMP_BUDGET {
            // Older guest events stay ahead of newly classified ones, but
            // their backpressure must not block hidden work at the head.
            self.flush_made(cx, slot);
            if !self.shadowing() {
                return;
            }
            // A pending stop gets the newly freed retention space before
            // unrelated physical events can fill it again.
            self.retry_guest_stop(cx);
            if !self.shadowing() {
                return;
            }
            let Some(interrupter) = self.interrupters.get_mut(slot) else {
                return;
            };
            let (Some(shadow), Some(_)) = (&mut interrupter.shadow, &interrupter.guest) else {
                break;
            };
            let event = match shadow.peek() {
                Ok(Some(event)) => event,
                Ok(None) => break,
                Err(_) => {
                    self.fail_stop(cx);
                    return;
                }
            };
            if interrupter.flags.contains(Flags::REPLACING) {
                // The controller writes the new ring: the one it replaced is
                // no longer reached.
                interrupter.flags.remove(Flags::REPLACING);
                self.arena.reclaim(Quiescence::Switched(index));
                continue;
            }
            // The shadow ring's own condition is not the guest's.
            if is_ring_full(event) {
                if let Some(shadow) = &mut interrupter.shadow {
                    shadow.advance();
                }
                Census::count(&cx.shared.census().hidden);
                moved += 1;
                continue;
            }
            // Classification retires commands and may synthesize their
            // replies. Reserve those slots before performing its effects.
            if !self.can_make(COMMAND_EVENTS) && !self.can_make(self.guest_event_budget(event)) {
                blocked = true;
                break;
            }
            let fate = self.classify(cx, event);
            let Some(interrupter) = self.interrupters.get_mut(slot) else {
                return;
            };
            if let Some(shadow) = &mut interrupter.shadow {
                shadow.advance();
            }
            moved += 1;
            match fate {
                Fate::Hide => Census::count(&cx.shared.census().hidden),
                Fate::Forward(event) => self.make_event(cx, slot, event),
            }
            if !self.shadowing() {
                return;
            }
        }
        let clear = !blocked;
        if moved > 0 || (asserted && clear) {
            self.write_dequeue(cx, slot, index, clear);
        }
        if (moved > 0 || asserted) && self.signalling == Signalling::Pin && slot == 0 {
            // The pin follows IP, independently of EHB (xHCI §4.17.3).
            // Deassert it even while exhausted deferred space keeps EHB set.
            let _ = cx.hc.set_iman(
                index,
                InterrupterManagementWrite::new()
                    .with_interrupt_enable(self.interrupters[slot].flags.contains(Flags::IE))
                    .with_interrupt_pending(true),
            );
        }
        self.copy_deferred(cx, false);
        self.look_for_mice(cx);
    }

    /// Writes what interrupter `slot`'s shadow ring holds as its dequeue to
    /// the controller's Event Ring Dequeue Pointer, releasing EHB only if
    /// `clear`: an event blocked by exhausted deferred space keeps EHB set.
    fn write_dequeue<G: DmaSpace>(
        &self,
        cx: &Cx<'_, G>,
        slot: usize,
        index: InterrupterTarget,
        clear: bool,
    ) {
        let Some(shadow) = self
            .interrupters
            .get(slot)
            .and_then(|interrupter| interrupter.shadow.as_ref())
        else {
            return;
        };
        let (dequeue, segment) = shadow.dequeue();
        let _ = cx.hc.set_erdp(
            index,
            EventRingDequeuePointerWrite::new()
                .with_event_ring_dequeue_pointer(dequeue)
                .with_dequeue_erst_segment_index(segment)
                .with_event_handler_busy(clear),
        );
    }

    /// What becomes of `event`, which interrupter `slot`'s shadow ring holds.
    fn classify<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, event: Trb) -> Fate {
        match event.trb_type().known() {
            Some(TrbType::CommandCompletionEvent) => self.complete_command(cx, event),
            Some(TrbType::TransferEvent) => self.transfer_event(cx, event),
            _ => Fate::Forward(event),
        }
    }

    /// Deferred slots classification can require unconditionally. Mouse
    /// reports check their own output capacity before consuming guest TDs.
    fn guest_event_budget(&self, event: Trb) -> usize {
        match event.trb_type().known() {
            Some(TrbType::CommandCompletionEvent) => {
                let completion = CommandCompletionEventTrb::from_trb(event);
                if completion.completion_code().known() == Some(CompletionCode::CommandRingStopped)
                {
                    1
                } else if self
                    .commands
                    .as_ref()
                    .is_some_and(|commands| commands.ring.executing_hidden())
                {
                    0
                } else {
                    COMMAND_EVENTS
                }
            }
            Some(TrbType::TransferEvent)
                if self.hides_mouse_event(TransferEventTrb::from_trb(event)) =>
            {
                0
            }
            _ => 1,
        }
    }

    /// Whether a guest ring with no room holds events back: the pump stops
    /// reading a shadow ring once the events made for the guest fill, and
    /// what lies behind them there waits for the guest, however long it takes
    /// to read its rings again.
    pub(super) fn held_back_by_guest(&self) -> bool {
        !self.made.is_empty()
            || self
                .interrupters
                .iter()
                .any(|interrupter| interrupter.flags.contains(Flags::STALLED))
    }

    /// Whether the layer can make `count` more events now.
    pub(crate) fn can_make(&self, count: usize) -> bool {
        self.made.len() + count <= MADE
    }

    /// Whether one event can be retained or written directly without waiting
    /// for a different interrupter's deferred events to drain.
    pub(super) fn can_publish_event<G: DmaSpace>(&self, cx: &Cx<'_, G>, slot: usize) -> bool {
        self.can_make(1)
            || (!self
                .made
                .iter()
                .any(|(target, _)| usize::from(*target) == slot)
                && self.interrupters.get(slot).is_some_and(|interrupter| {
                    !interrupter.flags.contains(Flags::STALLED)
                        && interrupter
                            .guest
                            .as_ref()
                            .is_none_or(|guest| matches!(guest.room(cx.guest), Ok(Room::Yes)))
                }))
    }

    /// Makes `event` for interrupter `slot`: it reaches the guest's ring
    /// after every event made for it before, and before any the shadow ring
    /// holds, as soon as the guest's ring has room. An interrupter the guest
    /// gave no ring takes no event, as a controller's does not (xHCI
    /// §4.17.4).
    pub(crate) fn make_event<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, slot: usize, event: Trb) {
        let ringed = self
            .interrupters
            .get(slot)
            .is_some_and(|interrupter| interrupter.guest.is_some());
        let Ok(index) = u16::try_from(slot) else {
            return;
        };
        if !ringed {
            Census::count(&cx.shared.census().hidden);
            return;
        }
        if !self.can_make(1) && self.can_publish_event(cx, slot) {
            if !self.write_guest_event(cx, slot, event) {
                self.fail_stop(cx);
            }
            return;
        }
        if self.made.push((index, event)).is_err() {
            // Every maker asks for room first.
            self.fail_stop(cx);
            return;
        }
        self.flush_made(cx, slot);
    }

    /// Writes the events made for interrupter `slot` to its guest ring,
    /// oldest first, for as long as it has room.
    fn flush_made<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, slot: usize) {
        loop {
            let Some(interrupter) = self.interrupters.get_mut(slot) else {
                return;
            };
            if interrupter.flags.contains(Flags::STALLED) {
                return;
            }
            let Some(index) = self
                .made
                .iter()
                .position(|(target, _)| usize::from(*target) == slot)
            else {
                return;
            };

            let Some(guest) = &mut interrupter.guest else {
                self.made.retain(|(target, _)| usize::from(*target) != slot);
                return;
            };
            match guest.room(cx.guest) {
                Ok(Room::Yes) => {
                    let (_, event) = self.made.remove(index);
                    self.write_guest_event(cx, slot, event);
                }
                Ok(Room::Last) => {
                    // The guest's ring is full: the error goes in the slot
                    // kept for it, and the event waits (Figure 4-12).
                    let waiting = self.made[index].1;
                    let _ = guest.push(cx.guest, waiting);
                    interrupter.flags.insert(Flags::STALLED);
                    interrupter.flags.insert(Flags::IPE);
                    Census::count(&cx.shared.census().full);
                    self.maybe_interrupt(cx, slot);
                    return;
                }
                Ok(Room::No) => {
                    interrupter.flags.insert(Flags::STALLED);
                    return;
                }
                Err(_) => {
                    self.fail_stop(cx);
                    return;
                }
            }
        }
    }

    /// Writes `event` to interrupter `slot`'s guest ring at once, returning
    /// whether the event reached it.
    fn write_guest_event<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, slot: usize, event: Trb) -> bool {
        let blocking = blocks(cx.guest, event);

        let Some(interrupter) = self.interrupters.get_mut(slot) else {
            return false;
        };
        let Some(guest) = &mut interrupter.guest else {
            return false;
        };
        let written = match guest.push(cx.guest, event) {
            Ok(Pushed::Written) => {
                Census::count(&cx.shared.census().forwarded);
                cx.shared.note(
                    cx.now,
                    Kind::Event,
                    u32::from(event.trb_type().get()) * 256 + event.status() / 0x100_0000,
                    event.parameter(),
                );
                if !blocking {
                    interrupter.flags.insert(Flags::IPE);
                }
                true
            }
            Ok(Pushed::Full) => {
                Census::count(&cx.shared.census().full);
                interrupter.flags.insert(Flags::IPE);
                interrupter.flags.insert(Flags::STALLED);
                false
            }
            Ok(Pushed::Stalled) => {
                interrupter.flags.insert(Flags::STALLED);
                false
            }
            Err(_) => {
                self.fail_stop(cx);
                return false;
            }
        };
        self.maybe_interrupt(cx, slot);
        written
    }

    /// Asserts interrupter `slot`'s interrupt if Figure 4-22 says it is due:
    /// an event may raise one, the handler is not busy, interrupts are
    /// enabled and the moderation counter is 0.
    pub(crate) fn maybe_interrupt<G>(&mut self, cx: &Cx<'_, G>, slot: usize) {
        let enabled = self.virt.usbcmd.interrupter_enable();
        let message = self.signalling != Signalling::Pin;
        let Some(interrupter) = self.interrupters.get_mut(slot) else {
            return;
        };
        if !(interrupter.flags.contains(Flags::IPE)
            && !interrupter.flags.contains(Flags::EHB)
            && interrupter.flags.contains(Flags::IE)
            && enabled
            && interrupter.expiry <= cx.now)
        {
            return;
        }
        let rose = !interrupter.flags.contains(Flags::IP);
        interrupter.flags.insert(Flags::IP);
        interrupter.flags.insert(Flags::EHB);
        interrupter.expiry = cx.now + Nanos::from(interrupter.interval) * MODERATION_TICK;
        if let Some(index) = u16::try_from(slot).ok().and_then(InterrupterTarget::new) {
            // Both counters restart at the guest interrupt, including one
            // found by a sweep or MMIO. The next hardware arrival then sees
            // an expired virtual window instead of waiting a second time.
            let _ = cx.hc.set_imod(index, interrupter.moderation(cx.now));
        }
        if rose {
            self.virt.status.set_event_interrupt(true);
        }
        if message {
            // A message clears IP once it is written (xHCI §4.17.5).
            interrupter.flags.remove(Flags::IP);
        }
        if let Ok(index) = u16::try_from(slot) {
            self.owed.set(index);
        }
    }

    /// Resets every interrupter as a controller reset does.
    pub(crate) fn reset_interrupters(&mut self) {
        for interrupter in &mut self.interrupters {
            *interrupter = Interrupter::reset();
        }
    }

    /// Writes the guest's own registers of every interrupter to the
    /// controller, undoing the layer's.
    pub(crate) fn give_back_interrupters<G>(&mut self, cx: &Cx<'_, G>) {
        for slot in 0..self.interrupters.len() {
            self.retire_shadow(slot, Quiescence::Halted);
            let Some(index) = u16::try_from(slot).ok().and_then(InterrupterTarget::new) else {
                continue;
            };
            let interrupter = &self.interrupters[slot];
            let _ = cx.hc.set_imod(
                index,
                InterrupterModeration::new()
                    .with_interrupt_moderation_interval(interrupter.interval),
            );
            let _ = cx.hc.set_erstsz(
                index,
                EventRingSegmentTableSize::from_bits(interrupter.erstsz),
            );
            let _ = cx.hc.set_erdp(
                index,
                EventRingDequeuePointerWrite::from_bits(interrupter.erdp),
            );
            if interrupter.erstba != 0 {
                let _ = cx.hc.set_erstba(
                    index,
                    EventRingSegmentTableBaseAddress::from_bits(interrupter.erstba),
                );
            }
        }
        self.arena.reclaim(Quiescence::Halted);
    }

    /// Builds the shadow of every interrupter the guest programmed that has
    /// none.
    pub(crate) fn build_missing_shadows<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) {
        for slot in 0..self.interrupters.len() {
            let interrupter = &self.interrupters[slot];
            if interrupter.programmed() && interrupter.shadow.is_none() {
                self.build_shadow(cx, slot);
            }
        }
    }
}

/// Whether `event` is the Event Ring Full Error of a shadow ring.
fn is_ring_full(event: Trb) -> bool {
    event.view::<HostControllerEventTrb>().is_some_and(|event| {
        event.completion_code().known() == Some(CompletionCode::EventRingFullError)
    })
}

/// Whether `event` is a blocking event: a Transfer Event a Normal or Isoch
/// TRB with Block Event Interrupt generated, reporting no error (xHCI
/// §4.17.5). The TRB is read from the guest's ring, which it still is in.
fn blocks(guest: &impl DmaSpace, event: Trb) -> bool {
    let Some(transfer) = event.view::<TransferEventTrb>() else {
        return false;
    };
    let succeeded = matches!(
        transfer.completion_code().known(),
        Some(CompletionCode::Success | CompletionCode::ShortPacket)
    );
    if !succeeded || transfer.event_data() {
        return false;
    }
    let Ok(trb) = guest.read_trb(Iova::new(transfer.trb_pointer())) else {
        return false;
    };
    trb.view::<NormalTrb>()
        .map(|normal| normal.block_event_interrupt())
        .or_else(|| {
            trb.view::<IsochTrb>()
                .map(|isoch| isoch.block_event_interrupt())
        })
        .unwrap_or(false)
}

/// The segment entry `entry` of the guest's Event Ring Segment Table at
/// `table` describes: where it begins and its TRBs.
fn guest_segment(guest: &impl DmaSpace, table: Ptr64, entry: u64) -> Option<(Iova, u16)> {
    let at = table.iova().checked_add(entry * ENTRY_BYTES)?;
    let mut bytes = [0; 16];
    guest.read(at, &mut bytes).ok()?;
    let entry = EventRingSegmentTableEntry::read_from_bytes(&bytes).ok()?;
    Some((
        entry.ring_segment_base_address().iova(),
        entry.ring_segment_size(),
    ))
}

/// TRBs the guest's ring of `size` segments at `table` holds in all.
fn guest_capacity(guest: &impl DmaSpace, table: Ptr64, size: u16) -> u64 {
    (0..u64::from(size))
        .filter_map(|entry| guest_segment(guest, table, entry))
        .map(|(_, trbs)| u64::from(trbs))
        .sum()
}
