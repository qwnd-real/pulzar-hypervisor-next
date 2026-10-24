//! Owned PIIX4-compatible host registers and immutable transaction snapshots.
//!
//! A START captures all setup registers after the complete I/O operand has
//! been written. Completion changes result latches only after a successful
//! native transaction; subsequent setup writes cannot reinterpret old data.

use bitfield_struct::bitfield;
use thiserror::Error;

/// Maximum payload accepted by the host controller's block FIFO.
pub const BLOCK_BYTES: usize = 32;
/// A transaction is still in progress.
pub const STATUS_BUSY: u8 = 0x01;
/// A transaction completed successfully.
pub const STATUS_COMPLETE: u8 = 0x02;
/// A target failed to acknowledge the native transaction.
pub const STATUS_DEVICE_ERROR: u8 = 0x04;
/// The physical bus reported an arbitration or protocol error.
pub const STATUS_BUS_ERROR: u8 = 0x08;
/// The controller could not execute or finish the requested transaction.
pub const STATUS_FAILED: u8 = 0x10;

/// A PIIX4 transaction selector, including selectors an engine may reject.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// Address and direction only, without a command or data byte.
    Quick,
    /// Send one command byte or receive the current-address byte.
    Byte,
    /// A command followed by one payload byte.
    ByteData,
    /// A command followed by two payload bytes in wire order.
    WordData,
    /// A two-byte write followed by a two-byte read without STOP.
    ProcessCall,
    /// Count-prefixed `SMBus` block traffic.
    Block,
    /// A sequential I2C transfer without a count byte on the wire.
    I2cBlock,
    /// A count-prefixed block write followed by a block read.
    BlockProcessCall,
}

impl Protocol {
    /// Decodes only the protocol selector in a host-control byte.
    #[must_use]
    pub const fn from_control(control: u8) -> Self {
        match control & PROTOCOL_MASK {
            0x00 => Self::Quick,
            0x04 => Self::Byte,
            0x08 => Self::ByteData,
            0x0c => Self::WordData,
            0x10 => Self::ProcessCall,
            0x14 => Self::Block,
            0x18 => Self::I2cBlock,
            _ => Self::BlockProcessCall,
        }
    }

    /// The selector in its host-control bit position.
    #[must_use]
    pub const fn selector(self) -> u8 {
        match self {
            Self::Quick => 0x00,
            Self::Byte => 0x04,
            Self::ByteData => 0x08,
            Self::WordData => 0x0c,
            Self::ProcessCall => 0x10,
            Self::Block => 0x14,
            Self::I2cBlock => 0x18,
            Self::BlockProcessCall => 0x1c,
        }
    }

    /// Whether result or outgoing payload bytes use the block FIFO.
    #[must_use]
    pub const fn is_block(self) -> bool {
        matches!(self, Self::Block | Self::I2cBlock | Self::BlockProcessCall)
    }
}

/// The complete guest request captured when START is accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transaction {
    /// Seven-bit physical target address, excluding the direction bit.
    pub address: u8,
    /// Whether the initial address phase requests a read.
    pub read: bool,
    /// Wire framing requested by the guest's protocol selector.
    pub protocol: Protocol,
    /// The captured command byte; receive-byte and Quick do not transmit it.
    pub command: u8,
    /// Outgoing payload bytes, in wire order, without an `SMBus` block count.
    pub data: [u8; BLOCK_BYTES],
    /// Outgoing payload size, or requested I2C block read size.
    pub length: u8,
    /// The captured control register, without the self-clearing START bit.
    pub control: u8,
}

impl Transaction {
    /// Whether successful completion supplies result payload bytes.
    #[must_use]
    pub const fn receives_data(self) -> bool {
        (self.read && !matches!(self.protocol, Protocol::Quick))
            || matches!(
                self.protocol,
                Protocol::ProcessCall | Protocol::BlockProcessCall
            )
    }
}

