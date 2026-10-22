//! The instructions a wait is made of.
//!
//! Each of these is entered with the processor's interrupts masked and ends
//! with them unmasked, because a wait is only safe as one sequence: the last
//! look at whether to wait happens masked, and the instruction that waits is
//! the one that unmasks — the instruction after `STI` is the one an interrupt
//! arriving after the look wakes. Every one of them is one block of assembly
//! for exactly that reason: nothing a compiler places between the unmask and
//! the wait can be allowed to exist.

use core::arch::asm;

use svm::permissions::IoWidth;
use x86_64::VirtAddr;

/// Arms the monitor on the line containing `address`, as `MONITOR` arms it.
///
/// # Safety
///
/// `address` must be mapped in the current address space, as a read of one
/// byte at it would need, and the processor must implement `MONITOR`.
pub(crate) unsafe fn monitor(address: VirtAddr) {
    // SAFETY: the caller guarantees the instruction exists and the address is
    // mapped; neither extension nor hint is asked for, which every processor
    // with the instruction accepts. Nothing in memory is written.
    unsafe {
        asm!(
            "monitor",
            in("rax") address.as_u64(),
            in("ecx") 0,
            in("edx") 0,
            options(nostack, preserves_flags, readonly),
        );
    }
}

/// Arms the monitor on the line containing `address`, as `MONITORX` arms it.
///
/// # Safety
///
/// As [`monitor`], with the processor implementing `MONITORX`.
pub(crate) unsafe fn monitorx(address: VirtAddr) {
    // SAFETY: as for `monitor`.
    unsafe {
        asm!(
            "monitorx",
            in("rax") address.as_u64(),
            in("ecx") 0,
            in("edx") 0,
            options(nostack, preserves_flags, readonly),
        );
    }
}

/// Unmasks interrupts and waits, with `hints`, on the line [`monitor`] armed
/// — until a store to it, an interrupt, or whatever else the processor ends a
/// wait for. Returns with interrupts unmasked, after any interrupt that ended
/// the wait has been taken.
///
/// # Safety
///
/// Interrupts must be masked, and unmasking them must be safe: every source
/// that can deliver to this processor has a handler. The processor must
/// implement `MWAIT`.
pub(crate) unsafe fn sti_mwait(hints: u32) {
    // SAFETY: the caller guarantees the instruction exists and that taking an
    // interrupt here is safe. No extension is asked for, which every processor
    // with the instruction accepts; the hints are a request the processor may
    // ignore and cannot fault on.
    unsafe {
        asm!(
            "sti",
            "mwait",
            in("eax") hints,
            in("ecx") 0,
            options(nostack),
        );
    }
}

/// As [`sti_mwait`], on the line [`monitorx`] armed, and for at most `ticks`
/// ticks of the timestamp counter.
///
/// # Safety
///
/// As [`sti_mwait`], with the processor implementing `MWAITX`, and `ticks`
/// not zero: zero is how the instruction is told there is no timer.
pub(crate) unsafe fn sti_mwaitx(hints: u32, ticks: u32) {
    // SAFETY: as for `sti_mwait`, with the timer extension asked for, which
    // every processor with the instruction implements. The timer is in `EBX`,
    // which the compiler reserves for itself, so the operand is exchanged into
    // it and back around the wait; an interrupt taken during the wait saves
    // and restores it with everything else.
    unsafe {
        asm!(
            "xchg {ticks:r}, rbx",
            "sti",
            "mwaitx",
            "xchg {ticks:r}, rbx",
            ticks = inout(reg) u64::from(ticks) => _,
            in("eax") hints,
            in("ecx") MWAITX_TIMER,
            options(nostack),
        );
    }
}

/// Reads `port` at `width` with interrupts masked, then unmasks them for one
/// instruction and returns with them unmasked — so that an interrupt that
/// ended an idle state the read entered is taken before this returns.
///
/// # Safety
///
/// Interrupts must be masked, and unmasking them must be safe. Reading the
/// port must be the guest's request made again: the port is one the
/// machine's firmware names as the way into an idle state.
pub(crate) unsafe fn read_and_unmask(port: u16, width: IoWidth) -> u32 {
    // SAFETY: the caller guarantees the read is one the machine's firmware
    // defines as entering an idle state, which has no effect but the state,
    // and that taking an interrupt after it is safe. `NOP` is the instruction
    // the unmask covers, so the interrupt is taken before it completes.
    unsafe {
        match width {
            IoWidth::Byte => {
                let value: u8;
                asm!("in al, dx", "sti", "nop", out("al") value, in("dx") port, options(nostack));
                u32::from(value)
            }
            IoWidth::Word => {
                let value: u16;
                asm!("in ax, dx", "sti", "nop", out("ax") value, in("dx") port, options(nostack));
                u32::from(value)
            }
            IoWidth::Dword => {
                let value: u32;
                asm!("in eax, dx", "sti", "nop", out("eax") value, in("dx") port, options(nostack));
                value
            }
        }
    }
}

/// `ECX[1]` of `MWAITX`: `EBX` holds the most timestamp ticks to wait.
const MWAITX_TIMER: u32 = 1 << 1;
