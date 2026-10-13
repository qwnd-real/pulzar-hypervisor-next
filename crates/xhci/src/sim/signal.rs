//! How an interrupt reaches the host: MSI-X, MSI or the `INTx` pin (xHCI
//! §4.17, §5.2.8), into a log a test reads.
//!
//! The controller does not write messages itself in a real system, a PCI
//! function does, under the mask bits of PCI configuration space and of the
//! MSI-X table. Those are modelled here as far as an xHC's behaviour depends
//! on them: a message that a mask holds back is not sent, its interrupt stays
//! pending, and it is sent once the mask is lifted.

use alloc::{vec, vec::Vec};

use super::Nanos;

/// Vectors MSI can have (PCI Local Bus Specification §6.8.1.3).
const MAX_MSI_VECTORS: usize = 32;

/// The MSI capability as software programmed it (PCI Local Bus Specification
/// §6.8.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Msi {
    /// Message Address.
    pub(crate) address: u64,
    /// Message Data, whose low bits are replaced with the vector.
    pub(crate) data: u32,
    /// Vectors enabled (Multiple Message Enable): 1, 2, 4, 8, 16 or 32.
    pub(crate) vectors: u8,
    /// Whether the function masks per vector.
    pub(crate) per_vector_masking: bool,
}

/// What reached the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signal {
    /// A Dword written to a message address.
    Message {
        /// The interrupter that asserted it.
        interrupter: u16,
        /// The vector it was sent on.
        vector: u16,
        /// Where it was written.
        address: u64,
        /// What was written.
        data: u32,
    },
    /// The `INTx` pin changed level.
    Pin {
        /// Whether it is now asserted.
        asserted: bool,
    },
}

/// A signal and when it happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Delivery {
    /// The virtual time.
    pub(crate) at: Nanos,
    /// What reached the host.
    pub(crate) signal: Signal,
}

/// An MSI-X table entry (PCI Local Bus Specification §6.8.2.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MsixEntry {
    /// Message Address.
    address: u64,
    /// Message Data.
    data: u32,
    /// Vector Control: Mask Bit, set after a reset.
    masked: bool,
}

/// The mechanism the function was enabled to use.
#[derive(Clone, Debug)]
enum Mechanism {
    /// None of the message mechanisms: the pin, which is the default.
    Pin,
    /// MSI, with the vectors masked.
    Msi {
        /// The capability.
        msi: Msi,
        /// Mask Bits, one per vector.
        masked: Vec<bool>,
    },
    /// MSI-X, with the function mask.
    MsiX {
        /// The table, one entry per interrupter.
        entries: Vec<MsixEntry>,
        /// The function's mask.
        function_masked: bool,
    },
}

/// The interrupt side of the function: its mechanism, what it holds back and
/// what it has delivered.
#[derive(Debug)]
pub(super) struct Signals {
    /// The mechanism enabled.
    mechanism: Mechanism,
    /// Pending bits, one per vector.
    pending: Vec<bool>,
    /// Interrupters whose message waits for a mask to lift, in the order they
    /// asserted.
    waiting: Vec<u16>,
    /// The level of the pin.
    pin: bool,
    /// What reached the host, not yet taken.
    log: Vec<Delivery>,
    /// Interrupters the controller has.
    interrupters: u16,
}

impl Signals {
    /// A function that has enabled none of the message mechanisms, for a
    /// controller with `interrupters`.
    pub(super) fn new(interrupters: u16) -> Self {
        Self {
            mechanism: Mechanism::Pin,
            pending: vec![false; usize::from(interrupters).max(MAX_MSI_VECTORS)],
            waiting: Vec::new(),
            pin: false,
            log: Vec::new(),
            interrupters,
        }
    }

    /// Whether the pin is the mechanism, which only Interrupter 0 may use
    /// (xHCI §4.17.4).
    pub(super) fn is_pin(&self) -> bool {
        matches!(self.mechanism, Mechanism::Pin)
    }

    /// Enables the pin alone.
    pub(super) fn use_pin(&mut self) {
        self.switch(Mechanism::Pin);
    }

    /// Enables MSI with `msi`, no vector masked.
    pub(super) fn use_msi(&mut self, msi: Msi) {
        let masked = vec![false; usize::from(msi.vectors)];
        self.switch(Mechanism::Msi { msi, masked });
    }

