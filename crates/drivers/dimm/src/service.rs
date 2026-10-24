//! Shared `SMBus` ownership, configuration aliases, and virtual register
//! access.
//!
//! Native engine addresses remain fixed. Every guest-encodable I/O aperture is
//! intercepted before publication; moving an MMIO alias is staged until its
//! new page has been trapped. Native transaction completion remains masked
//! until all transport helpers finish, then carries the virtual interrupt.
//! Recoverable packet and signal failures expose FAILED with delivery blocked;
//! they do not poison shared reconciliation. Mapping and configuration safety
//! failures remain sticky and prevent guest entry.
//!
//! The owner mutex serializes both setting and clearing the reconcile flag.
//! Callbacks publish pending aliases and sticky failures before unlocking. A
//! reconcile keeps the flag set while trapping an alias without the owner lock,
//! then clears it under that lock only for the completed request and with no
//! failure. A producer before that clear is either included or leaves a newer
//! generation pending; a producer after it sets the flag again. An idle acquire
//! load can precede a concurrent publication, but cannot consume or erase work.

mod config;
mod native;

#[cfg(test)]
mod tests;

use alloc::{boxed::Box, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering};

use config::{AliasUpdate, Configuration};
use emulate::{Capability, Commit, Data, Device, Hardware, Read, Region, Trap, Write};
use paging::{AddressSpace, PagingError};
use partition::{Partition, PartitionError};
use pci::{Offset, PciError};
use spin::{Mutex, Once};
use svm::permissions::{IoRange, IoWidth};
use thiserror::Error;
use x86_64::{PhysAddr, instructions::interrupts};

use crate::{
    amd::{Engine, PM_INDEX_PORT, Profile},
    hardware::{
        ACPI_ALIAS_BYTES, AUXILIARY_ALIAS_OFFSET, Budget, Controller as Descriptor, HardwareError,
        MAIN_ALIAS_OFFSET, PM_ALIAS_OFFSET, Physical,
    },
    proxy::{Completion, Controller},
    transport::{Transport, TransportError},
};

/// A physical controller retained by every alias that can reach its proxy.
pub struct Owned {
    descriptor: Descriptor,
    active: AtomicBool,
    reconcile_required: AtomicBool,
    state: Mutex<State>,
}

impl Owned {
    /// Prepares one controller without activating either identity surface.
    ///
    /// `routes` has one transport for each implemented main-engine mux route.
    /// On failure the native owner is returned, so its mapping can be released.
    ///
    /// # Errors
    ///
    /// Returns the owner with the failing configuration read or route count.
    pub fn new(
        mut physical: Physical,
        routes: Vec<Transport>,
    ) -> Result<Arc<Self>, (Box<Physical>, ServiceError)> {
        let descriptor = *physical.descriptor();
        let prepared = (|| {
            if routes.len() != usize::from(descriptor.profile.buses()) {
                return Err(ServiceError::Routes);
            }
            let mut configuration = Configuration::new(descriptor.profile, descriptor.acpi_base);
            for offset in 0..=u8::MAX {
                if configuration.pm_mask(offset) != 0 {
                    configuration.pm[usize::from(offset)] = physical.read_pm(offset)?;
                }
                if configuration.pci_mask(u16::from(offset)) != 0 {
                    configuration.pci[usize::from(offset)] =
                        pci::read_u8(&descriptor.function, Offset::new(u16::from(offset)))?;
                }
            }
            configuration.pm_index = native::input(PM_INDEX_PORT, IoWidth::Byte).to_le_bytes()[0];
            configuration.pci_index = native::input(PCI_INDEX_PORT, IoWidth::Dword);
            let auxiliary = Transport::new(0, Vec::new())?;
            Ok((configuration, auxiliary))
        })();
        let (configuration, auxiliary) = match prepared {
            Ok(value) => value,
            Err(error) => return Err((Box::new(physical), error)),
        };
        Ok(Arc::new(Self {
            descriptor,
            active: AtomicBool::new(false),
            reconcile_required: AtomicBool::new(false),
            state: Mutex::new(State {
                physical,
                configuration,
                engines: [Controller::default(), Controller::default()],
                semaphore: [0; 2],
                routes,
                auxiliary,
                failure: None,
                aliases: descriptor.acpi_base.into_iter().collect(),
            }),
        }))
    }

    /// Every original MMIO path, initially forwarding native accesses.
    #[must_use]
    pub fn regions(self: &Arc<Self>) -> Vec<Region> {
        let mut regions = Vec::new();
        if let Some(base) = self.descriptor.acpi_base {
            regions.push(self.region(base, Alias::Acpi));
        }
        if let Some(base) = self.descriptor.function.phys() {
            regions.push(self.region(base, Alias::Pci));
        }
        regions
    }

