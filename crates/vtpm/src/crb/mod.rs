//! The command response buffer interface the guest drives the TPM through,
//! presented where firmware described the machine's own.
//!
//! - [`geometry`] is where it is: the pages it occupies and the buffers it
//!   offers.
//! - [`registers`] is what its registers say, and how the guest's writes to
//!   them are answered.

pub mod geometry;
pub mod registers;