    /// Enables MSI-X, whose entries are all masked as a reset leaves them.
    pub(super) fn use_msix(&mut self) {
        let entry = MsixEntry {
            address: 0,
            data: 0,
            masked: true,
        };
        self.switch(Mechanism::MsiX {
            entries: vec![entry; usize::from(self.interrupters)],
            function_masked: false,
        });
    }

    /// Sets the message of MSI-X entry `index`.
    pub(super) fn set_entry(&mut self, index: u16, address: u64, data: u32) {
        if let Mechanism::MsiX { entries, .. } = &mut self.mechanism
            && let Some(entry) = entries.get_mut(usize::from(index))
        {
            entry.address = address;
            entry.data = data;
        }
    }

    /// Sets the Mask Bit of MSI-X entry `index`.
    pub(super) fn mask_entry(&mut self, index: u16, masked: bool) {
        if let Mechanism::MsiX { entries, .. } = &mut self.mechanism
            && let Some(entry) = entries.get_mut(usize::from(index))
        {
            entry.masked = masked;
        }
    }

    /// Sets the MSI-X Function Mask.
    pub(super) fn mask_function(&mut self, masked: bool) {
        if let Mechanism::MsiX {
            function_masked, ..
        } = &mut self.mechanism
        {
            *function_masked = masked;
        }
    }

    /// Sets the Mask Bit of MSI vector `vector`, if the function masks per
    /// vector.
    pub(super) fn mask_vector(&mut self, vector: u16, masked: bool) {
        if let Mechanism::Msi { msi, masked: bits } = &mut self.mechanism
            && msi.per_vector_masking
            && let Some(bit) = bits.get_mut(usize::from(vector))
        {
            *bit = masked;
        }
    }

    /// The Pending Bit of vector `vector`.
    pub(super) fn is_pending(&self, vector: u16) -> bool {
        self.pending
            .get(usize::from(vector))
            .copied()
            .unwrap_or(false)
    }

    /// Takes what reached the host since this was last called.
    pub(super) fn take(&mut self) -> Vec<Delivery> {
        core::mem::take(&mut self.log)
    }

    /// Changes the mechanism, dropping what was held for the old one.
    fn switch(&mut self, mechanism: Mechanism) {
        self.mechanism = mechanism;
        self.forget();
    }

    /// The vector interrupter `interrupter` is mapped to, if it has one (xHCI
    /// §4.17.1): its own entry for MSI-X, its index modulo the vectors enabled
    /// for MSI.
    fn vector_of(&self, interrupter: u16) -> Option<u16> {
        match &self.mechanism {
            Mechanism::Pin => None,
            Mechanism::Msi { msi, .. } => Some(interrupter % u16::from(msi.vectors)),
            Mechanism::MsiX { entries, .. } => {
                (usize::from(interrupter) < entries.len()).then_some(interrupter)
            }
        }
    }

    /// Whether a message on `vector` is held back.
    fn is_masked(&self, vector: u16) -> bool {
        match &self.mechanism {
            Mechanism::Pin => false,
            Mechanism::Msi { masked, .. } => {
                masked.get(usize::from(vector)).copied().unwrap_or(false)
            }
            Mechanism::MsiX {
                entries,
                function_masked,
            } => {
                *function_masked
                    || entries
                        .get(usize::from(vector))
                        .is_none_or(|entry| entry.masked)
            }
        }
    }

    /// The message of `vector`.
    fn message(&self, vector: u16) -> Option<(u64, u32)> {
        match &self.mechanism {
            Mechanism::Pin => None,
            Mechanism::Msi { msi, .. } => Some((msi.address, msi.data + u32::from(vector))),
            Mechanism::MsiX { entries, .. } => entries
                .get(usize::from(vector))
                .map(|entry| (entry.address, entry.data)),
        }
    }

    /// Interrupter `interrupter` asserts its interrupt at `now`. Returns
    /// whether the message was written, which clears IP; a message held back
    /// by a mask is written once the mask lifts.
    pub(super) fn raise(&mut self, interrupter: u16, now: Nanos) -> bool {
        let Some(vector) = self.vector_of(interrupter) else {
            return false;
        };
        if self.is_masked(vector) {
            self.pending[usize::from(vector)] = true;
            self.waiting.push(interrupter);
            return false;
        }
        self.send(interrupter, vector, now);
        true
    }

