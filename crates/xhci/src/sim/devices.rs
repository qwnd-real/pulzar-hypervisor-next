//! Scripted USB devices (USB 2.0 chapter 9, HID 1.11): devices that answer the
//! standard and HID requests from descriptors, send the input reports a test
//! queues, and misbehave when a test says so.
//!
//! A device is a [`ScriptedDevice`], what makes it that device: its
//! descriptors and its feature reports. [`Scripted`] gives it the behaviour
//! every such device shares. The test keeps a [`Handle`] to queue reports,
//! inject faults and see what the device was asked.

use alloc::{boxed::Box, collections::VecDeque, vec::Vec};
use std::sync::{Arc, Mutex, MutexGuard};

use usb::{DescriptorRequest, ReportKind, ReportSelector, Request, SetupPacket, Speed};

use super::device::{Device, Response};

/// The address of the interrupt IN endpoint of the devices here.
pub(crate) const INTERRUPT_IN: u8 = 0x81;

/// `CLEAR_FEATURE` (USB 2.0 Table 9-4) addressed to an endpoint (Table 9-2).
const CLEAR_FEATURE: u8 = 1;

/// `bmRequestType` of a standard request to an endpoint, host to device.
const ENDPOINT_REQUEST: u8 = 0x02;

/// What a device says about itself.
#[derive(Clone, Debug)]
pub(crate) struct Descriptors {
    /// The device descriptor (USB 2.0 §9.6.1).
    pub(crate) device: Vec<u8>,
    /// The configuration descriptor and what it holds (§9.6.3).
    pub(crate) configuration: Vec<u8>,
    /// The HID descriptor of interface 0 (HID 1.11 §6.2.1).
    pub(crate) hid: Vec<u8>,
    /// The report descriptor of interface 0 (HID 1.11 §6.2.2).
    pub(crate) report: Vec<u8>,
}

/// What makes a device that device.
pub(crate) trait ScriptedDevice: Send {
    /// The speed it signals at.
    fn speed(&self) -> Speed;

    /// Its descriptors.
    fn descriptors(&self) -> &Descriptors;

    /// The feature report `id`, if it has one.
    fn get_feature(&self, id: u8) -> Option<Vec<u8>> {
        let _ = id;
        None
    }

    /// Takes the feature report `id`; whether it is one the device has.
    fn set_feature(&mut self, id: u8, data: &[u8]) -> bool {
        let _ = (id, data);
        false
    }

    /// The device is reset.
    fn reset(&mut self) {}
}

/// A way a device misbehaves on the next transaction of its interrupt
/// endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    /// The endpoint stalls, and goes on stalling until the halt is cleared.
    Stall,
    /// The device is not ready, though it has a report.
    Nak,
    /// The transaction fails on the bus; the next one is fine.
    Error,
    /// The device is gone: this and every later transaction, on any endpoint,
    /// fails on the bus. The test detaches the port to match.
    Vanish,
}

/// What a device has been asked, and what it holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Observed {
    /// The address it was given.
    pub(crate) address: u8,
    /// The configuration it was set to.
    pub(crate) configuration: u8,
    /// The resets it has had.
    pub(crate) resets: u32,
    /// The requests it has been sent, in order.
    pub(crate) requests: Vec<Request>,
    /// Input reports taken by the host.
    pub(crate) delivered: u32,
    /// Whether the interrupt endpoint is halted.
    pub(crate) halted: bool,
}

/// What a device and its test share.
#[derive(Default)]
struct Shared {
    /// What the device has been asked.
    observed: Observed,
    /// Input reports waiting for the host.
    reports: VecDeque<Vec<u8>>,
    /// Faults waiting for a transaction.
    faults: VecDeque<Fault>,
    /// Whether the device is gone.
    vanished: bool,
}

/// A test's hold on a device it handed to a controller.
#[derive(Clone)]
pub(crate) struct Handle {
    /// What the device and the test share.
    shared: Arc<Mutex<Shared>>,
}

