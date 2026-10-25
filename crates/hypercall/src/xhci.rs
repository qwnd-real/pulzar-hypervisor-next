//! The USB mice the hypervisor speaks for, as they travel to and from a tool.
//!
//! Three commands: a list of the controllers taken over, the devices on them
//! with their interfaces and endpoints, and the mice and what each can report;
//! a batch of movement and button changes to inject into the mice; and the
//! numbers of the layer that does it, controller by controller.
//!
//! # Names
//!
//! A mouse is named by its place and its generation. The place is stable for
//! as long as the mouse is there; the generation grows every time the place
//! holds another mouse, so a name kept across an unplug and a replug is
//! refused ([`InjectStatus::StaleGeneration`]) rather than misdirected. An
//! event may carry generation 0 to name whatever mouse has the place.
//!
//! # Units
//!
//! Movement along X and Y is in the mouse's own counts, the logical units its
//! report descriptor gives the axes. The wheels are in detents, which the
//! hypervisor multiplies by the mouse's current Resolution Multiplier;
//! [`EventFlags::RAW_COUNTS`] says they are counts already. Button `i` of a
//! set is the Button page's usage `i + 1`.
//!
//! An image built without the layer answers every command with none of the
//! sections present.

use bitflags::bitflags;

use crate::{Dump, Wire, dump::DumpHeader};

/// The most events one injection carries.
pub const MAX_EVENTS: usize = 512;

/// The most mice the hypervisor speaks for at once.
pub const MAX_TARGETS: usize = 16;

/// How many axes a mouse's extents are given for: X, Y, Z, the wheel and the
/// horizontal wheel, in that order.
pub const AXES: usize = 5;

/// How many ways an event can end.
pub const INJECT_STATUSES: usize = InjectStatus::ALL.len();

/// The most controllers the hypervisor takes over.
pub const MAX_CONTROLLERS: usize = 8;

/// The most devices a list carries, on every controller together.
pub const MAX_DEVICES: usize = 32;

/// The most interfaces a list carries.
pub const MAX_INTERFACES: usize = 64;

/// The most endpoints a list carries.
pub const MAX_ENDPOINTS: usize = 128;

/// How many of a controller's counters a dump carries.
pub const CONTROLLER_COUNTERS: usize = 17;

/// Bytes of the text that says why a controller was left to the guest.
pub const REASON_BYTES: usize = 64;

/// UTF-8 bytes reserved for a device's product string, zero-filled after its
/// length.
pub const PRODUCT_BYTES: usize = 384;

/// How many of a controller's last notes a dump carries.
pub const JOURNAL_ENTRIES: usize = 48;

/// One note of a controller's journal: something that happened to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct JournalEntry {
    /// When, in nanoseconds on the hypervisor's clock.
    pub at: u64,
    /// What, as [`JournalKind`] numbers it.
    pub kind: u32,
    /// Which register, command, event or interrupter, as the kind says.
    pub a: u32,
    /// The value, as the kind says.
    pub value: u64,
}

/// What a journal note says happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum JournalKind {
    /// The guest wrote a register: `a` names it, the value is what it wrote.
    Write = 1,
    /// A guest command was copied to the controller: `a` is its TRB type, the
    /// value its parameter.
    Command = 2,
    /// An event reached a guest's Event Ring: `a` is its TRB type times 256
    /// plus its completion code, the value its parameter.
    Event = 3,
    /// An interrupt of interrupter `a` arrived: bit 0 of the value says the
    /// guest is owed it, bit 1 that the controller was busy, bit 2 that its
    /// events are shadowed.
    Arrival = 4,
    /// The hypervisor made interrupter `a`'s interrupt: the value is 1 if it
    /// wrote the message, 2 if a mask held it back, 3 if the function does
    /// not signal by MSI-X.
    Message = 5,
    /// The function's configuration space changed: `a` is the change, the
    /// value where BAR0 is.
    Config = 6,
    /// The hypervisor stopped the controller: `a` is the source line that did.
    FailStop = 7,
    /// The guest reset the controller.
    Reset = 8,
}

impl JournalKind {
    /// The kind numbered `number`.
    #[must_use]
    pub const fn from_number(number: u32) -> Option<Self> {
        Some(match number {
            1 => Self::Write,
            2 => Self::Command,
            3 => Self::Event,
            4 => Self::Arrival,
            5 => Self::Message,
            6 => Self::Config,
            7 => Self::FailStop,
            8 => Self::Reset,
            _ => return None,
        })
    }
}

