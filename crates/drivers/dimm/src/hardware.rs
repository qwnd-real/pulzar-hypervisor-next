//! Owned AMD host transactions and revision-dependent configuration access.
//!
//! Software callers serialize through the controller value. SB800 and later
//! additionally acquire the chipset semaphore; long `KernCZ` transfers
//! coordinate with the IMC mailbox. Every wait is bounded and every acquired
//! route and semaphore is restored even when the target reports an error.

use alloc::vec::Vec;
use core::ptr;

use bitflags::bitflags;
use paging::{AddressSpace, CacheType, Mapping, PagingError, Protection};
use pci::{Function, Offset, Pci, PciError};
use spin::Mutex;
use thiserror::Error;
use x86_64::{
    PhysAddr,
    instructions::{interrupts, port::Port},
};

use crate::{
    amd::{BaseSource, Engine, Family, PM_INDEX_PORT, PM_MMIO_BASE, PmAccess, PortBase, Profile},
    proxy::{Completion, Protocol, Transaction},
};

/// Offset of the PCI configuration alias within the ACPI MMIO page.
pub const PCI_ALIAS_OFFSET: u16 = 0;
/// Offset of the PM configuration alias within the ACPI MMIO page.
pub const PM_ALIAS_OFFSET: u16 = 0x300;
/// Offset of the auxiliary host engine within the ACPI MMIO page.
pub const AUXILIARY_ALIAS_OFFSET: u16 = 0x900;
/// Offset of the main host engine within the ACPI MMIO page.
pub const MAIN_ALIAS_OFFSET: u16 = 0xa00;
/// The entire page containing the controller's configuration and engine
/// aliases.
pub const ACPI_ALIAS_BYTES: u16 = 0x1000;

/// A discovered enabled controller and all native addresses used to reach it.
#[derive(Clone, Copy, Debug)]
pub struct Controller {
    /// The PCI function whose identity selected this profile.
    pub function: Function,
    /// The family and revision-specific register layout.
    pub profile: Profile,
    /// The main engine's enabled native I/O range.
    pub main: PortBase,
    /// The enabled auxiliary range, if firmware supplied one.
    pub auxiliary: Option<PortBase>,
    /// The native PM byte selecting the main engine's bus segment.
    pub mux_register: Option<u8>,
    /// Whether the IMC is active and needs long-transaction coordination.
    pub notify_imc: bool,
    /// The ACPI MMIO alias page, including its native relocation on older FCHs.
    pub acpi_base: Option<PhysAddr>,
}

/// A controller whose native registers are reachable for the entire ownership.
#[derive(Debug)]
pub struct Physical {
    descriptor: Controller,
    mapping: Option<Mapping>,
    pending: Option<Ownership>,
}

impl Physical {
    /// Discovers enabled AMD controllers from the existing PCI survey.
    ///
    /// The caller must retain each returned owner until all guest access paths
    /// have stopped using it. Discovery neither enables nor relocates a device.
    ///
    /// # Errors
    ///
    /// Reports inaccessible configuration or an unavailable alias mapping.
    /// Previously created mappings are released on a discovery failure.
    pub fn discover(space: &mut AddressSpace, pci: &Pci) -> Result<Vec<Self>, HardwareError> {
        let mut controllers = Vec::new();
        for function in pci.topology().functions() {
            let Some(profile) =
                Profile::select(function.vendor(), function.device(), function.revision())
            else {
                continue;
            };
            match Self::open(space, pci, function, profile) {
                Ok(Some(controller)) => controllers.push(controller),
                Ok(None) => {}
                Err(error) => {
                    for controller in controllers {
                        controller.release(space)?;
                    }
                    return Err(error);
                }
            }
        }
        Ok(controllers)
    }

    /// The native layout, unchanged by guest-side virtual relocation.
    #[must_use]
    pub const fn descriptor(&self) -> &Controller {
        &self.descriptor
    }

