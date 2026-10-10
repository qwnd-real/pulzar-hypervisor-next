pairs = [
('''    nested: &mut Nested,
    code: ExitCode,
    interrupts: &mut Pending,
) -> Flow {
    let decoded = match decode(vcpu, partition) {''','''    nested: &mut Nested,
    code: ExitCode,
    handed: bool,
    interrupts: &mut Pending,
) -> Flow {
    let decoded = match decode(vcpu, partition) {'''),
('''    let instruction = match (code, decoded.operation) {''','''    let instruction = match (code, decoded.operation) {
        (ExitCode::VMRUN, Operation::Vmrun) => Instruction::Vmrun { address, handed },'''),
('''/// Answers an instruction of the extension that names an address in the
/// accumulator: a control block, or for `INVLPGA` a page.''','''/// Answers an instruction of the extension that names an address in the
/// accumulator: a control block, or for `INVLPGA` a page — for `VMRUN` with
/// the guest past the firmware's hand-over of the machine where `handed` says
/// so.'''),
]
