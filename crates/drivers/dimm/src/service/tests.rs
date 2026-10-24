//! Host reconciliation model using the production configuration, publication,
//! sticky-failure and generation-commit helpers. Only allocation, interposition
//! and the hardware visibility barrier are replaced with controllable steps.

extern crate std;

use alloc::{sync::Arc, vec, vec::Vec};
use std::{sync::Barrier, thread};

use super::*;
use crate::amd::{AMD_VENDOR, HUDSON_DEVICE};

#[test]
fn idle_does_not_acquire_either_reconciliation_lock() {
    let model = Model::new();
    let _reconfiguring = model.reconfiguration.lock();
    let _state = model.state.lock();
    model
        .reconcile_with(|_| panic!("idle must not interpose"))
        .unwrap();
    assert!(!model.required.load(Ordering::Acquire));
}

#[test]
fn every_pm_lane_publishes_before_the_callback_unlocks() {
    let model = Model::new();
    for (lane, value) in (config::ACPI_BASE..config::ACPI_BASE + 4)
        .zip((u32::try_from(RELOCATED.as_u64()).unwrap() | 1).to_le_bytes())
    {
        model.callback(|configuration| {
            configuration.write_pm(lane, value);
            Ok(())
        });
        let state = model.state.lock();
        assert_eq!(
            model.required.load(Ordering::Acquire),
            state.configuration.pending_alias.is_some(),
        );
    }
    assert!(model.required.load(Ordering::Acquire));
    model.reconcile().unwrap();
    assert_idle_at(&model, Some(RELOCATED));
}

#[test]
fn a_partially_failed_operand_publishes_both_pending_work_and_the_first_error() {
    let model = Model::new();
    model.callback::<()>(|configuration| {
        configuration.write_pm(config::ACPI_BASE, 0);
        Err(ServiceError::AutoPolling)
    });
    assert!(model.required.load(Ordering::Acquire));
    assert!(matches!(model.reconcile(), Err(ServiceError::AutoPolling)));
    assert!(matches!(model.reconcile(), Err(ServiceError::Faulted)));
    assert_eq!(model.state.lock().configuration.alias, Some(ORIGINAL));
}

#[test]
fn an_unavailable_completion_signal_does_not_poison_every_reconcile() {
    let model = Model::new();
    let mut controller = Controller::default();
    controller.write(HOST_CONTROL, 1, 0x49).unwrap();
    controller.complete(Completion::failed());
    let mut signals = Vec::new();
    model.callback::<()>(|_| {
        signal_completion(&mut controller, |enabled| {
            signals.push(enabled);
            if enabled {
                Err(HardwareError::NoCompletionSignal)
            } else {
                Ok(())
            }
        })
    });
    model.reconcile().unwrap();
    model.reconcile().unwrap();
    assert_idle_at(&model, Some(ORIGINAL));
    assert_eq!(signals, [true, false]);
    assert!(!controller.interrupt_pending());
    assert_eq!(
        controller.read(0, 1).unwrap(),
        u32::from(crate::proxy::STATUS_FAILED)
    );
}

#[test]
fn completion_containment_does_not_hide_an_alias_safety_failure() {
    let model = Model::new();
    let mut controller = Controller::default();
    controller.write(HOST_CONTROL, 1, 0x49).unwrap();
    controller.complete(Completion::failed());
    model.callback::<()>(|_| signal_completion(&mut controller, |_| Err(HardwareError::NoAlias)));
    assert!(matches!(
        model.reconcile(),
        Err(ServiceError::Hardware(HardwareError::NoAlias))
    ));
    assert!(matches!(model.reconcile(), Err(ServiceError::Faulted)));
}

