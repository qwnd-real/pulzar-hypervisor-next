//! The device's side of an emulated endpoint: the private ring the
//! controller runs in place of the guest's, and the state the endpoint is in
//! on the controller (xHCI §4.6.8 to §4.6.10, §4.10.2).
//!
//! The endpoint runs on the controller only while the guest's runs, so that
//! the device sees the polling the guest would have caused, and nothing the
//! guest believes stopped is busy. What it takes to get there — a doorbell,
//! a Stop Endpoint Command, a recovery from a halt — is asked of the caller
//! one step at a time, and each step's completion is reported back.
//!
//! # Invariants
//!
//! - At most one command of the layer's own is in flight for the endpoint: a
//!   step is asked for only when the one before has completed.
//! - A halted endpoint is reset before it runs again, its ring emptied and
//!   pointed at again: the TD the device failed is not retried, a fresh one is.

use crate::{
    Iova,
    layout::{CompletionCode, InterrupterTarget, Ptr16, TransferEventTrb, TransferLength},
    ring::{Delivery, PrivateError, PrivateRing, RingMemory},
};

/// TDs the private ring keeps in flight.
pub const PHYSICAL_TDS: u16 = 4;

/// Errors in a row the layer retries silently while no TD of the guest's is
/// there to take them.
const SOFT_RETRIES: u8 = 3;

/// Where the endpoint is on the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    /// Running: the device is polled.
    Running,
    /// A Stop Endpoint Command of the layer's is in flight.
    Stopping,
    /// Stopped, its ring where it was: a doorbell runs it on.
    Stopped,
    /// Halted by an error of the device's.
    Halted,
    /// A Reset Endpoint Command of the layer's is in flight; the ring is
    /// pointed at again after it.
    Resetting,
    /// A Set TR Dequeue Pointer Command of the layer's is in flight,
    /// pointing the endpoint at the ring's start.
    Rehoming,
}

/// What the caller is to do for the endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Step {
    /// Ring the endpoint's doorbell.
    Doorbell,
    /// Place a Stop Endpoint Command for it.
    Stop,
    /// Place a Reset Endpoint Command for it, its transfer state not
    /// preserved.
    Reset,
    /// Place a Set TR Dequeue Pointer Command pointing it at `start`, with
    /// Dequeue Cycle State 1.
    Dequeue {
        /// The ring's start.
        start: Ptr16,
    },
}

/// What a Transfer Event of the endpoint comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// A TD completed with a report of this many bytes.
    Report(usize),
    /// The endpoint was stopped: nothing was lost.
    Stopped,
    /// The device answered with an error, which halted the endpoint.
    Error(CompletionCode),
}

/// The device's side of an emulated endpoint.
#[derive(Debug)]
pub struct Physical<M> {
    /// The ring.
    ring: PrivateRing<M>,
    /// Where the endpoint is.
    run: Run,
    /// Errors retried in a row.
    retries: u8,
    /// Whether the device is behind a Transaction Translator, whose errors
    /// the layer does not retry (xHCI §4.10.2.7).
    behind_tt: bool,
}

impl<M: RingMemory> Physical<M> {
    /// The device's side of an endpoint whose ring is `ring`, on a device
    /// behind a Transaction Translator if `behind_tt`. The endpoint is to be
    /// pointed at the ring's start; it is taken to be Stopped there.
    #[must_use]
    pub const fn new(ring: PrivateRing<M>, behind_tt: bool) -> Self {
        Self {
            ring,
            run: Run::Stopped,
            retries: 0,
            behind_tt,
        }
    }

    /// Where the endpoint is on the controller.
    #[must_use]
    pub const fn run(&self) -> Run {
        self.run
    }

    /// Where the endpoint is to be pointed: the ring's start.
    #[must_use]
    pub const fn start(&self) -> Ptr16 {
        self.ring.start()
    }

    /// Whether `event` names this endpoint's private ring. Its TDs have no
    /// Event Data TRBs, so an event carrying Event Data is earlier guest work.
    #[must_use]
    pub fn owns(&self, event: TransferEventTrb) -> bool {
        !event.event_data() && self.ring.contains(Iova::new(event.trb_pointer()))
    }

    /// The ring's memory and its buffers', to be retired once the controller
    /// no longer reaches them.
    pub fn into_memory(self) -> (M, M) {
        self.ring.into_memory()
    }

    /// The TDs queued from now on read up to `length` bytes and report to
    /// `interrupter`, as the guest's own last TD would have. A length the
    /// buffers cannot take keeps the length there was.
    pub fn follow(&mut self, length: TransferLength, interrupter: InterrupterTarget) {
        let _ = self.ring.set_transfer(length, interrupter);
    }

    /// What it takes for the endpoint to run if `running`, or to be still:
    /// the next step, if one is due and none is in flight.
    ///
    /// # Errors
    ///
    /// [`PrivateError::Memory`] if TDs could not be queued.
    pub fn want(&mut self, running: bool) -> Result<Option<Step>, PrivateError> {
        Ok(match (running, self.run) {
            (true, Run::Stopped) => {
                self.ring.fill()?;
                self.run = Run::Running;
                Some(Step::Doorbell)
            }
            (true, Run::Halted) => {
                self.run = Run::Resetting;
                Some(Step::Reset)
            }
            (false, Run::Running) => {
                self.run = Run::Stopping;
                Some(Step::Stop)
            }
            _ => None,
        })
    }

