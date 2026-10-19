//! Physical DIMM identification and byte-preserving serial substitution.
//!
//! Controller discovery describes where registers live; it does not establish
//! ownership of the bus. SPD overlays consume native read data and modify only
//! serial bytes and the DDR3 checksum lanes affected by those bytes.

#![no_std]
#![feature(allocator_api)]

extern crate alloc;

pub mod amd;
pub mod hardware;
pub mod identity;
pub mod probe;
pub mod proxy;
pub mod service;
pub mod spd;
pub mod transport;
