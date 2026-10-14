//! Driver models: deterministic scripts over
//! [`DriverApi`](super::driver::DriverApi) that drive a controller the way a
//! family of real drivers is documented to. None is claimed to equal a real
//! driver.
//!
//! Only the Linux-style model exists so far. Still to come: a Windows-style
//! one (Event Data TRBs on control and interrupt TDs, aggressive IMOD, batched
//! ERDP writes, several interrupters, Reset Device flows, ERST growth), a
//! firmware-style polling one (no interrupts, a single segment), a
//! minimal-spec one (the xHCI 4.2 and 4.3 sequences verbatim) and a pin
//! interrupt (`INTx`) one.

pub(super) mod linux;
mod ring;
