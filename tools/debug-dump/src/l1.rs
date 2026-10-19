//! What the guest's own hypervisor actually does, read out of its memory.
//!
//! The guest hands the processor a control block for each guest of its own, and
//! points that block at two maps: one of the ports it intercepts, one of the
//! registers. Both live in the guest's physical memory, which the hypervisor
//! can be asked to read — so what the guest intercepts is not a matter of
//! believing what it says, it is a matter of looking.
//!
//! The control block is found from the slot the calling processor runs the
//! guest's guest in, or named by the user. Its address and the maps' are the
//! guest's physical addresses, and are read in the guest's own space: as the
//! caller's when the caller is the guest, and in the guest's space when the
//! caller is its guest, which an image built to trust its guest allows.

use anyhow::{Context, Result, bail};
use hypercall::{MemorySpace, NestedDump, NestedPresent, SlotFlags};
use svm::{
    ControlArea, ExitCode,
    control::CONTROL_AREA_BYTES,
    permissions::{iopm_position, msrpm_position},
};

use crate::{
    code_name,
    guest::{self, Address},
    row,
    shell::Session,
};

/// The exit codes below which every one has an intercept bit.
const INTERCEPTED_CODES: u64 = 0xC0;

/// The guest's control block for a guest of its own, and the space to read it
/// in.
pub(crate) struct Block {
    space: MemorySpace,
    address: u64,
}

/// Finds the block: the one the user named, or the one the processor runs the
/// guest's guest with.
///
/// # Errors
///
/// Where the hypervisor could not be asked, or names none and the user named
/// none.
pub(crate) fn block(session: &Session, nested: &NestedDump) -> Result<Block> {
    let slot = nested
        .header
        .present
        .contains(NestedPresent::SLOT)
        .then_some(&nested.slot);
    // The caller is the guest's guest exactly when the hypervisor has a slot
    // for it, and then the guest's memory is the guest's, not the caller's.
    let space = if slot.is_some() {
        MemorySpace::Guest
    } else {
        MemorySpace::Own
    };
    let address = session
        .vmcb
        .or_else(|| {
            slot.filter(|slot| slot.flags.contains(SlotFlags::HELD))
                .map(|slot| slot.vmcb12)
        })
        .context(
            "the guest's control block is not known: this does not run in one of the guest's \
             guests, so name it with `l1 use <address>`",
        )?;
    Ok(Block { space, address })
}

/// Reads the control area of the block.
fn control(block: &Block) -> Result<ControlArea> {
    let fetched = guest::fetch(
        block.space,
        Address::Physical,
        block.address,
        CONTROL_AREA_BYTES as u64,
    )?;
    let bytes = <[u8; CONTROL_AREA_BYTES]>::try_from(fetched.bytes.as_slice()).map_err(|_| {
        anyhow::anyhow!(
            "only {} of {CONTROL_AREA_BYTES} bytes of the block at {:#x} could be read",
            fetched.bytes.len(),
            block.address
        )
    })?;
    Ok(ControlArea::from_bytes(&bytes))
}

/// Prints the control block's fields that say how the guest's guest runs.
pub(crate) fn show(block: &Block) -> Result<()> {
    let control = control(block)?;
    println!("the guest's control block at {:#018x}", block.address);
    let intercepted = (0..INTERCEPTED_CODES)
        .filter(|&code| {
            control
                .intercept_bitmap()
                .intercepts(ExitCode::from_bits(code))
        })
        .count();
    row(
        "intercepts",
        &format!("{intercepted} (see `l1 intercepts`)"),
    );
    row(
        "msr permission map",
        &format!("{:#018x}", control.msr_permissions),
    );
    row(
        "io permission map",
        &format!("{:#018x}", control.io_permissions),
    );
    row("asid", &control.asid.to_string());
    row("nested paging", enabled(control.nested_paging.enabled()));
    row("nested root", &format!("{:#018x}", control.nested_cr3));
    row("tsc offset", &format!("{:#018x}", control.tsc_offset));
    row(
        "interrupt control",
        &format!("{:#018x}", control.interrupt_control.into_bits()),
    );
    row(
        "virtualization control",
        &format!("{:#018x}", control.virtualization_control.into_bits()),
    );
    row(
        "event injection",
        &format!("{:#018x}", control.event_injection.into_bits()),
    );
    let code = control.exit_code.bits();
    row("last exit", &format!("{code:#x} {}", code_name(code)));
    row("exit info 1", &format!("{:#018x}", control.exit_info_1));
    row("exit info 2", &format!("{:#018x}", control.exit_info_2));
    Ok(())
}

