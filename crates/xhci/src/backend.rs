//! What the layer stands on: a controller's registers and memory of its own
//! that the controller reaches.
//!
//! The machine's controller is reached through [`Hc`] and its memory carved
//! from the reserved chunk as a [`DmaArena`]; host tests put a simulated
//! controller and memory it reaches in their place.

use crate::{
    arena::{ArenaError, Class, DmaArena, HostDma, Quiescence},
    hc::{Capabilities, Geometry, Hc, HcError},
    layout::{
        CommandRingControl, CommandRingControlWrite, Config, DeviceContextBaseAddressArrayPointer,
        Doorbell, EventRingDequeuePointer, EventRingDequeuePointerWrite,
        EventRingSegmentTableBaseAddress, EventRingSegmentTableSize, InterrupterManagement,
        InterrupterManagementWrite, InterrupterModeration, InterrupterTarget, PortStatusControl,
        UsbCommand, UsbStatus, UsbStatusClear,
    },
    ring::RingMemory,
};

/// A controller's registers, as the layer reaches them: each register it
/// reads or writes by name, as [`Hc`] has them.
pub trait Registers {
    /// The capability registers, read once.
    fn capabilities(&self) -> &Capabilities;

    /// Where the register sets lie and how many there are.
    fn geometry(&self) -> &Geometry;

    /// USBCMD.
    fn usbcmd(&self) -> UsbCommand;

    /// Writes USBCMD.
    fn set_usbcmd(&self, value: UsbCommand);

    /// USBSTS.
    fn usbsts(&self) -> UsbStatus;

    /// Writes USBSTS, clearing the bits `value` sets.
    fn clear_usbsts(&self, value: UsbStatusClear);

    /// CRCR.
    fn crcr(&self) -> CommandRingControl;

    /// Writes CRCR.
    fn set_crcr(&self, value: CommandRingControlWrite);

    /// DCBAAP.
    fn dcbaap(&self) -> DeviceContextBaseAddressArrayPointer;

    /// Writes DCBAAP.
    fn set_dcbaap(&self, value: DeviceContextBaseAddressArrayPointer);

    /// CONFIG.
    fn config(&self) -> Config;

    /// PORTSC of `port`, numbered from 1.
    ///
    /// # Errors
    ///
    /// [`HcError::NoSuchPort`] for a port the controller does not have.
    fn portsc(&self, port: u8) -> Result<PortStatusControl, HcError>;

    /// IMAN of interrupter `index`.
    ///
    /// # Errors
    ///
    /// [`HcError::NoSuchInterrupter`] for an interrupter the controller does
    /// not have.
    fn iman(&self, index: InterrupterTarget) -> Result<InterrupterManagement, HcError>;

    /// Writes IMAN of interrupter `index`.
    ///
    /// # Errors
    ///
    /// As [`Self::iman`].
    fn set_iman(
        &self,
        index: InterrupterTarget,
        value: InterrupterManagementWrite,
    ) -> Result<(), HcError>;

    /// IMOD of interrupter `index`.
    ///
    /// # Errors
    ///
    /// As [`Self::iman`].
    fn imod(&self, index: InterrupterTarget) -> Result<InterrupterModeration, HcError>;

    /// Writes IMOD of interrupter `index`.
    ///
    /// # Errors
    ///
    /// As [`Self::iman`].
    fn set_imod(
        &self,
        index: InterrupterTarget,
        value: InterrupterModeration,
    ) -> Result<(), HcError>;

    /// ERSTSZ of interrupter `index`.
    ///
    /// # Errors
    ///
    /// As [`Self::iman`].
    fn erstsz(&self, index: InterrupterTarget) -> Result<EventRingSegmentTableSize, HcError>;

    /// Writes ERSTSZ of interrupter `index`.
    ///
    /// # Errors
    ///
    /// As [`Self::iman`].
    fn set_erstsz(
        &self,
        index: InterrupterTarget,
        value: EventRingSegmentTableSize,
    ) -> Result<(), HcError>;

    /// ERSTBA of interrupter `index`.
    ///
    /// # Errors
    ///
    /// As [`Self::iman`].
    fn erstba(&self, index: InterrupterTarget)
    -> Result<EventRingSegmentTableBaseAddress, HcError>;

    /// Writes ERSTBA of interrupter `index`.
    ///
    /// # Errors
    ///
    /// As [`Self::iman`].
    fn set_erstba(
        &self,
        index: InterrupterTarget,
        value: EventRingSegmentTableBaseAddress,
    ) -> Result<(), HcError>;

    /// ERDP of interrupter `index`.
    ///
    /// # Errors
    ///
    /// As [`Self::iman`].
    fn erdp(&self, index: InterrupterTarget) -> Result<EventRingDequeuePointer, HcError>;

    /// Writes ERDP of interrupter `index`.
    ///
    /// # Errors
    ///
    /// As [`Self::iman`].
    fn set_erdp(
        &self,
        index: InterrupterTarget,
        value: EventRingDequeuePointerWrite,
    ) -> Result<(), HcError>;