/// The controllers taken over, what is on them, and the mice the hypervisor
/// speaks for.
///
/// The answer to [`Command::XHCI_ENUMERATE`](crate::Command::XHCI_ENUMERATE).
/// Each array holds its records first and zeroes after; a device's interfaces
/// follow it in `interfaces` in the order its records are listed, and an
/// interface's endpoints likewise.
#[derive(Debug)]
#[repr(C)]
pub struct XhciList {
    /// What this is, and whether the layer is in the image.
    pub header: DumpHeader<XhciPresent>,
    /// How many of `mice` hold a mouse.
    pub count: u32,
    /// How many of `controllers` hold a controller.
    pub controller_count: u32,
    /// How many of `devices` hold a device.
    pub device_count: u32,
    /// How many of `interfaces` hold an interface.
    pub interface_count: u32,
    /// How many of `endpoints` hold an endpoint.
    pub endpoint_count: u32,
    /// What did not fit.
    pub flags: ListFlags,
    /// The controllers.
    pub controllers: [ControllerRecord; MAX_CONTROLLERS],
    /// The devices.
    pub devices: [DeviceRecord; MAX_DEVICES],
    /// The interfaces.
    pub interfaces: [InterfaceRecord; MAX_INTERFACES],
    /// The endpoints.
    pub endpoints: [EndpointRecord; MAX_ENDPOINTS],
    /// The mice.
    pub mice: [MouseRecord; MAX_TARGETS],
}

/// A controller taken over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct ControllerRecord {
    /// The number its devices and mice name it by.
    pub number: u32,
    /// Its PCI function: segment in bits 31:16, bus 15:8, device 7:3,
    /// function 2:0.
    pub function: u32,
    /// Its vendor identifier.
    pub vendor: u32,
    /// Its device identifier.
    pub device: u32,
    /// Where it is in its life, as [`ControllerPhase`] numbers it.
    pub phase: u32,
    /// The layer's interrupt mechanism, as [`Signalling`] numbers it.
    /// This is not a live observation of PCI configuration.
    pub signalling: u32,
    /// Its root hub ports.
    pub ports: u32,
    /// Its device slots.
    pub slots: u32,
    /// Slots the guest has addressed a device in.
    pub slots_in_use: u32,
    /// Its interrupters.
    pub interrupters: u32,
    /// Interrupters whose Event Ring the hypervisor shadows.
    pub shadowed: u32,
    /// Endpoints the hypervisor emulates.
    pub emulated: u32,
}

/// A device the guest addressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct DeviceRecord {
    /// The controller's number.
    pub controller: u32,
    /// Its slot.
    pub slot: u32,
    /// The root hub port it is reached through.
    pub port: u32,
    /// The Protocol Speed ID of that port.
    pub speed: u32,
    /// Its vendor identifier; meaningful with [`DeviceFlags::DESCRIBED`].
    pub vendor: u32,
    /// Its product identifier.
    pub product: u32,
    /// Its class in bits 23:16, subclass 15:8 and protocol 7:0.
    pub class: u32,
    /// The configuration the guest set; meaningful with
    /// [`DeviceFlags::CONFIGURED`].
    pub configuration: u32,
    /// How many interfaces of that configuration follow it.
    pub interfaces: u32,
    /// What is known of it.
    pub flags: DeviceFlags,
    /// Its `iProduct` index, or zero if absent or unknown.
    pub product_index: u32,
    /// Its `iSerialNumber` index, or zero if absent or unknown.
    pub serial_index: u32,
    /// UTF-8 bytes in `product_name`; zero if no complete name was observed.
    pub product_name_length: u32,
    /// The last complete product string observed.
    pub product_name: [u8; PRODUCT_BYTES],
}

/// An interface of a device's active configuration, in its selected setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct InterfaceRecord {
    /// The controller's number.
    pub controller: u32,
    /// The device's slot.
    pub slot: u32,
    /// Its number.
    pub number: u32,
    /// Its selected setting.
    pub alternate: u32,
    /// Its class in bits 23:16, subclass 15:8 and protocol 7:0.
    pub class: u32,
    /// The HID protocol the guest set it to, as [`HidProtocol`] numbers it.
    pub protocol: u32,
    /// How many of its endpoints follow it.
    pub endpoints: u32,
    /// Zero.
    pub reserved: u32,
}

/// An endpoint of an interface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct EndpointRecord {
    /// The controller's number.
    pub controller: u32,
    /// The device's slot.
    pub slot: u32,
    /// The interface's number.
    pub interface: u32,
    /// Its address, the direction in bit 7.
    pub address: u32,
    /// Its Device Context Index.
    pub dci: u32,
    /// Its transfer type: 0 control, 1 isochronous, 2 bulk, 3 interrupt.
    pub kind: u32,
    /// Its bInterval.
    pub interval: u32,
    /// Its largest packet.
    pub max_packet: u32,
    /// Its EP State as the guest sees it (xHCI Table 6-8), or
    /// [`UNKNOWN_STATE`].
    pub state: u32,
    /// What the hypervisor does with it, as [`Handling`] numbers it.
    pub handling: u32,
}

/// An endpoint state that was not read.
pub const UNKNOWN_STATE: u32 = u32::MAX;

/// Where a controller is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ControllerPhase {
    /// Taken over, not programmed by the guest yet.
    Attached = 0,
    /// Halted and being programmed.
    Configuring = 1,
    /// Running, its rings shadowed.
    Running = 2,
    /// Halting.
    Halting = 3,
    /// Halted.
    Halted = 4,
    /// Being reset.
    Resetting = 5,
    /// Stopped by the hypervisor for an inconsistency.
    FailStopped = 6,
    /// Passed through, the guest having started it without programming it
    /// through the hypervisor.
    Legacy = 7,
}

