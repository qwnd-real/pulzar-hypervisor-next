//! The command response buffer interface the guest drives the TPM through,
//! presented where firmware described the machine's own.
//!
//! - [`geometry`] is where it is: the pages it occupies and the buffers it
//!   offers.

pub mod geometry;
