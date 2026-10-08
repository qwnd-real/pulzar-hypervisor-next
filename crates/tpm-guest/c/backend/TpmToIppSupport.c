//** Introduction
//
// The functions in this file are used for initialization of the interface to the
// Intel cryptography primitives.

//** Defines and Includes

#include <Ipp/BnIpp.h>

//*** BnSupportLibInit()
// This does any initialization required by the support library: it chooses the
// generation of the library to run if none was chosen, checks that the memory
// the TPM keeps for the library's contexts is as large as the library asks for,
// and builds the contexts of the curves.
//  Return Type: int
//      TRUE(1)         the library is ready
//      FALSE(0)        the processor cannot run any generation of the library, or
//                      the memory kept for a context is too small
LIB_EXPORT int BnSupportLibInit(void)
{
    if(ippOps == NULL)
        IppSelectGeneration(IppNewestGeneration());
    if(ippOps == NULL)
        return FALSE;
    return TpmIppSymCheck() && TpmIppHashCheck() && BnIppIntegerCheck()
#if ALG_ECC
           && BnIppCurvesInit()
#endif
        ;
}
