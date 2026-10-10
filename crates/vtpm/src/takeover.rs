//! Taking the machine's TPM over: the moment the TPM of the hypervisor's
//! own becomes the one the guest drives.
//!
//! At the end of firmware's boot services the machine's TPM holds what
//! firmware measured, and nothing has driven it since but firmware. So that
//! is when it is read, over the hypervisor's own driver for it, and the TPM of
//! the hypervisor's own is made the same TPM as far as the operating system
//! can tell: the same banks, the registers' values firmware measured into
//! them, and the hierarchies enabled as the machine's TPM had them, with the
//! platform's authorization one nobody knows. Only then is the interface
//! presented, at the machine's TPM's addresses — each of its pages backed by a
//! frame of the hypervisor's, which the TPM's guest is given in its window and
//! the duty tick polls.
//!
//! # How the presented TPM is started
//!
//! The interface is polled, so a command is seen by its start register and by
//! nothing else. A machine's TPM started through ACPI has the operating system
//! run firmware's start method for every command too — bytecode written for
//! the machine's TPM, which drives the machine's TPM and reaches the
//! interface's registers through the guest's view of them. So once the
//! interface is presented, firmware's TPM2 table is rewritten to say the TPM
//! is started by its start register alone, and the operating system never runs
//! that method. A table that already says so is left as it is.
//!
//! # Failing open
//!
//! Every step before the pages are backed can fail without the guest
//! noticing: it keeps the machine's TPM, which is what a machine without a
//! TPM of the hypervisor's own has, and why is logged. A page that cannot be
//! backed once others are is said loudly too; the interface is served all
//! the same in the pages that are.

use alloc::vec::Vec;

use acpi::StartMethod;
use log::{error, info, warn};
use npt::Change;
use paging::{AddressSpace, CacheType, Protection, as_usize, chunk::FRAME_SIZE};
use partition::Partition;
use spin::Once;
use tpm_guest::layout::request;
use vcpu::Vcpu;
use x86_64::PhysAddr;

use crate::{
    ENCLAVE, VtpmError,
    crb::{Device, geometry::Geometry},
    schedule,
};

/// The interface, once presented.
static DEVICE: Once<Device> = Once::new();

/// Takes the machine's TPM over for `partition`, the TPM's guest running on
/// the processor `on` runs on for what that asks of it.
///
/// Once, at the end of firmware's boot services, on the one processor
/// running, with the guest stopped where it made the call: nothing else may
/// drive the machine's TPM while it is read, and nothing may run the TPM's
/// guest while it is asked for what makes it the machine's.
///
/// # Errors
///
/// [`VtpmError::NotStarted`] if the TPM of the hypervisor's own was not
/// started, [`VtpmError::NoTpm`] if firmware describes no TPM,
/// [`VtpmError::Acpi`] or [`VtpmError::Tpm`] if the machine's TPM could not be
/// read, [`VtpmError::Geometry`] if it is where it cannot be presented, any
/// error of [`Enclave::ask`](crate::Enclave::ask) if the TPM's guest did not
/// take what was read, [`VtpmError::Deadline`] if the interface could not be
/// polled, or what describing the memory failed with. Each of those leaves
/// the guest the machine's TPM, but for [`VtpmError::Partition`] once a page
/// is backed, which leaves the interface served in the pages that are.
pub fn take_over(partition: &'static Partition, on: &Vcpu) -> Result<(), VtpmError> {
    let enclave = ENCLAVE.get().ok_or(VtpmError::NotStarted)?;
    let tpm2 = acpi::tpm2()?.ok_or(VtpmError::NoTpm)?;
    let (layout, measurements) = tpm::read(&tpm2)?;
    let geometry = Geometry::of(&layout)?;
    // SAFETY: every processor of the image built with the TPM enabled extended
    // state before it first entered its guest, and the TPM exists only in that
    // image — so this one did, as the one that started the TPM.
    unsafe {
        enclave.ask(on, request::ALLOCATE_PCRS, measurements.allocation())?;
        for read in measurements.reads() {
            enclave.ask(on, request::IMPORT_PCRS, read)?;
        }
        enclave.ask(
            on,
            request::LOCKDOWN,
            &measurements.startup().bits().to_be_bytes(),
        )?;
    }
    schedule::duty()?;
    let (device, owed, refused) = paging::with(|space| {
        let contents = geometry
            .pages()
            .iter()
            .map(|page| Ok((*page, physical(space, *page)?)))
            .collect::<Result<Vec<_>, VtpmError>>()?;
        let window = space.direct_map();
        let device = Device::new(enclave, geometry, space.frames(), window, |page, into| {
            let (_, bytes) =
                contents
                    .iter()
                    .find(|(at, _)| *at == page)
                    .ok_or(VtpmError::Unreachable {
                        phys: page.as_u64(),
                    })?;
            into.copy_from_slice(bytes);
            Ok(())
        })?;
        enclave.reveal(space.frames(), device.frames())?;
        let device = DEVICE.call_once(|| device);
        let mut owed = Change::None;
        let mut refused = None;
        for (page, frame) in device.geometry().pages().iter().zip(device.frames()) {
            match partition.back(space, *page, *frame) {
                Ok(change) => owed = owed.and(change),
                Err(error) => {
                    error!(
                        "vtpm: the TPM's page at {:#x} could not be backed: {error}",
                        page.as_u64()
                    );
                    refused.get_or_insert(error);
                }
            }
        }
        Ok::<_, VtpmError>((device, owed, refused))
    })??;
    let paid = partition.barrier(owed);
    schedule::watch(device);
    paid?;
    if let Some(error) = refused {
        return Err(error.into());
    }
    let geometry = device.geometry();
    info!(
        "vtpm: the TPM is presented over {} pages from {:#x}, {}, command buffer {} bytes at {:#x}, response buffer {} bytes at {:#x}",
        geometry.pages().len(),
        geometry.pages().first().map_or(0, |page| page.as_u64()),
        if geometry.localities().is_some() {
            "with five localities, locality 0 served"
        } else {
            "a control area alone"
        },
        geometry.command().size,
        geometry.command().at.as_u64(),
        geometry.response().size,
        geometry.response().at.as_u64(),
    );
    restart(tpm2.start_method());
    Ok(())
}

