//! What the layer knows of each device slot: the output Device Context the
//! controller writes in place of the guest's, the observer of its Default
//! Control Endpoint, and what the device said about itself there.
//!
//! The device model is fed only by control transfers the guest made and the
//! device completed: the layer reads what passed, it never asks the device
//! anything itself.

use usb::{
    DescriptorRequest, DeviceEvidence, ReportKind, Request, SetupPacket, TransferType,
    hid::ReportDescriptor,
};
use zerocopy::{FromBytes, IntoBytes};

use crate::{
    DmaSpace, Iova,
    arena::Class,
    backend::Arena,
    controller::{Nanos, control::Ep0},
    layout::{ContextStride, DcbaaEntry, DeviceContext, Ptr64},
    mouse::target::TargetId,
    ring::RingMemory,
};

/// The HID interface class (HID 1.11 §4.1).
const HID_CLASS: u8 = 3;

/// The boot interface subclass (HID 1.11 §4.2).
const BOOT_SUBCLASS: u8 = 1;

/// The mouse boot interface protocol (HID 1.11 §4.3).
const MOUSE_PROTOCOL: u8 = 2;

/// Mice of one device the layer speaks for at most.
const DEVICE_TARGETS: usize = 8;

/// Interfaces of a device whose mice the model tracks.
const INTERFACES: u8 = 32;

/// The output Device Context of a managed slot: the guest's, and the one the
/// controller writes in its place.
pub(crate) struct Output<M> {
    /// Where the guest's is.
    pub(crate) guest: Iova,
    /// The layer's own, which the controller writes.
    pub(crate) shadow: M,
}

/// One device slot.
pub(crate) struct Slot<M> {
    /// The output Device Context, once the slot is managed: from its first
    /// Address Device on.
    pub(crate) output: Option<Output<M>>,
    /// The observer of its Default Control Endpoint.
    pub(crate) ep0: Ep0,
    /// What its device said about itself.
    pub(crate) device: Device,
    /// The Device Context Indices whose context waits to be copied until the
    /// controller writes their EP State, one bit each.
    pub(crate) deferred: u32,
    /// Since when the oldest of them waits.
    pub(crate) deferred_since: Nanos,
}

impl<M: RingMemory> Slot<M> {
    /// A slot nothing is known of.
    pub(crate) fn new() -> Self {
        Self {
            output: None,
            ep0: Ep0::new(),
            device: Device::new(),
            deferred: 0,
            deferred_since: 0,
        }
    }

    /// Gives slot `id` an output Device Context of the layer's own, which the
    /// controller's Device Context Base Address Array `dcbaa` names in place
    /// of the guest's; the guest's array is at `dcbaap`, its contexts laid out
    /// `stride` apart.
    pub(crate) fn manage<A: Arena<Memory = M>>(
        &mut self,
        guest: &impl DmaSpace,
        arena: &mut A,
        dcbaa: &M,
        dcbaap: u64,
        stride: ContextStride,
        id: u8,
    ) -> Option<()> {
        let entry = Iova::new(dcbaap).checked_add(8 * u64::from(id))?;
        let mut bytes = [0; 8];
        guest.read(entry, &mut bytes).ok()?;
        let named = DcbaaEntry::read_from_bytes(&bytes).ok()?;
        let context = DeviceContext::new(Iova::new(0), stride)?;
        let shadow = arena.alloc(Class::OutputContext, context.bytes()).ok()?;
        let pointer = Ptr64::new(shadow.iova())?;
        let ours = DcbaaEntry::new().with_device_context_base_address(pointer);
        let at = dcbaa.iova().checked_add(8 * u64::from(id))?;
        dcbaa.write(at, ours.as_bytes()).ok()?;
        self.output = Some(Output {
            guest: named.device_context_base_address().iova(),
            shadow,
        });
        Some(())
    }
}

/// An interface of a device that could be a mouse the layer takes over: a
/// HID interface of the active configuration whose report descriptor
/// describes a mouse, with an interrupt IN endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseCandidate {
    /// The interface's number.
    pub interface: u8,
    /// Its interrupt IN endpoint's address.
    pub endpoint: u8,
    /// Whether the interface has the boot protocol.
    pub boot: bool,
}

/// What a request the device completed showed of its mice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    /// Nothing.
    Nothing,
    /// The report descriptor of this interface, which describes a mouse: it
    /// is parsed in the scratch descriptor.
    Report(u8),
    /// A request that changes how this interface reports: its protocol, an
    /// idle rate or a feature report.
    Class(u8),
    /// The device was set to another configuration: its interfaces are other
    /// ones.
    Configured,
}

/// What a device said about itself in the control transfers the guest made.
pub(crate) struct Device {
    /// The descriptors and settings seen.
    evidence: DeviceEvidence,
    /// The interfaces whose report descriptor describes a mouse, one bit
    /// each.
    mice: u32,
    /// The mice the layer speaks for, by interface.
    targets: heapless::Vec<(u8, TargetId), DEVICE_TARGETS>,
}

impl Device {
    /// A device nothing was seen of.
    pub(crate) const fn new() -> Self {
        Self {
            evidence: DeviceEvidence::new(),
            mice: 0,
            targets: heapless::Vec::new(),
        }
    }