impl ControllerPhase {
    /// Every phase, by its number.
    pub const ALL: [Self; 8] = [
        Self::Attached,
        Self::Configuring,
        Self::Running,
        Self::Halting,
        Self::Halted,
        Self::Resetting,
        Self::FailStopped,
        Self::Legacy,
    ];

    /// The phase numbered `number`.
    #[must_use]
    pub fn from_number(number: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|phase| *phase as u32 == number)
    }

    /// Its name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Attached => "attached",
            Self::Configuring => "configuring",
            Self::Running => "running",
            Self::Halting => "halting",
            Self::Halted => "halted",
            Self::Resetting => "resetting",
            Self::FailStopped => "fail-stopped",
            Self::Legacy => "legacy",
        }
    }
}

/// How a controller signals its interrupts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Signalling {
    /// The interrupt pin.
    Pin = 0,
    /// MSI.
    Msi = 1,
    /// MSI-X.
    MsiX = 2,
}

/// The HID protocol of an interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum HidProtocol {
    /// The guest set none.
    Unset = 0,
    /// The boot protocol.
    Boot = 1,
    /// The report protocol.
    Report = 2,
}

/// What the hypervisor does with an endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Handling {
    /// Nothing.
    Guest = 0,
    /// It is taking it over.
    Taking = 1,
    /// It gave up taking it over.
    Refused = 2,
    /// It emulates it.
    Emulated = 3,
}

impl XhciList {
    /// A buffer with nothing in it, which is what a caller passes in.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            header: DumpHeader {
                magic: 0,
                present: XhciPresent::empty(),
                version: 0,
                bytes: 0,
                cpu_index: 0,
                apic_id: 0,
                cpl: 0,
                processors: 0,
            },
            count: 0,
            controller_count: 0,
            device_count: 0,
            interface_count: 0,
            endpoint_count: 0,
            flags: ListFlags::empty(),
            controllers: [ControllerRecord::ZERO; MAX_CONTROLLERS],
            devices: [DeviceRecord::ZERO; MAX_DEVICES],
            interfaces: [InterfaceRecord::ZERO; MAX_INTERFACES],
            endpoints: [EndpointRecord::ZERO; MAX_ENDPOINTS],
            mice: [MouseRecord::zeroed(); MAX_TARGETS],
        }
    }

    /// The controllers the list holds.
    #[must_use]
    pub fn controllers(&self) -> &[ControllerRecord] {
        held(&self.controllers, self.controller_count)
    }

    /// The devices the list holds.
    #[must_use]
    pub fn devices(&self) -> &[DeviceRecord] {
        held(&self.devices, self.device_count)
    }

    /// The interfaces the list holds.
    #[must_use]
    pub fn interfaces(&self) -> &[InterfaceRecord] {
        held(&self.interfaces, self.interface_count)
    }

    /// The endpoints the list holds.
    #[must_use]
    pub fn endpoints(&self) -> &[EndpointRecord] {
        held(&self.endpoints, self.endpoint_count)
    }

    /// The mice the list holds.
    #[must_use]
    pub fn mice(&self) -> &[MouseRecord] {
        let count = usize::try_from(self.count).map_or(MAX_TARGETS, |count| count.min(MAX_TARGETS));
        &self.mice[..count]
    }
}

impl Dump for XhciList {
    type Present = XhciPresent;

    /// `"PULZXLST"`.
    const MAGIC: u64 = u64::from_le_bytes(*b"PULZXLST");

    fn header(&self) -> &DumpHeader<XhciPresent> {
        &self.header
    }
}

/// The first `count` records of `records`, or all of them.
fn held<T>(records: &[T], count: u32) -> &[T] {
    let count = usize::try_from(count).map_or(records.len(), |count| count.min(records.len()));
    &records[..count]
}

impl ControllerRecord {
    /// A record with nothing in it.
    pub const ZERO: Self = Self {
        number: 0,
        function: 0,
        vendor: 0,
        device: 0,
        phase: 0,
        signalling: 0,
        ports: 0,
        slots: 0,
        slots_in_use: 0,
        interrupters: 0,
        shadowed: 0,
        emulated: 0,
    };
}

impl DeviceRecord {
    /// A record with nothing in it.
    pub const ZERO: Self = Self {
        controller: 0,
        slot: 0,
        port: 0,
        speed: 0,
        vendor: 0,
        product: 0,
        class: 0,
        configuration: 0,
        interfaces: 0,
        flags: DeviceFlags::empty(),
        product_index: 0,
        serial_index: 0,
        product_name_length: 0,
        product_name: [0; PRODUCT_BYTES],
    };

    /// The product name, or empty if the record contains invalid text.
    #[must_use]
    pub fn product_name(&self) -> &str {
        core::str::from_utf8(held(&self.product_name, self.product_name_length)).unwrap_or_default()
    }
}

