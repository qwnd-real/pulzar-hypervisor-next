//! USB as a device speaks it, independent of the controller it is plugged into.
//!
//! The hypervisor sits between a guest and the USB devices behind a host
//! controller, and needs to understand just enough of what passes to recognise
//! a mouse and to speak for one: the descriptors a device reports about itself,
//! the setup packets a host sends it, and the HID reports it answers with. All
//! of that is bytes laid out by the USB and HID specifications, so this crate
//! is pure data and decoding.
//!
//! # Invariants
//!
//! - Nothing here touches a device or memory it was not handed: every function
//!   takes the bytes to decode, and `unsafe` code is forbidden outright.
//! - Bytes come from a device or from a guest and are never trusted. Decoding
//!   them returns an error for anything malformed and never panics.

#![no_std]
#![forbid(unsafe_code)]

mod descriptor;
mod evidence;
#[cfg(test)]
mod fixtures;
pub mod hid;
mod request;
mod setup;

pub use crate::{
    descriptor::{
        ClassDescriptor, Completeness, ConfigError, ConfigTree, ConfigurationDescriptor,
        Descriptor, DescriptorType, DescriptorWalker, DeviceDescriptor, EndpointAddress,
        EndpointAttributes, EndpointDescriptor, HID_CLASS, Hid, HidDescriptor, Interface,
        InterfaceDescriptor, Interfaces, Interval, KnownDescriptor, MaxPacketSize, Speed,
        StringDescriptor, StringError, TransferType, WalkError, WalkOutcome,
    },
    evidence::{
        CONFIGURATION_BYTES, CONFIGURATIONS, DeviceEvidence, EvidenceError, FEATURE_BYTES,
        FEATURE_REPORTS, IDLE_RATES, PRODUCT_BYTES,
    },
    request::{DescriptorRequest, IdleRate, Protocol, ReportKind, ReportSelector, Request},
    setup::{Direction, Recipient, RequestKind, RequestType, SetupPacket},
};
