//! The TPM 2.0 the guest is given: running the TPM's own guest, and the
//! interface the guest drives it through.
//!
//! The TPM is code that runs as a guest of its own, built by `tpm-guest`.
//! This crate is the hypervisor's side of it: loading that guest, deciding
//! when each processor runs it, presenting the command response buffer
//! interface the machine's firmware described, and handing the PCR values the
//! firmware measured into it.

#![no_std]