impl Default for DeviceRecord {
    fn default() -> Self {
        Self::ZERO
    }
}

impl InterfaceRecord {
    /// A record with nothing in it.
    pub const ZERO: Self = Self {
        controller: 0,
        slot: 0,
        number: 0,
        alternate: 0,
        class: 0,
        protocol: 0,
        endpoints: 0,
        reserved: 0,
    };
}

impl EndpointRecord {
    /// A record with nothing in it.
    pub const ZERO: Self = Self {
        controller: 0,
        slot: 0,
        interface: 0,
        address: 0,
        dci: 0,
        kind: 0,
        interval: 0,
        max_packet: 0,
        state: 0,
        handling: 0,
    };
}

impl Wire for XhciList {}

impl Wire for DumpHeader<XhciPresent> {}

/// One mouse, and what its reports can say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct MouseRecord {
    /// The place that names it.
    pub place: u32,
    /// How many mice the place has held, this one included; never 0.
    pub generation: u32,
    /// The controller it is on, by the number the hypervisor bound it with.
    pub controller: u32,
    /// The slot of the device it is part of.
    pub slot: u32,
    /// The number of the interface it is part of.
    pub interface: u32,
    /// What is true of it.
    pub flags: MouseFlags,
    /// The ID its reports start with; meaningful only with
    /// [`MouseFlags::REPORT_ID`].
    pub report_id: u32,
    /// The buttons it can report held, a set of Button page usages.
    pub buttons: u32,
    /// Which of `axes` hold an extent, by bit `n` for axis `n`.
    pub axes_present: u32,
    /// Zero.
    pub reserved: u32,
    /// The logical extents of each axis, where `axes_present` says it has
    /// one.
    pub axes: [AxisExtent; AXES],
    /// The Resolution Multipliers of the vertical and the horizontal wheel.
    pub multipliers: [Fraction; 2],
}

impl MouseRecord {
    /// A record with nothing in it.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            place: 0,
            generation: 0,
            controller: 0,
            slot: 0,
            interface: 0,
            flags: MouseFlags::empty(),
            report_id: 0,
            buttons: 0,
            axes_present: 0,
            reserved: 0,
            axes: [AxisExtent { min: 0, max: 0 }; AXES],
            multipliers: [Fraction {
                numerator: 0,
                denominator: 0,
            }; 2],
        }
    }
}

impl Wire for MouseRecord {}

/// The smallest and the largest value an axis reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct AxisExtent {
    /// The smallest.
    pub min: i32,
    /// The largest.
    pub max: i32,
}

/// A ratio, in lowest terms with a positive denominator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Fraction {
    /// The numerator.
    pub numerator: i64,
    /// The denominator.
    pub denominator: i64,
}

bitflags! {
    /// Which parts of a command's answer hold anything.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct XhciPresent: u64 {
        /// The image has the layer, and its records were read.
        const LAYER = 1 << 0;
    }

    /// What a list could not carry.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct ListFlags: u32 {
        /// Some devices, interfaces or endpoints did not fit.
        const TRUNCATED = 1 << 0;
    }

    /// What is known of a device.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct DeviceFlags: u32 {
        /// Its device descriptor was seen.
        const DESCRIBED = 1 << 0;
        /// The guest set a configuration.
        const CONFIGURED = 1 << 1;
    }

    /// What is true of a mouse.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct MouseFlags: u32 {
        /// An endpoint the hypervisor emulates carries its reports now.
        const ATTACHED = 1 << 0;
        /// The guest set its interface to the report protocol; clear, the
        /// boot protocol.
        const REPORT_PROTOCOL = 1 << 1;
        /// Its reports start with an ID.
        const REPORT_ID = 1 << 2;
        /// It has a report in the protocol the guest set, so it takes events.
        const INJECTABLE = 1 << 3;
    }

    /// What an event asks for beyond its movement and buttons.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct EventFlags: u32 {
        /// Every mouse that takes events, whatever the event names.
        const ALL_TARGETS = 1 << 0;
        /// Every button let go, whatever `buttons_clear` says.
        const RELEASE_ALL = 1 << 1;
        /// The wheels' movement is in the mouse's own counts already.
        const RAW_COUNTS = 1 << 2;
    }
}

/// A batch of events to inject, as the caller lays it out.
///
/// The input of [`Command::XHCI_INJECT`](crate::Command::XHCI_INJECT). Only
/// the first `count` events are read, so the caller passes
/// [`InjectBlock::bytes`] of it rather than all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C, align(8))]
pub struct InjectBlock {
    /// How many of `events` are the batch's.
    pub count: u32,
    /// Zero.
    pub flags: u32,
    /// The events, in the order they are applied.
    pub events: [InjectEvent; MAX_EVENTS],
}

impl InjectBlock {
    /// How many bytes come before the first event.
    pub const HEADER_BYTES: usize = core::mem::offset_of!(Self, events);