    /// Runs one owned packet and returns its actual completion and read bytes.
    ///
    /// Transactions run with interrupts masked. Terminal hardware status stays
    /// latched so [`Self::interrupt`] can assert the physical completion line
    /// after the entire guest transaction and its transport bookkeeping finish.
    /// No bus packet is retried after a target error or an uncertain timeout.
    ///
    /// # Errors
    ///
    /// Reports unsupported packets, disabled engines, invalid routes, missing
    /// timekeeping, timeout, or failure to acquire/release physical ownership.
    /// Target NACK/collision/failure status is returned in `Completion`.
    pub fn execute(
        &mut self,
        engine: Engine,
        route: u8,
        transaction: &Transaction,
    ) -> Result<Completion, HardwareError> {
        validate(transaction)?;
        self.with_bus(engine, route, |session| session.execute(transaction))?
    }

    /// Keeps native ownership and mux selection across one complete guest
    /// operation.
    ///
    /// Transport page queries, pointer commands and the guest packet execute in
    /// this same session. Firmware cannot acquire the hardware semaphore
    /// between a query and the packet whose byte provenance depends on that
    /// query.
    ///
    /// # Errors
    ///
    /// Reports invalid engine/route, missing timekeeping, or failed ownership
    /// acquisition/restoration. A packet that stays busy after KILL retains
    /// ownership until a later call observes that it has stopped.
    pub fn with_bus<R>(
        &mut self,
        engine: Engine,
        route: u8,
        work: impl FnOnce(&mut Session) -> R,
    ) -> Result<R, HardwareError> {
        if route >= self.descriptor.profile.buses() || (engine == Engine::Auxiliary && route != 0) {
            return Err(HardwareError::Route(route));
        }
        let base = self.base(engine)?;
        clock::now().ok_or(HardwareError::NoClock)?;
        interrupts::without_interrupts(|| {
            let _lock = CONFIGURATION.lock();
            self.with_bus_locked(base, engine, route, work)
        })
    }

    /// Acknowledges only terminal host-status bits requested by the guest.
    ///
    /// # Errors
    ///
    /// Reports an auxiliary engine firmware left disabled.
    pub fn clear_status(&mut self, engine: Engine, bits: u8) -> Result<(), HardwareError> {
        let base = self.base(engine)?;
        write_port(base.get() + STATUS, bits & Status::TERMINAL.bits());
        Ok(())
    }

    /// Arms or masks the native completion line without starting a bus packet.
    ///
    /// The terminal flag remains latched when the line is masked. This lets a
    /// virtual status acknowledgement lower the interrupt without destroying
    /// the native completion used to signal a later software-side error.
    /// Reading native control rewinds its FIFO, whose payload has already been
    /// copied into the virtual controller before this method is called.
    ///
    /// # Errors
    ///
    /// Reports a disabled engine, or an attempt to arm an engine without a
    /// settled native terminal status capable of asserting its interrupt line.
    pub fn interrupt(&mut self, engine: Engine, enabled: bool) -> Result<(), HardwareError> {
        let base = self.base(engine)?;
        interrupts::without_interrupts(|| {
            let _lock = CONFIGURATION.lock();
            let status = Status::from_bits_retain(read_port(base.get() + STATUS));
            if enabled && (status.contains(Status::BUSY) || !status.intersects(Status::TERMINAL)) {
                return Err(HardwareError::NoCompletionSignal);
            }
            let control =
                read_port(base.get() + CONTROL) & !(START | KILL | RESET | INTERRUPT_ENABLE);
            write_port(base.get() + CONTROL, control | u8::from(enabled));
            Ok(())
        })
    }

    /// Reads one PM register while preserving the shared indexed-port selector.
    ///
    /// # Errors
    ///
    /// Reports a family without PM configuration or an unavailable MMIO alias.
    pub fn read_pm(&mut self, offset: u8) -> Result<u8, HardwareError> {
        interrupts::without_interrupts(|| {
            let _lock = CONFIGURATION.lock();
            self.pm_read(offset)
        })
    }

    /// Writes one native PM byte while preserving the shared port selector.
    ///
    /// # Errors
    ///
    /// As [`Self::read_pm`].
    ///
    /// # Safety
    ///
    /// The value must preserve this owner's live engine ranges and mappings.
    /// Guest relocation belongs in virtual configuration, not in this method.
    pub unsafe fn write_pm(&mut self, offset: u8, value: u8) -> Result<(), HardwareError> {
        interrupts::without_interrupts(|| {
            let _lock = CONFIGURATION.lock();
            self.pm_write(offset, value)
        })
    }