/// Prints every exit the guest intercepts, by name.
pub(crate) fn intercepts(block: &Block) -> Result<()> {
    let control = control(block)?;
    let bitmap = control.intercept_bitmap();
    println!("what the guest intercepts of its guest:");
    let mut any = false;
    for code in 0..INTERCEPTED_CODES {
        if bitmap.intercepts(ExitCode::from_bits(code)) {
            any = true;
            println!("  {code:#04x} {}", code_name(code));
        }
    }
    if !any {
        println!("  nothing");
    }
    Ok(())
}

/// Says whether the guest intercepts reads and writes of a register, by
/// reading the bits of its permission map.
pub(crate) fn msr(block: &Block, msr: u32) -> Result<()> {
    let control = control(block)?;
    if !control.intercept_bitmap().intercepts(ExitCode::MSR) {
        println!(
            "msr {msr:#x}: the guest does not intercept register accesses at all, so reads and \
             writes both pass through"
        );
        return Ok(());
    }
    let Some(position) = msrpm_position(msr) else {
        println!(
            "msr {msr:#x}: outside the three ranges the map covers, which the processor \
             intercepts whatever the map says — reads and writes are both intercepted"
        );
        return Ok(());
    };
    let map = control.msr_permissions;
    let read = bit(block.space, map, position.read.byte, position.read.mask())?;
    let write = bit(block.space, map, position.write.byte, position.write.mask())?;
    println!(
        "msr {msr:#x}: reads {}, writes {}  (map {map:#x}, byte {:#x}, bits {} and {})",
        verdict(read),
        verdict(write),
        position.read.byte,
        position.read.bit,
        position.write.bit
    );
    Ok(())
}

/// Says whether the guest intercepts accesses to an I/O port.
pub(crate) fn io(block: &Block, port: u16) -> Result<()> {
    let control = control(block)?;
    if !control.intercept_bitmap().intercepts(ExitCode::IOIO) {
        println!("port {port:#x}: the guest does not intercept port accesses at all");
        return Ok(());
    }
    let position = iopm_position(port);
    let set = bit(
        block.space,
        control.io_permissions,
        position.byte,
        position.mask(),
    )?;
    println!("port {port:#x}: {}", verdict(set));
    Ok(())
}

/// Whether the bit `mask` selects is set in byte `byte` of the map at `map`.
fn bit(space: MemorySpace, map: u64, byte: usize, mask: u8) -> Result<bool> {
    if map == 0 {
        bail!("the guest has not given its block a permission map");
    }
    let at = map.wrapping_add(byte as u64);
    Ok(guest::byte(space, at)? & mask != 0)
}

/// What a set or clear permission bit means.
const fn verdict(set: bool) -> &'static str {
    if set { "intercepted" } else { "pass through" }
}

/// A feature flag as a word.
const fn enabled(on: bool) -> &'static str {
    if on { "enabled" } else { "disabled" }
}

#[cfg(test)]
mod tests {
    //! The words a verdict is reported in.

    use super::{enabled, verdict};

    #[test]
    fn a_set_bit_is_an_intercept() {
        assert_eq!(verdict(true), "intercepted");
        assert_eq!(verdict(false), "pass through");
        assert_eq!(enabled(true), "enabled");
        assert_eq!(enabled(false), "disabled");
    }
}
