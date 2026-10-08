//** Introduction
//
// The functions of the Intel cryptography primitives that the TPM calls, as one
// table for each processor generation the library is built for.
//
// The library is built once per generation, each with its own prefix on every
// symbol, and none of them is chosen by the library itself. The backend calls
// the library through the table of the generation it selected, so that one
// binary holds the code of every generation and runs the one the processor it
// finds itself on can.

#ifndef IPP_OPS_H
#define IPP_OPS_H

#include <ippcp.h>

// Every function the backend calls. A function used is added here and nowhere
// else: the table, its two instances and the call sites all follow from this.
// clang-format off
#define IPP_OPS(X)                         \
    X(ippsHashMethod_SHA1_TT)              \
    X(ippsHashMethod_SHA256_TT)            \
    X(ippsHashMethod_SHA384_TT)            \
    X(ippsHashMethod_SHA512_TT)            \
    X(ippsHashGetSizeOptimal_rmf)          \
    X(ippsHashInit_rmf)                    \
    X(ippsHashUpdate_rmf)                  \
    X(ippsHashFinal_rmf)                   \
    X(ippsHashDuplicate_rmf)               \
    X(ippsHashPack_rmf)                    \
    X(ippsHashUnpack_rmf)                  \
    X(ippsAESGetSize)                      \
    X(ippsAESInit)                         \
    X(ippsAESEncryptECB)                   \
    X(ippsAESDecryptECB)                   \
    X(ippsBigNumGetSize)                   \
    X(ippsBigNumInit)                      \
    X(ippsSet_BN)                          \
    X(ippsRef_BN)                          \
    X(ippsGetOctString_BN)                 \
    X(ippsMul_BN)                          \
    X(ippsDiv_BN)                          \
    X(ippsGcd_BN)                          \
    X(ippsModInv_BN)                       \
    X(ippsRSA_GetSizePublicKey)            \
    X(ippsRSA_InitPublicKey)               \
    X(ippsRSA_SetPublicKey)                \
    X(ippsRSA_GetBufferSizePublicKey)      \
    X(ippsRSA_Encrypt)                     \
    X(ippsRSA_GetSizePrivateKeyType1)      \
    X(ippsRSA_InitPrivateKeyType1)         \
    X(ippsRSA_SetPrivateKeyType1)          \
    X(ippsRSA_GetBufferSizePrivateKey)     \
    X(ippsRSA_Decrypt)                     \
    X(ippsGFpMethod_p256r1)                \
    X(ippsGFpMethod_p384r1)                \
    X(ippsGFpGetSize)                      \
    X(ippsGFpInitFixed)                    \
    X(ippsGFpElementGetSize)               \
    X(ippsGFpElementInit)                  \
    X(ippsGFpGetElement)                   \
    X(ippsGFpECGetSize)                    \
    X(ippsGFpECInitStd256r1)               \
    X(ippsGFpECInitStd384r1)               \
    X(ippsGFpECScratchBufferSize)          \
    X(ippsGFpECPointGetSize)               \
    X(ippsGFpECPointInit)                  \
    X(ippsGFpECSetPointAtInfinity)         \
    X(ippsGFpECGetPoint)                   \
    X(ippsGFpECTstPoint)                   \
    X(ippsGFpECCmpPoint)                   \
    X(ippsGFpECCpyPoint)                   \
    X(ippsGFpECMulPoint)                   \
    X(ippsGFpECAddPoint)
// clang-format on

typedef struct
{
#define IPP_OPS_MEMBER(name) __typeof__(&name) name;
    IPP_OPS(IPP_OPS_MEMBER)
#undef IPP_OPS_MEMBER
} IppOps;

#endif  // IPP_OPS_H