    /// Reads a byte from the mapped ACPI alias page.
    ///
    /// # Errors
    ///
    /// Reports an absent mapping or an offset outside the page.
    pub fn read_alias(&self, offset: u16) -> Result<u8, HardwareError> {
        let mapping = self.mapping.as_ref().ok_or(HardwareError::NoAlias)?;
        if offset >= ACPI_ALIAS_BYTES {
            return Err(HardwareError::AliasOffset(offset));
        }
        // SAFETY: this owner retains the uncached alias mapping, and the
        // checked byte falls within the mapped page. Registers require volatile
        // reads because hardware can change them independently of Rust.
        Ok(unsafe { ptr::read_volatile((mapping.addr() + u64::from(offset)).as_ptr()) })
    }

    /// Writes a byte in the mapped ACPI alias page.
    ///
    /// # Errors
    ///
    /// As [`Self::read_alias`].
    ///
    /// # Safety
    ///
    /// The caller must own the addressed register and preserve native engine
    /// ranges, native decode, mapping lifetime, and transaction serialization.
    pub unsafe fn write_alias(&mut self, offset: u16, value: u8) -> Result<(), HardwareError> {
        let mapping = self.mapping.as_ref().ok_or(HardwareError::NoAlias)?;
        if offset >= ACPI_ALIAS_BYTES {
            return Err(HardwareError::AliasOffset(offset));
        }
        // SAFETY: the caller owns the register and guarantees its value keeps
        // the mapping valid; the checked byte is in our live uncached mapping.
        unsafe { ptr::write_volatile((mapping.addr() + u64::from(offset)).as_mut_ptr(), value) };
        Ok(())
    }

    /// Releases the configuration mapping after the owner stops being used.
    ///
    /// # Errors
    ///
    /// Reports a paging failure while releasing the alias mapping.
    pub fn release(mut self, space: &mut AddressSpace) -> Result<(), HardwareError> {
        interrupts::without_interrupts(|| {
            let _lock = CONFIGURATION.lock();
            self.recover()
        })?;
        if let Some(mapping) = self.mapping {
            // SAFETY: consuming this owner removes the only retained addresses
            // into its mapping; callers can no longer issue hardware accesses.
            unsafe { space.unmap(mapping) }?;
        }
        Ok(())
    }

    fn open(
        space: &mut AddressSpace,
        pci: &Pci,
        function: &Function,
        profile: Profile,
    ) -> Result<Option<Self>, HardwareError> {
        let acpi_base = interrupts::without_interrupts(|| {
            let _lock = CONFIGURATION.lock();
            acpi_base(profile)
        });
        let mapping = if let Some(base) = acpi_base {
            // SAFETY: the profile identifies this FCH's ACPI register page;
            // the uncached mapping is retained by the sole controller owner.
            Some(unsafe {
                space.map_physical(
                    base,
                    u64::from(ACPI_ALIAS_BYTES),
                    Protection::ReadWrite,
                    CacheType::Uncached,
                )
            }?)
        } else {
            None
        };
        let result = interrupts::without_interrupts(|| {
            let _lock = CONFIGURATION.lock();
            let read_pm = |offset| pm_read(profile, mapping.as_ref(), offset);
            let Some(main) = discover_base(function, profile.base_source(Engine::Main), read_pm)?
            else {
                return Ok(None);
            };
            if profile.family() == Family::Hudson
                && read_port(main.get() + AUTO_POLL_CONTROL) & AUTO_POLL_ENABLE != 0
            {
                return Err(HardwareError::AutoPolling);
            }
            let auxiliary =
                discover_base(function, profile.base_source(Engine::Auxiliary), read_pm)?;
            let selection = if profile.mux() == crate::amd::MuxSource::Selectable {
                read_pm(PM_MUX_SELECT)?
            } else {
                0
            };
            let lpc = pci.topology().functions().iter().find(|candidate| {
                let address = candidate.address();
                address.segment() == function.address().segment()
                    && address.bus() == function.address().bus()
                    && address.device() == LPC_DEVICE
                    && address.function() == LPC_FUNCTION
            });
            let lpc_control = if profile.family() == Family::Kerncz {
                pci::read_u8(lpc.ok_or(HardwareError::MissingLpc)?, LPC_CONTROL)?
            } else {
                0
            };
            Ok(Some(Controller {
                function: *function,
                profile,
                main,
                auxiliary,
                mux_register: profile.mux().register(selection),
                notify_imc: profile.notify_imc(lpc_control),
                acpi_base,
            }))
        });
        match result {
            Ok(Some(descriptor)) => Ok(Some(Self {
                descriptor,
                mapping,
                pending: None,
            })),
            other => {
                if let Some(mapping) = mapping {
                    // SAFETY: no controller has escaped, and the discovery
                    // closure has stopped using this temporary mapping.
                    unsafe { space.unmap(mapping) }?;
                }
                other.map(|_| None)
            }
        }
    }

