//** Introduction
//
// Which generation of the Intel cryptography primitives the TPM computes with.
//
// The generations are chosen between once, when the TPM starts, by what the
// processor reports it can run. The choice is made through the table of
// functions of the generation, so every call into the library goes to code
// compiled for no more than the processor has.

#ifndef IPP_DISPATCH_H
#define IPP_DISPATCH_H

#include <Ipp/IppOps.h>

// The generations, oldest first. Each runs on everything the one before it does
// and more, so a processor that runs a generation runs all the earlier ones.
typedef enum
{
    IPP_GENERATION_NONE = 0,  // the processor can run none of them
    IPP_GENERATION_AVX2,      // AVX2 and the instructions that come with it
    IPP_GENERATION_AVX512     // AVX-512 with the integer multiply-add and the rest
                              // of what the Ice Lake processors added
} IppGeneration;

// The table of the generation that was selected, and null before one is.
extern const IppOps* ippOps;

// Calls a function of the library through the table of the selected generation.
#define IPP (*ippOps)

// The newest generation the processor and the operating system it runs under
// can run, from what the processor reports.
IppGeneration IppNewestGeneration(void);

// The generation the library runs, or IPP_GENERATION_NONE before one is
// selected.
IppGeneration IppSelectedGeneration(void);

// Makes 'generation' the one the library runs, if the processor can run it.
// Selecting IPP_GENERATION_NONE forgets the selection, so the newest is chosen
// the next time the TPM starts. Returns 1 if the selection was made.
int IppSelectGeneration(IppGeneration generation);

#endif  // IPP_DISPATCH_H
