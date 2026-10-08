//** Introduction
//
// This header file is used to 'splice' the Intel cryptography primitives into
// the TPM code as its hash functions.
//
// The library's hash state is made of pointers into itself, which is what a
// state cannot be copied by value for: it is duplicated, exported and imported
// by the library's own functions instead, each of which sets the pointers
// again. The TPM already treats a state that way, copying one only through the
// methods defined below.
//
#ifndef HASH_LIB_DEFINED
#define HASH_LIB_DEFINED

#define HASH_LIB_IPP

#include <stddef.h>
#include <stdint.h>

//***************************************************************
//** Links to the hash code
//***************************************************************

// The sizes of the library's state for each hash, which the library reports and
// are checked against at start. They differ with the hash because the state
// holds a block of the message and the hash computed so far.
#define IPP_HASH_STATE_SIZE_SHA1   144
#define IPP_HASH_STATE_SIZE_SHA256 152
#define IPP_HASH_STATE_SIZE_SHA384 248
#define IPP_HASH_STATE_SIZE_SHA512 248

// Redefine the internal name used for each of the hash state structures to the
// name used by the library.
// These defines need to be known in all parts of the TPM so that the structure
// sizes can be properly computed when needed.
#define IPP_HASH_STATE_TYPE(name)                                 \
    typedef struct                                                \
    {                                                             \
        _Alignas(8) uint8_t state[IPP_HASH_STATE_SIZE_##name];    \
    } tpmHashState##name##_t

IPP_HASH_STATE_TYPE(SHA1);
IPP_HASH_STATE_TYPE(SHA256);
IPP_HASH_STATE_TYPE(SHA384);
IPP_HASH_STATE_TYPE(SHA512);

// The functions behind the methods. Each takes the state as the pointer to it
// that the TPM holds, which the library reads as its own.
void TpmIppHashStart_SHA1(void* state);
void TpmIppHashStart_SHA256(void* state);
void TpmIppHashStart_SHA384(void* state);
void TpmIppHashStart_SHA512(void* state);
void TpmIppHashData(void* state, const uint8_t* buffer, size_t size);
void TpmIppHashEnd(uint8_t* digest, void* state);
void TpmIppHashStateCopy(void* to, const void* from, size_t size);
void TpmIppHashStateExport(uint8_t* to, const void* from, size_t size);
void TpmIppHashStateImport_SHA1(void* to, const uint8_t* from, size_t size);
void TpmIppHashStateImport_SHA256(void* to, const uint8_t* from, size_t size);
void TpmIppHashStateImport_SHA384(void* to, const uint8_t* from, size_t size);
void TpmIppHashStateImport_SHA512(void* to, const uint8_t* from, size_t size);

// The defines below are only needed when compiling CryptHash.c or CryptSmac.c.
// This isolation is primarily to avoid name space collision. However, if there
// is a real collision, it will likely show up when the linker tries to put things
// together.

#ifdef _CRYPT_HASH_C_

typedef BYTE*       PBYTE;
typedef const BYTE* PCBYTE;

// Define the interface between CryptHash.c to the functions provided by the
// library. For each method, define the calling parameters of the method and then
// define how the method is invoked in CryptHash.c.
//
// All hashes are required to have the same calling sequence. If they don't, create
// a simple adaptation function that converts from the "standard" form of the call
// to the form used by the specific hash.
//
// The macro that calls the method also defines how the
// parameters get swizzled between the default form (in CryptHash.c)and the
// library form.
//
// Initialize the hash context
#  define HASH_START_METHOD_DEF void(HASH_START_METHOD)(PANY_HASH_STATE state)
#  define HASH_START(hashState) ((hashState)->def->method.start)(&(hashState)->state);

// Add data to the hash
#  define HASH_DATA_METHOD_DEF \
      void(HASH_DATA_METHOD)(PANY_HASH_STATE state, PCBYTE buffer, size_t size)
#  define HASH_DATA(hashState, dInSize, dIn) \
      ((hashState)->def->method.data)(&(hashState)->state, dIn, dInSize)

// Finalize the hash and get the digest
#  define HASH_END_METHOD_DEF \
      void(HASH_END_METHOD)(BYTE * buffer, PANY_HASH_STATE state)
#  define HASH_END(hashState, buffer) \
      ((hashState)->def->method.end)(buffer, &(hashState)->state)

// Copy the hash context
// Note: The library's states are copied by the library, which sets the pointers
// within the copy to point into itself.
#  define HASH_STATE_COPY_METHOD_DEF \
      void(HASH_STATE_COPY_METHOD)(  \
          PANY_HASH_STATE to, PCANY_HASH_STATE from, size_t size)
#  define HASH_STATE_COPY(hashStateOut, hashStateIn)            \
      ((hashStateIn)->def->method.copy)(&(hashStateOut)->state, \
                                        &(hashStateIn)->state,  \
                                        (hashStateIn)->def->contextSize)

// Copy (with reformatting when necessary) an internal hash structure to an
// external blob
#  define HASH_STATE_EXPORT_METHOD_DEF \
      void(HASH_STATE_EXPORT_METHOD)(BYTE * to, PCANY_HASH_STATE from, size_t size)
#  define HASH_STATE_EXPORT(to, hashStateFrom)           \
      ((hashStateFrom)->def->method.copyOut)(            \
          &(((BYTE*)(to))[offsetof(HASH_STATE, state)]), \
          &(hashStateFrom)->state,                       \
          (hashStateFrom)->def->contextSize)

// Copy from an external blob to an internal formate (with reformatting when
// necessary
#  define HASH_STATE_IMPORT_METHOD_DEF \
      void(HASH_STATE_IMPORT_METHOD)(  \
          PANY_HASH_STATE to, const BYTE* from, size_t size)
#  define HASH_STATE_IMPORT(hashStateTo, from)                   \
      ((hashStateTo)->def->method.copyIn)(                       \
          &(hashStateTo)->state,                                 \
          &(((const BYTE*)(from))[offsetof(HASH_STATE, state)]), \
          (hashStateTo)->def->contextSize)

// Function aliases. The code in CryptHash.c uses the internal designation for the
// functions. These need to be translated to the function names of the library.
#  define tpmHashStart_SHA1          TpmIppHashStart_SHA1
#  define tpmHashData_SHA1           TpmIppHashData
#  define tpmHashEnd_SHA1            TpmIppHashEnd
#  define tpmHashStateCopy_SHA1      TpmIppHashStateCopy
#  define tpmHashStateExport_SHA1    TpmIppHashStateExport
#  define tpmHashStateImport_SHA1    TpmIppHashStateImport_SHA1
#  define tpmHashStart_SHA256        TpmIppHashStart_SHA256
#  define tpmHashData_SHA256         TpmIppHashData
#  define tpmHashEnd_SHA256          TpmIppHashEnd
#  define tpmHashStateCopy_SHA256    TpmIppHashStateCopy
#  define tpmHashStateExport_SHA256  TpmIppHashStateExport
#  define tpmHashStateImport_SHA256  TpmIppHashStateImport_SHA256
#  define tpmHashStart_SHA384        TpmIppHashStart_SHA384
#  define tpmHashData_SHA384         TpmIppHashData
#  define tpmHashEnd_SHA384          TpmIppHashEnd
#  define tpmHashStateCopy_SHA384    TpmIppHashStateCopy
#  define tpmHashStateExport_SHA384  TpmIppHashStateExport
#  define tpmHashStateImport_SHA384  TpmIppHashStateImport_SHA384
#  define tpmHashStart_SHA512        TpmIppHashStart_SHA512
#  define tpmHashData_SHA512         TpmIppHashData
#  define tpmHashEnd_SHA512          TpmIppHashEnd
#  define tpmHashStateCopy_SHA512    TpmIppHashStateCopy
#  define tpmHashStateExport_SHA512  TpmIppHashStateExport
#  define tpmHashStateImport_SHA512  TpmIppHashStateImport_SHA512

#endif  // _CRYPT_HASH_C_

// Nothing to do when the TPM starts: the library is selected and its context
// sizes are checked by BnSupportLibInit(), which the TPM calls with the rest of
// its cryptography.
#define LibHashInit()

// This definition would change if there were something to report
#define HashLibSimulationEnd()

#endif  // HASH_LIB_DEFINED