    /// Queues TDs again in place of those that completed, if the endpoint
    /// runs: returns whether the doorbell is to be rung.
    ///
    /// # Errors
    ///
    /// [`PrivateError::Memory`] if TDs could not be queued.
    pub fn refill(&mut self) -> Result<bool, PrivateError> {
        if self.run != Run::Running {
            return Ok(false);
        }
        Ok(self.ring.fill()? > 0)
    }

    /// What `event`, a Transfer Event of the endpoint, comes to; a report is
    /// copied into `into` as far as it fits.
    ///
    /// # Errors
    ///
    /// As [`PrivateRing::complete`].
    pub fn take(
        &mut self,
        event: TransferEventTrb,
        into: &mut [u8],
    ) -> Result<Taken, PrivateError> {
        Ok(match self.ring.complete(event, into)? {
            Delivery::Received { bytes } => {
                self.retries = 0;
                Taken::Report(usize::try_from(bytes).unwrap_or(usize::MAX))
            }
            Delivery::Stopped => Taken::Stopped,
            Delivery::Failed(code) => {
                self.run = Run::Halted;
                Taken::Error(code.known().unwrap_or(CompletionCode::UsbTransactionError))
            }
        })
    }

    /// The device answered with `code` and no TD of the guest's is there to
    /// take it: an error that may not recur is retried silently, unless the
    /// device is behind a Transaction Translator or it happened too often in
    /// a row (xHCI §4.10.2.7). The retry is a recovery as from any halt: the
    /// TD that failed moved no data, so a fresh one serves as well. Returns
    /// the step that retries it, or `None` if the error is to be charged to
    /// the guest's next TD.
    pub fn retry(&mut self, code: CompletionCode) -> Option<Step> {
        let transient = code == CompletionCode::UsbTransactionError;
        if !transient || self.behind_tt || self.retries >= SOFT_RETRIES || self.run != Run::Halted {
            return None;
        }
        self.retries += 1;
        self.run = Run::Resetting;
        Some(Step::Reset)
    }

