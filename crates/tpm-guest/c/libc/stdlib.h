// The byte-swap and rotate functions of Microsoft's C library, which the
// cryptography includes this header for when it is compiled for a Windows
// target, as it is here.
//
// Defined here, each as the compiler's own builtin: a freestanding compile
// does not take a declaration of them for the builtin it would be in a hosted
// one, and an image that called them would have nothing to call.

#ifndef TPM_GUEST_LIBC_STDLIB_H
#define TPM_GUEST_LIBC_STDLIB_H

#include <stddef.h>

static __inline unsigned short _byteswap_ushort(unsigned short value)
{
    return __builtin_bswap16(value);
}

static __inline unsigned long _byteswap_ulong(unsigned long value)
{
    return __builtin_bswap32(value);
}

static __inline unsigned long long _byteswap_uint64(unsigned long long value)
{
    return __builtin_bswap64(value);
}

static __inline unsigned long _lrotl(unsigned long value, int shift)
{
    return __builtin_rotateleft32(value, (unsigned int)shift);
}

static __inline unsigned long _lrotr(unsigned long value, int shift)
{
    return __builtin_rotateright32(value, (unsigned int)shift);
}

#endif  // TPM_GUEST_LIBC_STDLIB_H