impl Handle {
    /// Locks what is shared.
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().expect("the device's lock")
    }

    /// Queues an input report for the host to take.
    pub(crate) fn send(&self, report: &[u8]) {
        self.lock().reports.push_back(report.to_vec());
    }

    /// Makes the next transaction of the interrupt endpoint fail as `fault`
    /// says.
    pub(crate) fn inject(&self, fault: Fault) {
        self.lock().faults.push_back(fault);
    }

    /// What the device has been asked, and what it holds.
    pub(crate) fn observed(&self) -> Observed {
        self.lock().observed.clone()
    }
}

/// A [`ScriptedDevice`] as the bus sees it.
struct Scripted<D> {
    /// The device itself.
    device: D,
    /// What it shares with its test.
    shared: Arc<Mutex<Shared>>,
}

/// A device for a controller, and the test's hold on it.
pub(crate) fn scripted(device: impl ScriptedDevice + 'static) -> (Box<dyn Device>, Handle) {
    let shared = Arc::new(Mutex::new(Shared::default()));
    let handle = Handle {
        shared: Arc::clone(&shared),
    };
    (Box::new(Scripted { device, shared }), handle)
}

/// The first `length` bytes of `bytes`, as a control transfer's data stage.
fn reply(bytes: &[u8], length: u16) -> Response {
    Response::Data(bytes[..bytes.len().min(usize::from(length))].to_vec())
}

/// Answers a request that is none of the ones a device here takes: only
/// clearing the halt of the interrupt endpoint is.
fn other(shared: &mut Shared, setup: SetupPacket) -> Response {
    let clears_halt = setup.bm_request_type.into_bits() == ENDPOINT_REQUEST
        && setup.b_request == CLEAR_FEATURE
        && setup.w_value.get() == 0
        && setup.w_index.get() == u16::from(INTERRUPT_IN);
    if clears_halt {
        shared.observed.halted = false;
        Response::Data(Vec::new())
    } else {
        Response::Stall
    }
}

impl<D: ScriptedDevice> Device for Scripted<D> {
    fn speed(&self) -> Speed {
        self.device.speed()
    }

    fn reset(&mut self) {
        let mut shared = self.shared.lock().expect("the device's lock");
        let observed = &mut shared.observed;
        observed.address = 0;
        observed.configuration = 0;
        observed.halted = false;
        observed.resets += 1;
        shared.reports.clear();
        self.device.reset();
    }

    fn control(&mut self, setup: SetupPacket, data: &[u8]) -> Response {
        let shared = Arc::clone(&self.shared);
        let mut shared = shared.lock().expect("the device's lock");
        if shared.vanished {
            return Response::Error;
        }
        let request = Request::classify(setup);
        shared.observed.requests.push(request);
        let length = setup.w_length.get();
        let descriptors = self.device.descriptors().clone();
        let done = Response::Data(Vec::new());
        match request {
            Request::GetDescriptor(DescriptorRequest::Device) => reply(&descriptors.device, length),
            Request::GetDescriptor(DescriptorRequest::Configuration(0)) => {
                reply(&descriptors.configuration, length)
            }
            Request::GetDescriptor(DescriptorRequest::Hid { interface: 0 }) => {
                reply(&descriptors.hid, length)
            }
            Request::GetDescriptor(DescriptorRequest::Report { interface: 0 }) => {
                reply(&descriptors.report, length)
            }
            Request::SetAddress => {
                shared.observed.address = u8::try_from(setup.w_value.get()).unwrap_or(0);
                done
            }
            Request::SetConfiguration(value @ (0 | 1)) => {
                shared.observed.configuration = value;
                done
            }
            Request::SetInterface {
                interface: 0,
                alternate: 0,
            }
            | Request::SetIdle { .. }
            | Request::SetProtocol { .. } => done,
            Request::GetIdle { .. } => Response::Data(alloc::vec![0]),
            Request::GetProtocol { .. } => Response::Data(alloc::vec![1]),
            Request::GetReport {
                report:
                    ReportSelector {
                        kind: ReportKind::Feature,
                        id,
                    },
                interface: 0,
            } => self
                .device
                .get_feature(id)
                .map_or(Response::Stall, |bytes| reply(&bytes, length)),
            Request::SetReport {
                report:
                    ReportSelector {
                        kind: ReportKind::Feature,
                        id,
                    },
                interface: 0,
            } => {
                if self.device.set_feature(id, data) {
                    done
                } else {
                    Response::Stall
                }
            }
            _ => other(&mut shared, setup),
        }
    }

