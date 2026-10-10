//! Harmless user-mode AMD instruction reference probes for the audit.

use std::arch::asm;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(address: *mut std::ffi::c_void, size: usize, allocation: u32, protection: u32) -> *mut std::ffi::c_void;
    fn VirtualFree(address: *mut std::ffi::c_void, size: usize, operation: u32) -> i32;
}

fn compatibility_write(write: bool) -> Option<u64> {
    // A self-contained leaf function moves from the Windows 64-bit user code
    // selector (0x33) to its compatibility selector (0x23), writes EAX, and
    // returns through the original 64-bit stack. No privileged operations run.
    let mut bytes = vec![
        0x49, 0x89, 0xe3, // mov r11, rsp
        0x48, 0xb8, 0x44, 0x33, 0x22, 0x11, 0xdd, 0xcc, 0xbb, 0xaa,
        0x6a, 0x23, // push 32-bit code selector
        0x48, 0x8d, 0x15, 0x03, 0x00, 0x00, 0x00, // lea rdx, [rip+3]
        0x52, 0x48, 0xcb, // push rdx; retfq
        0xb8, 0x78, 0x56, 0x34, 0x12, // compatibility: mov eax, immediate
        0xea, 0, 0, 0, 0, 0x33, 0x00, // far jmp 64-bit selector, patched address
        0x4c, 0x89, 0xdc, 0xc3, // mov rsp, r11; ret
    ];
    if !write {
        bytes[25..30].fill(0x90);
    }
    // SAFETY: allocation is local to this short-lived probe process. The
    // generated function touches only its own return stack and caller-saved
    // registers. Its far targets lie within the allocation and are below 4GiB.
    unsafe {
        let memory = VirtualAlloc(0x1000_0000usize as *mut _, 4096, 0x3000, 0x40);
        if memory.is_null() || (memory as usize) > u32::MAX as usize - 4096 {
            return None;
        }
        let resume = (memory as usize + 37) as u32;
        bytes[31..35].copy_from_slice(&resume.to_le_bytes());
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), memory.cast::<u8>(), bytes.len());
        let execute: unsafe extern "C" fn() -> u64 = std::mem::transmute(memory);
        let answer = execute();
        VirtualFree(memory, 0, 0x8000);
        Some(answer)
    }
}

fn compare_exchange32(expected: u64, memory: u32) -> (u64, u32, u64) {
    let mut value = memory;
    let mut accumulator = expected;
    let flags: u64;
    // SAFETY: the pointer names writable local storage; only user-mode
    // integer operations run, and every changed register is declared.
    unsafe {
        asm!(
            "lock cmpxchg dword ptr [{address}], ecx",
            "pushfq",
            "pop {flags}",
            address = in(reg) &mut value,
            inout("rax") accumulator,
            in("ecx") 0x5566_7788u32,
            flags = lateout(reg) flags,
        );
    }
    (accumulator, value, flags)
}

fn repeat_move(prefix: u8) -> ([u8; 4], usize, usize, usize) {
    let from = [1u8, 2, 3, 4];
    let mut into = [0u8; 4];
    let mut source = from.as_ptr() as usize;
    let mut destination = into.as_mut_ptr() as usize;
    let mut count = from.len();
    let original_source = source;
    let original_destination = destination;
    // SAFETY: both slices have count bytes and do not overlap. DF is cleared
    // before the string instruction and every changed register is declared.
    unsafe {
        if prefix == 0xf2 {
            asm!(
                "cld", ".byte 0xf2, 0xa4",
                inout("rsi") source, inout("rdi") destination, inout("rcx") count,
                options(nostack),
            );
        } else {
            asm!(
                "cld", "rep movsb",
                inout("rsi") source, inout("rdi") destination, inout("rcx") count,
                options(nostack),
            );
        }
    }
    (into, source - original_source, destination - original_destination, count)
}

fn main() {
    if std::env::args().any(|argument| argument == "--compatibility") {
        println!("compatibility no GPR write RAX_after={:016x?}", compatibility_write(false));
        println!("compatibility EAX write RAX_after={:016x?}", compatibility_write(true));
        return;
    }
    for memory in [0x1122_3344u32, 0x1111_1111] {
        let (accumulator, value, flags) = compare_exchange32(0xaabb_ccdd_1122_3344, memory);
        println!("cmpxchg32 memory_before={memory:08x} rax_after={accumulator:016x} memory_after={value:08x} ZF={}", (flags >> 6) & 1);
    }
    for prefix in [0xf2u8, 0xf3] {
        let (bytes, source, destination, count) = repeat_move(prefix);
        println!("movsb prefix={prefix:02x} result={bytes:?} RSI_advance={source} RDI_advance={destination} RCX_after={count}");
    }
}