/// Native transaction outcome, with payload bytes before guest-side latching.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Completion {
    /// Native terminal host-status bits; BUSY must be clear.
    pub status: u8,
    /// Received payload bytes in wire order, excluding an `SMBus` block count.
    pub data: [u8; BLOCK_BYTES],
    /// Native result count; for `SMBus` block reads this is the wire count
    /// byte.
    pub length: u8,
}

impl Completion {
    /// A failure before completion, without inventing device response data.
    #[must_use]
    pub const fn failed() -> Self {
        Self {
            status: STATUS_FAILED,
            data: [0; BLOCK_BYTES],
            length: 0,
        }
    }

    /// Whether the native controller reported a successful completion.
    #[must_use]
    pub const fn succeeded(self) -> bool {
        self.status & (STATUS_BUSY | STATUS_ERRORS | STATUS_COMPLETE) == STATUS_COMPLETE
    }
}

/// Virtual host registers for one owned physical engine.
#[derive(Clone, Debug, Default)]
pub struct Controller {
    registers: [u8; REGISTER_BYTES],
    fifo: [u8; BLOCK_BYTES],
    cursor: usize,
    pending: Option<Transaction>,
    interrupt_blocked: bool,
}

impl Controller {
    /// Reads one architectural operand, including all FIFO/counter effects.
    ///
    /// # Errors
    ///
    /// Returns [`AccessError`] unless the width is 1, 2 or 4 and the entire
    /// operand lies inside the eight host registers.
    pub fn read(&mut self, offset: u8, width: u8) -> Result<u32, AccessError> {
        let range = access_range(offset, width)?;
        let mut bytes = [0; 4];
        for (lane, register) in range.enumerate() {
            bytes[lane] = match register {
                CONTROL => {
                    self.cursor = 0;
                    self.registers[CONTROL]
                }
                BLOCK_DATA => {
                    let byte = self.fifo[self.cursor];
                    self.advance_cursor();
                    byte
                }
                _ => self.registers[register],
            };
        }
        Ok(u32::from_le_bytes(bytes))
    }

    /// Writes one architectural operand and returns an accepted START.
    ///
    /// The caller executes each returned transaction exactly once against the
    /// native bus and supplies its result to [`Self::complete`]. A START while
    /// BUSY is ignored. Reading control rewinds the shared block FIFO cursor.
    ///
    /// # Errors
    ///
    /// Returns [`AccessError`] before changing any register for an invalid
    /// width or an operand extending beyond the host registers.
    pub fn write(
        &mut self,
        offset: u8,
        width: u8,
        value: u32,
    ) -> Result<Option<Transaction>, AccessError> {
        let range = access_range(offset, width)?;
        let bytes = value.to_le_bytes();
        let mut control = None;
        for (lane, register) in range.enumerate() {
            match register {
                STATUS => self.registers[STATUS] &= !(bytes[lane] & STATUS_TERMINAL),
                CONTROL => control = Some(HostControl::from_bits(bytes[lane])),
                BLOCK_DATA => {
                    self.fifo[self.cursor] = bytes[lane];
                    self.advance_cursor();
                }
                _ => self.registers[register] = bytes[lane],
            }
        }
        let Some(control) = control else {
            return Ok(None);
        };
        if control.reset() {
            *self = Self::default();
            return Ok(None);
        }
        self.registers[CONTROL] = control.with_start(false).into_bits();
        if control.kill() {
            if self.pending.take().is_some() {
                self.registers[STATUS] = STATUS_FAILED;
            }
            return Ok(None);
        }
        if !control.start() || self.pending.is_some() {
            return Ok(None);
        }
        let transaction = self.snapshot();
        self.pending = Some(transaction);
        self.registers[STATUS] = STATUS_BUSY;
        Ok(Some(transaction))
    }

    /// Latches a completed native request, preserving old data on failure.
    ///
    /// A cancelled request has no pending transaction and its late completion
    /// is ignored. Result bytes are already filtered by the endpoint transport.
    pub fn complete(&mut self, result: Completion) {
        let Some(transaction) = self.pending.take() else {
            return;
        };
        self.interrupt_blocked = false;
        self.registers[STATUS] = result.status & STATUS_TERMINAL;
        if !result.succeeded() || !transaction.receives_data() {
            return;
        }
        if transaction.protocol.is_block() {
            self.registers[DATA_LOW] = result.length;
            self.fifo = result.data;
        } else {
            self.registers[DATA_LOW] = result.data[0];
            if matches!(
                transaction.protocol,
                Protocol::WordData | Protocol::ProcessCall
            ) {
                self.registers[DATA_HIGH] = result.data[1];
            }
        }
    }

