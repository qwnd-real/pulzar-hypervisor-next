//** Introduction
//
// A jump back to a function that is still running, from anywhere below it: the
// way out of the TPM when it fails.
//
// What a jump has to put back is what the Windows convention says a function
// leaves as it found it: the general registers rbx, rbp, rdi, rsi and r12 to
// r15, the vector registers xmm6 to xmm15, the control bits of MXCSR and the x87
// control word, and the stack pointer. The function the jump returns to then
// finds them as they were when it set the jump, and so does every function
// above it.
//
// Neither of the usual ways to jump does that here. The C library's setjmp() is
// not in an image that has no C library. The compiler's __builtin_setjmp() saves
// the frame address and resumes with it in rbp, but a function compiled for this
// target keeps its frame pointer above the frame address, at an offset only it
// knows: the function resumes with every slot it addresses through rbp in the
// wrong place, the vector registers it restores on its way out among them.

#include "PlatformInternal.h"

// Offsets of the members of PlatformJump, for the assembly.
#define JUMP_RBX   0x00
#define JUMP_RBP   0x08
#define JUMP_RDI   0x10
#define JUMP_RSI   0x18
#define JUMP_R12   0x20
#define JUMP_R13   0x28
#define JUMP_R14   0x30
#define JUMP_R15   0x38
#define JUMP_RSP   0x40
#define JUMP_RIP   0x48
#define JUMP_MXCSR 0x50
#define JUMP_FPCW  0x54
#define JUMP_XMM   0x60

#define STRING(x)    #x
#define OFFSET(name) STRING(name)

_Static_assert(__builtin_offsetof(PlatformJump, rbx) == JUMP_RBX, "rbx");
_Static_assert(__builtin_offsetof(PlatformJump, rbp) == JUMP_RBP, "rbp");
_Static_assert(__builtin_offsetof(PlatformJump, rdi) == JUMP_RDI, "rdi");
_Static_assert(__builtin_offsetof(PlatformJump, rsi) == JUMP_RSI, "rsi");
_Static_assert(__builtin_offsetof(PlatformJump, r12) == JUMP_R12, "r12");
_Static_assert(__builtin_offsetof(PlatformJump, r13) == JUMP_R13, "r13");
_Static_assert(__builtin_offsetof(PlatformJump, r14) == JUMP_R14, "r14");
_Static_assert(__builtin_offsetof(PlatformJump, r15) == JUMP_R15, "r15");
_Static_assert(__builtin_offsetof(PlatformJump, rsp) == JUMP_RSP, "rsp");
_Static_assert(__builtin_offsetof(PlatformJump, rip) == JUMP_RIP, "rip");
_Static_assert(__builtin_offsetof(PlatformJump, mxcsr) == JUMP_MXCSR, "mxcsr");
_Static_assert(__builtin_offsetof(PlatformJump, fpcw) == JUMP_FPCW, "fpcw");
_Static_assert(__builtin_offsetof(PlatformJump, xmm) == JUMP_XMM, "xmm");

// The vector registers are saved with unaligned moves, so the buffer can be
// anywhere.
#define XMM(n, offset) "movups %xmm" #n ", " OFFSET(offset) "(%rcx)\n\t"
#define RESTORE_XMM(n, offset) "movups " OFFSET(offset) "(%rcx), %xmm" #n "\n\t"

//*** PlatformSetJump()
// Saves where the caller is in 'jump' and returns zero. A PlatformLongJump() to
// 'jump' later returns from here again, with one.
__attribute__((naked)) int PlatformSetJump(PlatformJump* jump)
{
    __asm__(
        "movq %rbx, " OFFSET(JUMP_RBX) "(%rcx)\n\t"
        "movq %rbp, " OFFSET(JUMP_RBP) "(%rcx)\n\t"
        "movq %rdi, " OFFSET(JUMP_RDI) "(%rcx)\n\t"
        "movq %rsi, " OFFSET(JUMP_RSI) "(%rcx)\n\t"
        "movq %r12, " OFFSET(JUMP_R12) "(%rcx)\n\t"
        "movq %r13, " OFFSET(JUMP_R13) "(%rcx)\n\t"
        "movq %r14, " OFFSET(JUMP_R14) "(%rcx)\n\t"
        "movq %r15, " OFFSET(JUMP_R15) "(%rcx)\n\t"
        // The stack as the caller has it once this returns, and where it returns
        // to.
        "leaq 8(%rsp), %rdx\n\t"
        "movq %rdx, " OFFSET(JUMP_RSP) "(%rcx)\n\t"
        "movq (%rsp), %rdx\n\t"
        "movq %rdx, " OFFSET(JUMP_RIP) "(%rcx)\n\t"
        "stmxcsr " OFFSET(JUMP_MXCSR) "(%rcx)\n\t"
        "fnstcw " OFFSET(JUMP_FPCW) "(%rcx)\n\t"
        XMM(6, 0x60) XMM(7, 0x70) XMM(8, 0x80) XMM(9, 0x90) XMM(10, 0xA0)
        XMM(11, 0xB0) XMM(12, 0xC0) XMM(13, 0xD0) XMM(14, 0xE0) XMM(15, 0xF0)
        "xorl %eax, %eax\n\t"
        "ret");
}

//*** PlatformLongJump()
// Returns one from the PlatformSetJump() that saved 'jump', whose caller must
// still be running.
__attribute__((naked)) void PlatformLongJump(const PlatformJump* jump)
{
    __asm__(
        "movq " OFFSET(JUMP_RBX) "(%rcx), %rbx\n\t"
        "movq " OFFSET(JUMP_RBP) "(%rcx), %rbp\n\t"
        "movq " OFFSET(JUMP_RDI) "(%rcx), %rdi\n\t"
        "movq " OFFSET(JUMP_RSI) "(%rcx), %rsi\n\t"
        "movq " OFFSET(JUMP_R12) "(%rcx), %r12\n\t"
        "movq " OFFSET(JUMP_R13) "(%rcx), %r13\n\t"
        "movq " OFFSET(JUMP_R14) "(%rcx), %r14\n\t"
        "movq " OFFSET(JUMP_R15) "(%rcx), %r15\n\t"
        "ldmxcsr " OFFSET(JUMP_MXCSR) "(%rcx)\n\t"
        "fldcw " OFFSET(JUMP_FPCW) "(%rcx)\n\t"
        RESTORE_XMM(6, 0x60) RESTORE_XMM(7, 0x70) RESTORE_XMM(8, 0x80)
        RESTORE_XMM(9, 0x90) RESTORE_XMM(10, 0xA0) RESTORE_XMM(11, 0xB0)
        RESTORE_XMM(12, 0xC0) RESTORE_XMM(13, 0xD0) RESTORE_XMM(14, 0xE0)
        RESTORE_XMM(15, 0xF0)
        "movq " OFFSET(JUMP_RSP) "(%rcx), %rsp\n\t"
        "movl $1, %eax\n\t"
        "jmpq *" OFFSET(JUMP_RIP) "(%rcx)");
}
