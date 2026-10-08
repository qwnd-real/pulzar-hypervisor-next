//! The driver for the machine's own TPM, used to read what the firmware
//! measured into it.
//!
//! Firmware extends the boot's measurements into the platform configuration
//! registers of the TPM the machine has, and an operating system trusts those
//! values to agree with the event log it is handed. When the hypervisor's TPM
//! replaces the machine's, it has to start from the same values, so this
//! driver speaks the command response buffer protocol to the physical TPM
//! once, before the replacement takes over, to read them.

#![no_std]
