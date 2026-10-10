import re
def edit(path, pairs):
    s = open(path, encoding='utf-8').read()
    for old, new in pairs:
        n = s.count(old)
        if n != 1:
            raise SystemExit(f"{path}: {n} matches for {old[:80]!r}")
        s = s.replace(old, new)
    open(path, 'w', encoding='utf-8', newline='').write(s)
    print(path, len(pairs))

edit('crates/vlapic/src/registers/mod.rs', [(
"""    away: AtomicBool,
    nmi: AtomicU8,
""",
"""    away: AtomicBool,
    /// How many times something has happened that may have given this
    /// controller an interrupt its guest would take where it had none:
    /// a request accepted, a request the hardware put in the backing page
    /// and woke the owner for, or a register written.
    ///
    /// What lets the owner skip a look at the register file that a previous
    /// look already answered with nothing: while this reads what it read
    /// then, and the guest has not run since, nothing has arrived and nothing
    /// that holds an interrupt back has moved. Advanced after whatever it
    /// counts and before the sender reads [`Vlapic::away`], sequentially
    /// consistent on both sides, so the owner that misses an advance is one
    /// the sender sees away and interrupts — the handshake the request
    /// register itself takes part in.
    news: AtomicU32,
    nmi: AtomicU8,
""")])

edit('crates/vlapic/src/registers/file.rs', [(
"""            away: AtomicBool::new(false),
            nmi: AtomicU8::new(0),
""",
"""            away: AtomicBool::new(false),
            news: AtomicU32::new(0),
            nmi: AtomicU8::new(0),
""")])

edit('crates/vlapic/src/registers/interrupts.rs', [(
"""            let coalesced = self.request.set(vector);
            if self.epoch.load(Ordering::SeqCst) == epoch {
                return if coalesced {
                    Accepted::Coalesced
                } else {
                    Accepted::Requested
                };
            }
""",
"""            let coalesced = self.request.set(vector);
            if self.epoch.load(Ordering::SeqCst) == epoch {
                // A request already there was counted when it was made.
                return if coalesced {
                    Accepted::Coalesced
                } else {
                    self.heard();
                    Accepted::Requested
                };
            }
"""), (
"""    /// What this controller has for its guest, left where it is.
    ///
    /// Deliberately does not consume anything.""",
"""    /// Counts something that may have given this controller an interrupt its
    /// guest would take where it had none — see [`Vlapic::news`].
    pub(crate) fn heard(&self) {
        self.news.fetch_add(1, Ordering::SeqCst);
    }

    /// How many times something has happened that may have given this
    /// controller an interrupt its guest would take where it had none.
    ///
    /// Sequentially consistent, as the load half of the handshake the count
    /// takes part in.
    pub(crate) fn news(&self) -> u32 {
        self.news.load(Ordering::SeqCst)
    }

    /// What this controller has for its guest, left where it is.
    ///
    /// Deliberately does not consume anything.""")])

edit('crates/vlapic/src/face/dispatch.rs', [(
"""pub(crate) fn write(vlapic: &Vlapic, register: Register, value: u32) -> Written {
    match register {""",
"""pub(crate) fn write(vlapic: &Vlapic, register: Register, value: u32) -> Written {
    // Any write may let through an interrupt something held back — the task
    // priority lowered, one in service retired, the controller enabled — and
    // what counts that is cheaper than telling which writes can.
    vlapic.heard();
    match register {""")])

edit('crates/vlapic/src/delivery/avic.rs', [(
"""fn kick(from: &Vlapic, target: &Vlapic) {
    doorbell::interrupt(from, target);""",
"""fn kick(from: &Vlapic, target: &Vlapic) {
    // The hardware put the request in the target's page, where nothing counted
    // it.
    target.heard();
    doorbell::interrupt(from, target);"""), (
"""    let requested = activation::request(vector, trigger)?;
    if !requested {""",
"""    let requested = activation::request(vector, trigger)?;
    if requested {
        vlapic.heard();
    } else {""")])

edit('crates/vlapic/src/machine/exits.rs', [(
"""pub fn set_held_task_priority(accelerated: bool, class: u8) -> Result<(), VlapicError> {
    let vlapic = current()?;
    vlapic.observe_task_priority(class);""",
"""pub fn set_held_task_priority(accelerated: bool, class: u8) -> Result<(), VlapicError> {
    let vlapic = current()?;
    vlapic.heard();
    vlapic.observe_task_priority(class);"""), (
"""/// Records that the guest really has been given `vector`, moving it from
/// requested to in service.""",
"""/// How many times something has happened that may have given this processor's
/// controller an interrupt its guest would take where it had none: a request
/// accepted from anywhere, a request the hardware put in its backing page, or
/// one of its registers written on its guest's behalf.
///
/// What lets this processor skip a [`nominate`] it already made: one that found
/// nothing deliverable while this read some value finds nothing again while
/// this still reads it — so long as the guest has not run in between, because
/// a running guest moves its own task priority and retires its own interrupts
/// without this hearing of it, and a running guest under the acceleration is
/// handed requests by the hardware directly.
///
/// The load half of the same handshake [`nominate`]'s scan takes part in: read
/// after [`set_away`] has said this processor stopped looking, a request this
/// misses is one whose sender sees it away and interrupts it.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn news() -> Result<u32, VlapicError> {
    current().map(Vlapic::news)
}

/// Records that the guest really has been given `vector`, moving it from
/// requested to in service.""")])

edit('crates/vlapic/src/lib.rs', [(
"""            committed, held_task_priority, nominate, observe_task_priority, raise_nmi, set_away,
            set_held_task_priority, take_nmi, task_priority,""",
"""            committed, held_task_priority, news, nominate, observe_task_priority, raise_nmi,
            set_away, set_held_task_priority, take_nmi, task_priority,""")])
