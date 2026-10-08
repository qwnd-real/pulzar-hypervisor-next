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

#[cfg(test)]
mod host;

#[cfg(test)]
mod ipp;

#[cfg(test)]
mod tests;
