<<<OLD
#[cfg(test)]
mod dispatch;
mod extension;
===
mod control;
#[cfg(test)]
mod dispatch;
mod extension;
>>>
<<<OLD
pub use crate::{
    extension::{AddressSize, Extension, Operation, extension},
===
pub use crate::{
    control::control_register_operand,
    extension::{AddressSize, Extension, Operation, extension},
>>>