/// Rewrites firmware's TPM2 table, which says the machine's TPM is started by
/// `method`, to say the TPM is started by its start register alone, where it
/// says it is started through ACPI.
///
/// Not fatal: the interface is presented either way, and a table left as it
/// was is said loudly, since commands its start method alone starts are never
/// seen.
fn restart(method: StartMethod) {
    if !matches!(method, StartMethod::Acpi | StartMethod::CrbAcpi) {
        return;
    }
    // SAFETY: the host maps every table it hands uACPI writable — through the
    // direct map, or through a mapping of its own that permits writes — and
    // this runs on the one processor running, with the guest stopped where it
    // made the call, so nothing else reads or writes the table meanwhile.
    match unsafe { acpi::set_start_method(StartMethod::Crb) } {
        Ok(_) => info!(
            "vtpm: firmware's TPM2 table said {method}, and now says {}",
            StartMethod::Crb
        ),
        Err(error) => warn!(
            "vtpm: firmware's TPM2 table still says {method}, so commands started through \
             acpi alone are not seen: {error}"
        ),
    }
}

/// What the machine's page at `page` holds, read a word at a time through a
/// mapping of its own that reaches the device itself.
///
/// # Errors
///
/// [`VtpmError::Paging`] if the page could not be mapped.
fn physical(space: &mut AddressSpace, page: PhysAddr) -> Result<Vec<u8>, VtpmError> {
    // SAFETY: the page is one of the machine's TPM's, which the TPM2 table or
    // the TPM's own control area names, and which nothing else maps for a
    // purpose of its own; it is only read, uncached, as the TPM's driver reads
    // it, and the mapping is given back below before anything else is mapped.
    let mapping =
        unsafe { space.map_physical(page, FRAME_SIZE, Protection::ReadOnly, CacheType::Uncached) }?;
    let words = mapping.addr().as_ptr::<u32>();
    let bytes = (0..as_usize(FRAME_SIZE) / 4)
        .flat_map(|index| {
            // SAFETY: the mapping covers the whole page from its first byte, so
            // every word of it is inside, aligned.
            unsafe { words.add(index).read_volatile() }.to_le_bytes()
        })
        .collect();
    // SAFETY: the mapping is this function's alone, and no pointer into it
    // outlives the reads above.
    unsafe { space.unmap(mapping) }?;
    Ok(bytes)
}