    /// The layer's command for the endpoint completed with `code`: the next
    /// step of a recovery, if one follows.
    ///
    /// # Errors
    ///
    /// [`PrivateError::Memory`] if the ring could not be emptied.
    pub fn completed(&mut self, code: CompletionCode) -> Result<Option<Step>, PrivateError> {
        let success = code == CompletionCode::Success;
        Ok(match self.run {
            Run::Resetting if success => {
                // Nothing in flight survives the reset: the ring starts anew.
                self.ring.rewind()?;
                self.run = Run::Rehoming;
                Some(Step::Dequeue {
                    start: self.ring.start(),
                })
            }
            Run::Stopping | Run::Rehoming if success => {
                self.run = Run::Stopped;
                None
            }
            // A stop that fails with Context State Error found the endpoint
            // halted; a recovery that fails leaves it so.
            Run::Stopping | Run::Resetting | Run::Rehoming => {
                self.run = Run::Halted;
                None
            }
            Run::Running | Run::Stopped | Run::Halted => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{PHYSICAL_TDS, Physical, Run, Step, Taken};
    use crate::{
        Iova,
        iova::TestMemory,
        layout::{CompletionCode, InterrupterTarget, TransferEventTrb, TransferLength, TrbView},
        ring::{
            PrivateRing,
            model::{InterruptEndpoint, TestRun},
        },
    };

    const RING: u64 = 0x10_0000;
    const BUFFERS: u64 = 0x20_0000;

    fn physical(memory: &TestMemory, behind_tt: bool) -> Physical<TestRun<'_>> {
        let ring = TestRun::new(memory, Iova::new(RING), 0x1000);
        let buffers = TestRun::new(memory, Iova::new(BUFFERS), 0x1000);
        let ring = PrivateRing::new(
            ring,
            buffers,
            PHYSICAL_TDS,
            TransferLength::new(8).unwrap(),
            InterrupterTarget::new(0).unwrap(),
        )
        .unwrap();
        Physical::new(ring, behind_tt)
    }

    #[test]
    fn only_non_event_data_pointers_in_the_private_ring_belong_to_it() {
        let memory = TestMemory::new();
        let physical = physical(&memory, false);
        let event = TransferEventTrb::typed().with_trb_pointer(RING);
        assert!(physical.owns(event));
        assert!(physical.owns(event.with_trb_pointer(RING + 0xff0)));
        assert!(!physical.owns(event.with_trb_pointer(RING - 16)));
        assert!(!physical.owns(event.with_trb_pointer(RING + 0x1000)));
        assert!(!physical.owns(event.with_event_data(true)));
    }

    /// The device's next report, through the controller's endpoint, taken.
    fn deliver(
        physical: &mut Physical<TestRun<'_>>,
        memory: &TestMemory,
        endpoint: &mut InterruptEndpoint,
        report: &[u8],
    ) -> Taken {
        let event = endpoint.send(memory, report).expect("a TD queued");
        let mut into = [0; 8];
        let taken = physical.take(event, &mut into).unwrap();
        if let Taken::Report(bytes) = taken {
            assert_eq!(&into[..bytes], report);
        }
        taken
    }

    #[test]
    fn the_endpoint_runs_only_while_it_is_wanted_to() {
        let memory = TestMemory::new();
        let mut physical = physical(&memory, false);
        let mut endpoint = InterruptEndpoint::new(Iova::new(RING), true);
        assert_eq!(physical.run(), Run::Stopped);
        assert_eq!(physical.want(false).unwrap(), None);
        assert_eq!(physical.want(true).unwrap(), Some(Step::Doorbell));
        assert_eq!(physical.want(true).unwrap(), None);
        assert_eq!(
            deliver(&mut physical, &memory, &mut endpoint, &[1, 2, 3]),
            Taken::Report(3)
        );
        assert!(physical.refill().unwrap());
        // Stopped with the guest's endpoint, and on with it again.
        assert_eq!(physical.want(false).unwrap(), Some(Step::Stop));
        assert_eq!(physical.want(false).unwrap(), None);
        assert!(!physical.refill().unwrap());
        assert_eq!(physical.completed(CompletionCode::Success).unwrap(), None);
        assert_eq!(physical.run(), Run::Stopped);
        assert_eq!(physical.want(true).unwrap(), Some(Step::Doorbell));
        assert_eq!(
            deliver(&mut physical, &memory, &mut endpoint, &[4; 8]),
            Taken::Report(8)
        );
    }

    #[test]
    fn a_halt_is_recovered_with_a_reset_and_the_ring_anew() {
        let memory = TestMemory::new();
        let mut physical = physical(&memory, false);
        let mut endpoint = InterruptEndpoint::new(Iova::new(RING), true);
        let _ = physical.want(true).unwrap();
        let stall = endpoint.stall(&memory).unwrap();
        assert_eq!(
            physical.take(stall, &mut []).unwrap(),
            Taken::Error(CompletionCode::StallError)
        );
        assert_eq!(physical.run(), Run::Halted);
        // A stall is the device's answer until it is cleared: not retried.
        assert_eq!(physical.retry(CompletionCode::StallError), None);
        assert_eq!(physical.want(true).unwrap(), Some(Step::Reset));
        let start = physical.start();
        assert_eq!(
            physical.completed(CompletionCode::Success).unwrap(),
            Some(Step::Dequeue { start })
        );
        assert_eq!(physical.completed(CompletionCode::Success).unwrap(), None);
        endpoint.reset(Iova::new(RING), true);
        assert_eq!(physical.want(true).unwrap(), Some(Step::Doorbell));
        assert_eq!(
            deliver(&mut physical, &memory, &mut endpoint, &[7]),
            Taken::Report(1)
        );
    }

    #[test]
    fn a_stop_that_finds_the_endpoint_halted_leaves_it_halted() {
        let memory = TestMemory::new();
        let mut physical = physical(&memory, false);
        let _ = physical.want(true).unwrap();
        assert_eq!(physical.want(false).unwrap(), Some(Step::Stop));
        assert_eq!(
            physical
                .completed(CompletionCode::ContextStateError)
                .unwrap(),
            None
        );
        assert_eq!(physical.run(), Run::Halted);
    }

    #[test]
    fn transaction_errors_are_retried_a_few_times_unless_behind_a_translator() {
        let memory = TestMemory::new();
        let transaction_error = TransferEventTrb::typed()
            .with_trb_pointer(RING)
            .with_completion_code(CompletionCode::UsbTransactionError.into());
        let mut physical = physical(&memory, false);
        let _ = physical.want(true).unwrap();
        let start = physical.start();
        for _ in 0..3 {
            assert_eq!(
                physical.take(transaction_error, &mut []).unwrap(),
                Taken::Error(CompletionCode::UsbTransactionError)
            );
            assert_eq!(
                physical.retry(CompletionCode::UsbTransactionError),
                Some(Step::Reset)
            );
            assert_eq!(
                physical.completed(CompletionCode::Success).unwrap(),
                Some(Step::Dequeue { start })
            );
            assert_eq!(physical.completed(CompletionCode::Success).unwrap(), None);
            assert_eq!(physical.want(true).unwrap(), Some(Step::Doorbell));
        }
        let _ = physical.take(transaction_error, &mut []).unwrap();
        assert_eq!(physical.retry(CompletionCode::UsbTransactionError), None);
        // Behind a Transaction Translator, never.
        let memory = TestMemory::new();
        let mut translated = self::physical(&memory, true);
        let _ = translated.want(true).unwrap();
        let _ = translated.take(transaction_error, &mut []).unwrap();
        assert_eq!(translated.retry(CompletionCode::UsbTransactionError), None);
    }
}
