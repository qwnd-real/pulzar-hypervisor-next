//** Introduction
//
// This header file is used to 'splice' the Intel cryptography primitives into
// the TPM code as its block cipher.
//
// The TPM asks of a library a single block encrypted or decrypted under a key
// schedule it keeps on its own stack, and builds every mode of operation on
// that. The key schedule here is the library's context for the key: it is
// initialized in place, and must not be moved or copied afterwards.

// All of the library-dependent headers should have the same guard to that only the
// first one gets defined.
#ifndef SYM_LIB_DEFINED
#define SYM_LIB_DEFINED

#define SYM_LIB_IPP

#include <stdint.h>

//***************************************************************
//** Links to the AES code
//***************************************************************

// The size of the library's context for an AES key, for either direction and
// every key size, which the library reports and is checked against at start.
#define IPP_AES_CONTEXT_SIZE 576

typedef struct
{
    _Alignas(16) uint8_t context[IPP_AES_CONTEXT_SIZE];
} tpmKeyScheduleAES;

// The Crypt functions that call the block encryption function use the parameters
// in the order:
//  1) keySchedule
//  2) in buffer
//  3) out buffer
// The functions below take the key schedule last, so the values are swizzled
// into the order they expect.
#define SWIZZLE(keySchedule, in, out) \
    (const BYTE*)(in), (BYTE*)(out), (void*)(keySchedule)

// Define the order of parameters to the functions that do block encryption
// and decryption.
typedef void (*TpmCryptSetSymKeyCall_t)(const BYTE* in, BYTE* out, void* keySchedule);

// Sets up a key schedule for either direction. The key is 'keySizeInBits' long.
// Returns zero, as the TPM expects of a function that sets up a key; a key the
// library refuses puts the TPM into failure mode.
int TpmIppAesSetKey(const uint8_t* key, int keySizeInBits, void* keySchedule);

// Encrypts or decrypts the one block at 'in' into 'out'.
void TpmIppAesEncrypt(const uint8_t* in, uint8_t* out, void* keySchedule);
void TpmIppAesDecrypt(const uint8_t* in, uint8_t* out, void* keySchedule);

#define TpmCryptSetEncryptKeyAES(key, keySizeInBits, schedule) \
    TpmIppAesSetKey((key), (keySizeInBits), (schedule))
#define TpmCryptSetDecryptKeyAES(key, keySizeInBits, schedule) \
    TpmIppAesSetKey((key), (keySizeInBits), (schedule))
#define TpmCryptEncryptAES TpmIppAesEncrypt
#define TpmCryptDecryptAES TpmIppAesDecrypt

// Forward reference

typedef union tpmCryptKeySchedule_t tpmCryptKeySchedule_t;

// This definition would change if there were something to report
#define SymLibSimulationEnd()

#endif  // SYM_LIB_DEFINED