    fn base(&self, engine: Engine) -> Result<PortBase, HardwareError> {
        match engine {
            Engine::Main => Ok(self.descriptor.main),
            Engine::Auxiliary => self.descriptor.auxiliary.ok_or(HardwareError::Disabled),
        }
    }

    fn with_bus_locked<R>(
        &mut self,
        base: PortBase,
        engine: Engine,
        route: u8,
        work: impl FnOnce(&mut Session) -> R,
    ) -> Result<R, HardwareError> {
        self.recover()?;
        let semaphore = engine == Engine::Main && self.descriptor.profile.semaphore();
        if semaphore {
            acquire(base)?;
        }
        let mut session = Session {
            registers: Native(base),
            notify_imc: semaphore && self.descriptor.notify_imc,
            sleeping: false,
            stuck: false,
        };
        let mut previous_mux = None;
        let result: Result<R, HardwareError> = (|| {
            if engine == Engine::Main
                && let Some(register) = self.descriptor.mux_register
            {
                let before = self.pm_read(register)?;
                let after = self
                    .descriptor
                    .profile
                    .mux()
                    .replace(before, route)
                    .ok_or(HardwareError::Route(route))?;
                previous_mux = Some((register, before));
                if after != before {
                    self.pm_write(register, after)?;
                }
            }
            Ok(work(&mut session))
        })();
        self.pending = Some(Ownership {
            base,
            semaphore,
            sleeping: session.sleeping,
            previous_mux,
        });
        if session.stuck {
            return Err(HardwareError::Stuck);
        }
        self.restore()?;
        result
    }

    fn recover(&mut self) -> Result<(), HardwareError> {
        if let Some(ownership) = &self.pending {
            if read_port(ownership.base.get() + STATUS) & Status::BUSY.bits() != 0 {
                return Err(HardwareError::Stuck);
            }
            self.restore()?;
        }
        Ok(())
    }

    fn restore(&mut self) -> Result<(), HardwareError> {
        let Some(mut ownership) = self.pending.take() else {
            return Ok(());
        };
        let restored = ownership.previous_mux.map_or(Ok(()), |(register, before)| {
            let mux = self.descriptor.profile.mux();
            let current = self.pm_read(register)?;
            let restored = mux
                .replace(current, mux.selected(before))
                .ok_or(HardwareError::Route(mux.selected(before)))?;
            self.pm_write(register, restored)
        });
        if restored.is_ok() {
            ownership.previous_mux = None;
        }
        if ownership.semaphore {
            release_semaphore(ownership.base);
            ownership.semaphore = false;
        }
        let awake = if ownership.sleeping {
            imc_command(IMC_RELEASE)
        } else {
            Ok(())
        };
        ownership.sleeping &= awake.is_err();
        if restored.is_err() || awake.is_err() {
            self.pending = Some(ownership);
        }
        restored?;
        awake?;
        Ok(())
    }

    fn pm_read(&self, offset: u8) -> Result<u8, HardwareError> {
        pm_read(self.descriptor.profile, self.mapping.as_ref(), offset)
    }

