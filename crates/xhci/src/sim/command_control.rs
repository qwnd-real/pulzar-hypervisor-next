//! Command Stop and Abort through the layer, including low-Dword-only
//! requests and high Dwords arriving after the ring has stopped or restarted.

use alloc::vec::Vec;

use super::{
    EventReader, SimConfig, Width,
    bench::{CONFIG, CRCR, DCBAAP, EHB, IE, INTE, RUN, USBCMD},
    driver::DriverApi,
    guest,
    producer::Producer,
    shadowed::Shadowed,
};
use crate::{
    Iova,
    controller::Phase,
    layout::{
        CommandCompletionEventTrb, CommandRingControl, CommandRingControlWrite, CompletionCode, Trb,
    },
};

/// Long enough for the test's queued commands to finish.
const SETTLE: u64 = 1_000_000;

/// One page of command or event TRBs.
const PAGE: u64 = 4096;

/// The number of TRBs in each test ring.
const TRBS: u16 = 256;

/// A controller behind the layer with guest command and event rings.
struct Commands {
    /// The controller and the layer through which the guest reaches it.
    host: Shadowed,
    /// The guest's command producer.
    ring: Producer,
    /// The guest's completion consumer.
    events: EventReader,
}

#[test]
fn low_only_stop_and_abort_take_effect_and_preserve_the_cursor() {
    for addressing_64 in [true, false] {
        for abort in [false, true] {
            let mut commands = Commands::new(addressing_64);
            let second = commands.stop(abort, Width::Dword);
            commands.resume(second, abort);
        }
    }
}

#[test]
fn qword_stop_and_abort_take_effect_and_preserve_the_cursor() {
    for addressing_64 in [true, false] {
        for abort in [false, true] {
            let mut commands = Commands::new(addressing_64);
            let second = commands.stop(abort, Width::Qword);
            commands.resume(second, abort);
        }
    }
}

#[test]
fn a_control_high_dword_after_stopping_does_not_rebase_the_ring() {
    for addressing_64 in [true, false] {
        for abort in [false, true] {
            let mut commands = Commands::new(addressing_64);
            let second = commands.stop(abort, Width::Dword);
            commands.high();
            commands.resume(second, abort);
        }
    }
}

#[test]
fn a_control_high_dword_after_restarting_does_not_repeat_stop_or_abort() {
    for addressing_64 in [true, false] {
        for abort in [false, true] {
            let mut commands = Commands::new(addressing_64);
            let second = commands.stop(abort, Width::Dword);
            commands.doorbell();
            commands.high();
            commands.host.wait(SETTLE);
            let events = commands.drain();
            assert_eq!(events.len(), 1, "{events:?}");
            assert_completion(events[0], second, CompletionCode::Success);
            commands.clean();
        }
    }
}

#[test]
fn a_new_pointer_write_replaces_an_unpaired_control_low_dword() {
    for width in [Width::Dword, Width::Qword] {
        let mut commands = Commands::new(true);
        commands.stop(true, Width::Dword);
        let base = commands.host.allocate(PAGE, PAGE);
        commands.ring = Producer::new(commands.host.memory(), base, &[TRBS]);
        let (start, cycle) = commands.ring.start();
        commands.write(width, start.as_u64() + u64::from(cycle));
        // A high-only write after the Qword must retain its new low half;
        // after the Dword it completes the new pointer's pair.
        commands.high();
        let at = commands.submit(guest::enable_slot());
        commands.host.wait(SETTLE);
        let events = commands.drain();
        assert_eq!(events.len(), 1, "{events:?}");
        assert_completion(events[0], at, CompletionCode::Success);
        assert_eq!(events[0].slot_id(), 1);
        commands.clean();
    }
}

