<<<OLD
            if let Some(invalid) = vcpu::pdpes(entries, self.limits.physical_bits) {
                return Ok(Err(invalid.into()));
            }
        }
===
            if let Some(invalid) = vcpu::pdpes(entries, self.limits.physical_bits) {
                return Ok(Err(invalid.into()));
            }
        }
        // The register is the guest's own whichever level runs: neither entry
        // swaps it, and the processor checks it at its guest's entry as it is.
        // A machine refusing the read has no shadow stacks to enable.
        if let Some(invalid) = vcpu::user_shadow_stack(&save, || probe::read(U_CET).unwrap_or(0)) {
            return Ok(Err(invalid.into()));
        }
>>>
<<<OLD
/// Bytes in the four page-directory-pointer entries.
const PDPT_BYTES: usize = 32;
===
/// Bytes in the four page-directory-pointer entries.
const PDPT_BYTES: usize = 32;

/// The user control-flow enforcement register.
const U_CET: u32 = 0x6A0;
>>>
