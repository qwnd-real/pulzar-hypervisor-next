//! The TPM 2.0 itself, as the freestanding image of a guest of its own.
//!
//! The Trusted Computing Group's reference implementation and the Intel
//! cryptography it computes with are C, built here out of their pinned
//! submodules. They never run in the hypervisor's address space: they are
//! linked into one image with its own entry point, which the hypervisor loads
//! into memory of its own and runs as a guest. This crate is that image and
//! the description of how to load it.

#![no_std]

#[cfg(test)]
extern crate std;

/// Where everything of the enclave is, at addresses that are the same
/// physical and virtual, and what the mailbox the hypervisor and the TPM talk
/// through holds.
///
/// Every region but the image's is at a fixed place below the image, apart
/// from the others, so that nothing is mapped between them.
pub mod layout {
    use super::Region;

    include!(concat!(env!("OUT_DIR"), "/layout.rs"));
}

/// A range of the enclave's addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// The first address.
    pub base: u64,
    /// How many bytes the region is.
    pub size: u64,
}

#[cfg(test)]
mod host;

#[cfg(test)]
mod ipp;

#[cfg(test)]
mod tests;
