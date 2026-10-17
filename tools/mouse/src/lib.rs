//! The commands of the mouse tool, and how each becomes events for the
//! hypervisor.
//!
//! Everything here is pure: a line of text is a [`Step`] or a pause, a step is
//! the events that carry it, and the events are packed into blocks of the size
//! the hypervisor takes. The program around it does the rest, which is making
//! the call and printing what came back.
//!
//! # The script language
//!
//! One command per line, the same ones the command line takes:
//!
//! - `move DX DY`: movement in the mouse's own counts.
//! - `click [BUTTON]`, `down [BUTTON]`, `up [BUTTON]`: a button is `left`,
//!   `right`, `middle`, or its number from 1 to 32; `left` if none is given.
//! - `wheel N`, `pan N`: scrolling in detents, positive up and right.
//! - `wait MS`: a pause, in a script only.
//!
//! Blank lines and everything after a `#` are ignored.

use std::{fmt::Write as _, time::Duration};

use hypercall::{
    AXES, ControllerPhase, ControllerRecord, DeviceFlags, EventFlags, Handling, HidProtocol,
    InjectBlock, InjectEvent, ListFlags, MAX_EVENTS, MouseFlags, MouseRecord, UNKNOWN_STATE,
    XhciList,
};
use thiserror::Error;

/// A mouse button, by its number on the Button page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button(u8);

impl Button {
    /// The most buttons a mouse is tracked to have.
    pub const COUNT: u8 = 32;

    /// The primary button.
    pub const LEFT: Self = Self(1);

    /// The button named `name`: one of the three usual names, or a number
    /// from 1 to [`Button::COUNT`].
    ///
    /// # Errors
    ///
    /// [`ParseError::Button`] for anything else.
    pub fn parse(name: &str) -> Result<Self, ParseError> {
        match name {
            "left" => Ok(Self::LEFT),
            "right" => Ok(Self(2)),
            "middle" => Ok(Self(3)),
            number => number
                .parse::<u8>()
                .ok()
                .filter(|number| (1..=Self::COUNT).contains(number))
                .map(Self)
                .ok_or_else(|| ParseError::Button(number.to_owned())),
        }
    }

    /// The set of buttons holding just this one, as the interface carries
    /// them.
    #[must_use]
    pub const fn mask(self) -> u32 {
        1 << (self.0 - 1)
    }
}

/// One thing to do to a mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Move by this many counts along X and Y.
    Move(i32, i32),
    /// Press a button and let it go.
    Click(Button),
    /// Press a button.
    Down(Button),
    /// Let a button go.
    Up(Button),
    /// Turn the vertical wheel by this many detents.
    Wheel(i32),
    /// Turn the horizontal wheel by this many detents.
    Pan(i32),
}

/// One line of a script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Something to do to the mice.
    Step(Step),
    /// A pause before the next line.
    Wait(Duration),
}

/// Why a line is not a command.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ParseError {
    /// The first word names no command.
    #[error("`{0}` is not a command")]
    Command(String),
    /// A command has too few or too many words after it.
    #[error("`{command}` takes {expected}")]
    Arguments {
        /// The command.
        command: &'static str,
        /// What it takes, in words.
        expected: &'static str,
    },
    /// A word that should be a whole number is not one, or does not fit.
    #[error("`{0}` is not a number this command takes")]
    Number(String),
    /// A word that should name a button does not.
    #[error("`{0}` is not a button: left, right, middle, or 1 to 32")]
    Button(String),
    /// A mouse's name is neither `PLACE` nor `PLACE.GENERATION`.
    #[error("`{0}` does not name a mouse: PLACE or PLACE.GENERATION")]
    Mouse(String),
}

/// Reads one line as a command; `None` for a line with nothing on it.
///
/// # Errors
///
/// [`ParseError`] for a line that has something on it and is not a command.
pub fn parse(line: &str) -> Result<Option<Action>, ParseError> {
    let line = line.split('#').next().unwrap_or_default();
    let mut words = line.split_whitespace();
    let Some(command) = words.next() else {
        return Ok(None);
    };
    let words: Vec<&str> = words.collect();
    let action = match (command, words.as_slice()) {
        ("move", [dx, dy]) => Action::Step(Step::Move(number(dx)?, number(dy)?)),
        ("move", _) => return Err(arguments("move", "two numbers")),
        ("click", button) => Action::Step(Step::Click(button_of("click", button)?)),
        ("down", button) => Action::Step(Step::Down(button_of("down", button)?)),
        ("up", button) => Action::Step(Step::Up(button_of("up", button)?)),
        ("wheel", [detents]) => Action::Step(Step::Wheel(number(detents)?)),
        ("wheel", _) => return Err(arguments("wheel", "one number")),
        ("pan", [detents]) => Action::Step(Step::Pan(number(detents)?)),
        ("pan", _) => return Err(arguments("pan", "one number")),
        ("wait", [millis]) => Action::Wait(Duration::from_millis(
            millis
                .parse()
                .map_err(|_| ParseError::Number((*millis).to_owned()))?,
        )),
        ("wait", _) => return Err(arguments("wait", "one number of milliseconds")),
        (other, _) => return Err(ParseError::Command(other.to_owned())),
    };
    Ok(Some(action))
}

