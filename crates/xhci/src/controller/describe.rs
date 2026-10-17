//! What a controller holds, as the hypervisor's interface lists it: its
//! devices, their interfaces and endpoints, and what the layer does with
//! each.

use usb::{DeviceEvidence, Protocol, TransferType};
use zerocopy::FromBytes;

use super::{Controller, Deliver, Phase};
use crate::{
    DmaSpace,
    backend::{Arena, Registers},
    config::{ConfigAccess, Signalling},
    layout::{DeviceContext, EndpointContext, EndpointId, EndpointState, SlotContext},
    mouse::emulate::Virtual,
    ring::RingMemory,
};

/// What a controller is, as it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summary {
    /// Where it is in its life.
    pub phase: Phase,
    /// Its root hub ports.
    pub ports: u8,
    /// Its device slots.
    pub slots: u8,
    /// Slots the guest has addressed a device in.
    pub slots_in_use: u8,
    /// Its interrupters.
    pub interrupters: u16,
    /// Interrupters whose Event Ring the layer shadows.
    pub shadowed: u16,
    /// How the function signals its interrupts.
    pub signalling: Signalling,
    /// Endpoints the layer emulates.
    pub emulated: u8,
}

/// A device in a slot, as the guest's control transfers showed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device<'a> {
    /// Its slot.
    pub slot: u8,
    /// The root hub port it is reached through.
    pub port: u8,
    /// The speed of its port, a Protocol Speed ID.
    pub speed: u8,
    /// Its vendor, if its device descriptor was seen.
    pub vendor: Option<u16>,
    /// Its product.
    pub product: u16,
    /// Its product string index, or zero if absent or unknown.
    pub product_index: u8,
    /// Its serial string index, or zero if absent or unknown.
    pub serial_index: u8,
    /// Its last complete product string, or empty if none was observed.
    pub product_name: &'a str,
    /// Its class, subclass and protocol.
    pub class: [u8; 3],
    /// The configuration the guest set, if it set one.
    pub configuration: Option<u8>,
    /// Interfaces of that configuration, in their selected settings.
    pub interfaces: u8,
}

/// An interface of a device's active configuration, in its selected setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interface {
    /// The device's slot.
    pub slot: u8,
    /// Its number.
    pub number: u8,
    /// Its selected setting.
    pub alternate: u8,
    /// Its class, subclass and protocol.
    pub class: [u8; 3],
    /// The HID protocol the guest set it to, if it set one.
    pub protocol: Option<Protocol>,
    /// Its endpoints.
    pub endpoints: u8,
}

/// What the layer does with an endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handling {
    /// Nothing: the guest's driver and the controller run it.
    Guest,
    /// The layer is taking it over, or waits to.
    Taking,
    /// The layer gave up taking it over.
    Refused,
    /// The layer emulates it: what the guest sees of it is the layer's.
    Emulated,
}

/// An endpoint of an interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    /// The device's slot.
    pub slot: u8,
    /// The interface's number.
    pub interface: u8,
    /// Its address, direction bit included.
    pub address: u8,
    /// Its Device Context Index.
    pub dci: u8,
    /// Its transfer type.
    pub kind: TransferType,
    /// Its bInterval.
    pub interval: u8,
    /// Its largest packet.
    pub max_packet: u16,
    /// Its state as the guest sees it, if known.
    pub state: Option<EndpointState>,
    /// What the layer does with it.
    pub handling: Handling,
}

/// One thing a controller holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item<'a> {
    /// A device.
    Device(Device<'a>),
    /// An interface of the last device.
    Interface(Interface),
    /// An endpoint of the last interface.
    Endpoint(Endpoint),
}

impl<R: Registers, A: Arena, C: ConfigAccess, D: Deliver> Controller<R, A, C, D> {
    /// What the controller is, as it stands.
    pub fn summary(&self) -> Summary {
        let state = self.state.lock();
        Summary {
            phase: state.phase,
            ports: state.geometry.max_ports,
            slots: state.geometry.max_slots,
            slots_in_use: u8::try_from(
                state
                    .slots
                    .iter()
                    .filter(|slot| slot.output.is_some())
                    .count(),
            )
            .unwrap_or(u8::MAX),
            interrupters: state.geometry.max_interrupters,
            shadowed: u16::try_from(
                state
                    .interrupters
                    .iter()
                    .filter(|interrupter| interrupter.has_shadow())
                    .count(),
            )
            .unwrap_or(u16::MAX),
            signalling: state.signalling,
            emulated: state.mice.emulated(),
        }
    }