    /// Writes the messages that a mask held back and no mask holds back any
    /// longer, one for each vector however many interrupters waited on it, and
    /// returns the interrupters that were waiting.
    pub(super) fn release(&mut self, now: Nanos) -> Vec<u16> {
        let mut released = Vec::new();
        let mut sent = Vec::new();
        for vector in 0..self.pending.len() {
            let vector = u16::try_from(vector).expect("a vector");
            if !self.pending[usize::from(vector)] || self.is_masked(vector) {
                continue;
            }
            self.pending[usize::from(vector)] = false;
            let (mine, rest): (Vec<_>, Vec<_>) = core::mem::take(&mut self.waiting)
                .into_iter()
                .partition(|&interrupter| self.vector_of(interrupter) == Some(vector));
            self.waiting = rest;
            if let Some(&first) = mine.first() {
                sent.push((first, vector));
            }
            released.extend(mine);
        }
        for (interrupter, vector) in sent {
            self.send(interrupter, vector, now);
        }
        released
    }

    /// Drops the messages held back, as a controller reset does by clearing
    /// the IP flags that wait for them.
    pub(super) fn forget(&mut self) {
        self.pending.fill(false);
        self.waiting.clear();
    }

    /// The level of Interrupter 0's IP drives the pin, when the pin is the
    /// mechanism (xHCI §4.17.4).
    pub(super) fn follow_pin(&mut self, level: bool, now: Nanos) {
        if self.is_pin() && level != self.pin {
            self.pin = level;
            self.log.push(Delivery {
                at: now,
                signal: Signal::Pin { asserted: level },
            });
        }
    }

    /// Writes the message of `vector` for `interrupter`.
    fn send(&mut self, interrupter: u16, vector: u16, now: Nanos) {
        let Some((address, data)) = self.message(vector) else {
            return;
        };
        self.log.push(Delivery {
            at: now,
            signal: Signal::Message {
                interrupter,
                vector,
                address,
                data,
            },
        });
    }
}

#[cfg(test)]
mod tests {
    //! Interrupts as a driver meets them: when the controller asserts one,
    //! what moderation holds back, and which mask holds a message.

    use alloc::vec::Vec;

    use super::{Delivery, Msi, Signal};
    use crate::{
        layout::{CompletionCode, InterrupterManagement, TransferEventTrb, Trb, TrbView},
        sim::bench::{Bench, IE, USBSTS},
    };

    /// Where the test's messages are written.
    const ADDRESS: u64 = 0xFEE0_0000;

    /// An event that says `sequence`.
    fn event(sequence: u64) -> Trb {
        TransferEventTrb::typed()
            .with_trb_pointer(sequence * 16)
            .with_completion_code(CompletionCode::Success.into())
            .into_trb()
    }

    /// A running controller with an Event Ring on interrupter 0 and an
    /// MSI-X entry for it, unmasked, and interrupts enabled.
    fn bench_with_msix() -> Bench {
        let bench = Bench::with_events();
        bench.hc.use_msix();
        bench.hc.set_msix_entry(0, ADDRESS, 0x41);
        bench.hc.mask_msix_entry(0, false);
        bench.enable_interrupter(0);
        bench.run_with_interrupts();
        bench
    }

    /// The message interrupter `interrupter` writes on `vector` at `at`.
    fn message(at: u64, interrupter: u16, vector: u16, data: u32) -> Delivery {
        Delivery {
            at,
            signal: Signal::Message {
                interrupter,
                vector,
                address: ADDRESS,
                data,
            },
        }
    }

    /// IMAN of interrupter `index`.
    fn iman(bench: &Bench, index: u16) -> InterrupterManagement {
        InterrupterManagement::from_bits(bench.get_rt(index, 0x00))
    }

    /// The Msi capability with `vectors` vectors and per-vector masking.
    fn msi(vectors: u8, per_vector_masking: bool) -> Msi {
        Msi {
            address: ADDRESS,
            data: 0x40,
            vectors,
            per_vector_masking,
        }
    }

