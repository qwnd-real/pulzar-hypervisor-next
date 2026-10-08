// The memory functions of the C library, which the reference implementation and
// the cryptography both call, declared for a compiler that provides no C
// library headers of its own.
//
// They are defined by the C runtime of whatever this is linked into: the
// host's for the tests, and a file of the image's own for the image.

#ifndef TPM_GUEST_LIBC_STRING_H
#define TPM_GUEST_LIBC_STRING_H

#include <stddef.h>

void* memcpy(void* destination, const void* source, size_t count);
void* memmove(void* destination, const void* source, size_t count);
void* memset(void* destination, int value, size_t count);
int   memcmp(const void* left, const void* right, size_t count);

#endif  // TPM_GUEST_LIBC_STRING_H
