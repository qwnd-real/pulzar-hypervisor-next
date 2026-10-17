//! A lock no interrupt can preempt, and the handoff that lets an interrupt
//! leave work to whoever holds it.
//!
//! The hypervisor takes interrupts while it answers a guest's exits, so the
//! interrupt a controller raises can arrive on the processor that is working
//! on that controller's state. An [`IrqLock`] masks the processor's
//! interrupts for as long as it is held: an interrupt handler never runs on
//! top of a holder on its own processor, and so never waits for a lock that
//! processor will not release.
//!
//! An interrupt handler must not wait for a holder on another processor
//! either. It [signals](IrqLock::signal) its work through a [`Handoff`]
//! instead and takes the lock only if it is free. A [`IrqLock::run`] holder
//! drains the work on release; users of plain guards must arrange another
//! draining entry while [`Handoff::is_pending`] reports work.
//!
//! # Invariants
//!
//! - Interrupts stay masked from before the lock is taken until after it is
//!   released, and come back as they were found.
//! - A signal is never lost: once [`IrqLock::signal`] returns, the work it
//!   signalled has been done, is being done, or remains pending for a draining
//!   entry. Plain guard users must schedule that entry.

use core::{
    ops::{Deref, DerefMut},
    sync::atomic::{AtomicU64, Ordering, fence},
};

use spin::{Mutex, MutexGuard};
#[cfg(not(any(test, feature = "test-support")))]
use x86_64::instructions::interrupts;

#[cfg(any(test, feature = "test-support"))]
use self::simulated as interrupts;

/// The processor's interrupts, masked until this is dropped and then
/// restored as they were found.
struct Masked {
    /// Whether they were enabled.
    were_enabled: bool,
}

impl Masked {
    /// Masks the processor's interrupts.
    fn new() -> Self {
        let were_enabled = interrupts::are_enabled();
        if were_enabled {
            interrupts::disable();
        }
        Self { were_enabled }
    }
}

impl Drop for Masked {
    fn drop(&mut self) {
        if self.were_enabled {
            interrupts::enable();
        }
    }
}

/// A lock held with the processor's interrupts masked.
pub struct IrqLock<T> {
    /// The value it guards.
    value: Mutex<T>,
}

/// The value of an [`IrqLock`], reachable while it is held.
pub struct IrqGuard<'a, T> {
    /// The lock, released first when the guard is dropped: fields are dropped
    /// in the order they are declared.
    guard: MutexGuard<'a, T>,
    /// The interrupts, restored once the lock is released.
    _masked: Masked,
}

impl<T> Deref for IrqGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> DerefMut for IrqGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

/// Work left for the holder of an [`IrqLock`], as a set of bits: what each
/// bit stands for is the lock's user's business.
#[derive(Debug, Default)]
pub struct Handoff {
    /// The work signalled and not taken yet.
    pending: AtomicU64,
}

impl Handoff {
    /// No work left.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pending: AtomicU64::new(0),
        }
    }

    /// Whether signalled work still needs a draining entry. A plain guard
    /// does not drain it on release; its owner must arrange that entry.
    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire) != 0
    }
}

impl<T> IrqLock<T> {
    /// A lock guarding `value`.
    pub const fn new(value: T) -> Self {
        Self {
            value: Mutex::new(value),
        }
    }