    fn transfer_in(&mut self, endpoint: u8, _max: usize) -> Response {
        let mut shared = self.shared.lock().expect("the device's lock");
        if shared.vanished {
            return Response::Error;
        }
        if endpoint != INTERRUPT_IN || shared.observed.configuration == 0 {
            return Response::Error;
        }
        match shared.faults.pop_front() {
            Some(Fault::Stall) => shared.observed.halted = true,
            Some(Fault::Nak) => return Response::Nak,
            Some(Fault::Error) => return Response::Error,
            Some(Fault::Vanish) => {
                shared.vanished = true;
                return Response::Error;
            }
            None => {}
        }
        if shared.observed.halted {
            return Response::Stall;
        }
        match shared.reports.pop_front() {
            Some(report) => {
                shared.observed.delivered += 1;
                Response::Data(report)
            }
            None => Response::Nak,
        }
    }
}

/// The report descriptor of [`ReportMouse`]: HID 1.11 Appendix E.10's mouse
/// widened to five buttons and 16-bit X and Y, with a Wheel and an AC Pan each
/// in a Logical collection with a Resolution Multiplier (HUT 1.7 §4.3.1).
///
/// Input report 0 (no ID), 7 bytes: buttons 1-5 at bit 0, X at 8, Y at 24,
/// Wheel at 40, AC Pan at 48. Feature report 0, 2 bytes: the Wheel's
/// multiplier at bit 0 and AC Pan's at bit 8, each logical 0 to 1 for
/// physical 1 to 4.
pub(crate) const MOUSE_REPORT: &[u8] = &[
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, // Mouse, Pointer
    0x05, 0x09, 0x19, 0x01, 0x29, 0x05, 0x15, 0x00, 0x25, 0x01, // five buttons
    0x95, 0x05, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x03, 0x81, 0x01, //
    0x05, 0x01, 0x09, 0x30, 0x09, 0x31, // X, Y
    0x16, 0x01, 0x80, 0x26, 0xFF, 0x7F, 0x75, 0x10, 0x95, 0x02, 0x81, 0x06, //
    0xA1, 0x02, // Logical collection: Wheel
    0x09, 0x48, 0x15, 0x00, 0x25, 0x01, 0x35, 0x01, 0x45, 0x04, //
    0x75, 0x02, 0x95, 0x01, 0xB1, 0x02, // multiplier at 0
    0x35, 0x00, 0x45, 0x00, 0x75, 0x06, 0xB1, 0x01, // padding
    0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x01, 0x81, 0x06, //
    0xC0, //
    0xA1, 0x02, // Logical collection: AC Pan
    0x09, 0x48, 0x15, 0x00, 0x25, 0x01, 0x35, 0x01, 0x45, 0x04, //
    0x75, 0x02, 0x95, 0x01, 0xB1, 0x02, // multiplier at 8
    0x35, 0x00, 0x45, 0x00, 0x75, 0x06, 0xB1, 0x01, // padding
    0x05, 0x0C, 0x0A, 0x38, 0x02, 0x15, 0x81, 0x25, 0x7F, //
    0x75, 0x08, 0x95, 0x01, 0x81, 0x06, //
    0xC0, //
    0xC0, 0xC0,
];

/// Bytes of an input report of [`ReportMouse`].
pub(crate) const MOUSE_REPORT_BYTES: usize = 7;