    /// Gives `visit` every device the guest addressed, each followed by the
    /// interfaces of its active configuration and each of those by its
    /// endpoints.
    pub fn describe(&self, mut visit: impl FnMut(Item<'_>)) {
        let state = self.state.lock();
        for (index, slot) in state.slots.iter().enumerate() {
            let (Some(output), Ok(id)) = (&slot.output, u8::try_from(index + 1)) else {
                continue;
            };
            let context = DeviceContext::new(output.shadow.iova(), state.geometry.context_stride);
            let slot_context = context.and_then(|context| {
                let mut bytes = [0; 32];
                output.shadow.read(context.slot(), &mut bytes).ok()?;
                SlotContext::read_from_bytes(&bytes).ok()
            });
            let evidence = slot.device.evidence();
            visit(Item::Device(device(id, slot_context.as_ref(), evidence)));
            let Some(configuration) = evidence.active_configuration() else {
                continue;
            };
            for interface in configuration.interfaces() {
                let descriptor = interface.descriptor();
                let number = descriptor.b_interface_number;
                if descriptor.b_alternate_setting != evidence.alternate_setting(number) {
                    continue;
                }
                visit(Item::Interface(Interface {
                    slot: id,
                    number,
                    alternate: descriptor.b_alternate_setting,
                    class: [
                        descriptor.b_interface_class,
                        descriptor.b_interface_sub_class,
                        descriptor.b_interface_protocol,
                    ],
                    protocol: evidence.protocol(number),
                    endpoints: descriptor.b_num_endpoints,
                }));
                for endpoint in interface.endpoints() {
                    let address = endpoint.b_endpoint_address;
                    let dci = 2 * address.endpoint_number()
                        + u8::from(address.direction() == usb::Direction::In);
                    let shown = context.and_then(|context| {
                        let at = context.endpoint(EndpointId::new(dci)?);
                        let mut bytes = [0; 32];
                        output.shadow.read(at, &mut bytes).ok()?;
                        let read = EndpointContext::read_from_bytes(&bytes).ok()?;
                        read.dword0.endpoint_state().known()
                    });
                    let (handling, emulated) = state.mice.handling(id, dci);
                    let state = emulated.map(Virtual::state).or(shown);
                    visit(Item::Endpoint(Endpoint {
                        slot: id,
                        interface: number,
                        address: address.into_bits(),
                        dci,
                        kind: endpoint.bm_attributes.transfer_type(),
                        interval: endpoint.b_interval,
                        max_packet: endpoint.w_max_packet_size.max_packet_size(),
                        state,
                        handling,
                    }));
                }
            }
        }
    }
}

/// The device in slot `id`, whose Slot Context reads `context`, as
/// `evidence` shows it.
fn device<'a>(id: u8, context: Option<&SlotContext>, evidence: &'a DeviceEvidence) -> Device<'a> {
    let descriptor = evidence.device();
    Device {
        slot: id,
        port: context.map_or(0, |context| context.dword1.root_hub_port_number()),
        speed: context.map_or(0, |context| context.dword0.speed().get()),
        vendor: descriptor.map(|descriptor| descriptor.id_vendor.get()),
        product: descriptor.map_or(0, |descriptor| descriptor.id_product.get()),
        product_index: descriptor.map_or(0, |descriptor| descriptor.i_product),
        serial_index: descriptor.map_or(0, |descriptor| descriptor.i_serial_number),
        product_name: evidence.product_name(),
        class: descriptor.map_or([0; 3], |descriptor| {
            [
                descriptor.b_device_class,
                descriptor.b_device_sub_class,
                descriptor.b_device_protocol,
            ]
        }),
        configuration: evidence.configuration_value(),
        interfaces: evidence.active_configuration().map_or(0, |configuration| {
            u8::try_from(
                configuration
                    .interfaces()
                    .filter(|interface| {
                        let descriptor = interface.descriptor();
                        descriptor.b_alternate_setting
                            == evidence.alternate_setting(descriptor.b_interface_number)
                    })
                    .count(),
            )
            .unwrap_or(u8::MAX)
        }),
    }
}
