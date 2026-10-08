//** Introduction
// This file contains the headers necessary to build the support for the
// TpmBigNum library, and for the TPM's hashes and block cipher, out of the Intel
// cryptography primitives.
#ifndef _BNIPP_H_
#define _BNIPP_H_

#include <stddef.h>
#include <stdint.h>

#include <public/tpm_public.h>
#include <public/prototypes/TpmFail_fp.h>
#include <Ipp/BnToIppMath.h>
#include <BnSupport_Interface.h>
#include <BnUtil_fp.h>
#include <BnMemory_fp.h>
#include <BnMath_fp.h>
#include <BnConvert_fp.h>
#include <Memory_fp.h>

#include <Ipp/IppDispatch.h>

// Room for a number of the library's, in memory the caller keeps. A number in
// the TPM is at most as large as the largest the TPM handles, and the product
// of two of them is the largest the library is asked for.
#define IPP_BN_DIGITS ((2 * LARGEST_NUMBER_BITS + 31) / 32)
#define IPP_BN_BYTES  (8 * IPP_BN_DIGITS + 128)

typedef struct
{
    _Alignas(16) uint8_t context[IPP_BN_BYTES];
} IppBn;

// Makes 'bn' a number of the library with the value of 'value', in 'storage'.
// Returns NULL if the library refused it.
IppsBigNumState* BnIppLoad(IppBn* storage, bigConst value);

// Makes a number of the library that is zero, with room for any result, in
// 'storage'. Returns NULL if the library refused it.
IppsBigNumState* BnIppEmpty(IppBn* storage);

// Stores the value of 'value' in 'bn', which receives nothing if it is null.
// Returns FALSE if it does not fit.
BOOL BnIppStore(bigNum bn, const IppsBigNumState* value);

// What the backend checks of the library at the start of the TPM: that every
// context the TPM keeps in memory of its own is large enough for the library's,
// and that the curves are set up. Each returns TRUE if all is well.
BOOL TpmIppSymCheck(void);
BOOL TpmIppHashCheck(void);
BOOL BnIppIntegerCheck(void);
BOOL BnIppCurvesInit(void);

#endif  // _BNIPP_H_