/// A full-speed mouse in report protocol with five buttons, 16-bit X and Y, a
/// Wheel, an AC Pan, and a Resolution Multiplier for each of those two.
pub(crate) struct ReportMouse {
    /// Its descriptors.
    descriptors: Descriptors,
    /// The Resolution Multiplier feature report.
    multipliers: [u8; 2],
}

impl ReportMouse {
    /// The mouse.
    pub(crate) fn new() -> Self {
        let report_length = u8::try_from(MOUSE_REPORT.len()).expect("a short descriptor");
        let hid = alloc::vec![9, 0x21, 0x11, 0x01, 0, 1, 0x22, report_length, 0,];
        let mut configuration = alloc::vec![
            9, 2, 34, 0, 1, 1, 0, 0xA0, 50, // configuration, bus powered
            9, 4, 0, 0, 1, 3, 0, 0, 0, // interface 0: HID, no boot subclass
        ];
        configuration.extend_from_slice(&hid);
        // The interrupt IN endpoint: 8 bytes, every 10 ms.
        configuration.extend_from_slice(&[7, 5, INTERRUPT_IN, 3, 8, 0, 10]);
        let device = alloc::vec![
            18, 1, 0, 2, 0, 0, 0, 8, // USB 2.0, class in the interface, EP0 of 8
            0x34, 0x12, 0x78, 0x56, 0, 1, 0, 0, 0, 1, // IDs, release, no strings
        ];
        Self {
            descriptors: Descriptors {
                device,
                configuration,
                hid,
                report: MOUSE_REPORT.to_vec(),
            },
            multipliers: [0; 2],
        }
    }

    /// An input report: `buttons` (bit 0 is button 1), movement, Wheel and AC
    /// Pan.
    pub(crate) fn report(buttons: u8, x: i16, y: i16, wheel: i8, pan: i8) -> Vec<u8> {
        let mut report = alloc::vec![buttons];
        report.extend_from_slice(&x.to_le_bytes());
        report.extend_from_slice(&y.to_le_bytes());
        report.extend_from_slice(&wheel.to_le_bytes());
        report.extend_from_slice(&pan.to_le_bytes());
        report
    }
}

impl ScriptedDevice for ReportMouse {
    fn speed(&self) -> Speed {
        Speed::Full
    }

    fn descriptors(&self) -> &Descriptors {
        &self.descriptors
    }

    fn get_feature(&self, id: u8) -> Option<Vec<u8>> {
        (id == 0).then(|| self.multipliers.to_vec())
    }

    fn set_feature(&mut self, id: u8, data: &[u8]) -> bool {
        match (id, <[u8; 2]>::try_from(data)) {
            (0, Ok(multipliers)) => {
                self.multipliers = multipliers;
                true
            }
            _ => false,
        }
    }

