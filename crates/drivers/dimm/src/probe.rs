//! Bounded SPD inventory reads through the owned main `SMBus` engine.
//!
//! Only the main engine's conventional SPD route is probed. No auxiliary
//! address scan is attempted: some FCH auxiliary buses acknowledge every
//! address. Confirmed DDR4 pages and DDR5 MR11 are restored before returning;
//! pointer-only commands establish a known current-read position without
//! programming any EEPROM byte.

use alloc::{vec, vec::Vec};

use pci::Address;
use thiserror::Error;

use crate::{
    amd::Engine,
    hardware::{HardwareError, Physical},
    proxy::{Completion, Protocol, Transaction},
    spd::{Generation, Spd, SpdError},
};

/// The physical controller, bus segment, and seven-bit address of one module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    /// The controller PCI address, never an enumeration-order surrogate.
    pub controller: Address,
    /// The physical main or auxiliary host engine.
    pub engine: Engine,
    /// The main engine's hardware mux selector.
    pub route: u8,
    /// The seven-bit target address, without the wire direction bit.
    pub address: u8,
}

/// A boot-only image and the proven transport state left after its read.
#[derive(Debug)]
pub struct Snapshot {
    /// The endpoint from which the NVM was read.
    pub endpoint: Endpoint,
    /// The full physical SPD NVM image, never hub or sensor registers.
    pub bytes: Vec<u8>,
    /// The native DDR4 bus-wide page restored after probing.
    pub ddr4_page: Option<u8>,
    /// The native DDR5 MR11 restored after probing.
    pub ddr5_mr11: Option<u8>,
    /// The native DDR5 MR18, read without changing its interface settings.
    pub ddr5_mr18: Option<u8>,
    /// The absolute NVM pointer established by the final pointer-only command.
    pub pointer: usize,
}

impl Snapshot {
    /// Parses the owned snapshot's generation and manufacturing metadata.
    ///
    /// # Errors
    ///
    /// Reports an unsupported SPD layout or a truncated snapshot.
    pub fn spd(&self) -> Result<Spd<'_>, SpdError> {
        Spd::parse(&self.bytes)
    }
}

impl Physical {
    /// Reads DDR3, DDR4 and one-address-byte DDR5 SPD on main route zero.
    ///
    /// The route matches operating-system SPD discovery. Other mux routes
    /// remain available to the runtime proxy without being classified as SPD.
    /// Original page/mode registers are restored even after a read failure.
    ///
    /// # Errors
    ///
    /// Reports arbitration/transport failure, unsupported DDR5 address mode,
    /// invalid SPD encoding, or a page or mode that could not be restored.
    pub fn probe(&mut self) -> Result<Vec<Snapshot>, ProbeError> {
        let controller = self.descriptor().function.address();
        inventory(self, controller)
    }
}