    #[test]
    fn a_non_blocking_event_writes_one_message_on_its_vector() {
        let bench = bench_with_msix();
        let start = bench.hc.config().power_on;
        bench.hc.advance(1_000);
        assert!(bench.hc.take_deliveries().is_empty());
        bench.hc.inject_event(0, event(0), true);
        assert_eq!(
            bench.hc.take_deliveries(),
            [message(start + 1_000, 0, 0, 0x41)]
        );
        // EINT is set, IP was cleared by the write's completion, and the
        // handler is busy (xHCI §4.17.2, §4.17.5).
        assert!(bench.status().event_interrupt());
        assert!(!iman(&bench, 0).interrupt_pending() && iman(&bench, 0).interrupt_enable());
        assert_ne!(bench.get_rt(0, 0x18) & 0b1000, 0);
        assert!(bench.hc.take_deliveries().is_empty());
    }

    #[test]
    fn blocking_events_write_no_message_and_the_next_event_does() {
        let bench = bench_with_msix();
        bench.hc.inject_event(0, event(0), false);
        bench.hc.advance(1_000_000);
        assert!(bench.hc.take_deliveries().is_empty());
        assert!(!bench.status().event_interrupt());
        // IPE is set by a Non-blocking Event, and the message follows it.
        bench.hc.inject_event(0, event(1), true);
        assert_eq!(bench.hc.take_deliveries().len(), 1);
    }

    #[test]
    fn a_busy_handler_and_the_moderation_counter_hold_the_next_message() {
        let bench = bench_with_msix();
        // 100 intervals of 250 ns.
        bench.set_rt(0, 0x04, 100);
        let first = bench.hc.config().power_on;
        bench.hc.inject_event(0, event(0), true);
        bench.hc.inject_event(0, event(1), true);
        bench.hc.inject_event(0, event(2), true);
        assert_eq!(bench.hc.take_deliveries(), [message(first, 0, 0, 0x41)]);
        // IMODC was loaded with IMODI, and counts down by 250 ns.
        assert_eq!(bench.counter(0), 100);
        bench.hc.advance(10_000);
        assert_eq!(bench.counter(0), 60);
        // The handler reads one event and clears EHB with the ring not empty:
        // IPE stays, and the message waits for the counter.
        assert_eq!(bench.read(0, 1).len(), 1);
        bench.acknowledge(0);
        assert!(bench.hc.take_deliveries().is_empty());
        bench.hc.advance(14_999);
        assert!(bench.hc.take_deliveries().is_empty());
        bench.hc.advance(1);
        assert_eq!(
            bench.hc.take_deliveries(),
            [message(first + 25_000, 0, 0, 0x41)]
        );
        // The counter was loaded again, and runs down to zero and stops.
        assert_eq!(bench.counter(0), 100);
        bench.hc.advance(1_000_000);
        assert_eq!(bench.counter(0), 0);
    }

    #[test]
    fn an_empty_ring_clears_the_pending_enable() {
        let bench = bench_with_msix();
        bench.set_rt(0, 0x04, 100);
        bench.hc.inject_event(0, event(0), true);
        bench.hc.inject_event(0, event(1), true);
        assert_eq!(bench.hc.take_deliveries().len(), 1);
        // The handler reads everything, and ERDP equals the Enqueue Pointer:
        // the ring is empty, and nothing is left to interrupt for.
        assert_eq!(bench.drain(0).len(), 2);
        bench.hc.advance(1_000_000);
        assert!(bench.hc.take_deliveries().is_empty());
        // The counter ran out long ago, so the next event is immediate.
        bench.hc.inject_event(0, event(2), true);
        assert_eq!(bench.hc.take_deliveries().len(), 1);
    }

    #[test]
    fn an_interval_of_zero_does_not_throttle() {
        let bench = bench_with_msix();
        bench.set_rt(0, 0x04, 0);
        bench.hc.inject_event(0, event(0), true);
        bench.hc.inject_event(0, event(1), true);
        assert_eq!(bench.read(0, 1).len(), 1);
        bench.acknowledge(0);
        assert_eq!(bench.hc.take_deliveries().len(), 2);
    }

    #[test]
    fn software_may_write_the_counter() {
        let bench = bench_with_msix();
        bench.set_moderation(0, 4000, 8);
        assert_eq!(bench.counter(0), 8);
        // A counter not yet at zero holds the first message back.
        bench.hc.inject_event(0, event(0), true);
        assert!(bench.hc.take_deliveries().is_empty());
        bench.hc.advance(1_999);
        assert!(bench.hc.take_deliveries().is_empty());
        bench.hc.advance(1);
        assert_eq!(bench.hc.take_deliveries().len(), 1);
        // With IE clear the counter reads zero, and stays there.
        bench.set_rt(0, 0x00, 0);
        assert_eq!(bench.counter(0), 0);
    }

