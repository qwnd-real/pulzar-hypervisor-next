//** Introduction
//
// The hash functions of the TPM, on the Intel cryptography primitives.
//
// A hash state is the library's context, held in the memory the TPM reserves
// for a state of that hash. The context points into itself, which is why it
// is moved only by the library: a copy duplicates it, an export packs it into a
// blob that can be placed anywhere, and an import unpacks one into a context
// that is set up for the hash first.

#include <limits.h>

#include <Ipp/BnIpp.h>
#include <Ipp/TpmToIppHash.h>

// The most the library is asked to hash in one call, whose length is an int.
#define HASH_CHUNK ((size_t)INT_MAX / 2)

static void Start(void* state, const IppsHashMethod* method)
{
    if(IPP.ippsHashInit_rmf((IppsHashState_rmf*)state, method) != ippStsNoErr)
        FAIL(FATAL_ERROR_CRYPTO);
}

//*** TpmIppHashStart_SHA1()
// Starts a hash in 'state'. One for each hash, as each has a method of its own.
void TpmIppHashStart_SHA1(void* state)
{
    Start(state, IPP.ippsHashMethod_SHA1_TT());
}

void TpmIppHashStart_SHA256(void* state)
{
    Start(state, IPP.ippsHashMethod_SHA256_TT());
}

void TpmIppHashStart_SHA384(void* state)
{
    Start(state, IPP.ippsHashMethod_SHA384_TT());
}

void TpmIppHashStart_SHA512(void* state)
{
    Start(state, IPP.ippsHashMethod_SHA512_TT());
}

//*** TpmIppHashData()
// Adds 'size' bytes at 'buffer' to the hash.
void TpmIppHashData(void* state, const uint8_t* buffer, size_t size)
{
    while(size > 0)
    {
        size_t chunk = size < HASH_CHUNK ? size : HASH_CHUNK;
        //
        if(IPP.ippsHashUpdate_rmf(buffer, (int)chunk, (IppsHashState_rmf*)state)
           != ippStsNoErr)
            FAIL(FATAL_ERROR_CRYPTO);
        buffer += chunk;
        size -= chunk;
    }
}

//*** TpmIppHashEnd()
// Finishes the hash and writes the digest to 'digest'.
void TpmIppHashEnd(uint8_t* digest, void* state)
{
    if(IPP.ippsHashFinal_rmf(digest, (IppsHashState_rmf*)state) != ippStsNoErr)
        FAIL(FATAL_ERROR_CRYPTO);
}

//*** TpmIppHashStateCopy()
// Copies a state to one that need not have been started.
void TpmIppHashStateCopy(void* to, const void* from, size_t size)
{
    NOT_REFERENCED(size);
    if(IPP.ippsHashDuplicate_rmf((const IppsHashState_rmf*)from, (IppsHashState_rmf*)to)
       != ippStsNoErr)
        FAIL(FATAL_ERROR_CRYPTO);
}

//*** TpmIppHashStateExport()
// Packs a state into the blob at 'to', which holds a state's size.
void TpmIppHashStateExport(uint8_t* to, const void* from, size_t size)
{
    if(IPP.ippsHashPack_rmf((const IppsHashState_rmf*)from, to, (int)size) != ippStsNoErr)
        FAIL(FATAL_ERROR_CRYPTO);
}

// Unpacks a blob into a state started for the hash it holds. The library takes
// the hash's method from the state and not from the blob, because the method is
// code and a blob can outlive the code that wrote it.
static void Import(void* to, const uint8_t* from, const IppsHashMethod* method)
{
    Start(to, method);
    if(IPP.ippsHashUnpack_rmf(from, (IppsHashState_rmf*)to) != ippStsNoErr)
        FAIL(FATAL_ERROR_CRYPTO);
}

//*** TpmIppHashStateImport_SHA1()
// Makes a state of the hash out of a blob an export wrote. One for each hash.
void TpmIppHashStateImport_SHA1(void* to, const uint8_t* from, size_t size)
{
    NOT_REFERENCED(size);
    Import(to, from, IPP.ippsHashMethod_SHA1_TT());
}

void TpmIppHashStateImport_SHA256(void* to, const uint8_t* from, size_t size)
{
    NOT_REFERENCED(size);
    Import(to, from, IPP.ippsHashMethod_SHA256_TT());
}

void TpmIppHashStateImport_SHA384(void* to, const uint8_t* from, size_t size)
{
    NOT_REFERENCED(size);
    Import(to, from, IPP.ippsHashMethod_SHA384_TT());
}

void TpmIppHashStateImport_SHA512(void* to, const uint8_t* from, size_t size)
{
    NOT_REFERENCED(size);
    Import(to, from, IPP.ippsHashMethod_SHA512_TT());
}

// Checks that a hash's state is as large as the library's context for it.
static BOOL StateFits(const IppsHashMethod* method, size_t size)
{
    int needed;
    //
    return IPP.ippsHashGetSizeOptimal_rmf(&needed, method) == ippStsNoErr
           && (size_t)needed <= size;
}

//*** TpmIppHashCheck()
// Checks that the states the TPM keeps are as large as the library's.
BOOL TpmIppHashCheck(void)
{
    return StateFits(IPP.ippsHashMethod_SHA1_TT(), sizeof(tpmHashStateSHA1_t))
           && StateFits(IPP.ippsHashMethod_SHA256_TT(), sizeof(tpmHashStateSHA256_t))
           && StateFits(IPP.ippsHashMethod_SHA384_TT(), sizeof(tpmHashStateSHA384_t))
           && StateFits(IPP.ippsHashMethod_SHA512_TT(), sizeof(tpmHashStateSHA512_t));
}