    /// A batch of no events.
    #[must_use]
    #[expect(
        clippy::large_stack_arrays,
        reason = "the wire form is one contiguous block; a caller boxes it, as the other buffers"
    )]
    pub const fn zeroed() -> Self {
        Self {
            count: 0,
            flags: 0,
            events: [InjectEvent::zeroed(); MAX_EVENTS],
        }
    }

    /// Adds `event` to the batch; hands it back if the batch is full.
    ///
    /// # Errors
    ///
    /// The event, if [`MAX_EVENTS`] are in the batch already.
    pub fn push(&mut self, event: InjectEvent) -> Result<(), InjectEvent> {
        let slot = usize::try_from(self.count)
            .ok()
            .and_then(|index| self.events.get_mut(index))
            .ok_or(event)?;
        *slot = event;
        self.count += 1;
        Ok(())
    }

    /// How many bytes of the block carry the batch: its header and the
    /// events counted.
    #[must_use]
    pub const fn bytes(&self) -> u64 {
        (Self::HEADER_BYTES + self.count as usize * size_of::<InjectEvent>()) as u64
    }
}

impl Wire for InjectBlock {}

impl Wire for InjectEvent {}

/// One change to inject into a mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct InjectEvent {
    /// The place of the mouse it is for.
    pub place: u32,
    /// The generation that place must be of, or 0 for whatever mouse has it.
    pub generation: u32,
    /// Movement along X, in the mouse's counts.
    pub dx: i32,
    /// Movement along Y, in the mouse's counts.
    pub dy: i32,
    /// Movement of the vertical wheel, in detents unless
    /// [`EventFlags::RAW_COUNTS`].
    pub wheel: i32,
    /// Movement of the horizontal wheel, in detents unless
    /// [`EventFlags::RAW_COUNTS`].
    pub hwheel: i32,
    /// Buttons to press, a set of Button page usages.
    pub buttons_set: u32,
    /// Buttons to let go.
    pub buttons_clear: u32,
    /// What else it asks for.
    pub flags: EventFlags,
    /// Zero.
    pub reserved: u32,
}

impl InjectEvent {
    /// The event the bytes of a block hold, in the order the fields are
    /// declared and in the byte order of the processor that reads it.
    #[must_use]
    pub fn from_wire(bytes: &[u8; size_of::<Self>()]) -> Self {
        let mut words = bytes
            .as_chunks::<{ size_of::<u32>() }>()
            .0
            .iter()
            .map(|&word| u32::from_ne_bytes(word));
        let mut next = move || words.next().unwrap_or_default();
        Self {
            place: next(),
            generation: next(),
            dx: next().cast_signed(),
            dy: next().cast_signed(),
            wheel: next().cast_signed(),
            hwheel: next().cast_signed(),
            buttons_set: next(),
            buttons_clear: next(),
            flags: EventFlags::from_bits_retain(next()),
            reserved: next(),
        }
    }

    /// An event that names place 0, any generation, and changes nothing.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            place: 0,
            generation: 0,
            dx: 0,
            dy: 0,
            wheel: 0,
            hwheel: 0,
            buttons_set: 0,
            buttons_clear: 0,
            flags: EventFlags::empty(),
            reserved: 0,
        }
    }
}

/// What became of each event of a batch.
///
/// The answer to [`Command::XHCI_INJECT`](crate::Command::XHCI_INJECT).
#[derive(Debug)]
#[repr(C)]
pub struct InjectResult {
    /// What this is, and whether the layer is in the image.
    pub header: DumpHeader<XhciPresent>,
    /// How many events the batch had, and so how many of `statuses` say
    /// anything.
    pub count: u32,
    /// How many mice the events were queued into, summed over the batch.
    pub queued: u32,
    /// The status of each event, as [`InjectStatus`] encodes it.
    pub statuses: [u8; MAX_EVENTS],
}

impl InjectResult {
    /// A buffer with nothing in it, which is what a caller passes in.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            header: DumpHeader {
                magic: 0,
                present: XhciPresent::empty(),
                version: 0,
                bytes: 0,
                cpu_index: 0,
                apic_id: 0,
                cpl: 0,
                processors: 0,
            },
            count: 0,
            queued: 0,
            statuses: [0; MAX_EVENTS],
        }
    }

    /// What became of each event, in the batch's order; `None` for a status
    /// this build does not define.
    pub fn outcomes(&self) -> impl Iterator<Item = Option<InjectStatus>> + '_ {
        let count = usize::try_from(self.count).map_or(MAX_EVENTS, |count| count.min(MAX_EVENTS));
        self.statuses[..count]
            .iter()
            .map(|&status| InjectStatus::from_byte(status))
    }
}

impl Dump for InjectResult {
    type Present = XhciPresent;

    /// `"PULZXRES"`.
    const MAGIC: u64 = u64::from_le_bytes(*b"PULZXRES");

    fn header(&self) -> &DumpHeader<XhciPresent> {
        &self.header
    }
}

impl Wire for InjectResult {}