/// Why physical SPD preparation could not establish a consistent inventory.
#[derive(Debug, Error)]
pub enum ProbeError {
    /// The native controller could not carry out or clean up the transaction.
    #[error(transparent)]
    Hardware(#[from] HardwareError),
    /// A confirmed SPD image uses an unsupported or malformed layout.
    #[error(transparent)]
    Spd(#[from] SpdError),
    /// A target returned native error status instead of valid data.
    #[error("SPD target {address:#x} returned SMBus status {status:#x}")]
    Transaction {
        /// The seven-bit target address.
        address: u8,
        /// The native terminal host status.
        status: u8,
    },
    /// A DDR5 hub is using a packet unavailable on the PIIX4-compatible engine.
    #[error("SPD target {address:#x} uses unsupported DDR5 address mode {mode:#x}")]
    AddressMode {
        /// The seven-bit target address.
        address: u8,
        /// The native MR11 value.
        mode: u8,
    },
    /// The DDR4 page-selection command did not establish its requested page.
    #[error("the EE1004 bus did not select page {0}")]
    Page(u8),
    /// A DDR5 page register did not retain the value it was given.
    #[error("the DDR5 hub at {0:#x} did not retain its page register")]
    HubPage(u8),
}

trait Bus {
    fn execute(&mut self, transaction: &Transaction) -> Result<Completion, ProbeError>;
}

impl Bus for Physical {
    fn execute(&mut self, transaction: &Transaction) -> Result<Completion, ProbeError> {
        Ok(self.execute(Engine::Main, SPD_ROUTE, transaction)?)
    }
}

fn inventory(bus: &mut impl Bus, controller: Address) -> Result<Vec<Snapshot>, ProbeError> {
    let mut found = Vec::new();
    let mut ddr4 = Vec::new();
    let mut unknown = Vec::new();
    for address in FIRST_SPD..=LAST_SPD {
        let Some(header) = header(bus, address)? else {
            continue;
        };
        if header[..2] == HUB_TYPE {
            found.push(read_ddr5(bus, endpoint(controller, address))?);
        } else if header[2] == Generation::Ddr3.memory_type() {
            found.push(read_ddr3(bus, endpoint(controller, address))?);
        } else if header[2] == Generation::Ddr4.memory_type() {
            ddr4.push(address);
        } else {
            unknown.push(address);
        }
    }
    if ddr4.is_empty() && unknown.is_empty() {
        return Ok(found);
    }
    let original_page = current_page(bus)?;
    let selected = select_page(bus, 0);
    if selected.is_err() && ddr4.is_empty() {
        // An unrecognized responder is not evidence of an EEPROM. A failed
        // selector which still reports the original page changed no EE1004
        // state, so leave that responder to its ordinary driver.
        if current_page(bus)? == original_page {
            return Ok(found);
        }
    }
    let result: Result<_, ProbeError> = (|| {
        selected?;
        for address in unknown {
            if header(bus, address)?.is_some_and(|bytes| bytes[2] == Generation::Ddr4.memory_type())
            {
                ddr4.push(address);
            }
        }
        for address in ddr4 {
            found.push(read_ddr4(
                bus,
                endpoint(controller, address),
                original_page,
            )?);
        }
        Ok(found)
    })();
    select_page(bus, original_page)?;
    let mut snapshots = result?;
    for snapshot in &mut snapshots {
        if snapshot.ddr4_page.is_some() {
            send_byte(bus, snapshot.endpoint.address, 0)?;
            snapshot.pointer = usize::from(original_page) * DDR4_PAGE_BYTES;
        }
    }
    Ok(snapshots)
}

fn read_ddr3(bus: &mut impl Bus, endpoint: Endpoint) -> Result<Snapshot, ProbeError> {
    let mut bytes = vec![0; Generation::Ddr3.bytes()];
    let result = read_range(bus, endpoint.address, 0, &mut bytes);
    send_byte(bus, endpoint.address, 0)?;
    result?;
    Spd::parse(&bytes)?;
    Ok(Snapshot {
        endpoint,
        bytes,
        ddr4_page: None,
        ddr5_mr11: None,
        ddr5_mr18: None,
        pointer: 0,
    })
}

fn read_ddr4(
    bus: &mut impl Bus,
    endpoint: Endpoint,
    original_page: u8,
) -> Result<Snapshot, ProbeError> {
    let mut bytes = vec![0; Generation::Ddr4.bytes()];
    for (page, part) in [0_u8, 1].into_iter().zip(bytes.chunks_mut(DDR4_PAGE_BYTES)) {
        select_page(bus, page)?;
        read_range(bus, endpoint.address, 0, part)?;
    }
    Spd::parse(&bytes)?;
    Ok(Snapshot {
        endpoint,
        bytes,
        ddr4_page: Some(original_page),
        ddr5_mr11: None,
        ddr5_mr18: None,
        pointer: usize::from(original_page) * DDR4_PAGE_BYTES,
    })
}

fn read_ddr5(bus: &mut impl Bus, endpoint: Endpoint) -> Result<Snapshot, ProbeError> {
    let mode = read_byte(bus, endpoint.address, HUB_MODE)?;
    if mode & HUB_TWO_ADDRESS_BYTES != 0 {
        return Err(ProbeError::AddressMode {
            address: endpoint.address,
            mode,
        });
    }
    let mut bytes = vec![0; Generation::Ddr5.bytes()];
    let result: Result<_, ProbeError> = (|| {
        hub_page(bus, endpoint.address, mode & !HUB_PAGE_MASK)?;
        let interface = read_byte(bus, endpoint.address, HUB_INTERFACE)?;
        for (page, part) in (0_u8..HUB_PAGES).zip(bytes.chunks_mut(DDR5_PAGE_BYTES)) {
            hub_page(bus, endpoint.address, (mode & !HUB_PAGE_MASK) | page)?;
            read_range(bus, endpoint.address, HUB_NVM, part)?;
        }
        Ok(interface)
    })();
    hub_page(bus, endpoint.address, mode)?;
    send_byte(bus, endpoint.address, HUB_NVM)?;
    let interface = result?;
    Spd::parse(&bytes)?;
    Ok(Snapshot {
        endpoint,
        bytes,
        ddr4_page: None,
        ddr5_mr11: Some(mode),
        ddr5_mr18: Some(interface),
        pointer: usize::from(mode & HUB_PAGE_MASK) * DDR5_PAGE_BYTES,
    })
}

fn endpoint(controller: Address, address: u8) -> Endpoint {
    Endpoint {
        controller,
        engine: Engine::Main,
        route: SPD_ROUTE,
        address,
    }
}

fn header(bus: &mut impl Bus, address: u8) -> Result<Option<[u8; 3]>, ProbeError> {
    let result = bus.execute(&request(address, Protocol::ByteData, true, 0))?;
    if result.status & ERROR_STATUS == DEVICE_NACK {
        return Ok(None);
    }
    check(address, &result)?;
    Ok(Some([
        result.data[0],
        read_byte(bus, address, 1)?,
        read_byte(bus, address, 2)?,
    ]))
}

fn read_range(
    bus: &mut impl Bus,
    address: u8,
    start: u8,
    bytes: &mut [u8],
) -> Result<(), ProbeError> {
    for (offset, output) in bytes.iter_mut().enumerate() {
        let command =
            u8::try_from(usize::from(start) + offset).map_err(|_| HardwareError::InvalidPacket)?;
        *output = read_byte(bus, address, command)?;
    }
    Ok(())
}

fn read_byte(bus: &mut impl Bus, address: u8, command: u8) -> Result<u8, ProbeError> {
    let result = bus.execute(&request(address, Protocol::ByteData, true, command))?;
    check(address, &result)?;
    Ok(result.data[0])
}

fn send_byte(bus: &mut impl Bus, address: u8, command: u8) -> Result<(), ProbeError> {
    let result = bus.execute(&request(address, Protocol::Byte, false, command))?;
    check(address, &result)
}

fn current_page(bus: &mut impl Bus) -> Result<u8, ProbeError> {
    let result = bus.execute(&request(DDR4_PAGE0, Protocol::Byte, true, 0))?;
    if result.status & ERROR_STATUS == DEVICE_NACK {
        return Ok(1);
    }
    check(DDR4_PAGE0, &result)?;
    Ok(0)
}

fn select_page(bus: &mut impl Bus, page: u8) -> Result<(), ProbeError> {
    let result = bus.execute(&request(DDR4_PAGE0 + page, Protocol::Byte, false, 0))?;
    if result.status & ERROR_STATUS != 0 && result.status & ERROR_STATUS != DEVICE_NACK {
        check(DDR4_PAGE0 + page, &result)?;
    }
    // Some EE1004 devices change pages but NACK a later byte of Send Byte.
    // The page-query ACK is the authority, not aggregate transaction success.
    if current_page(bus)? != page {
        return Err(ProbeError::Page(page));
    }
    Ok(())
}

fn hub_page(bus: &mut impl Bus, address: u8, value: u8) -> Result<(), ProbeError> {
    let mut transaction = request(address, Protocol::ByteData, false, HUB_MODE);
    transaction.data[0] = value;
    let result = bus.execute(&transaction)?;
    check(address, &result)?;
    if read_byte(bus, address, HUB_MODE)? != value {
        return Err(ProbeError::HubPage(address));
    }
    Ok(())
}

fn check(address: u8, result: &Completion) -> Result<(), ProbeError> {
    if result.status & ERROR_STATUS != 0 || result.status & COMPLETE == 0 {
        return Err(ProbeError::Transaction {
            address,
            status: result.status,
        });
    }
    Ok(())
}

fn request(address: u8, protocol: Protocol, read: bool, command: u8) -> Transaction {
    Transaction {
        address,
        read,
        protocol,
        command,
        data: [0; 32],
        length: 0,
        control: 0,
    }
}

const SPD_ROUTE: u8 = 0;
const FIRST_SPD: u8 = 0x50;
const LAST_SPD: u8 = 0x57;
const DDR4_PAGE0: u8 = 0x36;
const DDR4_PAGE_BYTES: usize = 256;
const DDR5_PAGE_BYTES: usize = 128;
const HUB_TYPE: [u8; 2] = [0x51, 0x18];
const HUB_MODE: u8 = 11;
const HUB_INTERFACE: u8 = 18;
const HUB_TWO_ADDRESS_BYTES: u8 = 1 << 3;
const HUB_PAGE_MASK: u8 = 7;
const HUB_PAGES: u8 = 8;
const HUB_NVM: u8 = 0x80;
const COMPLETE: u8 = 1 << 1;
const DEVICE_NACK: u8 = 1 << 2;
const ERROR_STATUS: u8 = 0x1c;

#[cfg(test)]
mod tests;
