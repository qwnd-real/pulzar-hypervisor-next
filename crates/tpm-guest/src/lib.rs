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

/// The image: where the enclave starts, and the sections the hypervisor loads
/// into the enclave's memory before it does.
///
/// The image is linked to run at [`layout::IMAGE_BASE`], and holds no
/// relocations and no imports: each section is copied to its address, the
/// rest of its size zeroed, and the image is ready to run.
pub mod image {
    use super::{Access, Section};

    include!(concat!(env!("OUT_DIR"), "/image.rs"));
}

/// A section of the image.
#[derive(Clone, Copy, Debug)]
pub struct Section {
    /// Where it goes, which is a page boundary.
    pub address: u64,
    /// How many bytes it is in memory.
    pub size: u64,
    /// What the enclave may do with it.
    pub access: Access,
    /// What it starts with: its first bytes, no more of them than its size,
    /// and zeros after them.
    pub bytes: &'static [u8],
}

/// What the enclave may do with a section, besides reading it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Run it: it is code.
    Execute,
    /// Nothing more: it is constants.
    Read,
    /// Write it: it is data.
    Write,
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