/// A whole number.
fn number(word: &str) -> Result<i32, ParseError> {
    word.parse()
        .map_err(|_| ParseError::Number(word.to_owned()))
}

/// The button a command names, or the primary one where it names none.
fn button_of(command: &'static str, words: &[&str]) -> Result<Button, ParseError> {
    match words {
        [] => Ok(Button::LEFT),
        [name] => Button::parse(name),
        _ => Err(arguments(command, "at most one button")),
    }
}

/// A command with the wrong number of words.
fn arguments(command: &'static str, expected: &'static str) -> ParseError {
    ParseError::Arguments { command, expected }
}

/// Which mice an event is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    /// Every mouse that takes events.
    All,
    /// One mouse, by its place, and its generation if the caller knows it.
    Mouse {
        /// The place that names it.
        place: u32,
        /// The generation that place must be of, or 0 for whatever has it.
        generation: u32,
    },
}

impl Aim {
    /// The mouse a `PLACE` or `PLACE.GENERATION` names.
    ///
    /// # Errors
    ///
    /// [`ParseError::Mouse`] for anything else.
    pub fn parse(name: &str) -> Result<Self, ParseError> {
        let (place, generation) = name.split_once('.').unwrap_or((name, "0"));
        match (place.parse(), generation.parse()) {
            (Ok(place), Ok(generation)) => Ok(Self::Mouse { place, generation }),
            _ => Err(ParseError::Mouse(name.to_owned())),
        }
    }
}

impl Step {
    /// The events that carry this step to the mice `aim` names.
    ///
    /// `raw` says the wheels' movement is in the mouse's own counts rather
    /// than in detents.
    #[must_use]
    pub fn events(self, aim: Aim, raw: bool) -> Vec<InjectEvent> {
        let (place, generation, mut flags) = match aim {
            Aim::All => (0, 0, EventFlags::ALL_TARGETS),
            Aim::Mouse { place, generation } => (place, generation, EventFlags::empty()),
        };
        flags.set(EventFlags::RAW_COUNTS, raw);
        let base = InjectEvent {
            place,
            generation,
            flags,
            ..InjectEvent::zeroed()
        };
        match self {
            Self::Move(dx, dy) => vec![InjectEvent { dx, dy, ..base }],
            Self::Down(button) => vec![InjectEvent {
                buttons_set: button.mask(),
                ..base
            }],
            Self::Up(button) => vec![InjectEvent {
                buttons_clear: button.mask(),
                ..base
            }],
            Self::Click(button) => vec![
                InjectEvent {
                    buttons_set: button.mask(),
                    ..base
                },
                InjectEvent {
                    buttons_clear: button.mask(),
                    ..base
                },
            ],
            Self::Wheel(wheel) => vec![InjectEvent { wheel, ..base }],
            Self::Pan(hwheel) => vec![InjectEvent { hwheel, ..base }],
        }
    }
}

/// `events` packed into blocks of the most the hypervisor takes at once, in
/// order.
#[must_use]
pub fn blocks(events: &[InjectEvent]) -> Vec<Box<InjectBlock>> {
    events
        .chunks(MAX_EVENTS)
        .map(|chunk| {
            let mut block = Box::new(InjectBlock::zeroed());
            for event in chunk {
                // A chunk is never longer than a block holds.
                let _ = block.push(*event);
            }
            block
        })
        .collect()
}