    /// Masks interrupts and takes the lock, waiting for it if another
    /// processor holds it.
    pub fn lock(&self) -> IrqGuard<'_, T> {
        let masked = Masked::new();
        IrqGuard {
            guard: self.value.lock(),
            _masked: masked,
        }
    }

    /// Masks interrupts and takes the lock if it is free; else restores the
    /// interrupts and returns `None`.
    pub fn try_lock(&self) -> Option<IrqGuard<'_, T>> {
        let masked = Masked::new();
        self.value.try_lock().map(|guard| IrqGuard {
            guard,
            _masked: masked,
        })
    }

    /// Runs `work` with the lock held; then, the lock released, does the work
    /// signalled through `handoff` meanwhile, by `drain` with the lock held
    /// again, as long as some is left and no one else holds the lock.
    pub fn run<R>(
        &self,
        handoff: &Handoff,
        work: impl FnOnce(&mut T) -> R,
        mut drain: impl FnMut(&mut T, u64),
    ) -> R {
        let result = work(&mut self.lock());
        self.drain(handoff, &mut drain);
        result
    }

    /// From a context that must not wait: leaves `bits` in `handoff`, then
    /// does the work left there by `drain` if the lock is free. Otherwise it
    /// stays pending for a draining holder or an explicitly scheduled entry.
    pub fn signal(&self, handoff: &Handoff, bits: u64, mut drain: impl FnMut(&mut T, u64)) {
        handoff.pending.fetch_or(bits, Ordering::Release);
        self.drain(handoff, &mut drain);
    }

    /// Does the work left in `handoff` while some is left and the lock can be
    /// taken without waiting.
    ///
    /// The release of the lock and the look at `handoff` that follows it, on
    /// one side, and the signal and the attempt to take the lock, on the
    /// other, are each ordered by a sequentially consistent fence: without
    /// them a processor may see the work as not left while the signaller sees
    /// the lock as still held, and the work would be lost.
    fn drain(&self, handoff: &Handoff, drain: &mut impl FnMut(&mut T, u64)) {
        loop {
            fence(Ordering::SeqCst);
            if handoff.pending.load(Ordering::Acquire) == 0 {
                return;
            }
            let Some(mut guard) = self.try_lock() else {
                return;
            };
            let bits = handoff.pending.swap(0, Ordering::Acquire);
            if bits != 0 {
                drain(&mut guard, bits);
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
mod simulated {
    //! The processor's interrupt flag as host tests see it: one flag per
    //! thread, each thread standing for a processor, and interrupts that
    //! arrive while it is clear held until it is set again, as a processor
    //! holds them.

    use alloc::{boxed::Box, vec::Vec};
    use core::cell::{Cell, RefCell};

    std::thread_local! {
        /// Whether this processor takes interrupts.
        static ENABLED: Cell<bool> = const { Cell::new(true) };
        /// Interrupts that arrived while it did not.
        static HELD: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
    }

    /// Whether this processor takes interrupts.
    pub(super) fn are_enabled() -> bool {
        ENABLED.with(Cell::get)
    }

    /// Masks this processor's interrupts.
    pub(super) fn disable() {
        ENABLED.with(|enabled| enabled.set(false));
    }

    /// Unmasks this processor's interrupts; those that arrived meanwhile are
    /// taken now, in order.
    pub(super) fn enable() {
        ENABLED.with(|enabled| enabled.set(true));
        let held = HELD.with(|held| core::mem::take(&mut *held.borrow_mut()));
        for handler in held {
            arrive(handler);
        }
    }

    /// An interrupt arrives at this processor: `handler` runs now if it takes
    /// interrupts, else once it does.
    pub(super) fn arrive(handler: impl FnOnce() + 'static) {
        if are_enabled() {
            handler();
        } else {
            HELD.with(|held| held.borrow_mut().push(Box::new(handler)));
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::{rc::Rc, sync::Arc, vec::Vec};
    use core::{
        cell::Cell,
        sync::atomic::{AtomicU64, Ordering},
    };

    use super::{Handoff, IrqLock, simulated};

    #[test]
    fn interrupts_are_masked_while_the_lock_is_held_and_restored_as_found() {
        let lock = IrqLock::new(0);
        assert!(simulated::are_enabled());
        {
            let mut guard = lock.lock();
            *guard += 1;
            assert!(!simulated::are_enabled());
        }
        assert!(simulated::are_enabled());
        // Taken with interrupts already masked, it leaves them masked.
        simulated::disable();
        drop(lock.lock());
        assert!(!simulated::are_enabled());
        simulated::enable();
        // A failed attempt restores them too.
        let held = lock.lock();
        simulated::enable();
        assert!(lock.try_lock().is_none());
        assert!(simulated::are_enabled());
        simulated::disable();
        drop(held);
        simulated::enable();
    }

    #[test]
    fn an_interrupt_never_runs_on_top_of_the_holder_on_its_own_processor() {
        let lock = Rc::new(IrqLock::new(Vec::new()));
        let free = Rc::new(Cell::new(None));
        {
            let mut guard = lock.lock();
            guard.push("holder");
            let (shared, seen) = (Rc::clone(&lock), Rc::clone(&free));
            simulated::arrive(move || {
                let taken = shared.try_lock();
                seen.set(Some(taken.is_some()));
                if let Some(mut guard) = taken {
                    guard.push("interrupt");
                }
            });
            // Held back while the lock is.
            assert_eq!(free.get(), None);
        }
        // Taken once the lock is released: it finds the lock free.
        assert_eq!(free.get(), Some(true));
        assert_eq!(*lock.lock(), ["holder", "interrupt"]);
    }

    #[test]
    fn work_signalled_while_the_lock_is_held_is_done_by_the_holder() {
        let lock = IrqLock::new(Vec::new());
        let handoff = Handoff::new();
        let result = lock.run(
            &handoff,
            |log| {
                log.push(0);
                // Signals that find the lock held leave their work.
                lock.signal(&handoff, 0b1, |log, bits| log.push(bits + 100));
                lock.signal(&handoff, 0b100, |log, bits| log.push(bits + 100));
                7
            },
            Vec::push,
        );
        assert_eq!(result, 7);
        assert_eq!(*lock.lock(), [0, 0b101]);
        // With the lock free, the signaller does the work itself.
        lock.signal(&handoff, 0b10, Vec::push);
        assert_eq!(*lock.lock(), [0, 0b101, 0b10]);
    }

    #[test]
    fn a_signal_is_never_lost_whoever_holds_the_lock() {
        // Workers take the lock for work of their own; signallers leave work
        // and take the lock only if it is free. Every signal is counted
        // before it is left, and the work done records the count it saw: once
        // everyone is done, the last count must have been seen.
        const ROUNDS: u64 = 20_000;
        let lock = Arc::new(IrqLock::new(0_u64));
        let handoff = Arc::new(Handoff::new());
        let requests = Arc::new(AtomicU64::new(0));
        let served = Arc::new(AtomicU64::new(0));
        let mut threads = Vec::new();
        for role in 0..6 {
            let (lock, handoff) = (Arc::clone(&lock), Arc::clone(&handoff));
            let (requests, served) = (Arc::clone(&requests), Arc::clone(&served));
            threads.push(std::thread::spawn(move || {
                let mut drain = |work: &mut u64, _bits: u64| {
                    *work += 1;
                    served.fetch_max(requests.load(Ordering::SeqCst), Ordering::SeqCst);
                };
                for _ in 0..ROUNDS {
                    if role % 2 == 0 {
                        lock.run(&handoff, |work| *work += 1, &mut drain);
                    } else {
                        requests.fetch_add(1, Ordering::SeqCst);
                        lock.signal(&handoff, 1, &mut drain);
                    }
                }
            }));
        }
        for thread in threads {
            thread.join().expect("a thread");
        }
        assert_eq!(requests.load(Ordering::SeqCst), 3 * ROUNDS);
        assert_eq!(served.load(Ordering::SeqCst), 3 * ROUNDS);
        assert_eq!(handoff.pending.load(Ordering::SeqCst), 0);
    }
}