    #[test]
    fn no_message_is_written_until_interrupts_are_enabled_in_both_places() {
        let bench = Bench::with_events();
        bench.hc.use_msix();
        bench.hc.set_msix_entry(0, ADDRESS, 0x41);
        bench.hc.mask_msix_entry(0, false);
        bench.run();
        bench.hc.inject_event(0, event(0), true);
        // INTE and IE are both clear.
        assert!(bench.hc.take_deliveries().is_empty());
        bench.enable_interrupter(0);
        assert!(bench.hc.take_deliveries().is_empty());
        bench.run_with_interrupts();
        assert_eq!(bench.hc.take_deliveries().len(), 1);
        // Clearing IE later stops the next one.
        bench.acknowledge(0);
        bench.set_rt(0, 0x00, 0);
        bench.hc.inject_event(0, event(1), true);
        assert!(bench.hc.take_deliveries().is_empty());
        bench.set_rt(0, 0x00, u64::from(IE));
        assert_eq!(bench.hc.take_deliveries().len(), 1);
    }

    #[test]
    fn the_pin_follows_ip_of_interrupter_0_alone() {
        let bench = Bench::with_events();
        // Back to the pin after another mechanism.
        bench.hc.use_msix();
        bench.hc.use_pin();
        bench.ring_up(1, &[16]);
        bench.enable_interrupter(0);
        bench.enable_interrupter(1);
        bench.run_with_interrupts();
        let start = bench.hc.config().power_on;
        bench.hc.inject_event(1, event(0), true);
        bench.hc.inject_event(0, event(0), true);
        // Only Interrupter 0 is enabled with the pin (xHCI §4.17.4), and IP
        // stays set until software clears it.
        assert_eq!(
            bench.hc.take_deliveries(),
            [Delivery {
                at: start,
                signal: Signal::Pin { asserted: true },
            }]
        );
        assert!(iman(&bench, 0).interrupt_pending() && !iman(&bench, 1).interrupt_pending());
        bench.hc.advance(500);
        bench.set_rt(0, 0x00, 0b11);
        assert_eq!(
            bench.hc.take_deliveries(),
            [Delivery {
                at: start + 500,
                signal: Signal::Pin { asserted: false },
            }]
        );
        // The handler is still busy: no second assertion.
        bench.hc.advance(10_000_000);
        assert!(bench.hc.take_deliveries().is_empty());
        assert_eq!(bench.read(0, 1).len(), 1);
        bench.acknowledge(0);
        bench.hc.inject_event(0, event(1), true);
        assert_eq!(bench.hc.take_deliveries().len(), 1);
        // The status register says an interrupt happened until software
        // clears it.
        assert!(bench.status().event_interrupt());
        bench.set_op(USBSTS, 0b1000);
        assert!(!bench.status().event_interrupt());
    }

    #[test]
    fn msi_maps_interrupters_to_vectors_by_modulo_and_adds_the_vector_to_the_data() {
        let bench = Bench::with_events();
        bench.ring_up(1, &[16]);
        bench.ring_up(2, &[16]);
        bench.hc.use_msi(msi(2, true));
        for index in 0..3 {
            bench.enable_interrupter(index);
        }
        bench.run_with_interrupts();
        let start = bench.hc.config().power_on;
        for index in 0..3 {
            bench.hc.inject_event(index, event(0), true);
        }
        assert_eq!(
            bench.hc.take_deliveries(),
            [
                message(start, 0, 0, 0x40),
                message(start, 1, 1, 0x41),
                message(start, 2, 0, 0x40),
            ]
        );
    }