/// The controllers of a list and what is on them, as an indented tree: each
/// controller, its devices, their interfaces and those interfaces' endpoints.
#[must_use]
pub fn tree(list: &XhciList) -> String {
    let mut text = String::new();
    let (mut interfaces, mut endpoints) = (list.interfaces().iter(), list.endpoints().iter());
    for controller in list.controllers() {
        let _ = writeln!(text, "{}", controller_line(controller));
        for device in list
            .devices()
            .iter()
            .filter(|device| device.controller == controller.number)
        {
            let _ = write!(
                text,
                "  slot {} port {} speed {}",
                device.slot, device.port, device.speed
            );
            if device.flags.contains(DeviceFlags::DESCRIBED) {
                let _ = write!(
                    text,
                    "  {:04x}:{:04x} class {:06x}",
                    device.vendor, device.product, device.class
                );
            }
            if device.flags.contains(DeviceFlags::CONFIGURED) {
                let _ = write!(text, "  configuration {}", device.configuration);
            }
            if !device.product_name().is_empty() {
                let _ = write!(text, "  {:?}", device.product_name());
            }
            text.push('\n');
            for interface in interfaces.by_ref().take(device.interfaces as usize) {
                let protocol = match interface.protocol {
                    p if p == HidProtocol::Boot as u32 => ", boot protocol",
                    p if p == HidProtocol::Report as u32 => ", report protocol",
                    _ => "",
                };
                let _ = writeln!(
                    text,
                    "    interface {}.{} class {:06x}{protocol}",
                    interface.number, interface.alternate, interface.class
                );
                for endpoint in endpoints.by_ref().take(interface.endpoints as usize) {
                    let kind = ["control", "isochronous", "bulk", "interrupt"]
                        .get(endpoint.kind as usize)
                        .copied()
                        .unwrap_or("?");
                    let state = match endpoint.state {
                        UNKNOWN_STATE => "unknown",
                        state => ["disabled", "running", "halted", "stopped", "error"]
                            .get(state as usize)
                            .copied()
                            .unwrap_or("reserved"),
                    };
                    let handling = match endpoint.handling {
                        h if h == Handling::Emulated as u32 => "  emulated",
                        h if h == Handling::Taking as u32 => "  being taken over",
                        h if h == Handling::Refused as u32 => "  not taken over",
                        _ => "",
                    };
                    let _ = writeln!(
                        text,
                        "      endpoint {:02x} dci {} {kind} interval {} max packet {} {state}{handling}",
                        endpoint.address, endpoint.dci, endpoint.interval, endpoint.max_packet
                    );
                }
            }
        }
    }
    if list.flags.contains(ListFlags::TRUNCATED) {
        text.push_str("(more devices than the list holds)\n");
    }
    text
}

/// A controller as a line of a listing.
fn controller_line(controller: &ControllerRecord) -> String {
    let function = controller.function;
    format!(
        "controller {}  {:04x}:{:02x}:{:02x}.{}  {:04x}:{:04x}  {}  {} ports, {} of {} slots, {} of \
         {} interrupters shadowed, {} endpoints emulated",
        controller.number,
        function >> 16,
        function >> 8 & 0xFF,
        function >> 3 & 0x1F,
        function & 0x7,
        controller.vendor,
        controller.device,
        ControllerPhase::from_number(controller.phase).map_or("?", ControllerPhase::name),
        controller.ports,
        controller.slots_in_use,
        controller.slots,
        controller.shadowed,
        controller.interrupters,
        controller.emulated,
    )
}

/// A mouse as a line of a listing.
#[must_use]
pub fn describe(mouse: &MouseRecord) -> String {
    let mut line = format!(
        "mouse {}.{}  controller {} slot {} interface {}",
        mouse.place, mouse.generation, mouse.controller, mouse.slot, mouse.interface
    );
    let mut state = Vec::new();
    for (flag, name) in [
        (MouseFlags::ATTACHED, "attached"),
        (MouseFlags::INJECTABLE, "injectable"),
    ] {
        if mouse.flags.contains(flag) {
            state.push(name);
        }
    }
    state.push(if mouse.flags.contains(MouseFlags::REPORT_PROTOCOL) {
        "report protocol"
    } else {
        "boot protocol"
    });
    let _ = write!(line, "\n  {}", state.join(", "));
    if mouse.flags.contains(MouseFlags::REPORT_ID) {
        let _ = write!(line, ", report id {}", mouse.report_id);
    }
    let buttons = (0..Button::COUNT)
        .filter(|bit| mouse.buttons >> bit & 1 == 1)
        .count();
    let _ = write!(line, "\n  {buttons} buttons");
    for (index, (name, extent)) in ["x", "y", "z", "wheel", "pan"]
        .into_iter()
        .zip(&mouse.axes)
        .enumerate()
        .take(AXES)
    {
        if mouse.axes_present >> index & 1 == 1 {
            let _ = write!(line, "\n  {name}: {} to {}", extent.min, extent.max);
        }
    }
    for (name, multiplier) in ["wheel", "pan"].into_iter().zip(&mouse.multipliers) {
        if multiplier.denominator != 0 {
            let _ = write!(
                line,
                "\n  {name} resolution multiplier {}/{}",
                multiplier.numerator, multiplier.denominator
            );
        }
    }
    line
}