#[test]
fn recoverable_packet_failure_preserves_payload_and_blocks_irq_reenable() {
    for error in [
        HardwareError::Busy,
        HardwareError::Stuck,
        HardwareError::Timeout,
        HardwareError::OperationTimeout,
        HardwareError::Semaphore,
        HardwareError::Imc,
        HardwareError::BlockCount(33),
        HardwareError::UnsupportedPacket,
        HardwareError::InvalidPacket,
        HardwareError::NoClock,
        HardwareError::Disabled,
    ] {
        let model = Model::new();
        let mut controller = Controller::default();
        controller.write(4, 1, 0xa1).unwrap();
        controller.write(HOST_CONTROL, 1, 0x4d).unwrap();
        let mut old = Completion::failed();
        old.status = crate::proxy::STATUS_COMPLETE;
        old.length = 2;
        old.data[..2].copy_from_slice(&[0xaa, 0xbb]);
        controller.complete(old);
        controller.write(HOST_CONTROL, 1, 0x4d).unwrap();
        let mut signals = Vec::new();
        model.callback::<()>(|_| {
            finish_transaction(&mut controller, Err(error), |enabled| {
                signals.push(enabled);
                Ok(())
            })
        });
        model.reconcile().unwrap();
        model.reconcile().unwrap();
        assert_idle_at(&model, Some(ORIGINAL));
        assert_eq!(
            controller.read(0, 1).unwrap(),
            u32::from(crate::proxy::STATUS_FAILED)
        );
        assert_eq!(controller.read(5, 2).unwrap(), 0xbbaa);
        // Rewriting enable cannot arm a late native completion, even after the
        // old hardware packet has become idle.
        controller.write(HOST_CONTROL, 1, 0x0d).unwrap();
        signal_completion(&mut controller, |enabled| {
            signals.push(enabled);
            Ok(())
        })
        .unwrap();
        assert_eq!(signals, [false, false]);
        assert!(!controller.interrupt_pending());
        // A new request is admitted only by physical recovery. Simulate its
        // settled, fully restored completion rather than resuming the old one.
        controller.write(HOST_CONTROL, 1, 0x4d).unwrap();
        finish_transaction(&mut controller, Ok(old), |enabled| {
            signals.push(enabled);
            Ok(())
        })
        .unwrap();
        assert_eq!(signals, [false, false, true]);
        assert!(controller.interrupt_pending());
    }
}

#[test]
fn missing_signal_before_publication_preserves_the_previous_successful_latches() {
    let mut controller = Controller::default();
    controller.write(4, 1, 0xa1).unwrap();
    controller.write(HOST_CONTROL, 1, 0x4d).unwrap();
    let mut completion = Completion::failed();
    completion.status = crate::proxy::STATUS_COMPLETE;
    completion.length = 2;
    completion.data[..2].copy_from_slice(&[0xaa, 0xbb]);
    controller.complete(completion);
    controller.write(HOST_CONTROL, 1, 0x4d).unwrap();
    completion.data[..2].copy_from_slice(&[0x33, 0x44]);
    let mut signals = Vec::new();
    finish_transaction(&mut controller, Ok(completion), |enabled| {
        signals.push(enabled);
        if enabled {
            Err(HardwareError::NoCompletionSignal)
        } else {
            Ok(())
        }
    })
    .unwrap();
    assert_eq!(signals, [true, false]);
    assert_eq!(
        controller.read(0, 1).unwrap(),
        u32::from(crate::proxy::STATUS_FAILED)
    );
    assert_eq!(controller.read(5, 2).unwrap(), 0xbbaa);
    assert!(!controller.interrupt_pending());
}

#[test]
fn packet_containment_keeps_mapping_errors_shared_and_fatal() {
    for error in [
        HardwareError::NoAlias,
        HardwareError::AliasOffset(0x1000),
        HardwareError::Paging(PagingError::OutOfFrames { order: 0 }),
    ] {
        let model = Model::new();
        let mut controller = Controller::default();
        controller.write(HOST_CONTROL, 1, 0x49).unwrap();
        model.callback::<()>(|_| {
            finish_transaction(&mut controller, Err(error), |enabled| {
                assert!(!enabled);
                Ok(())
            })
        });
        assert!(model.reconcile().is_err());
        assert!(matches!(model.reconcile(), Err(ServiceError::Faulted)));
    }
}

#[test]
fn alias_is_not_published_until_interposition_and_the_barrier_finish() {
    let model = Arc::new(Model::new());
    model.request(Some(RELOCATED));
    let rendezvous = Arc::new(Barrier::new(2));
    thread::scope(|scope| {
        scope.spawn(|| {
            model
                .reconcile_with(|base| {
                    assert!(model.state.try_lock().is_some());
                    rendezvous.wait();
                    rendezvous.wait();
                    model.trap(base);
                    rendezvous.wait();
                    rendezvous.wait();
                    Ok(())
                })
                .unwrap();
        });
        // The interposition step has been reached but has not completed.
        rendezvous.wait();
        assert_eq!(model.state.lock().configuration.alias, Some(ORIGINAL));
        assert!(model.required.load(Ordering::Acquire));
        rendezvous.wait();
        // The new trap exists, but its visibility barrier has not returned.
        rendezvous.wait();
        assert_eq!(model.state.lock().configuration.alias, Some(ORIGINAL));
        assert!(model.required.load(Ordering::Acquire));
        rendezvous.wait();
    });
    assert_idle_at(&model, Some(RELOCATED));
}

