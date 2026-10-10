<<<OLD
        // Of the virtual interrupt word, only what the processor writes back:
        // the task priority and whether the requested interrupt is still
        // pending. The rest stays as the guest wrote it.
        let mut word = [0; size_of::<u64>()];
        let interrupts = offset_of!(ControlArea, interrupt_control);
        vmcb12.read(window, interrupts, &mut word)?;
        let written = InterruptControl::from_bits(u64::from_le_bytes(word))
            .with_virtual_tpr(control.interrupt_control.virtual_tpr())
            .with_virtual_irq_pending(
                control.interrupt_control.virtual_irq_pending() || held.parked(),
            );
===
        // Of the virtual interrupt word, only what the processor writes back:
        // the task priority and whether the requested interrupt is still
        // pending — the guest's own request where it is held out of the block,
        // not whatever this hypervisor put there in its place. The rest stays
        // as the guest wrote it.
        let mut word = [0; size_of::<u64>()];
        let interrupts = offset_of!(ControlArea, interrupt_control);
        vmcb12.read(window, interrupts, &mut word)?;
        let requested = held.request().map_or(
            control.interrupt_control.virtual_irq_pending(),
            |request| request.pending,
        );
        let written = InterruptControl::from_bits(u64::from_le_bytes(word))
            .with_virtual_tpr(control.interrupt_control.virtual_tpr())
            .with_virtual_irq_pending(requested);
>>>