    fn pm_write(&mut self, offset: u8, value: u8) -> Result<(), HardwareError> {
        match self.descriptor.profile.pm_access() {
            Some(PmAccess::Ports) => indexed_write(PM_INDEX_PORT, offset, value),
            Some(PmAccess::Mmio) => {
                // SAFETY: only the bus selector is changed internally, or the
                // caller of write_pm guaranteed native configuration validity.
                unsafe { self.write_alias(PM_ALIAS_OFFSET + u16::from(offset), value) }?;
            }
            None => return Err(HardwareError::NoAlias),
        }
        Ok(())
    }
}

/// Packet access while the controller semaphore and mux remain owned.
///
/// Only [`Physical::with_bus`] can create a session. It cannot escape the
/// closure, so a transport cannot accidentally issue a helper after ownership
/// has been released.
pub struct Session {
    registers: Native,
    notify_imc: bool,
    sleeping: bool,
    stuck: bool,
}

impl Session {
    /// Executes a native packet without releasing ownership between helpers.
    ///
    /// # Errors
    ///
    /// Reports unsupported packets, controller/IMC timeout or an invalid block
    /// count. An unabortable packet prevents any subsequent session access.
    pub fn execute(&mut self, transaction: &Transaction) -> Result<Completion, HardwareError> {
        validate(transaction)?;
        if self.stuck {
            return Err(HardwareError::Stuck);
        }
        if self.notify_imc && !self.sleeping && transaction.protocol == Protocol::Block {
            self.sleeping = true;
            imc_command(IMC_REQUEST)?;
        }
        let result = run(&mut self.registers, transaction);
        self.stuck = matches!(result, Err(HardwareError::Stuck));
        result
    }
}