#[test]
fn two_producers_replacing_a_generation_during_the_barrier_are_not_cleared() {
    let model = Arc::new(Model::new());
    model.request(Some(RELOCATED));
    let old_generation = model.state.lock().configuration.alias_generation;
    let rendezvous = Arc::new(Barrier::new(2));
    thread::scope(|scope| {
        scope.spawn(|| {
            model
                .reconcile_with(|base| {
                    rendezvous.wait();
                    rendezvous.wait();
                    model.trap(base);
                    Ok(())
                })
                .unwrap();
        });
        rendezvous.wait();
        thread::scope(|producers| {
            producers.spawn(|| model.request(None));
            producers.spawn(|| model.request(Some(LATEST)));
        });
        let state = model.state.lock();
        assert!(state.configuration.alias_generation > old_generation);
        assert!(state.configuration.pending_alias.is_some());
        drop(state);
        rendezvous.wait();
    });
    let latest = model.state.lock().configuration.pending_alias.unwrap();
    assert_eq!(model.state.lock().configuration.alias, Some(ORIGINAL));
    assert!(model.state.lock().aliases.contains(&RELOCATED));
    assert!(model.required.load(Ordering::Acquire));
    model.reconcile().unwrap();
    assert_idle_at(&model, latest.base);
}

#[test]
fn producer_after_a_locked_clear_republishes_even_when_the_load_saw_idle() {
    let model = Model::new();
    model.request(Some(RELOCATED));
    model.trap(RELOCATED);
    let ready = Barrier::new(2);
    thread::scope(|scope| {
        let mut state = model.state.lock();
        let update = state.configuration.pending_alias.unwrap();
        scope.spawn(|| {
            ready.wait();
            model.request(Some(LATEST));
        });
        ready.wait();
        let ModelState {
            configuration,
            failure,
            ..
        } = &mut *state;
        finish_alias(configuration, failure, &model.required, update).unwrap();
        assert!(!model.required.load(Ordering::Acquire));
        // A pre-publication idle observation must not acquire either lock or
        // modify the flag. The blocked producer will republish on this unlock.
        model
            .reconcile_with(|_| panic!("idle must not interpose"))
            .unwrap();
        drop(state);
    });
    assert!(model.required.load(Ordering::Acquire));
    model.reconcile().unwrap();
    assert_idle_at(&model, Some(LATEST));
}

#[test]
fn a_failure_during_the_barrier_is_fatal_without_publishing_or_clearing() {
    let model = Arc::new(Model::new());
    model.request(Some(RELOCATED));
    let stage = Arc::new(Barrier::new(2));
    thread::scope(|scope| {
        scope.spawn(|| {
            assert!(matches!(
                model.reconcile_with(|base| {
                    stage.wait();
                    stage.wait();
                    model.trap(base);
                    Ok(())
                }),
                Err(ServiceError::AutoPolling)
            ));
        });
        stage.wait();
        model.callback::<()>(|_| Err(ServiceError::AutoPolling));
        stage.wait();
    });
    assert_eq!(model.state.lock().configuration.alias, Some(ORIGINAL));
    assert!(model.required.load(Ordering::Acquire));
    model.request(Some(LATEST));
    for _ in 0..3 {
        assert!(matches!(model.reconcile(), Err(ServiceError::Faulted)));
        assert!(model.required.load(Ordering::Acquire));
    }
}

#[test]
fn a_failure_published_after_clear_rearms_the_fast_path_permanently() {
    let model = Model::new();
    model.request(None);
    let ready = Barrier::new(2);
    thread::scope(|scope| {
        let mut state = model.state.lock();
        let update = state.configuration.pending_alias.unwrap();
        scope.spawn(|| {
            ready.wait();
            model.callback::<()>(|_| Err(ServiceError::AutoPolling));
        });
        ready.wait();
        let ModelState {
            configuration,
            failure,
            ..
        } = &mut *state;
        finish_alias(configuration, failure, &model.required, update).unwrap();
        assert!(!model.required.load(Ordering::Acquire));
        drop(state);
    });
    assert!(matches!(model.reconcile(), Err(ServiceError::AutoPolling)));
    model.callback(|_| Ok(()));
    assert!(matches!(model.reconcile(), Err(ServiceError::Faulted)));
    assert!(model.required.load(Ordering::Acquire));
}

#[test]
fn failed_allocation_interposition_or_barrier_never_commits_or_clears() {
    for error in [
        ServiceError::OutOfMemory,
        ServiceError::Paging(PagingError::OutOfFrames { order: 0 }),
        ServiceError::Faulted,
    ] {
        let model = Model::new();
        model.request(Some(RELOCATED));
        assert!(model.reconcile_with(|_| Err(error)).is_err());
        assert_eq!(model.state.lock().configuration.alias, Some(ORIGINAL));
        assert!(!model.state.lock().aliases.contains(&RELOCATED));
        assert!(model.required.load(Ordering::Acquire));
        assert!(matches!(model.reconcile(), Err(ServiceError::Faulted)));
    }
}