#[cfg(test)]
mod tests {
    //! Lines that parse and lines that do not, the events each step becomes,
    //! and a listing a person can read.

    use std::time::Duration;

    use hypercall::{
        AxisExtent, ControllerPhase, ControllerRecord, DeviceFlags, DeviceRecord, EndpointRecord,
        EventFlags, Fraction, Handling, HidProtocol, InjectEvent, InterfaceRecord, MAX_EVENTS,
        MouseFlags, MouseRecord, XhciList,
    };

    use super::{Action, Aim, Button, ParseError, Step, blocks, describe, parse, tree};

    fn step(line: &str) -> Step {
        match parse(line) {
            Ok(Some(Action::Step(step))) => step,
            other => panic!("`{line}` is not a step: {other:?}"),
        }
    }

    #[test]
    fn every_command_parses() {
        assert_eq!(step("move 3 -4"), Step::Move(3, -4));
        assert_eq!(step("click"), Step::Click(Button::LEFT));
        assert_eq!(step("click right"), Step::Click(Button(2)));
        assert_eq!(step("down middle"), Step::Down(Button(3)));
        assert_eq!(step("up 32"), Step::Up(Button(32)));
        assert_eq!(step("wheel -2"), Step::Wheel(-2));
        assert_eq!(step("pan 1  # right"), Step::Pan(1));
        assert_eq!(
            parse("wait 250"),
            Ok(Some(Action::Wait(Duration::from_millis(250))))
        );
        assert_eq!(parse("   # nothing"), Ok(None));
        assert_eq!(parse(""), Ok(None));
    }

    #[test]
    fn a_line_that_is_not_a_command_says_why() {
        assert_eq!(parse("jump"), Err(ParseError::Command("jump".into())));
        assert_eq!(
            parse("move 1"),
            Err(ParseError::Arguments {
                command: "move",
                expected: "two numbers"
            })
        );
        assert_eq!(parse("move 1 x"), Err(ParseError::Number("x".into())));
        assert_eq!(
            parse("move 1 99999999999"),
            Err(ParseError::Number("99999999999".into()))
        );
        assert_eq!(parse("click 0"), Err(ParseError::Button("0".into())));
        assert_eq!(parse("click 33"), Err(ParseError::Button("33".into())));
        assert_eq!(
            parse("click left right"),
            Err(ParseError::Arguments {
                command: "click",
                expected: "at most one button"
            })
        );
        assert_eq!(parse("wait -1"), Err(ParseError::Number("-1".into())));
    }

    #[test]
    fn a_mouse_is_named_by_its_place_and_maybe_its_generation() {
        assert_eq!(
            Aim::parse("3"),
            Ok(Aim::Mouse {
                place: 3,
                generation: 0
            })
        );
        assert_eq!(
            Aim::parse("3.7"),
            Ok(Aim::Mouse {
                place: 3,
                generation: 7
            })
        );
        for bad in ["", "x", "3.", "3.x", "-1"] {
            assert_eq!(Aim::parse(bad), Err(ParseError::Mouse(bad.into())));
        }
    }

    #[test]
    fn a_step_becomes_the_events_that_carry_it() {
        let aim = Aim::Mouse {
            place: 2,
            generation: 5,
        };
        let events = Step::Move(3, -4).events(aim, false);
        assert_eq!(events.len(), 1);
        assert_eq!((events[0].place, events[0].generation), (2, 5));
        assert_eq!((events[0].dx, events[0].dy), (3, -4));
        assert_eq!(events[0].flags, EventFlags::empty());

        let click = Step::Click(Button(3)).events(Aim::All, false);
        assert_eq!(click.len(), 2);
        assert_eq!((click[0].buttons_set, click[0].buttons_clear), (0b100, 0));
        assert_eq!((click[1].buttons_set, click[1].buttons_clear), (0, 0b100));
        assert!(
            click
                .iter()
                .all(|event| event.flags == EventFlags::ALL_TARGETS)
        );

        let wheel = Step::Wheel(-2).events(Aim::All, true);
        assert_eq!(wheel[0].wheel, -2);
        assert_eq!(
            wheel[0].flags,
            EventFlags::ALL_TARGETS | EventFlags::RAW_COUNTS
        );
        assert_eq!(Step::Pan(4).events(Aim::All, false)[0].hwheel, 4);
        assert_eq!(
            Step::Down(Button(32)).events(Aim::All, false)[0].buttons_set,
            1 << 31
        );
        assert_eq!(
            Step::Up(Button::LEFT).events(Aim::All, false)[0].buttons_clear,
            1
        );
    }