    fn reset(&mut self) {
        self.multipliers = [0; 2];
    }
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, vec::Vec};

    use usb::{ConfigTree, RequestType, SetupPacket, hid::ReportDescriptor};

    use super::{Fault, INTERRUPT_IN, MOUSE_REPORT_BYTES, ReportMouse, scripted};
    use crate::sim::device::Response;

    /// A request of `kind` with `request`, `value`, `index` and `length`.
    fn setup(kind: u8, request: u8, value: u16, index: u16, length: u16) -> SetupPacket {
        let mut bytes = [kind, request, 0, 0, 0, 0, 0, 0];
        bytes[2..4].copy_from_slice(&value.to_le_bytes());
        bytes[4..6].copy_from_slice(&index.to_le_bytes());
        bytes[6..8].copy_from_slice(&length.to_le_bytes());
        SetupPacket::from_trb_parameter(u64::from_le_bytes(bytes))
    }

    #[test]
    fn the_mouse_describes_itself_to_the_usb_crate_as_a_relative_mouse() {
        let mouse = ReportMouse::new();
        let mut descriptor = ReportDescriptor::new();
        descriptor
            .parse(&mouse.descriptors.report)
            .expect("a valid descriptor");
        assert_eq!(descriptor.mice().count(), 1);
        let tree =
            ConfigTree::from_bytes(&mouse.descriptors.configuration).expect("a configuration");
        assert_eq!(tree.interfaces().count(), 1);
        assert_eq!(mouse.descriptors.configuration.len(), 34);
        let report = ReportMouse::report(0b10101, -2, 3, 1, -1);
        assert_eq!(report.len(), MOUSE_REPORT_BYTES);
    }

    #[test]
    fn the_mouse_answers_requests_from_its_descriptors_and_keeps_its_state() {
        let (mut device, handle) = scripted(ReportMouse::new());
        let get = |device: &mut Box<dyn crate::sim::Device>, kind, value, length| {
            device.control(setup(kind, 6, value, 0, length), &[])
        };
        // GET_DESCRIPTOR(Device), cut to wLength.
        let Response::Data(bytes) = get(&mut device, 0x80, 0x0100, 8) else {
            panic!("data");
        };
        assert_eq!(bytes.len(), 8);
        let Response::Data(report) = get(&mut device, 0x81, 0x2200, 255) else {
            panic!("data");
        };
        assert_eq!(report, super::MOUSE_REPORT);
        assert_eq!(
            device.control(setup(0, 9, 1, 0, 0), &[]),
            Response::Data(Vec::new())
        );
        // The Resolution Multipliers are a feature report.
        assert_eq!(
            device.control(setup(0x21, 9, 0x0300, 0, 2), &[1, 1]),
            Response::Data(Vec::new())
        );
        assert_eq!(
            device.control(setup(0xA1, 1, 0x0300, 0, 2), &[]),
            Response::Data(alloc::vec![1, 1])
        );
        assert_eq!(handle.observed().configuration, 1);
        // Anything else stalls.
        assert_eq!(
            device.control(setup(0xC0, 0x42, 0, 0, 4), &[]),
            Response::Stall
        );
        device.reset();
        assert_eq!(handle.observed().configuration, 0);
        assert_eq!(handle.observed().resets, 1);
    }

    #[test]
    fn the_interrupt_endpoint_sends_queued_reports_and_misbehaves_when_told() {
        let (mut device, handle) = scripted(ReportMouse::new());
        // Not configured: the endpoint does not exist.
        assert_eq!(device.transfer_in(INTERRUPT_IN, 8), Response::Error);
        device.control(setup(0, 9, 1, 0, 0), &[]);
        assert_eq!(device.transfer_in(INTERRUPT_IN, 8), Response::Nak);
        let report = ReportMouse::report(1, 5, 0, 0, 0);
        handle.send(&report);
        handle.inject(Fault::Nak);
        handle.inject(Fault::Error);
        assert_eq!(device.transfer_in(INTERRUPT_IN, 8), Response::Nak);
        assert_eq!(device.transfer_in(INTERRUPT_IN, 8), Response::Error);
        assert_eq!(device.transfer_in(INTERRUPT_IN, 8), Response::Data(report));
        // A stall lasts until the halt is cleared.
        handle.inject(Fault::Stall);
        assert_eq!(device.transfer_in(INTERRUPT_IN, 8), Response::Stall);
        assert_eq!(device.transfer_in(INTERRUPT_IN, 8), Response::Stall);
        assert!(handle.observed().halted);
        device.control(
            setup(RequestType::from_bits(0x02).into_bits(), 1, 0, 0x81, 0),
            &[],
        );
        assert_eq!(device.transfer_in(INTERRUPT_IN, 8), Response::Nak);
        // Once vanished, everything fails.
        handle.inject(Fault::Vanish);
        assert_eq!(device.transfer_in(INTERRUPT_IN, 8), Response::Error);
        assert_eq!(device.control(setup(0, 9, 1, 0, 0), &[]), Response::Error);
        assert_eq!(handle.observed().delivered, 1);
    }
}
