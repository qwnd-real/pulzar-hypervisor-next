//! Learning what an instruction costs by running it here.
//!
//! On a machine of the guest's own its `CPUID` would execute where it was, so
//! what it costs is what the same instruction costs executed natively — which
//! this hypervisor can do, in host mode, at privilege level zero. The first
//! counter is borrowed for it, configured to count the event in host mode, and
//! given back exactly as it was. The cost is the count across the instruction
//! less the count across nothing at all, which is what starting and stopping
//! the counter itself costs.

use x86_64::instructions::interrupts;

use crate::{
    hardware::{self, Register},
    machine::Machine,
    selector::Config,
};

/// What a `CPUID` of `leaf` and `subleaf` costs in the event `config` counts.
pub(crate) fn cpuid(machine: &Machine, config: Config, leaf: u32, subleaf: u32) -> u64 {
    // Nothing else may run on the host while the counter counts the host.
    interrupts::without_interrupts(|| {
        let select = Register::Select(0);
        let counter = Register::Counter(0);
        let kept_select = hardware::read(machine, select);
        let kept_count = hardware::read(machine, counter);
        let kept_global = machine
            .global()
            .then(|| hardware::read(machine, Register::GlobalControl));
        if machine.global() {
            hardware::write(machine, Register::GlobalControl, FIRST);
        }
        let measuring = config.measuring().into_bits();
        let idle = span(machine, measuring, || {});
        let asked = span(machine, measuring, || {
            core::hint::black_box(processor::cpuid(leaf, subleaf));
        });
        hardware::write(machine, select, kept_select);
        hardware::write(machine, counter, kept_count);
        if let Some(global) = kept_global {
            hardware::write(machine, Register::GlobalControl, global);
        }
        asked.saturating_sub(idle)
    })
}

/// The first counter's count across `run`, counting `measuring`.
fn span(machine: &Machine, measuring: u64, run: impl FnOnce()) -> u64 {
    hardware::write(machine, Register::Counter(0), 0);
    hardware::write(machine, Register::Select(0), measuring);
    run();
    hardware::write(machine, Register::Select(0), 0);
    hardware::read(machine, Register::Counter(0))
}

/// The global control bit of the first counter.
const FIRST: u64 = 1;
