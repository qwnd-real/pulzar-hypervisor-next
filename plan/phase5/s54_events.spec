<<<OLD
    /// Where the guest's block intercepts the exception, the guest is told of
    /// it as an exit, as the processor would have told it — with the fault
    /// address in the exit's information rather than in its guest's fault
    /// address register, which an intercepted fault leaves alone. Otherwise
===
    /// Where the guest's block intercepts the exception, the guest is told of
    /// it as an exit, as the processor would have told it — with the fault
    /// address in the exit's information rather than in its guest's fault
    /// address register, which an intercepted fault leaves alone, and with the
    /// bytes the processor fetched of the instruction where it fetched them
    /// for this exit ([`intercepted_exit`]). Otherwise
>>>
<<<OLD
        if let Some(code) = self.intercepted(slot, event.vector()) {
            let interrupted = self.undelivered(vcpu, slot);
            let exit =
                ExitInfo::synthesized(code, error_code(event), address.unwrap_or(0), interrupted);
            return self.synthesize(vcpu, partition, slot, exit);
        }
===
        if let Some(code) = self.intercepted(slot, event.vector()) {
            let interrupted = self.undelivered(vcpu, slot);
            let exit = intercepted_exit(code, event, address, interrupted, vcpu.control());
            return self.synthesize(vcpu, partition, slot, exit);
        }
>>>
<<<OLD
/// The error code an exception's exit reports in its first information field,
/// or zero for an exception that has none.
===
/// The exit the guest is told of for the exception `event` it intercepts in
/// its guest as `code`, raised at `address` where it is a page fault, while
/// `interrupted` was being delivered — raised answering the exit `control`
/// reports.
///
/// Nothing of the exit is the processor's, which took a different one, but
/// for a page fault met performing the instruction a nested page fault
/// stopped at: that is the instruction the processor fetched for the nested
/// page fault, and a page fault it intercepts itself reports the bytes it
/// fetched of the instruction, so this one reports those.
fn intercepted_exit(
    code: ExitCode,
    event: Event,
    address: Option<u64>,
    interrupted: Event,
    control: &ControlArea,
) -> ExitInfo {
    let mut exit =
        ExitInfo::synthesized(code, error_code(event), address.unwrap_or(0), interrupted);
    if event.vector() == PAGE_FAULT && control.exit_code == ExitCode::NPF {
        exit.fetched = ExitInfo::reported(control).fetched;
    }
    exit
}

/// The error code an exception's exit reports in its first information field,
/// or zero for an exception that has none.
>>>
<<<OLD
/// The error code of a security exception an `INIT` became.
const REDIRECTED_INIT: u32 = 1;
===
/// The error code of a security exception an `INIT` became.
const REDIRECTED_INIT: u32 = 1;

/// The page fault's vector.
const PAGE_FAULT: Vector = Vector::new(14);
>>>
<<<OLD
use svm::{
    CleanBits, Event, ExitCode,
    control::InterruptControl,
===
use svm::{
    CleanBits, ControlArea, Event, ExitCode,
    control::InterruptControl,
>>>
<<<OLD
    use processor::SvmFeatures;
    use svm::{control::InterruptControl, intercept::Intercepts1};

    use super::{Gate, Intercepted, Request, Virtualized, WINDOW};
===
    use descriptors::Vector;
    use processor::SvmFeatures;
    use svm::{
        ControlArea, Event, ExitCode, control::InterruptControl, intercept::Intercepts1,
    };

    use super::{Gate, Intercepted, PAGE_FAULT, Request, Virtualized, WINDOW, intercepted_exit};

    /// An exit the processor took for an instruction it fetched four bytes of.
    fn taken(code: ExitCode) -> ControlArea {
        let mut control = ControlArea::zeroed();
        control.exit_code = code;
        control.next_rip = 0x1004;
        control.fetched_bytes = 4;
        control.instruction_bytes[..4].copy_from_slice(&[0x48, 0x89, 0x07, 0x90]);
        control
    }

    #[test]
    fn a_page_fault_met_after_a_nested_page_fault_reports_its_instructions_bytes() {
        let fault = Event::exception_with_code(PAGE_FAULT, 0b10);
        let code = ExitCode::exception(PAGE_FAULT).unwrap();
        let control = taken(ExitCode::NPF);
        let exit = intercepted_exit(code, fault, Some(0xDEAD_0000), Event::none(), &control);
        assert_eq!((exit.code, exit.info1, exit.info2), (code, 0b10, 0xDEAD_0000));
        assert_eq!(exit.fetched, (4, control.instruction_bytes));
        assert_eq!(exit.next_rip, 0, "an exception's exit has no next instruction");
    }

    #[test]
    fn any_other_raised_exception_reports_no_bytes() {
        let fault = Event::exception_with_code(PAGE_FAULT, 0);
        let code = ExitCode::exception(PAGE_FAULT).unwrap();
        let exit = intercepted_exit(code, fault, Some(0), Event::none(), &taken(ExitCode::MSR));
        assert_eq!(exit.fetched.0, 0, "the bytes belong to no page fault");

        let general = Event::exception_with_code(Vector::GENERAL_PROTECTION, 0);
        let code = ExitCode::exception(Vector::GENERAL_PROTECTION).unwrap();
        let exit = intercepted_exit(code, general, None, Event::none(), &taken(ExitCode::NPF));
        assert_eq!(exit.fetched.0, 0, "a general protection fault reports none");
        assert_eq!(exit.next_rip, 0);
    }
>>>
