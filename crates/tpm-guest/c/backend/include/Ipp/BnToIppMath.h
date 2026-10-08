//** Introduction
// This file contains the functions called by the TpmBigNum library to provide
// the TpmBigNum + Intel cryptography primitives math support.
//
// The library keeps a big number as an array of 32-bit digits, least
// significant first, and the TPM keeps one as an array of words of the
// processor's width, least significant first. On the little-endian processor
// this is built for those are the same bytes, so a number crosses between them
// by copying digits and without any rearrangement.

#ifndef _BN_TO_IPP_MATH_H_
#define _BN_TO_IPP_MATH_H_

#define MATH_LIB_IPP

// Require TPM Big Num types
#if !defined(MATH_LIB_TPMBIGNUM) && !defined(_BNIPP_H_)
#  error this interface expects to be used from TpmBigNum
#endif

#include <BnValues.h>

// Make sure that the library is using the correct size for a crypt word. The
// conversions read a word as two digits.
#if RADIX_BITS != 64
#  error the Intel cryptography primitives interface needs 64-bit words
#endif

// A curve the library has been set up for. Defined with the code that makes
// them.
typedef struct IppCurve IppCurve;

typedef struct
{
    const TPMBN_ECC_CURVE_CONSTANTS* C;      // the TPM curve values
    const IppCurve*                  curve;  // the library's contexts for the curve
} IPP_CURVE_DATA;

// Define the curve data type expected by the TpmBigNum library:
typedef IPP_CURVE_DATA bigCurveData;

TPM_INLINE const TPMBN_ECC_CURVE_CONSTANTS* AccessCurveConstants(
    const bigCurveData* E)
{
    return E->C;
}

// This definition would change if there were something to report
#define MathLibSimulationEnd()

#endif  // _BN_TO_IPP_MATH_H_