    #[test]
    fn events_are_packed_in_order_into_blocks_the_hypervisor_takes() {
        let events: Vec<InjectEvent> = (0..MAX_EVENTS * 2 + 3)
            .map(|index| InjectEvent {
                dx: i32::try_from(index).unwrap(),
                ..InjectEvent::zeroed()
            })
            .collect();
        let packed = blocks(&events);
        assert_eq!(
            packed.iter().map(|block| block.count).collect::<Vec<_>>(),
            [512, 512, 3]
        );
        assert_eq!(packed[1].events[0].dx, 512);
        assert_eq!(packed[2].events[2].dx, 1026);
        assert!(blocks(&[]).is_empty());
    }

    #[test]
    fn a_tree_shows_each_device_under_its_controller() {
        let mut list = Box::new(XhciList::zeroed());
        list.controller_count = 1;
        list.controllers[0] = ControllerRecord {
            number: 0,
            function: 0x0000_0310,
            vendor: 0x1022,
            device: 0x15B6,
            phase: ControllerPhase::Running as u32,
            ports: 4,
            slots: 64,
            slots_in_use: 1,
            interrupters: 8,
            shadowed: 1,
            emulated: 1,
            ..ControllerRecord::ZERO
        };
        list.device_count = 1;
        list.devices[0] = DeviceRecord {
            slot: 1,
            port: 2,
            speed: 2,
            vendor: 0x046D,
            product: 0xC077,
            interfaces: 1,
            configuration: 1,
            flags: DeviceFlags::DESCRIBED | DeviceFlags::CONFIGURED,
            ..DeviceRecord::ZERO
        };
        list.interface_count = 1;
        list.interfaces[0] = InterfaceRecord {
            slot: 1,
            class: 0x0003_0102,
            protocol: HidProtocol::Report as u32,
            endpoints: 1,
            ..InterfaceRecord::ZERO
        };
        list.endpoint_count = 1;
        list.endpoints[0] = EndpointRecord {
            slot: 1,
            address: 0x81,
            dci: 3,
            kind: 3,
            interval: 10,
            max_packet: 4,
            state: 1,
            handling: Handling::Emulated as u32,
            ..EndpointRecord::ZERO
        };
        let name = b"Razer Viper V3 Pro";
        list.devices[0].product_name[..name.len()].copy_from_slice(name);
        list.devices[0].product_name_length = u32::try_from(name.len()).expect("a short name");
        let text = tree(&list);
        assert!(text.contains("Razer Viper V3 Pro"));
        for wanted in [
            "controller 0  0000:03:02.0  1022:15b6  running  4 ports, 1 of 64 slots",
            "  slot 1 port 2 speed 2  046d:c077 class 000000  configuration 1",
            "    interface 0.0 class 030102, report protocol",
            "      endpoint 81 dci 3 interrupt interval 10 max packet 4 running  emulated",
        ] {
            assert!(text.contains(wanted), "{wanted} in {text}");
        }
    }

    #[test]
    fn a_listing_names_what_a_mouse_can_report() {
        let mut mouse = MouseRecord::zeroed();
        mouse.place = 1;
        mouse.generation = 4;
        mouse.flags = MouseFlags::ATTACHED | MouseFlags::INJECTABLE | MouseFlags::REPORT_PROTOCOL;
        mouse.buttons = 0b111;
        mouse.axes_present = 0b01011;
        mouse.axes[0] = AxisExtent {
            min: -127,
            max: 127,
        };
        mouse.axes[3] = AxisExtent {
            min: -127,
            max: 127,
        };
        mouse.multipliers[0] = Fraction {
            numerator: 1,
            denominator: 8,
        };
        let text = describe(&mouse);
        assert!(text.starts_with("mouse 1.4 "), "{text}");
        for wanted in [
            "attached, injectable, report protocol",
            "3 buttons",
            "x: -127 to 127",
            "y: 0 to 0",
            "wheel: -127 to 127",
            "wheel resolution multiplier 1/8",
        ] {
            assert!(text.contains(wanted), "{wanted} in {text}");
        }
        assert!(!text.contains("pan"), "{text}");
    }
}
