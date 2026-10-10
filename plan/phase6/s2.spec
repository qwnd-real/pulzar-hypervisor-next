<<<OLD
use svm::{
    CleanBits, ControlArea, Event, PAGE_BYTES, Vmcb,
    intercept::{InterceptBitmap, Intercepts1},
    permissions::{IOPM_BYTES, MAP_ALIGN},
};
===
use svm::{
    CleanBits, ControlArea, Event, PAGE_BYTES, Vmcb, VmcbView,
    intercept::{InterceptBitmap, Intercepts1},
    permissions::{IOPM_BYTES, MAP_ALIGN},
};
>>>
<<<OLD
use crate::{
    NestedError, compose,
    events::{Gate, Intercepted, Interrupted, Request, Virtualized},
    permissions::{self, MsrMap},
===
use crate::{
    NestedError, compose,
    events::{Gate, Intercepted, Interrupted, Request, Virtualized},
    merge,
    permissions::{self, MsrMap},
>>>
<<<OLD
    route: Route,
    block: BlockId,
    vmcb12: Option<Vmcb12>,
===
    route: Route,
    block: BlockId,
    vmcb12: Option<Vmcb12>,
    /// The groups of registers the block holds as the guest's block had them
    /// at the last entry — or as the processor left them at the exit since,
    /// which is what the guest's block was given — and so may keep wherever
    /// the guest says they are unchanged.
    registers: CleanBits,
>>>
<<<OLD
            route: route::compose(InterceptBitmap::EMPTY, Inputs::empty()).route,
            block: BlockId::Primary,
            vmcb12: None,
===
            route: route::compose(InterceptBitmap::EMPTY, Inputs::empty()).route,
            block: BlockId::Primary,
            vmcb12: None,
            registers: CleanBits::empty(),
>>>
<<<OLD
    fn empty(&mut self, vcpu: &mut Vcpu, partition: &Partition) {
        self.vmcb12 = None;
        self.asid12 = None;
===
    fn empty(&mut self, vcpu: &mut Vcpu, partition: &Partition) {
        self.vmcb12 = None;
        self.registers = CleanBits::empty();
        self.asid12 = None;
>>>
<<<OLD
    /// Records that the slot is built from `vmcb12`.
    pub const fn hold(&mut self, vmcb12: Vmcb12) {
        self.vmcb12 = Some(vmcb12);
    }
===
    /// Records that the slot is built from `vmcb12`.
    pub const fn hold(&mut self, vmcb12: Vmcb12) {
        self.vmcb12 = Some(vmcb12);
    }

    /// The groups of registers to read out of the guest's block afresh, for a
    /// block whose clean field is `clean`: every group but those the guest
    /// says are unchanged and the slot's block holds as the guest's had them.
    ///
    /// A guest's guest that cleared its extended feature register's enable
    /// bit has it clear in the guest's block, which the processor refuses to
    /// enter, and set in the slot's, which the processor insists on — so its
    /// control registers are read afresh whatever the guest says.
    #[must_use]
    pub fn stale(&self, clean: CleanBits) -> CleanBits {
        let mut kept = clean.intersection(self.registers);
        if !self.svme {
            kept.remove(CleanBits::CONTROL_REGISTERS);
        }
        merge::REGISTERS.difference(kept)
    }

    /// Records which groups of registers the block holds as the guest's block
    /// had them.
    pub const fn set_registers(&mut self, groups: CleanBits) {
        self.registers = groups;
    }
>>>
<<<OLD
    /// Copies the block's bytes from `offset` on, through `window`.
===
    /// The block, to be read a field at a time through `window`.
    ///
    /// # Errors
    ///
    /// [`NestedError::Paging`] if `window` does not reach it.
    pub fn view(&self, window: DirectMap) -> Result<VmcbView<'static>, NestedError> {
        let block = window.ptr::<Vmcb>(self.host)?;
        // SAFETY: `find` proved the page ordinary memory of the guest's, which
        // the window reaches for as long as this hypervisor runs, and `ptr`
        // proved it aligned for a block and wholly inside the window. The
        // guest may write it meanwhile, which is what the view is for.
        Ok(unsafe { VmcbView::new(block) })
    }

    /// Copies the block's bytes from `offset` on, through `window`.
>>>