    /// Releases an owner which no registered alias or global service retains.
    ///
    /// # Errors
    ///
    /// A registered owner remains retained by its aliases; otherwise reports
    /// an error releasing the native register mapping.
    pub fn release(self: Arc<Self>, space: &mut AddressSpace) -> Result<(), ServiceError> {
        let owned = Arc::try_unwrap(self).map_err(|_| ServiceError::Referenced)?;
        owned.state.into_inner().physical.release(space)?;
        Ok(())
    }

    fn region(self: &Arc<Self>, base: PhysAddr, alias: Alias) -> Region {
        Region {
            gpa: base,
            bytes: u64::from(ACPI_ALIAS_BYTES),
            trap: Some(Trap::Everything),
            device: Box::new(AliasDevice {
                owner: Arc::clone(self),
                base,
                alias,
            }),
        }
    }

    fn try_region(self: &Arc<Self>, base: PhysAddr) -> Result<Region, ServiceError> {
        let device = Box::try_new(AliasDevice {
            owner: Arc::clone(self),
            base,
            alias: Alias::Acpi,
        })
        .map_err(|_| ServiceError::OutOfMemory)?;
        Ok(Region {
            gpa: base,
            bytes: u64::from(ACPI_ALIAS_BYTES),
            trap: Some(Trap::Everything),
            device,
        })
    }
}

/// Immutable permission coverage for every legal virtual engine location.
#[must_use]
pub fn ranges(profile: Profile) -> Vec<IoRange> {
    let config = Configuration::new(profile, None);
    let mut ranges: Vec<_> = config.ranges().collect();
    ranges.extend(IoRange::new(PM_INDEX_PORT, 2));
    ranges.extend(IoRange::new(PCI_INDEX_PORT, 8));
    ranges
}

/// Activates the prepared proxies before any guest processor is entered.
///
/// All table edits and interception aliases must already be prepared. Indexed
/// FCH configuration ports describe one southbridge, so multiple owners sharing
/// those aliases are refused before any owner becomes active.
///
/// # Errors
///
/// Refuses an empty/multiple-controller set or a second installation.
pub fn install(owners: Vec<Arc<Owned>>) -> Result<(), ServiceError> {
    if owners.len() != 1 {
        return Err(ServiceError::Controllers);
    }
    let mut installed = false;
    OWNERS.call_once(|| {
        installed = true;
        owners
    });
    if !installed {
        return Err(ServiceError::Installed);
    }
    if let Some(owners) = OWNERS.get() {
        for owner in owners {
            owner.active.store(true, Ordering::Release);
        }
    }
    Ok(())
}

/// Reads an owned I/O access, or returns `None` for native passthrough.
#[must_use]
pub fn input(port: u16, width: IoWidth) -> Option<u32> {
    let owner = OWNERS.get()?.first()?;
    interrupts::without_interrupts(|| {
        let mut state = owner.state.lock();
        if !state.claims(port, width) {
            return None;
        }
        let result = state.port_input(port, width);
        Some(
            state
                .record(result, &owner.reconcile_required)
                .unwrap_or(u32::MAX),
        )
    })
}

/// Writes an owned I/O access, returning whether it was consumed.
#[must_use]
pub fn output(port: u16, width: IoWidth, value: u32) -> bool {
    let Some(owner) = OWNERS.get().and_then(|owners| owners.first()) else {
        return false;
    };
    interrupts::without_interrupts(|| {
        let mut state = owner.state.lock();
        if !state.claims(port, width) {
            return false;
        }
        let result = state.port_output(port, width, value);
        state.record(result, &owner.reconcile_required);
        true
    })
}

/// Traps pending aliases after instruction callbacks release their NPT guards.
///
/// Call before every guest entry. No service lock is held while changing NPT
/// or taking the device registry lock; an INS destination holds those locks
/// before it calls a service port callback.
///
/// # Errors
///
/// Reports native access failures or an alias page that cannot be interposed.
/// The guest must not resume after an error.
#[inline]
pub fn reconcile(partition: &Partition) -> Result<(), ServiceError> {
    let Some(owners) = OWNERS.get() else {
        return Ok(());
    };
    if !owners
        .iter()
        .any(|owner| owner.reconcile_required.load(Ordering::Acquire))
    {
        return Ok(());
    }
    reconcile_pending(partition, owners)
}