#[test]
fn disabling_reversing_and_reusing_a_trapped_alias_clear_only_the_latest_request() {
    let model = Model::new();
    model.request(None);
    model.request(Some(ORIGINAL));
    model
        .reconcile_with(|_| panic!("the original alias is already trapped"))
        .unwrap();
    assert_idle_at(&model, Some(ORIGINAL));
    model.request(Some(RELOCATED));
    model.reconcile().unwrap();
    model.request(None);
    model
        .reconcile_with(|_| panic!("disabling an alias needs no new trap"))
        .unwrap();
    assert_idle_at(&model, None);
    model.request(Some(RELOCATED));
    model
        .reconcile_with(|_| panic!("old traps remain installed"))
        .unwrap();
    assert_idle_at(&model, Some(RELOCATED));
}

#[test]
fn generation_wrap_does_not_clear_a_replacement_of_the_last_generation() {
    let model = Model::new();
    model.state.lock().configuration.alias_generation = u64::MAX - 2;
    model.request(Some(RELOCATED));
    assert_eq!(model.state.lock().configuration.alias_generation, u64::MAX);
    model
        .reconcile_with(|base| {
            model.callback(|configuration| {
                configuration.write_pm(config::ACPI_BASE, 0);
                Ok(())
            });
            assert_eq!(model.state.lock().configuration.alias_generation, 0);
            model.trap(base);
            Ok(())
        })
        .unwrap();
    assert!(model.required.load(Ordering::Acquire));
    assert_eq!(model.state.lock().configuration.alias, Some(ORIGINAL));
    model.reconcile().unwrap();
    assert_idle_at(&model, None);
}

#[test]
fn a_full_generation_cycle_cannot_commit_a_different_latest_base() {
    let model = Model::new();
    model.request(Some(RELOCATED));
    let generation = model.state.lock().configuration.alias_generation;
    model
        .reconcile_with(|base| {
            // Compress a full counter cycle while the trap is outstanding.
            // The real producer still publishes its final request.
            model.state.lock().configuration.alias_generation = generation.wrapping_sub(4);
            model.request(Some(LATEST));
            assert_eq!(
                model.state.lock().configuration.alias_generation,
                generation
            );
            model.trap(base);
            Ok(())
        })
        .unwrap();
    assert_eq!(model.state.lock().configuration.alias, Some(ORIGINAL));
    assert!(model.required.load(Ordering::Acquire));
    assert_eq!(
        model.state.lock().configuration.pending_alias.unwrap().base,
        Some(LATEST)
    );
    model.reconcile().unwrap();
    assert_idle_at(&model, Some(LATEST));
}

#[test]
fn ins_and_a_reconcile_waiting_for_its_mapping_do_not_reverse_owner_lock_order() {
    let model = Model::new();
    model.request(Some(RELOCATED));
    let reached_trap = Barrier::new(2);
    thread::scope(|scope| {
        // INS holds destination mapping/registry guards before its port
        // callback. The cold reconcile must release owner state first.
        let mapping = model.mapping.lock();
        let registry = model.registry.lock();
        scope.spawn(|| {
            model
                .reconcile_with(|base| {
                    assert!(model.state.try_lock().is_some());
                    reached_trap.wait();
                    model.trap(base);
                    Ok(())
                })
                .unwrap();
        });
        reached_trap.wait();
        assert!(model.reconfiguration.try_lock().is_none());
        model.request(Some(LATEST));
        drop(registry);
        drop(mapping);
    });
    assert!(model.required.load(Ordering::Acquire));
    model.reconcile().unwrap();
    assert_idle_at(&model, Some(LATEST));
}

#[test]
fn concurrent_producers_and_reconcilers_preserve_the_final_generation() {
    let model = Model::new();
    let start = Barrier::new(5);
    let producers_done = AtomicBool::new(false);
    thread::scope(|scope| {
        let mut producers = Vec::new();
        for destinations in [[None, Some(RELOCATED)], [Some(ORIGINAL), Some(LATEST)]] {
            let model = &model;
            let start = &start;
            producers.push(scope.spawn(move || {
                start.wait();
                for _ in 0..1_000 {
                    for base in destinations {
                        model.request(base);
                        thread::yield_now();
                    }
                }
            }));
        }
        for _ in 0..2 {
            scope.spawn(|| {
                start.wait();
                while !producers_done.load(Ordering::Acquire) {
                    model.reconcile().unwrap();
                    thread::yield_now();
                }
            });
        }
        start.wait();
        for producer in producers {
            producer.join().unwrap();
        }
        model.request(Some(LATEST));
        producers_done.store(true, Ordering::Release);
    });
    model.reconcile().unwrap();
    assert_idle_at(&model, Some(LATEST));
}