    #[test]
    fn a_masked_msi_vector_holds_its_message_and_sends_one_when_unmasked() {
        let bench = Bench::with_events();
        bench.ring_up(1, &[16]);
        bench.ring_up(2, &[16]);
        bench.hc.use_msi(msi(2, true));
        for index in 0..3 {
            bench.enable_interrupter(index);
        }
        bench.run_with_interrupts();
        bench.hc.mask_msi_vector(0, true);
        let start = bench.hc.config().power_on;
        // Interrupters 0 and 2 share vector 0: its Pending Bit is one bit.
        bench.hc.inject_event(0, event(0), true);
        bench.hc.inject_event(2, event(0), true);
        assert!(bench.hc.take_deliveries().is_empty());
        assert!(bench.hc.vector_pending(0) && !bench.hc.vector_pending(1));
        // IP stays set for both: the write has not completed.
        assert!(iman(&bench, 0).interrupt_pending() && iman(&bench, 2).interrupt_pending());
        bench.hc.advance(7_000);
        bench.hc.mask_msi_vector(0, false);
        assert_eq!(
            bench.hc.take_deliveries(),
            [message(start + 7_000, 0, 0, 0x40)]
        );
        assert!(!bench.hc.vector_pending(0));
        assert!(!iman(&bench, 0).interrupt_pending() && !iman(&bench, 2).interrupt_pending());
    }

    #[test]
    fn a_function_without_per_vector_masking_cannot_mask_a_vector() {
        let bench = Bench::with_events();
        bench.hc.use_msi(msi(1, false));
        bench.enable_interrupter(0);
        bench.run_with_interrupts();
        bench.hc.mask_msi_vector(0, true);
        bench.hc.inject_event(0, event(0), true);
        assert_eq!(bench.hc.take_deliveries().len(), 1);
    }

    #[test]
    fn the_msix_function_mask_and_entry_masks_hold_messages() {
        let bench = Bench::with_events();
        bench.hc.use_msix();
        bench.hc.set_msix_entry(0, ADDRESS, 0x41);
        bench.enable_interrupter(0);
        bench.run_with_interrupts();
        let start = bench.hc.config().power_on;
        // Entries are masked as a reset leaves them.
        bench.hc.inject_event(0, event(0), true);
        assert!(bench.hc.take_deliveries().is_empty() && bench.hc.vector_pending(0));
        bench.hc.mask_msix_function(true);
        bench.hc.mask_msix_entry(0, false);
        assert!(bench.hc.take_deliveries().is_empty() && bench.hc.vector_pending(0));
        bench.hc.advance(3_000);
        bench.hc.mask_msix_function(false);
        assert_eq!(
            bench.hc.take_deliveries(),
            [message(start + 3_000, 0, 0, 0x41)]
        );
        assert!(!bench.hc.vector_pending(0));
        // An entry the table does not have is ignored.
        bench.hc.set_msix_entry(99, ADDRESS, 0);
        bench.hc.mask_msix_entry(99, false);
        assert!(!bench.hc.vector_pending(99));
    }

    #[test]
    fn a_controller_reset_drops_interrupts_held_back() {
        let bench = Bench::with_events();
        bench.hc.use_msix();
        bench.hc.set_msix_entry(0, ADDRESS, 0x41);
        bench.enable_interrupter(0);
        bench.run_with_interrupts();
        bench.hc.inject_event(0, event(0), true);
        assert!(bench.hc.vector_pending(0));
        bench.set_op(0, 0);
        bench.hc.advance(bench.hc.config().halt);
        bench.set_op(0, 0b10);
        assert!(!bench.hc.vector_pending(0));
        bench.hc.advance(bench.hc.config().reset);
        bench.hc.mask_msix_entry(0, false);
        assert!(bench.hc.take_deliveries().is_empty());
        assert!(!iman(&bench, 0).interrupt_pending());
    }

    #[test]
    fn messages_are_never_closer_than_the_moderation_interval() {
        let bench = bench_with_msix();
        // 40 intervals of 250 ns: 10 microseconds.
        bench.set_rt(0, 0x04, 40);
        let start = bench.hc.config().power_on;
        let mut times = Vec::new();
        for round in 0..6 {
            bench.hc.inject_event(0, event(round), true);
            bench.hc.inject_event(0, event(round + 100), true);
            bench.hc.advance(4_000);
            // Read one event each time, so the ring is never empty and IPE
            // stays set.
            if !bench.read(0, 1).is_empty() {
                bench.acknowledge(0);
            }
            bench.hc.advance(6_000);
            times.extend(
                bench
                    .hc
                    .take_deliveries()
                    .iter()
                    .map(|delivery| delivery.at),
            );
        }
        assert_eq!(times.first(), Some(&start));
        assert!(times.len() >= 4);
        assert!(times.windows(2).all(|pair| pair[1] - pair[0] >= 10_000));
    }
}
