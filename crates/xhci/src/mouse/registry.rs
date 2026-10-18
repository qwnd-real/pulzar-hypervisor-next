//! Every mouse the layer speaks for, on any controller, by name.
//!
//! The registry is a fixed set of places made when it is, so that a target
//! is created where nothing may be allocated: from the event pump, which an
//! interrupt may run. Each place has a lock of its own, so that injecting
//! into one mouse waits for nothing but that mouse.
//!
//! # Invariants
//!
//! - A name is given once: a place's generation grows with every target it
//!   holds, and never comes back to one it had, nor to 0.
//! - No place's lock is taken with another's held.

use alloc::{boxed::Box, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering};

use super::target::{MouseTarget, TargetId};
use crate::lock::IrqLock;

/// Mice the layer speaks for at once, on every controller together.
pub const TARGETS: usize = 16;

/// What one place holds.
#[derive(Debug)]
struct Held {
    /// How many targets the place has held.
    generation: u32,
    /// The target it holds.
    target: Option<MouseTarget>,
}

/// One place.
struct Entry {
    /// Whether the place is taken, or being taken.
    taken: AtomicBool,
    /// What it holds.
    held: IrqLock<Held>,
}

/// The registry every controller's mice and the hypervisor's interface share:
/// made when first asked for, which allocates.
#[must_use]
pub fn shared() -> &'static Arc<Registry> {
    static SHARED: spin::Once<Arc<Registry>> = spin::Once::new();
    SHARED.call_once(|| Arc::new(Registry::new()))
}

/// Every mouse the layer speaks for.
pub struct Registry {
    /// The places.
    entries: Box<[Entry]>,
}

impl Default for Registry {
    fn default() -> Self {
        Self::new()
    }
}

impl Registry {
    /// A registry with every place free.
    #[must_use]
    pub fn new() -> Self {
        let entries: Vec<Entry> = (0..TARGETS)
            .map(|_| {
                // Empty target storage must not pass through nested lock
                // constructors on the small host stack.
                const {
                    Entry {
                        taken: AtomicBool::new(false),
                        held: IrqLock::new(Held {
                            generation: 0,
                            target: None,
                        }),
                    }
                }
            })
            .collect();
        Self {
            entries: entries.into_boxed_slice(),
        }
    }

    /// Puts the target `make` makes for its name in a free place, and returns
    /// the name; `None` if every place is taken.
    pub fn create(&self, make: impl FnOnce(TargetId) -> MouseTarget) -> Option<TargetId> {
        let (index, entry) = self.entries.iter().enumerate().find(|(_, entry)| {
            entry
                .taken
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        })?;
        let index = u16::try_from(index).ok()?;
        let mut held = entry.held.lock();
        held.generation = held.generation.checked_add(1).unwrap_or(1);
        let id = TargetId {
            index,
            generation: held.generation,
        };
        held.target = Some(make(id));
        Some(id)
    }

    /// Takes the target named `id` out, if a target has that name: the name
    /// reaches nothing from now on.
    pub fn remove(&self, id: TargetId) {
        let Some(entry) = self.entries.get(usize::from(id.index)) else {
            return;
        };
        let removed = {
            let mut held = entry.held.lock();
            held.generation == id.generation && held.target.take().is_some()
        };
        if removed {
            entry.taken.store(false, Ordering::Release);
        }
    }

    /// The name of the target in place `index`, if one is there.
    #[must_use]
    pub fn named(&self, index: u16) -> Option<TargetId> {
        let held = self.entries.get(usize::from(index))?.held.lock();
        held.target.as_ref().map(MouseTarget::id)
    }

    /// Runs `work` on the target named `id`, if a target has that name.
    pub fn with<T>(&self, id: TargetId, work: impl FnOnce(&mut MouseTarget) -> T) -> Option<T> {
        let entry = self.entries.get(usize::from(id.index))?;
        let mut held = entry.held.lock();
        if held.generation != id.generation {
            return None;
        }
        held.target.as_mut().map(work)
    }

    /// Runs `work` on every target, one at a time.
    pub fn each(&self, mut work: impl FnMut(&mut MouseTarget)) {
        for entry in &*self.entries {
            if let Some(target) = entry.held.lock().target.as_mut() {
                work(target);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{Registry, TARGETS};
    use crate::mouse::target::{MouseTarget, Owner};

    fn owner(slot: u8) -> Owner {
        Owner {
            controller: 0,
            slot,
            interface: 0,
        }
    }

    #[test]
    fn a_name_reaches_its_target_until_it_is_removed_and_never_again() {
        let registry = Registry::new();
        let id = registry
            .create(|id| MouseTarget::new(id, owner(1), None, true))
            .unwrap();
        assert_eq!(id.generation, 1);
        assert_eq!(registry.with(id, |target| target.owner()), Some(owner(1)));
        registry.remove(id);
        assert_eq!(registry.with(id, |target| target.id()), None);
        // Removing it again removes nothing.
        registry.remove(id);
        // The place is used again, under another generation.
        let next = registry
            .create(|id| MouseTarget::new(id, owner(2), None, true))
            .unwrap();
        assert_eq!((next.index, next.generation), (id.index, 2));
        assert_eq!(registry.with(id, |_| ()), None);
        assert_eq!(registry.with(next, |target| target.id()), Some(next));
    }

    #[test]
    fn a_full_registry_makes_no_target() {
        let registry = Registry::new();
        let ids: Vec<_> = (0..TARGETS)
            .map(|slot| {
                let slot = u8::try_from(slot).unwrap();
                registry
                    .create(|id| MouseTarget::new(id, owner(slot), None, true))
                    .unwrap()
            })
            .collect();
        assert!(
            registry
                .create(|id| MouseTarget::new(id, owner(99), None, true))
                .is_none()
        );
        let mut seen = 0;
        registry.each(|_| seen += 1);
        assert_eq!(seen, TARGETS);
        registry.remove(ids[3]);
        let again = registry
            .create(|id| MouseTarget::new(id, owner(99), None, true))
            .unwrap();
        assert_eq!(again.index, ids[3].index);
    }
}