    /// The request `setup` completed, its data stage having moved `data`; a
    /// report descriptor is parsed in `scratch`. Answers what it showed of the
    /// device's mice.
    pub(crate) fn observe(
        &mut self,
        setup: SetupPacket,
        data: &[u8],
        scratch: &mut ReportDescriptor,
    ) -> Seen {
        let configured = self.evidence.configuration_value();
        // What did not fit is lost to the model, which then knows less; the
        // guest's transfer is not affected.
        let _ = self.evidence.observe(setup, data);
        match Request::classify(setup) {
            Request::GetDescriptor(DescriptorRequest::Report { interface })
                if interface < INTERFACES =>
            {
                let bit = 1_u32.checked_shl(u32::from(interface)).unwrap_or(0);
                let mouse = scratch.parse(data).is_ok() && scratch.mice().next().is_some();
                if mouse {
                    self.mice |= bit;
                    Seen::Report(interface)
                } else {
                    self.mice &= !bit;
                    Seen::Nothing
                }
            }
            Request::SetProtocol { interface, .. } | Request::SetIdle { interface, .. } => {
                Seen::Class(interface)
            }
            Request::SetReport { report, interface } | Request::GetReport { report, interface }
                if report.kind == ReportKind::Feature =>
            {
                Seen::Class(interface)
            }
            Request::SetConfiguration(_) if self.evidence.configuration_value() != configured => {
                self.mice = 0;
                Seen::Configured
            }
            _ => Seen::Nothing,
        }
    }

    /// The descriptors and settings seen.
    pub(crate) const fn evidence(&self) -> &DeviceEvidence {
        &self.evidence
    }

    /// The mice the layer speaks for of `interface`.
    pub(crate) fn targets(&self, interface: u8) -> impl Iterator<Item = TargetId> + '_ {
        self.targets
            .iter()
            .filter(move |(owner, _)| *owner == interface)
            .map(|(_, id)| *id)
    }

    /// The interfaces with mice the layer speaks for, each once.
    pub(crate) fn interfaces(&self) -> impl Iterator<Item = u8> + '_ {
        self.targets
            .iter()
            .enumerate()
            .filter(|(index, (interface, _))| {
                self.targets[..*index]
                    .iter()
                    .all(|(earlier, _)| earlier != interface)
            })
            .map(|(_, (interface, _))| *interface)
    }

    /// Notes that the layer speaks for the mouse `id` of `interface`; `false`
    /// if the device has as many as it can.
    pub(crate) fn adopt(&mut self, interface: u8, id: TargetId) -> bool {
        self.targets.push((interface, id)).is_ok()
    }

    /// The mice the layer speaks for, which it no longer does.
    pub(crate) fn abandon(&mut self) -> heapless::Vec<(u8, TargetId), DEVICE_TARGETS> {
        core::mem::take(&mut self.targets)
    }

    /// The Device Context Index of the interrupt IN endpoint of `interface`
    /// in its selected setting, if it has one.
    pub(crate) fn interrupt_in(&self, interface: u8) -> Option<u8> {
        self.evidence
            .active_interface(interface)?
            .endpoints()
            .find(|endpoint| {
                endpoint.bm_attributes.transfer_type() == TransferType::Interrupt
                    && endpoint.b_endpoint_address.direction() == usb::Direction::In
            })
            .map(|endpoint| 2 * endpoint.b_endpoint_address.endpoint_number() + 1)
    }

    /// Whether `interface`, in its selected setting, is a boot mouse (HID
    /// 1.11 §4.2, §4.3).
    pub(crate) fn boot_mouse(&self, interface: u8) -> bool {
        self.evidence
            .active_interface(interface)
            .is_some_and(|found| {
                let descriptor = found.descriptor();
                descriptor.b_interface_class == HID_CLASS
                    && descriptor.b_interface_sub_class == BOOT_SUBCLASS
                    && descriptor.b_interface_protocol == MOUSE_PROTOCOL
            })
    }

    /// The interfaces of the active configuration that could be mice.
    pub(crate) fn candidates(&self) -> heapless::Vec<MouseCandidate, 8> {
        let mut found = heapless::Vec::new();
        let Some(configuration) = self.evidence.active_configuration() else {
            return found;
        };
        for interface in configuration.interfaces() {
            let descriptor = interface.descriptor();
            let number = descriptor.b_interface_number;
            let bit = 1_u32.checked_shl(u32::from(number)).unwrap_or(0);
            let current = descriptor.b_alternate_setting == self.evidence.alternate_setting(number);
            if !current || descriptor.b_interface_class != HID_CLASS || self.mice & bit == 0 {
                continue;
            }
            let endpoint = interface.endpoints().find(|endpoint| {
                endpoint.bm_attributes.transfer_type() == TransferType::Interrupt
                    && endpoint.b_endpoint_address.direction() == usb::Direction::In
            });
            if let Some(endpoint) = endpoint {
                let _ = found.push(MouseCandidate {
                    interface: number,
                    endpoint: endpoint.b_endpoint_address.into_bits(),
                    boot: descriptor.b_interface_sub_class == BOOT_SUBCLASS,
                });
            }
        }
        found
    }
}
