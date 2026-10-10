<<<OLD
//! # The permission maps
//!
//! Each slot has a register permission map of its own, composed at every
//! entry out of the guest's map and what this hypervisor intercepts for the
//! guest ([`crate::permissions`]). The guest's port permission map is handed
//! to the processor as it is wherever it is ordinary memory of the guest's,
//! because nothing of this hypervisor's goes in it — and an edit the guest
//! makes to it then takes effect as on a machine of its own. Where it is not,
//! what the guest would read there is copied into pages the slot has for it.
===
//! # The permission maps
//!
//! Each slot has a register permission map of its own, composed out of the
//! guest's map and what this hypervisor intercepts for the guest
//! ([`crate::permissions`]). The guest's port permission map is handed to the
//! processor as it is wherever it is ordinary memory of the guest's, because
//! nothing of this hypervisor's goes in it — and an edit the guest makes to it
//! then takes effect as on a machine of its own. Where it is not, what the
//! guest would read there is copied into pages the slot has for it.
//!
//! Composing a register map reads two pages of the guest's and writes two,
//! which is more than the rest of an entry costs together, so the maps are
//! built again only when building them would give something else. The pages
//! of the guest's register map are held for what they say, which makes every
//! write to them reported ([`npt::nested`]), and the maps a slot built are
//! kept with the count of those writes and of what the guest's memory has
//! been made stricter in: while both read the same, the guest names the same
//! maps, and its port map was found where it can be handed over as it is, the
//! maps are what they were. A copied port map is copied again at every entry,
//! because nothing reports a change to what was copied. What a slot holds
//! outlasts the block of the guest's it was built for, because what it
//! depends on is the guest's maps alone — and a guest's blocks often share
//! them.
>>>
<<<OLD
use memory::MemoryError;
use paging::{DirectMap, Frames};
use partition::Partition;
===
use memory::MemoryError;
use npt::nested::Held;
use paging::{DirectMap, Frames};
use partition::Partition;
>>>
<<<OLD
use crate::{
    NestedError,
    events::{Gate, Intercepted, Interrupted, Request, Virtualized},
    permissions::{MsrMap, compose},
===
use crate::{
    NestedError, compose,
    events::{Gate, Intercepted, Interrupted, Request, Virtualized},
    permissions::{self, MsrMap},
>>>
<<<OLD
    /// The identifier the guest last entered its guest with in this slot
    /// with nested paging of its own: a guest moving its guest to another
    /// one is flushing that guest's translations.
    asid12: Option<u32>,
}
===
    /// The identifier the guest last entered its guest with in this slot
    /// with nested paging of its own: a guest moving its guest to another
    /// one is flushing that guest's translations.
    asid12: Option<u32>,
    /// The permission maps the slot last built, while they can be kept.
    built: Option<Built>,
    /// The pages of the guest's register permission map the slot holds for
    /// what they say.
    held: [Option<PhysAddr>; MSRPM_PAGES],
}

/// The permission maps a slot built, and what decides whether building them
/// again would give the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Built {
    /// The guest's register permission map they were composed out of, or
    /// `None` where the guest intercepted no register.
    msr12: Option<PhysAddr>,
    /// The guest's port permission map, or `None` where the guest intercepted
    /// no port.
    io12: Option<PhysAddr>,
    /// The maps.
    maps: Maps,
    /// [`Partition::tightened`] before the guest's maps were looked up.
    tightened: u64,
    /// [`Composing::rewritten`] before the guest's register map was read.
    ///
    /// [`Composing::rewritten`]: partition::Composing::rewritten
    rewritten: u64,
}
>>>
<<<OLD
            msrpm12: PhysAddr::zero(),
            paging: None,
            asid12: None,
        }; SLOTS];
===
            msrpm12: PhysAddr::zero(),
            paging: None,
            asid12: None,
            built: None,
            held: [None; MSRPM_PAGES],
        }; SLOTS];
>>>
<<<OLD
    /// Makes every slot forget the block of the guest's it was built from,
    /// and let go of the tree of composed tables it held.
    ///
    /// What a guest that can no longer have any guest running is owed: none of
    /// its blocks is to be believed any more.
    pub fn forget(&mut self, vcpu: &mut Vcpu, partition: &Partition) {
        for slot in &mut self.slots {
            slot.empty(vcpu, partition);
        }
    }