    /// Whether the completed virtual request requests a host interrupt.
    #[must_use]
    pub fn interrupt_pending(&self) -> bool {
        !self.interrupt_blocked
            && HostControl::from_bits(self.registers[CONTROL]).interrupt_enable()
            && self.registers[STATUS] & STATUS_TERMINAL != 0
    }

    /// Whether a pending request's outcome would require a completion signal.
    ///
    /// Used before latching data, so an unavailable native signal can fail-stop
    /// the request without overwriting the previous successful payload.
    #[must_use]
    pub fn completion_interrupt(&self, result: Completion) -> bool {
        self.pending.is_some()
            && HostControl::from_bits(self.registers[CONTROL]).interrupt_enable()
            && result.status & STATUS_TERMINAL != 0
    }

    /// Stops completion delivery and exposes FAILED without changing payload.
    ///
    /// Guest interrupt-enable writes cannot undo this gate. Only a newly
    /// admitted completed request or an architectural reset clears it; reset
    /// does not discharge the physical owner's retained restoration.
    pub fn fail_stop(&mut self) {
        self.pending = None;
        self.interrupt_blocked = true;
        self.registers[STATUS] = STATUS_FAILED;
        self.registers[CONTROL] = HostControl::from_bits(self.registers[CONTROL])
            .with_interrupt_enable(false)
            .into_bits();
    }

    fn snapshot(&self) -> Transaction {
        let protocol = Protocol::from_control(self.registers[CONTROL]);
        let mut data = [0; BLOCK_BYTES];
        let length = if protocol.is_block() {
            data = self.fifo;
            self.registers[DATA_LOW]
        } else {
            data[..2].copy_from_slice(&self.registers[DATA_LOW..=DATA_HIGH]);
            match protocol {
                Protocol::Quick => 0,
                Protocol::WordData | Protocol::ProcessCall => 2,
                _ => 1,
            }
        };
        Transaction {
            address: self.registers[ADDRESS] >> 1,
            read: self.registers[ADDRESS] & 1 != 0,
            protocol,
            command: self.registers[COMMAND],
            data,
            length,
            control: self.registers[CONTROL],
        }
    }

    fn advance_cursor(&mut self) {
        self.cursor = (self.cursor + 1) % BLOCK_BYTES;
    }
}

/// A port operand that cannot address the virtual host-register bank.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error("invalid SMBus host register operand")]
pub struct AccessError;

fn access_range(offset: u8, width: u8) -> Result<core::ops::Range<usize>, AccessError> {
    let start = usize::from(offset);
    let end = start + usize::from(width);
    if matches!(width, 1 | 2 | 4) && end <= REGISTER_BYTES {
        Ok(start..end)
    } else {
        Err(AccessError)
    }
}

#[bitfield(u8)]
struct HostControl {
    interrupt_enable: bool,
    kill: bool,
    #[bits(3)]
    _protocol: u8,
    _reserved: bool,
    start: bool,
    reset: bool,
}

const REGISTER_BYTES: usize = 8;
const STATUS: usize = 0;
const CONTROL: usize = 2;
const COMMAND: usize = 3;
const ADDRESS: usize = 4;
const DATA_LOW: usize = 5;
const DATA_HIGH: usize = 6;
const BLOCK_DATA: usize = 7;
const PROTOCOL_MASK: u8 = 0x1c;
const STATUS_ERRORS: u8 = STATUS_DEVICE_ERROR | STATUS_BUS_ERROR | STATUS_FAILED;
const STATUS_TERMINAL: u8 = STATUS_COMPLETE | STATUS_ERRORS;

#[cfg(test)]
mod tests;