/// A physical acquisition, packet or restoration failure.
#[derive(Debug, Error)]
pub enum HardwareError {
    /// Configuration space could not be reached.
    #[error(transparent)]
    Pci(#[from] PciError),
    /// An MMIO alias mapping could not be created or released.
    #[error(transparent)]
    Paging(#[from] PagingError),
    /// No installed timer can bound the physical transaction.
    #[error("no clock is installed for SMBus timeouts")]
    NoClock,
    /// Firmware did not enable the requested host engine.
    #[error("the SMBus engine is disabled")]
    Disabled,
    /// The LPC configuration needed to detect the IMC was unavailable.
    #[error("the KernCZ LPC configuration is unavailable")]
    MissingLpc,
    /// The route is not implemented by this engine.
    #[error("SMBus route {0} is not implemented")]
    Route(u8),
    /// This family has no mapped configuration alias.
    #[error("the SMBus configuration alias is unavailable")]
    NoAlias,
    /// A requested register lies outside the mapped alias page.
    #[error("ACPI alias offset {0:#x} is outside the mapped page")]
    AliasOffset(u16),
    /// The host engine has no documented packet encoding for the request.
    #[error("the AMD SMBus engine does not implement the requested packet")]
    UnsupportedPacket,
    /// The request contains a seven-bit address or count which cannot be sent.
    #[error("the SMBus packet address or block count is invalid")]
    InvalidPacket,
    /// A preexisting transaction did not become idle.
    #[error("the SMBus host did not become idle")]
    Busy,
    /// A started packet did not complete before its deadline.
    #[error("the SMBus transaction timed out")]
    Timeout,
    /// The physical owner did not grant the hardware semaphore.
    #[error("the SMBus ownership semaphore timed out")]
    Semaphore,
    /// The IMC did not acknowledge an ownership request or release.
    #[error("the IMC ownership mailbox timed out")]
    Imc,
    /// The target returned an impossible `SMBus` block count.
    #[error("the target returned an invalid SMBus block count {0}")]
    BlockCount(u8),
    /// No completed native transaction can assert the hardware interrupt line.
    #[error("the SMBus engine has no settled completion to signal")]
    NoCompletionSignal,
    /// KILL did not stop an active packet; ownership stays held until it stops.
    #[error("the SMBus host remained busy after bounded abort")]
    Stuck,
    /// Autonomous thermal polling would overwrite owned host setup and IRQ
    /// state.
    #[error("active Hudson thermal auto-polling prevents exclusive SMBus ownership")]
    AutoPolling,
}

#[derive(Debug)]
struct Ownership {
    base: PortBase,
    semaphore: bool,
    sleeping: bool,
    previous_mux: Option<(u8, u8)>,
}

trait Registers {
    fn read(&mut self, offset: u16) -> u8;
    fn write(&mut self, offset: u16, value: u8);
    fn delay(&mut self, micros: u64) -> Result<(), HardwareError>;
}

struct Native(PortBase);

impl Registers for Native {
    fn read(&mut self, offset: u16) -> u8 {
        read_port(self.0.get() + offset)
    }

    fn write(&mut self, offset: u16, value: u8) {
        write_port(self.0.get() + offset, value);
    }

    fn delay(&mut self, micros: u64) -> Result<(), HardwareError> {
        delay(micros)
    }
}

fn run(
    registers: &mut impl Registers,
    transaction: &Transaction,
) -> Result<Completion, HardwareError> {
    validate(transaction)?;
    for attempt in 0..POLL_ATTEMPTS {
        if registers.read(STATUS) & Status::BUSY.bits() == 0 {
            break;
        }
        if attempt == POLL_ATTEMPTS - 1 {
            return Err(HardwareError::Busy);
        }
        registers.delay(POLL_MICROS)?;
    }
    registers.write(STATUS, Status::TERMINAL.bits());
    if registers.read(STATUS) & Status::ALL.bits() != 0 {
        return Err(HardwareError::Busy);
    }
    let control = transaction.protocol.selector();
    registers.write(CONTROL, control);
    registers.write(
        ADDRESS,
        (transaction.address << 1) | u8::from(transaction.read),
    );
    if transaction.protocol != Protocol::Quick
        && !(transaction.protocol == Protocol::Byte && transaction.read)
    {
        registers.write(COMMAND, transaction.command);
    }
    if !transaction.read {
        match transaction.protocol {
            Protocol::ByteData => registers.write(DATA0, transaction.data[0]),
            Protocol::WordData => {
                registers.write(DATA0, transaction.data[0]);
                registers.write(DATA1, transaction.data[1]);
            }
            Protocol::Block => {
                registers.write(DATA0, transaction.length);
                registers.read(CONTROL);
                for &value in &transaction.data[..usize::from(transaction.length)] {
                    registers.write(BLOCK_DATA, value);
                }
            }
            _ => {}
        }
    }
    registers.write(CONTROL, control | START);
    for _ in 0..POLL_ATTEMPTS {
        registers.delay(POLL_MICROS)?;
        let status = Status::from_bits_retain(registers.read(STATUS));
        if !status.contains(Status::BUSY) && status.intersects(Status::TERMINAL) {
            return read_completion(registers, transaction, status.bits());
        }
    }
    registers.write(CONTROL, control | KILL);
    for _ in 0..POLL_ATTEMPTS {
        registers.delay(POLL_MICROS)?;
        if registers.read(STATUS) & Status::BUSY.bits() == 0 {
            registers.write(CONTROL, control);
            return Err(HardwareError::Timeout);
        }
    }
    registers.write(CONTROL, control);
    Err(HardwareError::Stuck)
}

fn read_completion(
    registers: &mut impl Registers,
    transaction: &Transaction,
    status: u8,
) -> Result<Completion, HardwareError> {
    let mut completion = Completion {
        status,
        data: [0; 32],
        length: 0,
    };
    if status & Status::ERRORS.bits() != 0 || !transaction.read {
        return Ok(completion);
    }
    completion.length = match transaction.protocol {
        Protocol::Quick => 0,
        Protocol::Byte | Protocol::ByteData => {
            completion.data[0] = registers.read(DATA0);
            1
        }
        Protocol::WordData => {
            completion.data[0] = registers.read(DATA0);
            completion.data[1] = registers.read(DATA1);
            2
        }
        Protocol::Block => {
            let length = registers.read(DATA0);
            if !(1..=32).contains(&length) {
                return Err(HardwareError::BlockCount(length));
            }
            registers.read(CONTROL);
            for value in &mut completion.data[..usize::from(length)] {
                *value = registers.read(BLOCK_DATA);
            }
            length
        }
        _ => return Err(HardwareError::UnsupportedPacket),
    };
    Ok(completion)
}

fn validate(transaction: &Transaction) -> Result<(), HardwareError> {
    if !matches!(
        transaction.protocol,
        Protocol::Quick
            | Protocol::Byte
            | Protocol::ByteData
            | Protocol::WordData
            | Protocol::Block
    ) {
        return Err(HardwareError::UnsupportedPacket);
    }
    if transaction.address > MAX_ADDRESS
        || (!transaction.read
            && transaction.protocol == Protocol::Block
            && !(1..=32).contains(&transaction.length))
    {
        return Err(HardwareError::InvalidPacket);
    }
    Ok(())
}

fn discover_base(
    function: &Function,
    source: BaseSource,
    read_pm: impl Fn(u8) -> Result<u8, HardwareError>,
) -> Result<Option<PortBase>, HardwareError> {
    let (word, enable) = match source {
        BaseSource::Pci {
            offset,
            enable_offset,
        } => (
            pci::read_u16(function, Offset::new(u16::from(offset)))?,
            enable_offset
                .map(|offset| pci::read_u8(function, Offset::new(u16::from(offset))))
                .transpose()?,
        ),
        BaseSource::Pm { offset } => (
            u16::from_le_bytes([read_pm(offset)?, read_pm(offset + 1)?]),
            None,
        ),
        BaseSource::Decode { .. } => (
            u16::from_le_bytes([read_pm(PM_DECODE)?, read_pm(PM_DECODE + 1)?]),
            None,
        ),
    };
    if word == u16::MAX {
        return Err(HardwareError::NoAlias);
    }
    Ok(source.decode(word, enable))
}

fn acpi_base(profile: Profile) -> Option<PhysAddr> {
    match profile.pm_access()? {
        PmAccess::Mmio => Some(PhysAddr::new(PM_MMIO_BASE - u64::from(PM_ALIAS_OFFSET))),
        PmAccess::Ports => {
            let modern = matches!(profile.base_source(Engine::Main), BaseSource::Decode { .. });
            if modern {
                Some(PhysAddr::new(PM_MMIO_BASE - u64::from(PM_ALIAS_OFFSET)))
            } else {
                let bytes =
                    [0, 1, 2, 3].map(|lane| indexed_read(PM_INDEX_PORT, PM_ACPI_BASE + lane));
                let value = u32::from_le_bytes(bytes);
                let base = value & ACPI_BASE_MASK;
                (base != 0 && value != u32::MAX).then(|| PhysAddr::new(u64::from(base)))
            }
        }
    }
}

fn pm_read(profile: Profile, mapping: Option<&Mapping>, offset: u8) -> Result<u8, HardwareError> {
    match profile.pm_access() {
        Some(PmAccess::Ports) => Ok(indexed_read(PM_INDEX_PORT, offset)),
        Some(PmAccess::Mmio) => {
            let mapping = mapping.ok_or(HardwareError::NoAlias)?;
            let address = mapping.addr() + u64::from(PM_ALIAS_OFFSET) + u64::from(offset);
            // SAFETY: the live mapping covers the entire ACPI page, including
            // all 256 PM bytes; uncached volatile access preserves register I/O.
            Ok(unsafe { ptr::read_volatile(address.as_ptr()) })
        }
        None => Err(HardwareError::NoAlias),
    }
}

fn acquire(base: PortBase) -> Result<(), HardwareError> {
    for _ in 0..OWNERSHIP_ATTEMPTS {
        let current = read_port(base.get() + SLAVE_CONTROL);
        write_port(base.get() + SLAVE_CONTROL, current | SEMAPHORE_REQUEST);
        if read_port(base.get() + SLAVE_CONTROL) & SEMAPHORE_REQUEST != 0 {
            return Ok(());
        }
        delay(OWNERSHIP_MICROS)?;
    }
    Err(HardwareError::Semaphore)
}

fn release_semaphore(base: PortBase) {
    let current = read_port(base.get() + SLAVE_CONTROL);
    write_port(base.get() + SLAVE_CONTROL, current | SEMAPHORE_RELEASE);
}

fn imc_command(command: u8) -> Result<(), HardwareError> {
    indexed_write(IMC_INDEX, IMC_RESPONSE_REGISTER, 0);
    indexed_write(IMC_INDEX, IMC_ARGUMENT_REGISTER, command);
    indexed_write(IMC_INDEX, IMC_COMMAND_REGISTER, IMC_OWNERSHIP_COMMAND);
    for _ in 0..OWNERSHIP_ATTEMPTS {
        if indexed_read(IMC_INDEX, IMC_RESPONSE_REGISTER) == IMC_ACKNOWLEDGE {
            return Ok(());
        }
        delay(OWNERSHIP_MICROS)?;
    }
    Err(HardwareError::Imc)
}

fn delay(micros: u64) -> Result<(), HardwareError> {
    clock::sleep_micros(micros).map_err(|_| HardwareError::NoClock)
}

fn indexed_read(port: u16, index: u8) -> u8 {
    let previous = read_port(port);
    write_port(port, index);
    let result = read_port(port + 1);
    write_port(port, previous);
    result
}

fn indexed_write(port: u16, index: u8, value: u8) {
    let previous = read_port(port);
    write_port(port, index);
    write_port(port + 1, value);
    write_port(port, previous);
}

fn read_port(port: u16) -> u8 {
    // SAFETY: callers supply only discovered engine ports or this FCH's
    // specified PM/IMC index-data ports. Controller ownership serializes them.
    unsafe { Port::<u8>::new(port).read() }
}

fn write_port(port: u16, value: u8) {
    // SAFETY: callers own this discovered engine or configuration register and
    // provide its protocol-defined value; all shared indexed sequences lock.
    unsafe { Port::<u8>::new(port).write(value) };
}

bitflags! {
    struct Status: u8 {
        const BUSY = 1;
        const COMPLETE = 1 << 1;
        const DEVICE_ERROR = 1 << 2;
        const COLLISION = 1 << 3;
        const FAILED = 1 << 4;
        const ERRORS = Self::DEVICE_ERROR.bits() | Self::COLLISION.bits() | Self::FAILED.bits();
        const TERMINAL = Self::COMPLETE.bits() | Self::ERRORS.bits();
        const ALL = Self::BUSY.bits() | Self::TERMINAL.bits();
    }
}

const STATUS: u16 = 0;
const CONTROL: u16 = 2;
const COMMAND: u16 = 3;
const ADDRESS: u16 = 4;
const DATA0: u16 = 5;
const DATA1: u16 = 6;
const BLOCK_DATA: u16 = 7;
const SLAVE_CONTROL: u16 = 8;
const AUTO_POLL_CONTROL: u16 = 0x14;
const AUTO_POLL_ENABLE: u8 = 1;
const INTERRUPT_ENABLE: u8 = 1;
const KILL: u8 = 1 << 1;
const START: u8 = 1 << 6;
const RESET: u8 = 1 << 7;
const SEMAPHORE_REQUEST: u8 = 1 << 4;
const SEMAPHORE_RELEASE: u8 = 1 << 5;
const MAX_ADDRESS: u8 = 0x7f;
const POLL_ATTEMPTS: usize = 500;
const POLL_MICROS: u64 = 250;
const OWNERSHIP_ATTEMPTS: usize = 500;
const OWNERSHIP_MICROS: u64 = 1000;
const PM_DECODE: u8 = 0;
const PM_ACPI_BASE: u8 = 0x24;
const PM_MUX_SELECT: u8 = 0x2f;
const ACPI_BASE_MASK: u32 = 0xffff_f000;
const LPC_DEVICE: u8 = 0x14;
const LPC_FUNCTION: u8 = 3;
const LPC_CONTROL: Offset = Offset::new(0x40);
const IMC_INDEX: u16 = 0x3e;
const IMC_COMMAND_REGISTER: u8 = 0x80;
const IMC_RESPONSE_REGISTER: u8 = 0x82;
const IMC_ARGUMENT_REGISTER: u8 = 0x83;
const IMC_OWNERSHIP_COMMAND: u8 = 0x96;
const IMC_ACKNOWLEDGE: u8 = 0xfa;
const IMC_REQUEST: u8 = 0xb4;
const IMC_RELEASE: u8 = 0xb5;
static CONFIGURATION: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests;