// Keep the allocation/barrier transaction and its large frame off idle exits.
#[cold]
#[inline(never)]
fn reconcile_pending(partition: &Partition, owners: &[Arc<Owned>]) -> Result<(), ServiceError> {
    let _reconfiguring = RECONFIGURATION.lock();
    for owner in owners {
        let pending = {
            let mut state = owner.state.lock();
            check_failure(&mut state.failure)?;
            let pending = state.configuration.pending_alias.map(|update| {
                (
                    update,
                    update
                        .base
                        .is_some_and(|base| state.aliases.contains(&base)),
                )
            });
            if pending.is_some_and(|(update, trapped)| update.base.is_some() && !trapped)
                && state.aliases.try_reserve(1).is_err()
            {
                state.record(
                    Err::<(), _>(ServiceError::Faulted),
                    &owner.reconcile_required,
                );
                return Err(ServiceError::OutOfMemory);
            }
            pending
        };
        let Some((update, trapped)) = pending else {
            continue;
        };
        if let Some(base) = update.base
            && !trapped
        {
            let result = (|| {
                let region = owner.try_region(base)?;
                let change = paging::with(|space| partition.interpose(space, [region]))??;
                partition.barrier(change)?;
                Ok::<(), ServiceError>(())
            })();
            if let Err(error) = result {
                owner.state.lock().record(
                    Err::<(), _>(ServiceError::Faulted),
                    &owner.reconcile_required,
                );
                return Err(error);
            }
        }
        let mut state = owner.state.lock();
        if let Some(base) = update.base
            && !trapped
        {
            state.aliases.push(base);
        }
        let State {
            configuration,
            failure,
            ..
        } = &mut *state;
        finish_alias(configuration, failure, &owner.reconcile_required, update)?;
    }
    Ok(())
}

