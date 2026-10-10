<<<OLD
use crate::{
    NestedError,
    events::Interrupted,
===
use crate::{
    NestedError,
    events::{Gate, Interrupted, Request},
>>>
<<<OLD
    /// The global interrupt flag of a guest's guest that sets and clears its
    /// own with instructions the guest leaves to this hypervisor.
    gif: bool,
    /// Whether the interrupt the guest requested for its guest is held back
    /// out of the block because that flag is clear: the processor would
    /// deliver it whatever the flag says.
    parked: bool,
===
    /// The global interrupt flag of a guest's guest that sets and clears its
    /// own with instructions the guest leaves to this hypervisor.
    gif: bool,
    /// The interrupt the guest requested for its guest, while it is held out
    /// of the block: because that flag is clear, and the processor would
    /// deliver it whatever the flag says, or because this hypervisor's window
    /// has the block's virtual interrupt.
    request: Option<Request>,
    /// Whether the block's virtual interrupt is this hypervisor's window,
    /// armed to be told when the guest's guest can be interrupted.
    window: bool,
    /// When an interrupt of the guest's own counts while its guest runs.
    gate: Gate,
>>>
<<<OLD
            gif: true,
            parked: false,
            msrpm12: PhysAddr::zero(),
===
            gif: true,
            request: None,
            window: false,
            gate: Gate::Closed,
            msrpm12: PhysAddr::zero(),
>>>
<<<OLD
    /// Starts a run of the guest's guest whose block injects `injected`.
    ///
    /// The block the guest wrote has the extension's enable bit set, because
    /// the processor refuses one without it — so that is what its guest sees
    /// at first.
    pub fn begin(&mut self, injected: Event) {
        self.svme = true;
        self.injected = injected.valid().then_some(injected);
        self.interrupted = None;
        self.gif = true;
        self.parked = false;
    }
===
    /// Starts a run of the guest's guest whose block injects `injected`, the
    /// guest's own interrupts counting while it runs as `gate` says.
    ///
    /// The block the guest wrote has the extension's enable bit set, because
    /// the processor refuses one without it — so that is what its guest sees
    /// at first.
    pub fn begin(&mut self, injected: Event, gate: Gate) {
        self.svme = true;
        self.injected = injected.valid().then_some(injected);
        self.interrupted = None;
        self.gif = true;
        self.request = None;
        self.window = false;
        self.gate = gate;
    }
>>>
<<<OLD
    /// Whether the guest's request for an interrupt in its guest is held back.
    #[must_use]
    pub const fn parked(&self) -> bool {
        self.parked
    }

    /// Holds the request back, or lets it go.
    pub const fn set_parked(&mut self, parked: bool) {
        self.parked = parked;
    }
===
    /// Whether the guest's request for an interrupt in its guest is held back
    /// because its guest's global interrupt flag is clear.
    #[must_use]
    pub const fn parked(&self) -> bool {
        self.request.is_some() && !self.gif
    }

    /// The guest's request for an interrupt in its guest, while it is held
    /// out of the block.
    #[must_use]
    pub const fn request(&self) -> Option<Request> {
        self.request
    }

    /// Records the request as held out of the block, or as back in it.
    pub const fn set_request(&mut self, request: Option<Request>) {
        self.request = request;
    }

    /// Whether this hypervisor's window has the block's virtual interrupt.
    #[must_use]
    pub const fn window(&self) -> bool {
        self.window
    }

    /// Records the window as armed, or as withdrawn.
    pub const fn set_window(&mut self, window: bool) {
        self.window = window;
    }

    /// When an interrupt of the guest's own counts while its guest runs.
    #[must_use]
    pub const fn gate(&self) -> Gate {
        self.gate
    }
>>>
