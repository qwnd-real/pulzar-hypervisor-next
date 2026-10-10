pairs = [
('''            ExitCode::VMLOAD | ExitCode::VMSAVE | ExitCode::INVLPGA
                if let Some(nested) = &mut self.nested =>
            {
                extension::operand(vcpu, self.partition, nested, code, &mut self.interrupts)
            }''','''            ExitCode::VMRUN | ExitCode::VMLOAD | ExitCode::VMSAVE | ExitCode::INVLPGA
                if let Some(nested) = &mut self.nested =>
            {
                // Every processor but the one the guest was entered on joins it
                // after the hand-over, and has no firmware stage of its own.
                let handed = self.firmware.as_ref().is_none_or(Firmware::handed);
                extension::operand(
                    vcpu,
                    self.partition,
                    nested,
                    code,
                    handed,
                    &mut self.interrupts,
                )
            }'''),
]
