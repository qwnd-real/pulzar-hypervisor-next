import sys

def edit(path, pairs):
    s = open(path, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            sys.exit(f'{path}: {s.count(old)} matches for {old[:120]!r}')
        s = s.replace(old, new)
    open(path, 'w', encoding='utf-8', newline='').write(s)
    print(path, len(pairs))

edit('crates/vlapic/src/registers/startup.rs', [
("""    /// Takes the page this processor has been given, if it is waiting and has
    /// one, and starts running.""",
"""    /// Drops the INIT this processor has been sent and not yet applied,
    /// without the reset it asks for, answering whether there was one.
    ///
    /// For a processor whose guest turns an INIT into an exception instead: it
    /// goes on running, so a start-up page the INIT carried is dropped with it,
    /// as a processor that was never reset refuses one. One step, so an INIT
    /// that lands after this is one the next exit boundary applies.
    pub(crate) fn redirected(&self) -> bool {
        self.0
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |bits| {
                matches!(Phase::from_bits(bits), Phase::InitRequested(_))
                    .then_some(Phase::Running.bits())
            })
            .is_ok()
    }

    /// Takes the page this processor has been given, if it is waiting and has
    /// one, and starts running."""),
])

edit('crates/vlapic/src/lifecycle/mod.rs', [
("""/// Whether this processor's guest is running, rather than reset and waiting to
/// be started again.""",
"""/// Drops the INIT this processor's guest has been sent and this processor has
/// not applied yet, without resetting anything — answering whether there was
/// one.
///
/// For a guest that turns an INIT into an exception rather than a reset, which
/// a hypervisor may ask its processor to do: the guest takes the exception and
/// goes on running, so nothing the reset would have discarded is discarded.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn redirect_init() -> Result<bool, VlapicError> {
    current().map(|vlapic| vlapic.startup().redirected())
}

/// Whether this processor's guest is running, rather than reset and waiting to
/// be started again."""),
])

edit('crates/vlapic/src/lib.rs', [
("""    lifecycle::{arrival::arrived, hold, running, settle, settle::Resumption},""",
"""    lifecycle::{arrival::arrived, hold, redirect_init, running, settle, settle::Resumption},"""),
])