/// What became of one event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum InjectStatus {
    /// It was queued.
    Queued = 0,
    /// The mouse that had that name is gone, and another has its place.
    StaleGeneration = 1,
    /// No mouse has that place.
    UnknownTarget = 2,
    /// The mouse's queue had no room for the change of buttons; the movement
    /// was queued.
    QueueFull = 3,
    /// No endpoint the hypervisor emulates carries the mouse's reports now.
    NotAttached = 4,
    /// The mouse has no report in the protocol the guest set.
    NotInjectable = 5,
    /// The event asks for something this interface does not define: a flag
    /// it does not have, or a place no mouse could have.
    BadEvent = 6,
}

impl InjectStatus {
    /// Every status, in the order of the bytes they travel as.
    pub const ALL: [Self; 7] = [
        Self::Queued,
        Self::StaleGeneration,
        Self::UnknownTarget,
        Self::QueueFull,
        Self::NotAttached,
        Self::NotInjectable,
        Self::BadEvent,
    ];

    /// The status a byte names, or `None` for one this build does not
    /// define.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        Some(match byte {
            0 => Self::Queued,
            1 => Self::StaleGeneration,
            2 => Self::UnknownTarget,
            3 => Self::QueueFull,
            4 => Self::NotAttached,
            5 => Self::NotInjectable,
            6 => Self::BadEvent,
            _ => return None,
        })
    }

    /// The byte this status travels as.
    #[must_use]
    pub const fn byte(self) -> u8 {
        self as u8
    }

    /// What to call it in a report.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::StaleGeneration => "the mouse is gone and another has its place",
            Self::UnknownTarget => "no mouse has that place",
            Self::QueueFull => "the mouse's queue is full",
            Self::NotAttached => "no endpoint carries the mouse's reports now",
            Self::NotInjectable => "the mouse has no report in the protocol the guest set",
            Self::BadEvent => "the event asks for something undefined",
        }
    }
}

/// The numbers of the layer that speaks for the mice.
///
/// The answer to [`Command::XHCI_DUMP`](crate::Command::XHCI_DUMP).
#[derive(Debug)]
#[repr(C)]
pub struct XhciDump {
    /// What this is, and whether the layer is in the image.
    pub header: DumpHeader<XhciPresent>,
    /// How many mice the hypervisor can speak for at once.
    pub capacity: u32,
    /// How many it speaks for now.
    pub mice: u32,
    /// How many of those an endpoint carries the reports of.
    pub attached: u32,
    /// How many of those take events.
    pub injectable: u32,
    /// How many events have been injected, on every processor, by what
    /// became of them as [`InjectStatus`] orders them.
    pub injected: [u64; INJECT_STATUSES],
    /// How many controllers were found, which `controllers` holds first.
    pub found: u32,
    /// Zero.
    pub reserved: u32,
    /// Each controller found, and what became of it.
    pub controllers: [ControllerDump; MAX_CONTROLLERS],
}

/// A controller found, and what became of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct ControllerDump {
    /// Its PCI function, as [`ControllerRecord::function`] encodes it.
    pub function: u32,
    /// Its vendor identifier.
    pub vendor: u32,
    /// Its device identifier.
    pub device: u32,
    /// The number it was taken over as; meaningful with
    /// [`Takeover::Taken`].
    pub number: u32,
    /// What became of it, as [`Takeover`] numbers it.
    pub takeover: u32,
    /// The step that failed, as [`TakeoverStage`] numbers it; meaningful
    /// with [`Takeover::Left`].
    pub stage: u32,
    /// Where it is in its life, as [`ControllerPhase`] numbers it.
    pub phase: u32,
    /// How many of `journal` hold a note, which come first.
    pub journal_count: u32,
    /// Its counters, in the order [`COUNTER_NAMES`] names them.
    /// Retired PCI counters occupy their original slots and are always zero.
    pub counters: [u64; CONTROLLER_COUNTERS],
    /// Its last notes, the oldest first.
    pub journal: [JournalEntry; JOURNAL_ENTRIES],
    /// Why it was left to the guest, as UTF-8 cut to fit and padded with
    /// zeroes.
    pub reason: [u8; REASON_BYTES],
}

impl ControllerDump {
    /// A record with nothing in it.
    pub const ZERO: Self = Self {
        function: 0,
        vendor: 0,
        device: 0,
        number: 0,
        takeover: 0,
        stage: 0,
        phase: 0,
        journal_count: 0,
        counters: [0; CONTROLLER_COUNTERS],
        journal: [JournalEntry {
            at: 0,
            kind: 0,
            a: 0,
            value: 0,
        }; JOURNAL_ENTRIES],
        reason: [0; REASON_BYTES],
    };

    /// The notes the controller's journal holds.
    #[must_use]
    pub fn journal(&self) -> &[JournalEntry] {
        let count = usize::try_from(self.journal_count)
            .map_or(JOURNAL_ENTRIES, |count| count.min(JOURNAL_ENTRIES));
        &self.journal[..count]
    }

