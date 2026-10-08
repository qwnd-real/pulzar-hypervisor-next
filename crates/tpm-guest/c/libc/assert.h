// An assertion that is compiled out, as the standard's is in a build that
// defines NDEBUG, which is the only kind of build there is of this code.
//
// The reference implementation checks its own invariants itself and enters
// failure mode when one does not hold, so a failed assertion would only be a
// way to stop that TPM without telling the guest why.

#ifndef TPM_GUEST_LIBC_ASSERT_H
#define TPM_GUEST_LIBC_ASSERT_H

#ifndef NDEBUG
#  error the TPM is built without assertions
#endif

#define assert(condition) ((void)0)

#endif  // TPM_GUEST_LIBC_ASSERT_H