    /// Rings doorbell `index`, 0 being the Host Controller's.
    ///
    /// # Errors
    ///
    /// [`HcError::NoSuchDoorbell`] for a doorbell the controller does not
    /// have.
    fn ring(&self, index: u8, doorbell: Doorbell) -> Result<(), HcError>;
}

impl Registers for Hc {
    fn capabilities(&self) -> &Capabilities {
        Self::capabilities(self)
    }

    fn geometry(&self) -> &Geometry {
        Self::geometry(self)
    }

    fn usbcmd(&self) -> UsbCommand {
        Self::usbcmd(self)
    }

    fn set_usbcmd(&self, value: UsbCommand) {
        Self::set_usbcmd(self, value);
    }

    fn usbsts(&self) -> UsbStatus {
        Self::usbsts(self)
    }

    fn clear_usbsts(&self, value: UsbStatusClear) {
        Self::clear_usbsts(self, value);
    }

    fn crcr(&self) -> CommandRingControl {
        Self::crcr(self)
    }

    fn set_crcr(&self, value: CommandRingControlWrite) {
        Self::set_crcr(self, value);
    }

    fn dcbaap(&self) -> DeviceContextBaseAddressArrayPointer {
        Self::dcbaap(self)
    }

    fn set_dcbaap(&self, value: DeviceContextBaseAddressArrayPointer) {
        Self::set_dcbaap(self, value);
    }

    fn config(&self) -> Config {
        Self::config(self)
    }

    fn portsc(&self, port: u8) -> Result<PortStatusControl, HcError> {
        Self::portsc(self, port)
    }

    fn iman(&self, index: InterrupterTarget) -> Result<InterrupterManagement, HcError> {
        Self::iman(self, index)
    }

    fn set_iman(
        &self,
        index: InterrupterTarget,
        value: InterrupterManagementWrite,
    ) -> Result<(), HcError> {
        Self::set_iman(self, index, value)
    }

    fn imod(&self, index: InterrupterTarget) -> Result<InterrupterModeration, HcError> {
        Self::imod(self, index)
    }

    fn set_imod(
        &self,
        index: InterrupterTarget,
        value: InterrupterModeration,
    ) -> Result<(), HcError> {
        Self::set_imod(self, index, value)
    }

    fn erstsz(&self, index: InterrupterTarget) -> Result<EventRingSegmentTableSize, HcError> {
        Self::erstsz(self, index)
    }

    fn set_erstsz(
        &self,
        index: InterrupterTarget,
        value: EventRingSegmentTableSize,
    ) -> Result<(), HcError> {
        Self::set_erstsz(self, index, value)
    }

    fn erstba(
        &self,
        index: InterrupterTarget,
    ) -> Result<EventRingSegmentTableBaseAddress, HcError> {
        Self::erstba(self, index)
    }

    fn set_erstba(
        &self,
        index: InterrupterTarget,
        value: EventRingSegmentTableBaseAddress,
    ) -> Result<(), HcError> {
        Self::set_erstba(self, index, value)
    }

    fn erdp(&self, index: InterrupterTarget) -> Result<EventRingDequeuePointer, HcError> {
        Self::erdp(self, index)
    }

    fn set_erdp(
        &self,
        index: InterrupterTarget,
        value: EventRingDequeuePointerWrite,
    ) -> Result<(), HcError> {
        Self::set_erdp(self, index, value)
    }

    fn ring(&self, index: u8, doorbell: Doorbell) -> Result<(), HcError> {
        Self::ring(self, index, doorbell)
    }
}

/// Memory of the layer's own that a controller reaches, handed out by class
/// and taken back once the controller is done with it, as [`DmaArena`] does.
pub trait Arena {
    /// A run of the memory.
    type Memory: RingMemory;

    /// A zeroed run of `class` memory of at least `bytes` bytes.
    ///
    /// # Errors
    ///
    /// As [`DmaArena::alloc`].
    fn alloc(&mut self, class: Class, bytes: u64) -> Result<Self::Memory, ArenaError>;

    /// Takes back `memory`, to be handed out again once `until` has happened.
    fn retire(&mut self, memory: Self::Memory, until: Quiescence);

    /// Hands out again every run retired until something `observed` having
    /// happened implies.
    fn reclaim(&mut self, observed: Quiescence);

    /// Whether every run is free: none handed out, none retired.
    fn is_idle(&self) -> bool;
}

impl Arena for DmaArena {
    type Memory = HostDma;

    fn alloc(&mut self, class: Class, bytes: u64) -> Result<HostDma, ArenaError> {
        Self::alloc(self, class, bytes)
    }

    fn retire(&mut self, memory: HostDma, until: Quiescence) {
        Self::retire(self, memory, until);
    }

    fn reclaim(&mut self, observed: Quiescence) {
        Self::reclaim(self, observed);
    }

    fn is_idle(&self) -> bool {
        Self::is_idle(self)
    }
}
