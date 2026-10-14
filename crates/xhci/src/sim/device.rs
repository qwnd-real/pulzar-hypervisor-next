//! A USB device behind a simulated controller's port.

use alloc::vec::Vec;

use usb::{SetupPacket, Speed};

/// What a device answers to a transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Response {
    /// The transaction succeeded. For an IN transaction these are the bytes
    /// the device sent, at most as many as the packet size; for a control
    /// request they are the data stage, empty if the request has none.
    Data(Vec<u8>),
    /// The device is not ready: the controller asks again later.
    Nak,
    /// The device stalls the endpoint.
    Stall,
    /// The transaction failed on the bus, such as a timeout or a bad CRC: a
    /// retry may succeed.
    Error,
}

/// A device as the bus sees it.
///
/// The bus is driven by the controller: a device answers what it is asked and
/// never acts on its own, and what a script makes it say it queues beforehand.
pub(crate) trait Device: Send {
    /// The speed the device signals at when it is attached.
    fn speed(&self) -> Speed;

    /// Resets the device to the Default state, as a bus reset does (USB 2.0
    /// §9.1.1.1): it drops its address and its configuration.
    fn reset(&mut self);

    /// Answers a control request on the default pipe: `setup` is the Setup
    /// stage and `data` what the Data stage sends to the device, empty for a
    /// request that reads or has no data.
    fn control(&mut self, setup: SetupPacket, data: &[u8]) -> Response;

    /// Answers an IN transaction on endpoint `endpoint` (its USB endpoint
    /// address, direction bit included) that asks for at most `max` bytes:
    /// [`Response::Data`] carries what the device sends.
    fn transfer_in(&mut self, endpoint: u8, max: usize) -> Response {
        let _ = (endpoint, max);
        Response::Stall
    }

    /// Answers an OUT transaction on endpoint `endpoint` that sends `data`:
    /// [`Response::Data`] acknowledges it.
    fn transfer_out(&mut self, endpoint: u8, data: &[u8]) -> Response {
        let _ = (endpoint, data);
        Response::Stall
    }

    /// The device behind port `port` of a hub, numbered from 1, if this is a
    /// hub and has one there.
    fn downstream(&mut self, port: u8) -> Option<&mut dyn Device> {
        let _ = port;
        None
    }
}
