//** Introduction
//
// What the code of the image expects of a C runtime, for an image that has none.
//
// The reference implementation and the cryptography call the memory functions
// of the C library, and the compiler calls them too, for copies it makes of its
// own. The cryptography, compiled for Windows, also calls the byte swaps the
// Microsoft runtime provides, and refers to the symbol that runtime defines to
// say that floating point is used. The compiler calls __chkstk() in the prologue
// of every function whose frame is larger than a page.
//
// The copies and fills are the string instructions, which the processors this
// image runs on execute at the speed of their widest stores.

#include <stddef.h>
#include <stdint.h>

void*         memcpy(void* destination, const void* source, size_t count);
void*         memmove(void* destination, const void* source, size_t count);
void*         memset(void* destination, int value, size_t count);
int           memcmp(const void* left, const void* right, size_t count);
unsigned long _byteswap_ulong(unsigned long value);
uint64_t      _byteswap_uint64(uint64_t value);
void          __chkstk(void);
extern int    _fltused;

int _fltused;

void* memcpy(void* destination, const void* source, size_t count)
{
    void* result = destination;
    //
    __asm__ volatile("rep movsb"
                     : "+D"(destination), "+S"(source), "+c"(count)
                     :
                     : "memory");
    return result;
}

void* memmove(void* destination, const void* source, size_t count)
{
    // Copying forwards is right unless the destination starts inside the
    // source, which is copied backwards instead, from its last byte.
    if((uintptr_t)destination - (uintptr_t)source >= count)
        return memcpy(destination, source, count);
    unsigned char*       to   = (unsigned char*)destination + count - 1;
    const unsigned char* from = (const unsigned char*)source + count - 1;
    __asm__ volatile("std\n\t"
                     "rep movsb\n\t"
                     "cld"
                     : "+D"(to), "+S"(from), "+c"(count)
                     :
                     : "memory");
    return destination;
}

void* memset(void* destination, int value, size_t count)
{
    void* result = destination;
    //
    __asm__ volatile("rep stosb"
                     : "+D"(destination), "+c"(count)
                     : "a"(value)
                     : "memory");
    return result;
}

int memcmp(const void* left, const void* right, size_t count)
{
    const unsigned char* a = left;
    const unsigned char* b = right;
    //
    for(size_t at = 0; at < count; at++)
        if(a[at] != b[at])
            return a[at] < b[at] ? -1 : 1;
    return 0;
}

unsigned long _byteswap_ulong(unsigned long value)
{
    return __builtin_bswap32(value);
}

uint64_t _byteswap_uint64(uint64_t value)
{
    return __builtin_bswap64(value);
}

//*** __chkstk()
// Touches each page of the frame about to be made, 'rax' bytes below the
// caller's stack, from the top down, so that a frame that would reach past the
// end of the stack faults on the unmapped page there rather than reaching over
// it. Every register but the flags is left as it was.
__attribute__((naked)) void __chkstk(void)
{
    __asm__("pushq %rcx\n\t"
            "pushq %rax\n\t"
            // The caller's stack: above the two registers and the return address.
            "leaq 24(%rsp), %rcx\n\t"
            "cmpq $0x1000, %rax\n\t"
            "jb 2f\n"
            "1:\n\t"
            "subq $0x1000, %rcx\n\t"
            "testq %rcx, (%rcx)\n\t"
            "subq $0x1000, %rax\n\t"
            "cmpq $0x1000, %rax\n\t"
            "ja 1b\n"
            "2:\n\t"
            "subq %rax, %rcx\n\t"
            "testq %rcx, (%rcx)\n\t"
            "popq %rax\n\t"
            "popq %rcx\n\t"
            "retq");
}