    /// Why it was left to the guest, as far as it reads as text.
    #[must_use]
    pub fn reason(&self) -> &str {
        let end = self
            .reason
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(REASON_BYTES);
        let bytes = &self.reason[..end];
        core::str::from_utf8(bytes).unwrap_or_else(|error| {
            core::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap_or_default()
        })
    }
}

/// The names of a controller's counters, in the order a dump carries them.
pub const COUNTER_NAMES: [&str; CONTROLLER_COUNTERS] = [
    "guest commands copied",
    "events forwarded",
    "events hidden",
    "guest event ring full",
    "undefined writes ignored",
    "slots not observed",
    "context copies deferred",
    "own commands timed out",
    "configuration changes (not observed)",
    "fail-stops",
    "registers moved (not observed)",
    "bus mastering lost (not observed)",
    "power lost (not observed)",
    "legacy starts",
    "messages made",
    "messages held by a mask",
    "messages not supported",
];

/// What became of a controller found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Takeover {
    /// It was taken over.
    Taken = 0,
    /// It was left to the guest.
    Left = 1,
}

/// The step of a takeover that failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum TakeoverStage {
    /// Finding its registers.
    Registers = 0,
    /// Asking how far its registers decode.
    Size = 1,
    /// Mapping them.
    Map = 2,
    /// Setting the hypervisor's memory for it aside.
    Arena = 3,
    /// Taking it from firmware.
    Halt = 4,
    /// Intercepting its pages.
    Interpose = 5,
}

impl TakeoverStage {
    /// Every stage, by its number.
    pub const ALL: [Self; 6] = [
        Self::Registers,
        Self::Size,
        Self::Map,
        Self::Arena,
        Self::Halt,
        Self::Interpose,
    ];

    /// Its name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Registers => "registers",
            Self::Size => "size",
            Self::Map => "map",
            Self::Arena => "memory",
            Self::Halt => "halt",
            Self::Interpose => "interception",
        }
    }
}

impl XhciDump {
    /// A buffer with nothing in it, which is what a caller passes in.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            header: DumpHeader {
                magic: 0,
                present: XhciPresent::empty(),
                version: 0,
                bytes: 0,
                cpu_index: 0,
                apic_id: 0,
                cpl: 0,
                processors: 0,
            },
            capacity: 0,
            mice: 0,
            attached: 0,
            injectable: 0,
            injected: [0; INJECT_STATUSES],
            found: 0,
            reserved: 0,
            controllers: [ControllerDump::ZERO; MAX_CONTROLLERS],
        }
    }
}

impl Dump for XhciDump {
    type Present = XhciPresent;

    /// `"PULZXDMP"`.
    const MAGIC: u64 = u64::from_le_bytes(*b"PULZXDMP");

    fn header(&self) -> &DumpHeader<XhciPresent> {
        &self.header
    }
}

impl Wire for XhciDump {}

/// Every structure is a padding-free run of doublewords and quadwords, which
/// is what makes [`Wire`] sound for it.
const _: () = assert!(
    size_of::<DumpHeader<XhciPresent>>() == 40
        && size_of::<AxisExtent>() == 8
        && size_of::<Fraction>() == 16
        && size_of::<MouseRecord>() == 10 * 4 + AXES * 8 + 2 * 16
        && size_of::<InjectEvent>() == 10 * 4
        && size_of::<ControllerRecord>() == 12 * 4
        && size_of::<DeviceRecord>() == 13 * 4 + PRODUCT_BYTES
        && size_of::<InterfaceRecord>() == 8 * 4
        && size_of::<EndpointRecord>() == 10 * 4
        && size_of::<JournalEntry>() == 24
        && size_of::<ControllerDump>()
            == 8 * 4 + CONTROLLER_COUNTERS * 8 + JOURNAL_ENTRIES * 24 + REASON_BYTES
        && size_of::<XhciList>()
            == 40
                + 24
                + MAX_CONTROLLERS * size_of::<ControllerRecord>()
                + MAX_DEVICES * size_of::<DeviceRecord>()
                + MAX_INTERFACES * size_of::<InterfaceRecord>()
                + MAX_ENDPOINTS * size_of::<EndpointRecord>()
                + MAX_TARGETS * size_of::<MouseRecord>()
        && size_of::<InjectBlock>() == 8 + MAX_EVENTS * size_of::<InjectEvent>()
        && size_of::<InjectResult>() == 40 + 8 + MAX_EVENTS
        && size_of::<XhciDump>()
            == 40 + 16 + INJECT_STATUSES * 8 + 8 + MAX_CONTROLLERS * size_of::<ControllerDump>()
        && align_of::<XhciList>() as u64 == crate::ALIGNMENT
        && align_of::<InjectBlock>() as u64 == crate::ALIGNMENT
        && align_of::<InjectResult>() as u64 == crate::ALIGNMENT
        && align_of::<XhciDump>() as u64 == crate::ALIGNMENT,
    "a structure of the mouse interface has changed size, so its fields no longer pack without padding",
);

#[cfg(test)]
mod tests {
    //! Headers a reader can tell from its own zeroes, encodings that round
    //! trip, and the sizes the wire is pinned to.