fn assert_idle_at(model: &Model, alias: Option<PhysAddr>) {
    let state = model.state.lock();
    assert_eq!(state.configuration.alias, alias);
    assert!(state.configuration.pending_alias.is_none());
    assert!(state.failure.is_none());
    assert!(!model.required.load(Ordering::Acquire));
    if let Some(base) = alias {
        assert!(model.barriers.lock().contains(&base));
    }
}

struct Model {
    required: AtomicBool,
    state: Mutex<ModelState>,
    reconfiguration: Mutex<()>,
    mapping: Mutex<()>,
    registry: Mutex<()>,
    barriers: Mutex<Vec<PhysAddr>>,
}

impl Model {
    fn new() -> Self {
        let profile = Profile::select(AMD_VENDOR, HUDSON_DEVICE, 0x20).unwrap();
        let mut configuration = Configuration::new(profile, Some(ORIGINAL));
        configuration.pci[usize::from(config::PCI_COMMAND)] = 3;
        configuration.pm[0x24..0x28].copy_from_slice(&0xfed8_0001_u32.to_le_bytes());
        Self {
            required: AtomicBool::new(false),
            state: Mutex::new(ModelState {
                configuration,
                failure: None,
                aliases: vec![ORIGINAL],
            }),
            reconfiguration: Mutex::new(()),
            mapping: Mutex::new(()),
            registry: Mutex::new(()),
            barriers: Mutex::new(vec![ORIGINAL]),
        }
    }

    fn callback<T>(
        &self,
        operation: impl FnOnce(&mut Configuration) -> Result<T, ServiceError>,
    ) -> Option<T> {
        let mut state = self.state.lock();
        let result = operation(&mut state.configuration);
        let ModelState {
            configuration,
            failure,
            ..
        } = &mut *state;
        record(&self.required, configuration, failure, result)
    }

    fn request(&self, base: Option<PhysAddr>) {
        self.callback(|configuration| {
            let address = base.map_or(0, PhysAddr::as_u64);
            let value = u32::try_from(address).unwrap() | u32::from(base.is_some());
            for (offset, value) in
                (config::ACPI_BASE..config::ACPI_BASE + 4).zip(value.to_le_bytes())
            {
                configuration.write_pm(offset, value);
            }
            Ok(())
        });
    }

    fn reconcile(&self) -> Result<(), ServiceError> {
        self.reconcile_with(|base| {
            self.trap(base);
            Ok(())
        })
    }

    fn trap(&self, base: PhysAddr) {
        let _mapping = self.mapping.lock();
        let _registry = self.registry.lock();
        self.barriers.lock().push(base);
    }

    fn reconcile_with(
        &self,
        trap: impl FnOnce(PhysAddr) -> Result<(), ServiceError>,
    ) -> Result<(), ServiceError> {
        if !self.required.load(Ordering::Acquire) {
            return Ok(());
        }
        let _reconfiguring = self.reconfiguration.lock();
        let pending = {
            let mut state = self.state.lock();
            check_failure(&mut state.failure)?;
            state.configuration.pending_alias.map(|update| {
                (
                    update,
                    update
                        .base
                        .is_some_and(|base| state.aliases.contains(&base)),
                )
            })
        };
        let Some((update, trapped)) = pending else {
            return Ok(());
        };
        if let Some(base) = update.base
            && !trapped
            && let Err(error) = trap(base)
        {
            self.callback::<()>(|_| Err(ServiceError::Faulted));
            return Err(error);
        }
        let mut state = self.state.lock();
        if let Some(base) = update.base
            && !trapped
        {
            state.aliases.push(base);
        }
        let ModelState {
            configuration,
            failure,
            ..
        } = &mut *state;
        finish_alias(configuration, failure, &self.required, update)
    }
}

struct ModelState {
    configuration: Configuration,
    failure: Option<ServiceError>,
    aliases: Vec<PhysAddr>,
}

const ORIGINAL: PhysAddr = PhysAddr::new(0xfed8_0000);
const RELOCATED: PhysAddr = PhysAddr::new(0xfedc_0000);
const LATEST: PhysAddr = PhysAddr::new(0xfed0_0000);