===
    /// Makes every slot forget the block of the guest's it was built from,
    /// and let go of the tree of composed tables it held and of the pages of
    /// the guest's it held for what they say.
    ///
    /// What a guest that can no longer have any guest running is owed: none of
    /// its blocks is to be believed any more, and its memory is about to be
    /// put to whatever it starts over with.
    pub fn forget(&mut self, vcpu: &mut Vcpu, partition: &Partition) {
        for slot in &mut self.slots {
            slot.empty(vcpu, partition);
            slot.built = None;
            slot.watch(partition, None);
        }
    }
>>>
<<<OLD
    /// The permission maps a guest's guest with `control` runs with in this
    /// slot, built afresh: the register map out of the guest's and `l0`, the
    /// registers this hypervisor intercepts for the guest; the port map the
    /// guest's own, or a copy of what it would read there.
    ///
    /// The guest's maps are read the way the guest's own access would read
    /// them, so a page that is not ordinary memory of the guest's reads as
    /// zeroes.
    ///
    /// # Errors
    ///
    /// [`NestedError`] if the guest's memory or the slot's pages could not be
    /// reached.
    pub fn maps(
        &mut self,
        window: DirectMap,
        partition: &Partition,
        control: &ControlArea,
        l0: &MsrMap,
    ) -> Result<Maps, NestedError> {
        self.msrpm12 = page(control.msr_permissions);
        let mut msr = window.ptr::<MsrMap>(self.msrpm)?;
        // SAFETY: the two pages were allocated to this slot when it was made
        // and are never handed to anything else, and nothing else of this
        // hypervisor's reaches them. The processor reads them only while it
        // runs the slot's block, which it is not doing while its processor is
        // here.
        let msr = unsafe { msr.as_mut() };
        if control.intercept_1.contains(Intercepts1::MSR_PROT) {
            read_pages(partition, self.msrpm12, msr)?;
        } else {
            msr.fill(0);
        }
        compose(msr, l0);
        let io = if !control.intercept_1.contains(Intercepts1::IOIO_PROT) {
            0
        } else if let Some(host) = ordinary_run(partition, page(control.io_permissions))? {
            host.as_u64()
        } else {
            let mut copy = window.ptr::<[u8; IOPM_BYTES]>(self.iopm)?;
            // SAFETY: as for the register map, for the pages this slot has for
            // a copy of the guest's port map.
            let copy = unsafe { copy.as_mut() };
            read_pages(partition, page(control.io_permissions), copy)?;
            self.iopm.as_u64()
        };
        Ok(Maps {
            msr: self.msrpm,
            io,
        })
    }
}
===
    /// The permission maps a guest's guest with `control` runs with in this
    /// slot: the register map out of the guest's and `l0`, the registers this
    /// hypervisor intercepts for the guest; the port map the guest's own, or a
    /// copy of what it would read there.
    ///
    /// The maps the slot last built where building them again would give the
    /// same, and built afresh otherwise.
    ///
    /// # Errors
    ///
    /// [`NestedError`] if the guest's memory or the slot's pages could not be
    /// reached.
    pub fn maps(
        &mut self,
        window: DirectMap,
        partition: &Partition,
        control: &ControlArea,
        l0: &MsrMap,
    ) -> Result<Maps, NestedError> {
        self.msrpm12 = page(control.msr_permissions);
        let msr12 = control
            .intercept_1
            .contains(Intercepts1::MSR_PROT)
            .then_some(self.msrpm12);
        let io12 = control
            .intercept_1
            .contains(Intercepts1::IOIO_PROT)
            .then(|| page(control.io_permissions));
        if let Some(built) = self.built
            && built.msr12 == msr12
            && built.io12 == io12
            && built.tightened == partition.tightened()
            && (msr12.is_none() || Some(built.rewritten) == rewritten(partition))
        {
            return Ok(built.maps);
        }
        self.build(window, partition, msr12, io12, l0)
    }

    /// Builds the permission maps out of the guest's register map at `msr12`
    /// and port map at `io12`, where the guest intercepts any register or
    /// port, and `l0`; and keeps them where they can be.
    ///
    /// The guest's maps are read the way the guest's own access would read
    /// them, so a page that is not ordinary memory of the guest's reads as
    /// zeroes — which nothing reports a change to, so a map read from one is
    /// not kept.
    fn build(
        &mut self,
        window: DirectMap,
        partition: &Partition,
        msr12: Option<PhysAddr>,
        io12: Option<PhysAddr>,
        l0: &MsrMap,
    ) -> Result<Maps, NestedError> {
        self.built = None;
        let watched = self.watch(partition, msr12);
        // Both before anything is read: a change made while it is being read
        // leaves what is kept looking stale rather than current.
        let tightened = partition.tightened();
        let rewritten = rewritten(partition);
        let mut msr = window.ptr::<MsrMap>(self.msrpm)?;
        // SAFETY: the two pages were allocated to this slot when it was made
        // and are never handed to anything else, and nothing else of this
        // hypervisor's reaches them. The processor reads them only while it
        // runs the slot's block, which it is not doing while its processor is
        // here.
        let msr = unsafe { msr.as_mut() };
        match msr12 {
            Some(base) => read_pages(partition, base, msr)?,
            None => msr.fill(0),
        }
        permissions::compose(msr, l0);
        let (io, direct) = match io12 {
            None => (0, true),
            Some(base) => match ordinary_run(partition, base)? {
                Some(host) => (host.as_u64(), true),
                None => {
                    let mut copy = window.ptr::<[u8; IOPM_BYTES]>(self.iopm)?;
                    // SAFETY: as for the register map, for the pages this
                    // slot has for a copy of the guest's port map.
                    let copy = unsafe { copy.as_mut() };
                    read_pages(partition, base, copy)?;
                    (self.iopm.as_u64(), false)
                }
            },
        };
        let maps = Maps {
            msr: self.msrpm,
            io,
        };
        if let Some(rewritten) = rewritten
            && direct
            && (msr12.is_none() || watched)
        {
            self.built = Some(Built {
                msr12,
                io12,
                maps,
                tightened,
                rewritten,
            });
        }
        Ok(maps)
    }

    /// Holds the pages of the guest's register permission map at `msr12` for
    /// what they say, and lets go of those the slot held before; answers
    /// whether every write to them is reported from here on.
    ///
    /// The new pages are held before the old are let go of, so that a page
    /// both name is never given back in between — which would make watching
    /// it again cost a barrier. Watching a page that has only just begun is in
    /// force on the processors that entered the guest since, so the barrier
    /// that makes it so everywhere is passed here, once for every page
    /// pending.
    fn watch(&mut self, partition: &Partition, msr12: Option<PhysAddr>) -> bool {
        let Some(composing) = partition.composing() else {
            return false;
        };
        let mut held = [None; MSRPM_PAGES];
        let mut everywhere = msr12.is_some();
        let mut pending = false;
        if let Some(base) = msr12 {
            for (held, offset) in held.iter_mut().zip((0..).step_by(PAGE_BYTES)) {
                let page = base + offset;
                match composing.hold(page) {
                    Some(Held::Everywhere) => *held = Some(page),
                    Some(Held::Pending) => {
                        *held = Some(page);
                        pending = true;
                    }
                    None => everywhere = false,
                }
            }
        }
        for page in core::mem::replace(&mut self.held, held)
            .into_iter()
            .flatten()
        {
            composing.unhold(page);
        }
        if everywhere && pending {
            everywhere = composing.settle_pending(compose::keeps).is_ok();
        }
        everywhere
    }
}
>>>
<<<OLD
/// The order of the run of pages a register permission map takes.
const MSRPM_ORDER: usize = 1;
===
/// How many writes have been reported to the guest's pages held for what they
/// say, or `None` for a guest with nothing to hold them, whose maps are never
/// kept.
fn rewritten(partition: &Partition) -> Option<u64> {
    partition
        .composing()
        .map(|composing| composing.rewritten())
}

/// The order of the run of pages a register permission map takes.
const MSRPM_ORDER: usize = 1;

/// The pages a register permission map takes.
const MSRPM_PAGES: usize = 1 << MSRPM_ORDER;
>>>
