//! Boot-time activation of one identity across live SPD and every Type 17 view.
//!
//! Physical snapshots and table binding precede interception publication. The
//! final table copy is infallible and runs before the first guest entry.

use alloc::{sync::Arc, vec::Vec};

use dimm::{
    amd::{Engine, Profile},
    hardware::{HardwareError, Physical},
    identity::{Identities, IdentityError},
    probe::{ProbeError, Snapshot},
    service::{self, Owned, ServiceError},
    spd::SpdError,
    transport::{Endpoint, Transport, TransportError},
};
use handoff::Handoff;
use log::{info, warn};
use paging::AddressSpace;
use partition::{Partition, PartitionError};
use pci::Pci;
use thiserror::Error;

use crate::smbios::{MemoryError, MemoryPublication};

/// Installs every legal controller port aperture before vCPU attachment.
///
/// Does nothing when DIMM spoofing is disabled.
pub fn intercept(partition: &mut Partition, pci: &Pci) {
    if !config::DIMM {
        return;
    }
    for function in pci.topology().functions() {
        if let Some(profile) =
            Profile::select(function.vendor(), function.device(), function.revision())
        {
            for range in service::ranges(profile) {
                partition.intercept_ports(range);
            }
        }
    }
}

/// Prepares and publishes the complete DIMM identity during BSP bring-up.
///
/// Leaves controllers and memory-device records untouched when DIMM spoofing
/// is disabled.
///
/// # Errors
///
/// Reports unsupported or busy hardware, incomplete inventory or table binding,
/// and failure to prepare the memory and register interception resources.
pub fn activate(
    space: &mut AddressSpace,
    partition: &Partition,
    handoff: &Handoff,
    pci: &Pci,
) -> Result<(), Error> {
    if !config::DIMM {
        return Ok(());
    }
    let mut physical = Physical::discover(space, pci)?;
    if physical.is_empty() {
        info!("dimm: no enabled AMD SMBus controller");
        return Ok(());
    }
    let prepared = prepare(space, partition, handoff, &mut physical);
    let (tables, transports, modules) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            release_physical(space, physical);
            return Err(error);
        }
    };
    let owners = own(space, physical, transports)?;
    let mut change = tables.change();
    for owner in &owners {
        match partition.interpose(space, owner.regions()) {
            Ok(owed) => change = change.and(owed),
            Err(error) => {
                release_owners(space, owners);
                return Err(error.into());
            }
        }
    }
    if let Err(error) = partition.barrier(change) {
        release_owners(space, owners);
        return Err(error.into());
    }
    let controllers = owners.len();
    service::install(owners)?;
    tables.commit();
    info!("dimm: {modules} module identities active through {controllers} AMD controllers");
    Ok(())
}

/// Why DIMM identity publication was left inactive.
#[derive(Debug, Error)]
pub enum Error {
    /// Physical controller discovery or cleanup failed.
    #[error(transparent)]
    Hardware(#[from] HardwareError),
    /// The live SPD inventory could not be established and restored.
    #[error(transparent)]
    Probe(#[from] ProbeError),
    /// A physical SPD snapshot has an unsupported layout.
    #[error(transparent)]
    Spd(#[from] SpdError),
    /// The replacement identity mapping is ambiguous or incomplete.
    #[error(transparent)]
    Identity(#[from] IdentityError),
    /// A live transport cannot be initialized from the snapshot.
    #[error(transparent)]
    Transport(#[from] TransportError),
    /// Register mediation could not be prepared.
    #[error(transparent)]
    Service(#[from] ServiceError),
    /// The guest's complete SMBIOS view could not be prepared.
    #[error(transparent)]
    Tables(#[from] MemoryError),
    /// Register aliases or replacement table pages could not be described.
    #[error(transparent)]
    Partition(#[from] PartitionError),
}

fn prepare(
    space: &mut AddressSpace,
    partition: &Partition,
    handoff: &Handoff,
    controllers: &mut [Physical],
) -> Result<(MemoryPublication, Vec<Vec<Transport>>, usize), Error> {
    let mut snapshots = Vec::new();
    for controller in controllers.iter_mut() {
        snapshots.extend(controller.probe()?);
    }
    let spds = snapshots
        .iter()
        .map(Snapshot::spd)
        .collect::<Result<Vec<_>, _>>()?;
    let identities = Identities::new(&spds, &config::serial_seed())?;
    let mut transports = Vec::with_capacity(controllers.len());
    for controller in controllers {
        let descriptor = controller.descriptor();
        let mut routes = Vec::with_capacity(usize::from(descriptor.profile.buses()));
        for route in 0..descriptor.profile.buses() {
            let mut endpoints = Vec::new();
            let mut page = 0;
            for (snapshot, identity) in snapshots.iter().zip(identities.modules()) {
                if snapshot.endpoint.controller != descriptor.function.address()
                    || snapshot.endpoint.engine != Engine::Main
                    || snapshot.endpoint.route != route
                {
                    continue;
                }
                page = snapshot.ddr4_page.unwrap_or(page);
                endpoints.push(Endpoint::new(
                    snapshot.endpoint.address,
                    identity.spd(),
                    identity.replacement(),
                    snapshot.pointer,
                    snapshot.ddr5_mr11.unwrap_or(0),
                    snapshot.ddr5_mr18.unwrap_or(0),
                )?);
            }
            routes.push(Transport::new(page, endpoints)?);
        }
        transports.push(routes);
    }
    let tables = MemoryPublication::prepare(space, partition, handoff, &identities)?;
    Ok((tables, transports, snapshots.len()))
}

fn own(
    space: &mut AddressSpace,
    physical: Vec<Physical>,
    transports: Vec<Vec<Transport>>,
) -> Result<Vec<Arc<Owned>>, Error> {
    let mut owners = Vec::with_capacity(physical.len());
    let mut pending = physical.into_iter().zip(transports);
    while let Some((physical, routes)) = pending.next() {
        match Owned::new(physical, routes) {
            Ok(owner) => owners.push(owner),
            Err((physical, error)) => {
                release_physical(
                    space,
                    core::iter::once(*physical).chain(pending.map(|pair| pair.0)),
                );
                release_owners(space, owners);
                return Err(error.into());
            }
        }
    }
    Ok(owners)
}

fn release_physical(space: &mut AddressSpace, physical: impl IntoIterator<Item = Physical>) {
    for controller in physical {
        if let Err(error) = controller.release(space) {
            warn!("dimm: controller mapping could not be released: {error}");
        }
    }
}

fn release_owners(space: &mut AddressSpace, owners: Vec<Arc<Owned>>) {
    for owner in owners {
        if let Err(error) = owner.release(space) {
            warn!("dimm: inactive controller mapping retained: {error}");
        }
    }
}