impl Commands {
    /// Starts a controller with no scratchpad buffers or attached devices.
    fn new(addressing_64: bool) -> Self {
        let config = SimConfig {
            addressing_64,
            scratchpad_buffers: 0,
            ..SimConfig::default()
        };
        let mut host = Shadowed::new(&config);
        let layout = host.layout();
        host.write(
            layout.operational + CONFIG,
            Width::Dword,
            u64::from(config.max_slots),
        );
        let dcbaa = host.allocate(8 * (u64::from(config.max_slots) + 1), 64);
        host.write(layout.operational + DCBAAP, Width::Qword, dcbaa.as_u64());
        let base = host.allocate(PAGE, PAGE);
        let ring = Producer::new(host.memory(), base, &[TRBS]);
        let (start, cycle) = ring.start();
        host.write(
            layout.operational + CRCR,
            Width::Qword,
            start.as_u64() + u64::from(cycle),
        );
        let table = host.allocate(PAGE, PAGE);
        let pages = host.allocate(PAGE, PAGE);
        let events = EventReader::new(host.memory(), table, pages, &[TRBS]);
        let interrupter = layout.runtime + 0x20;
        host.write(interrupter + 8, Width::Dword, u64::from(events.size()));
        host.write(interrupter + 24, Width::Qword, events.start().as_u64());
        host.write(interrupter + 16, Width::Qword, events.table().as_u64());
        host.write(interrupter, Width::Dword, u64::from(IE));
        host.write(
            layout.operational + USBCMD,
            Width::Dword,
            u64::from(RUN + INTE),
        );
        assert_eq!(host.layer().phase(), Phase::Running);
        Self { host, ring, events }
    }

    /// Stops the ring while Enable Slot executes, leaving a No Op queued.
    fn stop(&mut self, abort: bool, width: Width) -> Iova {
        let first = self.submit(guest::enable_slot());
        let second = self.submit(guest::no_op());
        let request = CommandRingControlWrite::new()
            .with_command_stop(!abort)
            .with_command_abort(abort);
        self.write(width, request.into_bits());
        self.host.wait(SETTLE);
        let events = self.drain();
        assert_eq!(events.len(), 2, "{events:?}");
        assert_completion(
            events[0],
            first,
            if abort {
                CompletionCode::CommandAborted
            } else {
                CompletionCode::Success
            },
        );
        assert_completion(events[1], second, CompletionCode::CommandRingStopped);
        let crcr = self
            .host
            .read(self.host.layout().operational + CRCR, Width::Qword);
        assert!(!CommandRingControl::from_bits(crcr).command_ring_running());
        second
    }

    /// Restarts at the command after the stopped or aborted Enable Slot.
    fn resume(&mut self, second: Iova, abort: bool) {
        self.doorbell();
        self.host.wait(SETTLE);
        let events = self.drain();
        assert_eq!(events.len(), 1, "{events:?}");
        assert_completion(events[0], second, CompletionCode::Success);
        let next = self.submit(guest::enable_slot());
        self.host.wait(SETTLE);
        let events = self.drain();
        assert_eq!(events.len(), 1, "{events:?}");
        assert_completion(events[0], next, CompletionCode::Success);
        assert_eq!(events[0].slot_id(), if abort { 1 } else { 2 });
        self.clean();
    }

    /// Writes the high Dword of a control request that carries no pointer.
    fn high(&mut self) {
        self.host
            .write(self.host.layout().operational + CRCR + 4, Width::Dword, 0);
    }

    /// Writes CRCR, or just its low Dword.
    fn write(&mut self, width: Width, value: u64) {
        self.host
            .write(self.host.layout().operational + CRCR, width, value);
    }

    /// Places a command and rings its doorbell.
    fn submit(&mut self, command: Trb) -> Iova {
        let at = self.ring.push(self.host.memory(), command);
        self.doorbell();
        at
    }

    /// Rings the Host Controller doorbell.
    fn doorbell(&mut self) {
        self.host
            .write(self.host.layout().doorbells, Width::Dword, 0);
    }

    /// Consumes and acknowledges the guest's completions.
    fn drain(&mut self) -> Vec<CommandCompletionEventTrb> {
        let events = self.events.read(self.host.memory(), usize::from(TRBS));
        self.host.write(
            self.host.layout().runtime + 0x38,
            Width::Qword,
            self.events.dequeue().as_u64() + EHB,
        );
        events
            .into_iter()
            .map(|event| {
                event
                    .view::<CommandCompletionEventTrb>()
                    .expect("a command completion")
            })
            .collect()
    }

    /// The layer has kept running without violating the controller's rules.
    fn clean(&self) {
        assert_eq!(self.host.layer().phase(), Phase::Running);
        assert!(
            self.host.violations().is_empty(),
            "{:?}",
            self.host.violations()
        );
    }
}

/// A completion names exactly the expected guest command and outcome.
fn assert_completion(event: CommandCompletionEventTrb, at: Iova, code: CompletionCode) {
    assert_eq!(event.command_trb_pointer().iova(), at);
    assert_eq!(event.completion_code().known(), Some(code));
}
