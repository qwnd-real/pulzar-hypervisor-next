//! Serial replacement and product names through the complete controller path.

use alloc::{boxed::Box, vec::Vec};

use usb::{DescriptorRequest, Request, SetupPacket, Speed};

use super::{
    SimConfig,
    device::{Device, Response},
    devices::{self, ReportMouse},
    drivers::linux::Linux,
    shadowed::Shadowed,
};
use crate::controller::{Phase, describe::Item};

/// A mouse whose device and string descriptors carry a product and serial.
struct Identified {
    inner: Box<dyn Device>,
}

impl Device for Identified {
    fn speed(&self) -> Speed {
        self.inner.speed()
    }

    fn reset(&mut self) {
        self.inner.reset();
    }

    fn control(&mut self, setup: SetupPacket, data: &[u8]) -> Response {
        match Request::classify(setup) {
            Request::GetDescriptor(DescriptorRequest::Device) => {
                let mut response = self.inner.control(setup, data);
                if let Response::Data(bytes) = &mut response {
                    if let Some(index) = bytes.get_mut(15) {
                        *index = 2;
                    }
                    if let Some(index) = bytes.get_mut(16) {
                        *index = 3;
                    }
                }
                response
            }
            Request::GetDescriptor(DescriptorRequest::String { index, .. }) => {
                let mut bytes = match index {
                    0 => Vec::from([4, 3, 9, 4]),
                    2 => string("Razer Viper V3 Pro"),
                    3 => string("SN-ABC123456789"),
                    _ => return Response::Stall,
                };
                bytes.truncate(usize::from(setup.w_length.get()));
                Response::Data(bytes)
            }
            _ => self.inner.control(setup, data),
        }
    }
}

fn string(text: &str) -> Vec<u8> {
    let mut bytes = Vec::from([0, 3]);
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    bytes[0] = u8::try_from(bytes.len()).expect("USB string");
    bytes
}

#[test]
fn a_driver_gets_spoofed_serial_prefixes_and_the_census_gets_the_product() {
    let host = Shadowed::new(&SimConfig::default());
    let (inner, _handle) = devices::scripted(ReportMouse::new());
    host.attach(1, Box::new(Identified { inner }))
        .expect("port");
    let mut linux = Linux::new(host).expect("driver");
    let mut hid = linux.enumerate(1).expect("enumeration");
    let serial = string("SN-ABC123456789");
    let mut expected = serial.clone();
    spoof::serial_fragment(&mut expected[2..], 0, &config::serial_seed());
    for length in [2, 3, 8, 128, 255] {
        let bytes = linux
            .control(&mut hid, 0x80, 6, 0x0303, 0x0409, length, &[])
            .expect("serial");
        assert_eq!(bytes, expected[..usize::from(length).min(expected.len())]);
    }
    let product = linux
        .control(&mut hid, 0x80, 6, 0x0302, 0x0409, 255, &[])
        .expect("product");
    assert_eq!(product, string("Razer Viper V3 Pro"));
    let mut named = false;
    linux.api().layer().describe(|item| {
        if let Item::Device(device) = item {
            assert_eq!(device.product_name, "Razer Viper V3 Pro");
            assert_eq!((device.product_index, device.serial_index), (2, 3));
            named = true;
        }
    });
    assert!(named);
    assert_eq!(linux.api().layer().phase(), Phase::Running);
    assert!(
        linux.api().violations().is_empty(),
        "{:?}",
        linux.api().violations()
    );
}
