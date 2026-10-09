//** Introduction
//
// Choosing the generation of the Intel cryptography primitives to run.
//
// What a generation may use is what its code was compiled to assume, and the
// compiler was told the instruction sets of the processors the generation is
// for. A processor is therefore asked for every one of them, and not only for
// the one that names the generation: it is not enough to have AVX-512 when the
// code was also built to use a bit-manipulation instruction an early AVX-512
// processor lacks.

#include <cpuid.h>
#include <stddef.h>
#include <stdint.h>

#include <Ipp/IppDispatch.h>

extern const IppOps ipp_ops_avx2;
extern const IppOps ipp_ops_avx512;

const IppOps* ippOps = NULL;

// Leaf 1, ECX
#define BASELINE_ECX                                                         \
    (bit_PCLMUL | bit_FMA | bit_MOVBE | bit_POPCNT | bit_AES | bit_OSXSAVE | \
     bit_AVX | bit_F16C | bit_RDRND)

// Leaf 7, EBX: what the AVX2 generation is built to use
#define AVX2_EBX (bit_BMI | bit_AVX2 | bit_BMI2)

// Leaf 7, EBX and ECX: what the AVX-512 generation is built to use on top of it
#define AVX512_EBX                                                         \
    (bit_AVX512F | bit_AVX512DQ | bit_RDSEED | bit_ADX | bit_AVX512IFMA |  \
     bit_AVX512CD | bit_SHA | bit_AVX512BW | bit_AVX512VL)
#define AVX512_ECX                                                              \
    (bit_AVX512VBMI | bit_AVX512VBMI2 | bit_GFNI | bit_VAES | bit_VPCLMULQDQ | \
     bit_AVX512VNNI | bit_AVX512BITALG | bit_AVX512VPOPCNTDQ)

// Leaf 0x80000001, ECX
#define LZCNT_ECX bit_LZCNT

// The state components the operating system saves for the code to use: the
// registers of SSE and AVX, and for AVX-512 the mask registers and the upper
// halves of the 512-bit ones.
#define XCR0_AVX    0x06
#define XCR0_AVX512 (0x06 | 0xe0)

static uint64_t ExtendedControlRegister0(void)
{
    uint32_t low, high;
    __asm__ volatile("xgetbv" : "=a"(low), "=d"(high) : "c"(0));
    return ((uint64_t)high << 32) | low;
}

// The four registers a leaf of CPUID answers with, or false if the processor
// has no such leaf.
typedef struct
{
    unsigned int eax, ebx, ecx, edx;
} Leaf;

static int ReadLeaf(unsigned int leaf, unsigned int subleaf, Leaf* answer)
{
    unsigned int base = leaf & 0x80000000u;
    //
    return __get_cpuid_max(base, NULL) >= leaf
           && __get_cpuid_count(leaf, subleaf, &answer->eax, &answer->ebx, &answer->ecx, &answer->edx);
}

IppGeneration IppNewestGeneration(void)
{
    Leaf features, structured, extended;
    //
    if(!ReadLeaf(1, 0, &features) || !ReadLeaf(7, 0, &structured)
       || !ReadLeaf(0x80000001, 0, &extended))
        return IPP_GENERATION_NONE;

    // The extended control register can only be read once the operating system
    // has said it manages the state it describes.
    if((features.ecx & BASELINE_ECX) != BASELINE_ECX || (extended.ecx & LZCNT_ECX) == 0
       || (structured.ebx & AVX2_EBX) != AVX2_EBX
       || (ExtendedControlRegister0() & XCR0_AVX) != XCR0_AVX)
        return IPP_GENERATION_NONE;

    if((structured.ebx & AVX512_EBX) == AVX512_EBX
       && (structured.ecx & AVX512_ECX) == AVX512_ECX
       && (ExtendedControlRegister0() & XCR0_AVX512) == XCR0_AVX512)
        return IPP_GENERATION_AVX512;
    return IPP_GENERATION_AVX2;
}

IppGeneration IppSelectedGeneration(void)
{
    if(ippOps == &ipp_ops_avx512)
        return IPP_GENERATION_AVX512;
    if(ippOps == &ipp_ops_avx2)
        return IPP_GENERATION_AVX2;
    return IPP_GENERATION_NONE;
}

int IppSelectGeneration(IppGeneration generation)
{
    switch(generation)
    {
        case IPP_GENERATION_NONE:
            ippOps = NULL;
            return 1;
        case IPP_GENERATION_AVX2:
            ippOps = &ipp_ops_avx2;
            break;
        case IPP_GENERATION_AVX512:
            ippOps = &ipp_ops_avx512;
            break;
        default:
            return 0;
    }
    return 1;
}
