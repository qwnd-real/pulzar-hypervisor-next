//! What a control block carries when the hardware drives its processor's
//! controller, and the one way that is changed.
//!
//! The block's two enable bits are the whole truth about whether the hardware
//! is driving: they are what the processor is entered with. Every decision
//! about the run that is happening — who delivers, whether an access the
//! hardware reported was one it completed — is made from them and from nothing
//! else.

use paging::DirectMap;
use svm::{CleanBits, control::InterruptControl};
use vcpu::{BlockId, Invalid, MsrPassthrough, Vcpu, VcpuError};

use crate::page::Register;

/// The face the hardware drives a controller in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// The older face: the register page, with eight-bit identifiers.
    XAvic,
    /// The wider face: model-specific registers, with 32-bit identifiers.
    X2Avic,
}

/// Who delivers a processor's interrupts on the run its control block
/// describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Driver {
    /// The hardware delivers out of the register page, and nothing is injected
    /// but what no controller holds in service.
    Hardware,
    /// The host delivers by injection.
    Software,
}

impl Driver {
    /// Who delivers for a block in `face`.
    #[must_use]
    pub const fn of(face: Option<Face>) -> Self {
        match face {
            Some(_) => Self::Hardware,
            None => Self::Software,
        }
    }
}

/// The face a block's enable bits name, or nothing.
///
/// The wider bit without the base bit is an encoding the architecture defines
/// no meaning for, and it names no face.
#[must_use]
pub const fn face(enables: InterruptControl) -> Option<Face> {
    match (enables.avic_enable(), enables.x2avic_enable()) {
        (true, false) => Some(Face::XAvic),
        (true, true) => Some(Face::X2Avic),
        (false, _) => None,
    }
}

/// What arming and disarming hardware delivery asks of a control block.
///
/// Implemented for a processor's primary block, and by the tests for a block
/// of their own that records what was asked of it.
pub trait Block {
    /// The block's interrupt-control word, which holds its enable bits.
    fn enables(&self) -> InterruptControl;

    /// The rule arming the block in `face`, over a physical table reaching
    /// `max_index`, would break — checked before anything changes, because a
    /// refused entry executes no guest instruction and cannot be resumed.
    fn refusal(&self, face: Face, max_index: u16) -> Option<Invalid>;

    /// Hands the guest the x2APIC registers the hardware answers in the wider
    /// face, or takes them back. All of them or none.
    ///
    /// # Errors
    ///
    /// Whatever stopped the permission map changing; it is then unchanged.
    fn grant(&mut self, granted: bool) -> Result<(), VcpuError>;

    /// Sets the enable bits to `face`, publishes `max_index` as how far the
    /// hardware may walk the physical table, and leaves CR8 writes intercepted
    /// exactly while nothing is armed.
    fn enable(&mut self, face: Option<Face>, max_index: u16);
}

/// A processor's primary control block, with the window its permission map is
/// reached through.
pub(crate) struct Primary<'v> {
    vcpu: &'v mut Vcpu,
    window: DirectMap,
}

impl<'v> Primary<'v> {
    /// The primary block of `vcpu`.
    pub(crate) const fn new(vcpu: &'v mut Vcpu, window: DirectMap) -> Self {
        Self { vcpu, window }
    }
}

impl Block for Primary<'_> {
    fn enables(&self) -> InterruptControl {
        self.vcpu.primary_control().interrupt_control
    }

    fn refusal(&self, face: Face, max_index: u16) -> Option<Invalid> {
        self.vcpu
            .avic_refusal(matches!(face, Face::X2Avic), max_index)
    }

    fn grant(&mut self, granted: bool) -> Result<(), VcpuError> {
        if granted {
            self.vcpu.passthrough_msrs(self.window, passthrough())
        } else {
            self.vcpu
                .intercept_msrs(self.window, passthrough().map(|access| access.index))
        }
    }

    fn enable(&mut self, face: Option<Face>, max_index: u16) {
        self.vcpu.intercept_task_priority(face.is_none());
        let control = self.vcpu.primary_control_mut();
        if face.is_some() {
            control.avic_physical_table = control.avic_physical_table.with_max_index(max_index);
        }
        control.interrupt_control = control
            .interrupt_control
            .with_avic_enable(face.is_some())
            .with_x2avic_enable(matches!(face, Some(Face::X2Avic)));
        self.vcpu.soil_block(
            BlockId::Primary,
            CleanBits::INTERRUPT.union(CleanBits::AVIC),
        );
        // A translation of the register page cached under the other setting of
        // the bits would go on redirecting, or go on not redirecting.
        self.vcpu.flush();
    }
}