/// Why the shared proxy could not be prepared or safely continued.
#[derive(Debug, Error)]
pub enum ServiceError {
    /// The route vector did not match the profile's mux.
    #[error("the SMBus transport count does not match its hardware routes")]
    Routes,
    /// The indexed configuration aliases do not identify one controller.
    #[error("DIMM activation requires exactly one owned FCH controller")]
    Controllers,
    /// Installation has already published an owner set.
    #[error("the DIMM service is already installed")]
    Installed,
    /// A registered MMIO alias still retains the owner.
    #[error("the DIMM owner remains retained by its interception aliases")]
    Referenced,
    /// The native controller failed.
    #[error(transparent)]
    Hardware(#[from] HardwareError),
    /// Native PCI configuration could not be accessed.
    #[error(transparent)]
    Pci(#[from] PciError),
    /// The route's endpoint state could not be prepared.
    #[error(transparent)]
    Transport(#[from] TransportError),
    /// A new alias could not be mapped.
    #[error(transparent)]
    Paging(#[from] PagingError),
    /// Interception or its visibility barrier failed.
    #[error(transparent)]
    Partition(#[from] PartitionError),
    /// A controller register operand was outside its admitted host block.
    #[error(transparent)]
    Access(#[from] crate::proxy::AccessError),
    /// Autonomous polling cannot run beside the owned transaction engine.
    #[error("autonomous SMBus polling cannot be enabled while its engine is proxied")]
    AutoPolling,
    /// A new interception alias could not be allocated.
    #[error("the SMBus alias could not be allocated")]
    OutOfMemory,
    /// A previous failure permanently stopped the proxy.
    #[error("the SMBus proxy cannot resume after an earlier failure")]
    Faulted,
}

struct State {
    physical: Physical,
    configuration: Configuration,
    engines: [Controller; 2],
    semaphore: [u8; 2],
    routes: Vec<Transport>,
    auxiliary: Transport,
    failure: Option<ServiceError>,
    aliases: Vec<PhysAddr>,
}

impl State {
    fn record<T>(&mut self, result: Result<T, ServiceError>, required: &AtomicBool) -> Option<T> {
        record(required, &self.configuration, &mut self.failure, result)
    }

    fn engine_at(&self, port: u16) -> Option<(Engine, u8)> {
        [Engine::Main, Engine::Auxiliary]
            .into_iter()
            .find_map(|engine| {
                let base = self.configuration.base(engine)?;
                let offset = port.checked_sub(base)?;
                (offset < engine_bytes(self.physical.descriptor().profile))
                    .then(|| (engine, offset.to_le_bytes()[0]))
            })
    }

    fn original_engine_at(&self, port: u16) -> bool {
        let descriptor = self.physical.descriptor();
        [Some(descriptor.main), descriptor.auxiliary]
            .into_iter()
            .flatten()
            .any(|base| {
                port.checked_sub(base.get())
                    .is_some_and(|offset| offset < engine_bytes(descriptor.profile))
            })
    }

    fn claims(&self, port: u16, width: IoWidth) -> bool {
        (0..u16::from(width.bytes())).any(|lane| {
            let Some(at) = port.checked_add(lane) else {
                return false;
            };
            (PM_INDEX_PORT..=PM_INDEX_PORT + 1).contains(&at)
                || (PCI_INDEX_PORT..=PCI_DATA_PORT + 3).contains(&at)
                || self.engine_at(at).is_some()
                || self.original_engine_at(at)
        })
    }

    fn port_input(&mut self, port: u16, width: IoWidth) -> Result<u32, ServiceError> {
        if self.native_pci(port, width) {
            return Ok(pci::legacy_transaction(
                self.configuration.pci_index,
                || native::input(port, width),
            ));
        }
        let mut value = [0; 4];
        for lane in 0..width.bytes() {
            let Some(at) = port.checked_add(u16::from(lane)) else {
                value[usize::from(lane)] = u8::MAX;
                continue;
            };
            value[usize::from(lane)] = if at == PM_INDEX_PORT {
                self.configuration.pm_index
            } else if at == PM_INDEX_PORT + 1 {
                self.read_pm(self.configuration.pm_index)?
            } else if (PCI_INDEX_PORT..PCI_DATA_PORT).contains(&at) {
                self.configuration.pci_index.to_le_bytes()[usize::from(at - PCI_INDEX_PORT)]
            } else if (PCI_DATA_PORT..=PCI_DATA_PORT + 3).contains(&at) && self.selected() {
                self.read_pci(self.pci_offset(at))?
            } else if let Some((engine, offset)) = self.engine_at(at) {
                self.read_engine(engine, offset)?
            } else if self.original_engine_at(at) {
                u8::MAX
            } else {
                native::input(at, IoWidth::Byte).to_le_bytes()[0]
            };
        }
        Ok(u32::from_le_bytes(value))
    }

    fn port_output(&mut self, port: u16, width: IoWidth, value: u32) -> Result<(), ServiceError> {
        if self.native_pci(port, width) {
            pci::legacy_transaction(self.configuration.pci_index, || {
                native::output(port, width, value);
            });
            return Ok(());
        }
        let bytes = value.to_le_bytes();
        let mut controls = [None; 2];
        let mut touched = [false; 2];
        let mut budget = None;
        for lane in 0..width.bytes() {
            let Some(at) = port.checked_add(u16::from(lane)) else {
                continue;
            };
            let value = bytes[usize::from(lane)];
            if at == PM_INDEX_PORT {
                self.configuration.pm_index = value;
            } else if at == PM_INDEX_PORT + 1 {
                self.write_pm(self.configuration.pm_index, value)?;
            } else if (PCI_INDEX_PORT..PCI_DATA_PORT).contains(&at) {
                let mut selector = self.configuration.pci_index.to_le_bytes();
                selector[usize::from(at - PCI_INDEX_PORT)] = value;
                self.configuration.pci_index = u32::from_le_bytes(selector);
            } else if (PCI_DATA_PORT..=PCI_DATA_PORT + 3).contains(&at) && self.selected() {
                self.write_pci(self.pci_offset(at), value)?;
            } else if let Some((engine, offset)) = self.engine_at(at) {
                if offset < HOST_BYTES && offset != SLAVE_STATUS {
                    let index = engine_index(engine);
                    touched[index] = true;
                    if offset == HOST_CONTROL {
                        controls[index] = Some(value);
                    } else {
                        self.engines[index].write(offset, 1, u32::from(value))?;
                    }
                } else {
                    self.write_engine_native(engine, offset, value)?;
                }
            } else if !self.original_engine_at(at) {
                native::output(at, IoWidth::Byte, u32::from(value));
            }
        }
        for (index, control) in controls.into_iter().enumerate() {
            let engine = if index == 0 {
                Engine::Main
            } else {
                Engine::Auxiliary
            };
            if let Some(control) = control
                && let Some(request) =
                    self.engines[index].write(HOST_CONTROL, 1, u32::from(control))?
            {
                self.execute(engine, &request, budget.get_or_insert_with(Budget::start))?;
                touched[index] = false;
            }
            if touched[index]
                && (self.physical.descriptor().auxiliary.is_some() || engine == Engine::Main)
            {
                signal_completion(&mut self.engines[index], |enabled| {
                    self.physical.interrupt(engine, enabled)
                })?;
            }
        }
        Ok(())
    }

    fn execute(
        &mut self,
        engine: Engine,
        request: &crate::proxy::Transaction,
        budget: &mut Budget,
    ) -> Result<(), ServiceError> {
        let route = if engine == Engine::Main {
            self.configuration.route()
        } else {
            0
        };
        let transport = if engine == Engine::Auxiliary {
            Some(&mut self.auxiliary)
        } else {
            self.routes.get_mut(usize::from(route))
        };
        let result = transport.map_or_else(
            || Err(HardwareError::Route(route)),
            |transport| {
                self.physical
                    .with_bus_budget(engine, route, budget, |session| {
                        run_transport(transport, request, |packet| session.execute(packet))
                    })
                    .and_then(core::convert::identity)
            },
        );
        finish_transaction(&mut self.engines[engine_index(engine)], result, |enabled| {
            self.physical.interrupt(engine, enabled)
        })
    }

    fn read_engine(&mut self, engine: Engine, offset: u8) -> Result<u8, ServiceError> {
        if offset < HOST_BYTES && offset != SLAVE_STATUS {
            return Ok(self.engines[engine_index(engine)]
                .read(offset, 1)?
                .to_le_bytes()[0]);
        }
        let base = self.native_base(engine);
        let native = base.map_or(u8::MAX, |base| {
            native::input(base + u16::from(offset), IoWidth::Byte).to_le_bytes()[0]
        });
        Ok(
            if engine == Engine::Main
                && offset == SLAVE_CONTROL
                && self.physical.descriptor().profile.semaphore()
            {
                native & !SEMAPHORE_BITS | self.semaphore[engine_index(engine)]
            } else {
                native
            },
        )
    }

    fn native_base(&self, engine: Engine) -> Option<u16> {
        match engine {
            Engine::Main => Some(self.physical.descriptor().main.get()),
            Engine::Auxiliary => self
                .physical
                .descriptor()
                .auxiliary
                .map(crate::amd::PortBase::get),
        }
    }

    fn write_engine_native(
        &mut self,
        engine: Engine,
        offset: u8,
        value: u8,
    ) -> Result<(), ServiceError> {
        if engine == Engine::Main
            && self.physical.descriptor().profile.family() == crate::amd::Family::Hudson
            && offset == AUTO_POLL_CONTROL
            && value & 1 != 0
        {
            return Err(ServiceError::AutoPolling);
        }
        let mut value = value;
        if engine == Engine::Main
            && offset == SLAVE_CONTROL
            && self.physical.descriptor().profile.semaphore()
        {
            let owned = &mut self.semaphore[engine_index(engine)];
            if value & SEMAPHORE_RELEASE != 0 {
                *owned = 0;
            } else if value & SEMAPHORE_REQUEST != 0 {
                *owned = SEMAPHORE_REQUEST;
            }
            if let Some(base) = self.native_base(engine) {
                let native =
                    native::input(base + u16::from(offset), IoWidth::Byte).to_le_bytes()[0];
                if value & !SEMAPHORE_BITS == native & !SEMAPHORE_BITS {
                    return Ok(());
                }
                value = value & !SEMAPHORE_BITS | native & SEMAPHORE_REQUEST;
            }
        }
        if let Some(base) = self.native_base(engine) {
            native::output(base + u16::from(offset), IoWidth::Byte, u32::from(value));
        }
        Ok(())
    }

    fn native_pci(&self, port: u16, width: IoWidth) -> bool {
        (PCI_DATA_PORT..=PCI_DATA_PORT + 3).contains(&port)
            && (!self.selected()
                || (0..width.bytes()).all(|lane| {
                    self.configuration
                        .pci_mask(self.pci_offset(port) + u16::from(lane))
                        == 0
                }))
    }

    fn selected(&self) -> bool {
        let address = self.physical.descriptor().function.address();
        self.configuration.pci_index & PCI_ENABLE != 0
            && address.segment().get() == 0
            && ((self.configuration.pci_index >> 8) & 0xffff) == u32::from(address.routing_id())
    }

    fn pci_offset(&self, port: u16) -> u16 {
        let low = self.configuration.pci_index.to_le_bytes()[0] & 0xfc;
        u16::from(low) + port - PCI_DATA_PORT
    }

    fn read_pci(&mut self, at: u16) -> Result<u8, ServiceError> {
        let native = pci::read_u8(&self.physical.descriptor().function, Offset::new(at))?;
        let mask = self.configuration.pci_mask(at);
        Ok((native & !mask)
            | self
                .configuration
                .pci
                .get(usize::from(at))
                .copied()
                .unwrap_or(0)
                & mask)
    }

    fn write_pci(&mut self, at: u16, value: u8) -> Result<(), ServiceError> {
        let mask = self.configuration.pci_mask(at);
        let function = &self.physical.descriptor().function;
        let prior = if mask == 0 {
            0
        } else {
            pci::read_u8(function, Offset::new(at))?
        };
        native::write_pci(function, at, (value & !mask) | (prior & mask))?;
        if let Some(byte) = self.configuration.pci.get_mut(usize::from(at)) {
            *byte = value;
        }
        Ok(())
    }

    fn read_pm(&mut self, at: u8) -> Result<u8, ServiceError> {
        let native = self.physical.read_pm(at)?;
        let mask = self.configuration.pm_mask(at);
        let mut visible = self.configuration.pm[usize::from(at)];
        if self.configuration.pending_alias.is_some()
            && (config::ACPI_BASE..config::ACPI_BASE + 4).contains(&at)
        {
            let bytes = self
                .configuration
                .alias
                .map_or(0, PhysAddr::as_u64)
                .to_le_bytes();
            let lane = usize::from(at - config::ACPI_BASE);
            let address_mask = if lane == 0 {
                0
            } else if lane == 1 {
                0xf0
            } else {
                u8::MAX
            };
            visible = visible & !address_mask | bytes[lane] & address_mask;
        }
        Ok(native & !mask | visible & mask)
    }

    fn write_pm(&mut self, at: u8, value: u8) -> Result<(), ServiceError> {
        let mask = self.configuration.pm_mask(at);
        let prior = if mask == 0 {
            0
        } else {
            self.physical.read_pm(at)?
        };
        native::write_pm(&mut self.physical, at, (value & !mask) | (prior & mask))?;
        self.configuration.write_pm(at, value);
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Alias {
    Acpi,
    Pci,
}

struct AliasDevice {
    owner: Arc<Owned>,
    base: PhysAddr,
    alias: Alias,
}

impl Device for AliasDevice {
    fn capability(&self) -> Capability {
        Capability::scalar()
    }
    fn hardware(&self) -> Hardware {
        Hardware::Reached
    }
    fn hardware_base(&self) -> Option<PhysAddr> {
        match self.alias {
            Alias::Acpi => self.owner.descriptor.acpi_base,
            Alias::Pci => self.owner.descriptor.function.phys(),
        }
    }

    fn read(&self, access: Read<'_>) -> Data {
        if !self.owner.active.load(Ordering::Acquire) {
            return access
                .hardware()
                .unwrap_or_else(|| Data::from_u64(u64::MAX, access.width()));
        }
        interrupts::without_interrupts(|| {
            let mut state = self.owner.state.lock();
            if self.native(&state, access.offset(), access.width().bytes()) {
                return access
                    .hardware()
                    .unwrap_or_else(|| Data::from_u64(u64::MAX, access.width()));
            }
            let mut bytes = [0; 8];
            for (lane, byte) in bytes[..access.width().bytes()].iter_mut().enumerate() {
                let offset = access.offset() + lane as u64;
                let result = match self.alias {
                    Alias::Pci => state.read_pci(page_offset(offset)),
                    Alias::Acpi
                        if state.configuration.alias != Some(self.base)
                            || !state.configuration.alias_enabled() =>
                    {
                        Ok(u8::MAX)
                    }
                    Alias::Acpi => alias_read(&mut state, page_offset(offset)),
                };
                *byte = state
                    .record(result, &self.owner.reconcile_required)
                    .unwrap_or(u8::MAX);
            }
            Data::from_u64(u64::from_le_bytes(bytes), access.width())
        })
    }

    fn write(&self, access: Write<'_>) -> Commit {
        if !self.owner.active.load(Ordering::Acquire) {
            return Commit::Hardware;
        }
        interrupts::without_interrupts(|| {
            let mut state = self.owner.state.lock();
            if self.native(&state, access.offset(), access.width().bytes()) {
                return Commit::Hardware;
            }
            let alias_visible =
                state.configuration.alias == Some(self.base) && state.configuration.alias_enabled();
            let bytes = access.value().as_u64().to_le_bytes();
            let mut control = None;
            let mut budget = None;
            for (lane, &byte) in bytes[..access.width().bytes()].iter().enumerate() {
                let offset = access.offset() + lane as u64;
                if matches!(self.alias, Alias::Acpi)
                    && matches!(page_offset(offset), at if at == MAIN_ALIAS_OFFSET + u16::from(HOST_CONTROL) || at == AUXILIARY_ALIAS_OFFSET + u16::from(HOST_CONTROL))
                {
                    control = Some((page_offset(offset), byte));
                    continue;
                }
                let result = match self.alias {
                    Alias::Pci => state.write_pci(page_offset(offset), byte),
                    Alias::Acpi if !alias_visible => Ok(()),
                    Alias::Acpi => alias_write(&mut state, page_offset(offset), byte, &mut budget),
                };
                state.record(result, &self.owner.reconcile_required);
            }
            if let Some((offset, byte)) = control {
                let result = if alias_visible {
                    alias_write(&mut state, offset, byte, &mut budget)
                } else {
                    Ok(())
                };
                state.record(result, &self.owner.reconcile_required);
            }
            Commit::Discard
        })
    }
}

impl AliasDevice {
    fn native(&self, state: &State, offset: u64, bytes: usize) -> bool {
        if matches!(self.alias, Alias::Acpi)
            && (state.configuration.alias != Some(self.base)
                || !state.configuration.alias_enabled())
        {
            return false;
        }
        !(0..bytes).any(|lane| {
            let at = page_offset(offset + lane as u64);
            match self.alias {
                Alias::Pci => state.configuration.pci_mask(at) != 0,
                Alias::Acpi if at < PCI_ALIAS_BYTES => state.configuration.pci_mask(at) != 0,
                Alias::Acpi if (PM_ALIAS_OFFSET..PM_ALIAS_OFFSET + PM_BYTES).contains(&at) => {
                    state
                        .configuration
                        .pm_mask((at - PM_ALIAS_OFFSET).to_le_bytes()[0])
                        != 0
                }
                Alias::Acpi => {
                    [MAIN_ALIAS_OFFSET, AUXILIARY_ALIAS_OFFSET]
                        .into_iter()
                        .any(|base| {
                            (base..base + engine_bytes(self.owner.descriptor.profile)).contains(&at)
                        })
                }
            }
        })
    }
}

// Called with the owner mutex held, including after partially failed operands.
fn record<T>(
    required: &AtomicBool,
    configuration: &Configuration,
    failure: &mut Option<ServiceError>,
    result: Result<T, ServiceError>,
) -> Option<T> {
    let value = match result {
        Ok(value) => Some(value),
        Err(error) => {
            failure.get_or_insert(error);
            None
        }
    };
    if configuration.pending_alias.is_some() || failure.is_some() {
        required.store(true, Ordering::Release);
    }
    value
}

fn check_failure(failure: &mut Option<ServiceError>) -> Result<(), ServiceError> {
    if let Some(error) = failure.take() {
        *failure = Some(ServiceError::Faulted);
        return Err(error);
    }
    Ok(())
}

// Called with the owner mutex held after the trap's visibility barrier. A
// failure arriving during that unlocked work is fatal before alias publication.
fn finish_alias(
    configuration: &mut Configuration,
    failure: &mut Option<ServiceError>,
    required: &AtomicBool,
    update: AliasUpdate,
) -> Result<(), ServiceError> {
    check_failure(failure)?;
    // Include the base so even a full generation-counter wrap cannot commit a
    // different latest alias using this completed trap.
    if configuration.pending_alias == Some(update) {
        configuration.alias = update.base;
        configuration.pending_alias = None;
        required.store(false, Ordering::Release);
    }
    Ok(())
}

fn alias_read(state: &mut State, offset: u16) -> Result<u8, ServiceError> {
    if offset < PCI_ALIAS_BYTES {
        return state.read_pci(offset);
    }
    if (PM_ALIAS_OFFSET..PM_ALIAS_OFFSET + PM_BYTES).contains(&offset) {
        return state.read_pm((offset - PM_ALIAS_OFFSET).to_le_bytes()[0]);
    }
    for (engine, base) in [
        (Engine::Main, MAIN_ALIAS_OFFSET),
        (Engine::Auxiliary, AUXILIARY_ALIAS_OFFSET),
    ] {
        if (base..base + engine_bytes(state.physical.descriptor().profile)).contains(&offset) {
            return state.read_engine(engine, (offset - base).to_le_bytes()[0]);
        }
    }
    Ok(state.physical.read_alias(offset)?)
}

fn alias_write(
    state: &mut State,
    offset: u16,
    value: u8,
    budget: &mut Option<Budget>,
) -> Result<(), ServiceError> {
    if offset < PCI_ALIAS_BYTES {
        return state.write_pci(offset, value);
    }
    if (PM_ALIAS_OFFSET..PM_ALIAS_OFFSET + PM_BYTES).contains(&offset) {
        return state.write_pm((offset - PM_ALIAS_OFFSET).to_le_bytes()[0], value);
    }
    for (engine, base) in [
        (Engine::Main, MAIN_ALIAS_OFFSET),
        (Engine::Auxiliary, AUXILIARY_ALIAS_OFFSET),
    ] {
        if (base..base + engine_bytes(state.physical.descriptor().profile)).contains(&offset) {
            let register = (offset - base).to_le_bytes()[0];
            if register < HOST_BYTES && register != SLAVE_STATUS {
                let index = engine_index(engine);
                if let Some(request) = state.engines[index].write(register, 1, u32::from(value))? {
                    return state.execute(
                        engine,
                        &request,
                        budget.get_or_insert_with(Budget::start),
                    );
                }
                signal_completion(&mut state.engines[index], |enabled| {
                    state.physical.interrupt(engine, enabled)
                })?;
            } else {
                state.write_engine_native(engine, register, value)?;
            }
            return Ok(());
        }
    }
    Ok(native::write_alias(&mut state.physical, offset, value)?)
}

fn signal_completion(
    controller: &mut Controller,
    mut signal: impl FnMut(bool) -> Result<(), HardwareError>,
) -> Result<(), ServiceError> {
    match signal(controller.interrupt_pending()) {
        Ok(()) => Ok(()),
        Err(HardwareError::NoCompletionSignal | HardwareError::Disabled) => {
            controller.fail_stop();
            mask_completion(&mut signal)
        }
        Err(error) => Err(error.into()),
    }
}

/// Runs transport bookkeeping without hiding errors behind an accepted packet.
///
/// The first hardware error prevents any more native packets in this operation.
/// The caller separately classifies that error and any ownership restoration
/// failure before publishing a guest completion.
pub(crate) fn run_transport(
    transport: &mut Transport,
    request: &crate::proxy::Transaction,
    mut execute: impl FnMut(&crate::proxy::Transaction) -> Result<Completion, HardwareError>,
) -> Result<Completion, HardwareError> {
    let mut packet_error = None;
    let completion = transport.execute(
        &mut |packet: &crate::proxy::Transaction| {
            if packet_error.is_some() {
                return Completion::failed();
            }
            match execute(packet) {
                Ok(completion) => completion,
                Err(error) => {
                    packet_error = Some(error);
                    Completion::failed()
                }
            }
        },
        request,
    );
    packet_error.map_or(Ok(completion), Err)
}

// Called with the owner mutex held across IRQ arming and latch publication.
// Another guest CPU can receive the IRQ but cannot read stale registers in
// between; a refused source leaves the previous payload untouched.
fn finish_transaction(
    controller: &mut Controller,
    result: Result<Completion, HardwareError>,
    mut signal: impl FnMut(bool) -> Result<(), HardwareError>,
) -> Result<(), ServiceError> {
    match result {
        Ok(completion) => match signal(controller.completion_interrupt(completion)) {
            Ok(()) => {
                controller.complete(completion);
                Ok(())
            }
            Err(HardwareError::NoCompletionSignal | HardwareError::Disabled) => {
                controller.fail_stop();
                mask_completion(&mut signal)
            }
            Err(error) => Err(error.into()),
        },
        Err(error) => {
            controller.fail_stop();
            mask_completion(&mut signal)?;
            match error {
                HardwareError::NoClock
                | HardwareError::Disabled
                | HardwareError::Route(_)
                | HardwareError::UnsupportedPacket
                | HardwareError::InvalidPacket
                | HardwareError::Busy
                | HardwareError::Timeout
                | HardwareError::OperationTimeout
                | HardwareError::Semaphore
                | HardwareError::Imc
                | HardwareError::BlockCount(_)
                | HardwareError::NoCompletionSignal
                | HardwareError::Stuck => Ok(()),
                HardwareError::Pci(_)
                | HardwareError::Paging(_)
                | HardwareError::MissingLpc
                | HardwareError::NoAlias
                | HardwareError::AliasOffset(_)
                | HardwareError::AutoPolling => Err(error.into()),
            }
        }
    }
}

fn mask_completion(
    signal: &mut impl FnMut(bool) -> Result<(), HardwareError>,
) -> Result<(), ServiceError> {
    match signal(false) {
        // An engine which firmware never enabled has no native line to mask.
        Ok(()) | Err(HardwareError::Disabled) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

const fn engine_index(engine: Engine) -> usize {
    match engine {
        Engine::Main => 0,
        Engine::Auxiliary => 1,
    }
}
const fn engine_bytes(profile: Profile) -> u16 {
    if profile.semaphore() { 32 } else { 16 }
}
fn page_offset(offset: u64) -> u16 {
    let [low, high, ..] = offset.to_le_bytes();
    u16::from_le_bytes([low, high])
}
const PCI_INDEX_PORT: u16 = 0xcf8;
const PCI_DATA_PORT: u16 = 0xcfc;
const PCI_ENABLE: u32 = 1 << 31;
const HOST_BYTES: u8 = 8;
const HOST_CONTROL: u8 = 2;
const SLAVE_STATUS: u8 = 1;
const SLAVE_CONTROL: u8 = 8;
const AUTO_POLL_CONTROL: u8 = 0x14;
const SEMAPHORE_REQUEST: u8 = 1 << 4;
const SEMAPHORE_RELEASE: u8 = 1 << 5;
const SEMAPHORE_BITS: u8 = SEMAPHORE_REQUEST | SEMAPHORE_RELEASE;
const PCI_ALIAS_BYTES: u16 = 256;
const PM_BYTES: u16 = 256;
static OWNERS: Once<Vec<Arc<Owned>>> = Once::new();
static RECONFIGURATION: Mutex<()> = Mutex::new(());
