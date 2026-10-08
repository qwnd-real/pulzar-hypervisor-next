//** Introduction
//
// The platform configuration registers of the TPM, which are what a platform
// profile defines, and what they start as.
//
// The profile says which registers there are, which localities may extend and
// reset each, and which of them restart as all ones rather than all zeros. The
// registers that firmware measures into are the first sixteen. They begin at
// zero and are extended; this TPM is given the values firmware measured into
// the physical TPM before it is handed to anything else.

#include "Tpm.h"

// The initial value of PCR attributes.  The value of these fields should be
// consistent with the platform profile.  The bitfield meanings are defined by
// the TPM Reference code.
// The number of registers is IMPLEMENTATION_PCR, which is twenty four.
static const PCR_Attributes s_initAttributes[] = {
    // PCR 0 - 15, the registers measured into by the static root of trust
    // PCR[0]
    {
        1,  // save state
        0,  // in the "do not increment the PcrCounter" group? (0 = increment the PcrCounter)
        0,  // supportsPolicyAuth group number? 0 = policyAuth not supported for this PCR.
        0,  // supportsAuthValue group number? 0 = AuthValue not supported for this PCR.
        0,  // 0 = reset localities (cannot reset)
        0x1F  // 0x1F = extendlocalities [0,4]
    },
    {1, 0, 0, 0, 0, 0x1F},  // PCR 1-3
    {1, 0, 0, 0, 0, 0x1F},
    {1, 0, 0, 0, 0, 0x1F},
    {1, 0, 0, 0, 0, 0x1F},  // PCR 4-6
    {1, 0, 0, 0, 0, 0x1F},
    {1, 0, 0, 0, 0, 0x1F},
    {1, 0, 0, 0, 0, 0x1F},  // PCR 7-9
    {1, 0, 0, 0, 0, 0x1F},
    {1, 0, 0, 0, 0, 0x1F},
    {1, 0, 0, 0, 0, 0x1F},  // PCR 10-12
    {1, 0, 0, 0, 0, 0x1F},
    {1, 0, 0, 0, 0, 0x1F},
    {1, 0, 0, 0, 0, 0x1F},  // PCR 13-15
    {1, 0, 0, 0, 0, 0x1F},
    {1, 0, 0, 0, 0, 0x1F},

    // these PCRs are never saved
    {0, 0, 0, 0, 0x0F, 0x1F},  // PCR 16, Debug, reset allowed, extend all
    {0, 0, 0, 0, 0x10, 0x1C},  // PCR 17, Locality 4, extend loc 2+
    {0, 0, 0, 0, 0x10, 0x1C},  // PCR 18, Locality 3, extend loc 2+
    {0, 0, 0, 0, 0x10, 0x0C},  // PCR 19, Locality 2, extend loc 2, 3
    // these three support doNotIncrement, PolicyAuth, and AuthValue.
    {0, 1, 1, 1, 0x14, 0x0E},  // PCR 20, Locality 1, extend loc 1, 2, 3
    {0, 1, 1, 1, 0x14, 0x04},  // PCR 21, Dynamic OS, extend loc 2
    {0, 1, 1, 1, 0x14, 0x04},  // PCR 22, Dynamic OS, extend loc 2
    {0, 0, 0, 0, 0x0F, 0x1F},  // PCR 23, reset allowed, App specific, extend all
};

#ifndef ARRAYSIZE
#  define ARRAYSIZE(a) (sizeof(a) / sizeof(a[0]))
#endif

MUST_BE(ARRAYSIZE(s_initAttributes) == IMPLEMENTATION_PCR);

// The banks that are active in a TPM that has just been manufactured, which is
// every hash the TPM implements.
static const TPM_ALG_ID s_defaultActivePcrBanks[] = {
#if ALG_SHA1
    TPM_ALG_SHA1,
#endif
#if ALG_SHA256
    TPM_ALG_SHA256,
#endif
#if ALG_SHA384
    TPM_ALG_SHA384,
#endif
#if ALG_SHA512
    TPM_ALG_SHA512,
#endif
};

//*** _platPcr__NumberOfPcrs()
// The number of registers the platform defines.
UINT32 _platPcr__NumberOfPcrs(void)
{
    return ARRAYSIZE(s_initAttributes);
}

//*** _platPcr__GetPcrInitializationAttributes()
// Return the initialization attributes of a given PCR. 'pcrNumber' is expected
// to be in [0, _platPcr__NumberOfPcrs), and the attributes of PCR[0] are
// returned if it is not.
PCR_Attributes _platPcr__GetPcrInitializationAttributes(UINT32 pcrNumber)
{
    if(pcrNumber >= _platPcr__NumberOfPcrs())
        pcrNumber = 0;
    return s_initAttributes[pcrNumber];
}

//*** _platPcr_IsPcrBankDefaultActive()
// Whether the given PCR algorithm is active in a new TPM.
BOOL _platPcr_IsPcrBankDefaultActive(TPM_ALG_ID pcrAlg)
{
    for(size_t i = 0; i < ARRAYSIZE(s_defaultActivePcrBanks); i++)
    {
        if(s_defaultActivePcrBanks[i] == pcrAlg)
            return TRUE;
    }
    return FALSE;
}

//*** _platPcr__GetInitialValueForPcr()
// Fill a given buffer with the PCR initialization value for a particular PCR and
// hash combination, and return its length.
TPM_RC _platPcr__GetInitialValueForPcr(
    UINT32     pcrNumber,        // IN: PCR to be initialized
    TPM_ALG_ID pcrAlg,           // IN: Algorithm of the PCR Bank being initialized
    BYTE       startupLocality,  // IN: locality where startup is being called from
    BYTE*      pcrData,          // OUT: buffer to put PCR initialization value into
    uint16_t   bufferSize,       // IN: maximum size of value buffer can hold
    uint16_t*  pcrLength  // OUT: size of initialization value returned in pcrBuffer
)
{
    uint16_t       pcrSize = CryptHashGetDigestSize(pcrAlg);
    PCR_Attributes pcrAttributes;
    BYTE           defaultValue = 0;
    //
    pAssert_RC(pcrNumber < _platPcr__NumberOfPcrs());
    pAssert_RC(bufferSize >= pcrSize);
    pAssert_RC(pcrLength != NULL);
    pcrAttributes = _platPcr__GetPcrInitializationAttributes(pcrNumber);
    // PCRs that can be cleared from locality 4 are DRTM and initialize to all 0xFF
    if((pcrAttributes.resetLocality & 0x10) != 0)
        defaultValue = 0xFF;
    MemorySet(pcrData, defaultValue, pcrSize);
    if(pcrNumber == HCRTM_PCR)
        pcrData[pcrSize - 1] = startupLocality;
    *pcrLength = pcrSize;
    return TPM_RC_SUCCESS;
}