/// The x2APIC accesses the guest makes without an exit while the hardware
/// drives its controller in the wider face.
///
/// Reads of every register whose word in the register page is exactly what the
/// controller model would answer — the ones it stores there, and the ones it
/// writes there after every change — and the four writes the hardware
/// performs or completes: the task priority, the acknowledgement, the
/// interrupt command and the self-interrupt. Everything else exits, which is
/// where reserved bits fault and where the local vector table's entries are
/// answered with the real sources' delivery state.
pub fn passthrough() -> impl Iterator<Item = MsrPassthrough> {
    let reads = [
        Register::ID,
        Register::VERSION,
        Register::PROCESSOR_PRIORITY,
        Register::LOGICAL_DESTINATION,
        Register::SPURIOUS,
        Register::ERROR_STATUS,
        Register::TIMER_INITIAL_COUNT,
        Register::TIMER_DIVIDE,
    ]
    .into_iter()
    .chain(banks())
    .map(|register| MsrPassthrough::reads(register.msr()));
    let writes = [
        Register::END_OF_INTERRUPT,
        Register::COMMAND_LOW,
        Register::SELF_IPI,
    ]
    .into_iter()
    .map(|register| MsrPassthrough::writes(register.msr()));
    core::iter::once(MsrPassthrough::both(Register::TASK_PRIORITY.msr()))
        .chain(reads)
        .chain(writes)
}

/// Every slot of the three vector banks.
fn banks() -> impl Iterator<Item = Register> {
    [
        Register::IN_SERVICE,
        Register::TRIGGER_MODE,
        Register::INTERRUPT_REQUEST,
    ]
    .into_iter()
    .flat_map(|first| {
        (0..apic::VECTOR_WORDS as u64)
            .filter_map(move |slot| Register::at(u64::from(first.offset()) + slot * 0x10))
    })
}

#[cfg(test)]
mod tests {
    //! The encoding of a block's bits, and the exact set of accesses handed to
    //! a guest.

    use alloc::vec::Vec;

    use svm::control::InterruptControl;
    use vcpu::MsrPassthrough;

    use super::{Driver, Face, face, passthrough};

    #[test]
    fn the_enable_bits_name_a_face_only_with_the_base_bit() {
        let bits = |avic, x2avic| {
            InterruptControl::new()
                .with_avic_enable(avic)
                .with_x2avic_enable(x2avic)
        };
        assert_eq!(face(bits(false, false)), None);
        assert_eq!(face(bits(true, false)), Some(Face::XAvic));
        assert_eq!(face(bits(true, true)), Some(Face::X2Avic));
        assert_eq!(face(bits(false, true)), None);
        assert_eq!(Driver::of(None), Driver::Software);
        assert_eq!(Driver::of(Some(Face::X2Avic)), Driver::Hardware);
    }

    #[test]
    fn the_guest_is_handed_exactly_these_accesses() {
        // Written as literals, so that an access moving fails a test rather
        // than moving with it.
        let banks = (0x810..=0x817).chain(0x818..=0x81F).chain(0x820..=0x827);
        let expected: Vec<MsrPassthrough> = [MsrPassthrough::both(0x808)]
            .into_iter()
            .chain(
                [0x802, 0x803, 0x80A, 0x80D, 0x80F, 0x828, 0x838, 0x83E]
                    .into_iter()
                    .chain(banks)
                    .map(MsrPassthrough::reads),
            )
            .chain([0x80B, 0x830, 0x83F].map(MsrPassthrough::writes))
            .collect();
        assert_eq!(passthrough().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn no_register_is_handed_over_twice() {
        let indices: Vec<u32> = passthrough().map(|access| access.index).collect();
        for (position, index) in indices.iter().enumerate() {
            assert!(
                !indices[position + 1..].contains(index),
                "{index:#x} appears twice"
            );
        }
    }

    #[test]
    fn nothing_that_faults_or_answers_live_state_is_read_without_an_exit() {
        // The local vector table answers with the real sources' delivery state,
        // the remaining count is computed, the command answers what the
        // hardware leaves in flight, and the acknowledgement and the
        // self-interrupt may not be read at all.
        for index in [
            0x80B, 0x82F, 0x830, 0x832, 0x833, 0x834, 0x835, 0x836, 0x837, 0x839, 0x83F,
        ] {
            assert!(
                !passthrough().any(|access| access.index == index && access.read),
                "{index:#x}"
            );
        }
    }
}
