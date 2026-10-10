//** Introduction
//
// The TPM's entropy.
//
// Entropy comes from the processor's hardware random number generators:
// RDSEED, which is the one made for seeding, and RDRAND when RDSEED keeps
// declining. Both can decline when asked more often than they can answer, and
// are asked again a bounded number of times before they are taken to have
// failed.

#include <immintrin.h>

#include "Tpm.h"

#include "PlatformInternal.h"

// How many times a generator is asked before it is taken to have failed.
#define ATTEMPTS 100

// The last block of entropy produced. The standard asks of a generator that each
// block of its output be compared with the one before it, and that the generator
// be taken to have failed if two are the same.
static uint64_t s_lastBlock;
static int      s_haveLastBlock;

// The generators are reached through the compiler's builtins rather than the
// intrinsics of <immintrin.h>, which some versions of clang declare for a
// Windows target only where the whole file is compiled for the feature.
__attribute__((target("rdseed"))) static int Seed(unsigned long long* block)
{
    for(int attempt = 0; attempt < ATTEMPTS; attempt++)
    {
        if(__builtin_ia32_rdseed64_step(block))
            return TRUE;
        _mm_pause();
    }
    return FALSE;
}

__attribute__((target("rdrnd"))) static int Random(unsigned long long* block)
{
    for(int attempt = 0; attempt < ATTEMPTS; attempt++)
    {
        if(__builtin_ia32_rdrand64_step(block))
            return TRUE;
        _mm_pause();
    }
    return FALSE;
}

//*** PlatformEntropyReset()
// Forgets what the entropy source last produced.
void PlatformEntropyReset(void)
{
    s_haveLastBlock = FALSE;
}

//*** _plat__GetEntropy()
// This function is used to get available hardware entropy. It gives eight bytes
// at a time, which the TPM asks again for if it wants more.
//  Return Type: int32_t
//  < 0        hardware failure of the entropy generator, this is sticky
// >= 0        the returned amount of entropy (bytes)
LIB_EXPORT int32_t _plat__GetEntropy(unsigned char* entropy,  // output buffer
                                     uint32_t       amount    // amount requested
)
{
    unsigned long long block;
    uint32_t           produced;
    //
    if(amount == 0)
    {
        // The source is started when the TPM is powered on.
        PlatformEntropyReset();
        return 0;
    }
    if(PlatformSources.entropy != NULL)
        return PlatformSources.entropy(entropy, amount);
    if(!Seed(&block) && !Random(&block))
        return -1;
    // The first block after the source starts is kept for the comparison with the
    // next and is not used.
    if(!s_haveLastBlock)
    {
        s_haveLastBlock = TRUE;
        s_lastBlock     = block;
        if(!Seed(&block) && !Random(&block))
            return -1;
    }
    if(block == s_lastBlock)
        return -1;
    s_lastBlock = block;
    produced    = amount < sizeof(block) ? amount : (uint32_t)sizeof(block);
    memcpy(entropy, &block, produced);
    return (int32_t)produced;
}