    use super::{
        EventFlags, InjectBlock, InjectEvent, InjectResult, InjectStatus, MAX_EVENTS, MouseRecord,
        XhciDump, XhciList, XhciPresent,
    };
    use crate::{Dump, DumpHeader, Mismatch, Wire};

    #[test]
    fn a_written_header_is_the_one_this_build_reads() {
        let mut list = XhciList::zeroed();
        assert_eq!(list.validate(), Err(Mismatch::Magic { magic: 0 }));
        list.header = DumpHeader::new::<XhciList>(XhciPresent::LAYER, 0, 0, 3, 1);
        assert_eq!(list.validate(), Ok(()));
        let mut result = InjectResult::zeroed();
        result.header = DumpHeader::new::<InjectResult>(XhciPresent::LAYER, 0, 0, 3, 1);
        assert_eq!(result.validate(), Ok(()));
        let mut dump = XhciDump::zeroed();
        dump.header = DumpHeader::new::<XhciDump>(XhciPresent::LAYER, 0, 0, 3, 1);
        assert_eq!(dump.validate(), Ok(()));
        // A header of one kind is not another's.
        dump.header.magic = XhciList::MAGIC;
        assert_eq!(
            dump.validate(),
            Err(Mismatch::Magic {
                magic: XhciList::MAGIC
            })
        );
    }

    #[test]
    fn wire_sizes_are_pinned() {
        assert_eq!(size_of::<MouseRecord>(), 112);
        assert_eq!(size_of::<InjectEvent>(), 40);
        assert_eq!(
            size_of::<XhciList>(),
            64 + 8 * 48 + 32 * 436 + 64 * 32 + 128 * 40 + 16 * 112
        );
        assert_eq!(size_of::<InjectBlock>(), 8 + 512 * 40);
        assert_eq!(size_of::<InjectResult>(), 48 + 512);
        assert_eq!(size_of::<XhciDump>(), 56 + 7 * 8 + 8 + 8 * (232 + 48 * 24));
        assert_eq!(InjectBlock::HEADER_BYTES, 8);
    }

    #[test]
    fn a_block_carries_only_the_events_pushed() {
        let mut block = InjectBlock::zeroed();
        assert_eq!(block.bytes(), 8);
        for index in 0..MAX_EVENTS {
            let event = InjectEvent {
                dx: i32::try_from(index).unwrap(),
                ..InjectEvent::zeroed()
            };
            assert_eq!(block.push(event), Ok(()));
        }
        assert_eq!(block.bytes(), size_of::<InjectBlock>() as u64);
        let overflow = InjectEvent::zeroed();
        assert_eq!(block.push(overflow), Err(overflow));
        assert_eq!(block.events[MAX_EVENTS - 1].dx, 511);
    }

    #[test]
    fn an_event_is_read_back_from_the_bytes_it_travels_as() {
        let event = InjectEvent {
            place: 3,
            generation: 9,
            dx: -5,
            dy: 7,
            wheel: -1,
            hwheel: 2,
            buttons_set: 0b101,
            buttons_clear: 0b10,
            flags: EventFlags::RAW_COUNTS | EventFlags::RELEASE_ALL,
            reserved: 0,
        };
        assert_eq!(
            InjectEvent::from_wire(event.wire().try_into().unwrap()),
            event
        );
        let unknown = InjectEvent {
            flags: EventFlags::from_bits_retain(1 << 31),
            ..event
        };
        let read = InjectEvent::from_wire(unknown.wire().try_into().unwrap());
        assert_eq!(read.flags.bits(), 1 << 31);
    }

    #[test]
    fn every_status_round_trips_through_its_byte() {
        for (index, status) in InjectStatus::ALL.into_iter().enumerate() {
            assert_eq!(InjectStatus::from_byte(status.byte()), Some(status));
            assert_eq!(
                usize::from(status.byte()),
                index,
                "the list is in byte order"
            );
            assert!(!status.name().is_empty());
        }
        assert_eq!(InjectStatus::from_byte(u8::MAX), None);
    }

    #[test]
    fn the_outcomes_are_the_events_counted() {
        let mut result = InjectResult::zeroed();
        result.count = 3;
        result.statuses[1] = InjectStatus::QueueFull.byte();
        result.statuses[2] = u8::MAX;
        result.statuses[3] = InjectStatus::NotAttached.byte();
        assert!(result.outcomes().eq([
            Some(InjectStatus::Queued),
            Some(InjectStatus::QueueFull),
            None
        ]));
        result.count = u32::MAX;
        assert_eq!(result.outcomes().count(), MAX_EVENTS);
    }

    #[test]
    fn a_structure_travels_as_exactly_its_own_bytes() {
        assert_eq!(XhciList::zeroed().wire().len(), size_of::<XhciList>());
        assert_eq!(XhciDump::zeroed().wire().len(), size_of::<XhciDump>());
        let mut list = XhciList::zeroed();
        list.count = u32::MAX;
        assert_eq!(list.mice().len(), 16);
    }
}
