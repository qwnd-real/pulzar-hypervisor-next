//** Introduction
//
// The block cipher of the TPM, on the Intel cryptography primitives.
//
// The TPM builds every mode of operation out of single blocks. The library has
// bulk functions for the same modes, which are faster; a block at a time is
// what the TPM's interface allows, and each call here goes through the table
// of the selected generation.

#include <Ipp/BnIpp.h>
#include <Ipp/TpmToIppSym.h>

//*** TpmIppAesSetKey()
// Sets up a key schedule for either direction. The library keeps both in one
// context.
int TpmIppAesSetKey(const uint8_t* key, int keySizeInBits, void* keySchedule)
{
    tpmKeyScheduleAES* schedule = keySchedule;
    //
    if(IPP.ippsAESInit(key,
                       keySizeInBits / 8,
                       (IppsAESSpec*)schedule->context,
                       sizeof(schedule->context))
       != ippStsNoErr)
        FAIL(FATAL_ERROR_CRYPTO);
    return 0;
}

//*** TpmIppAesEncrypt()
// Encrypts the one block at 'in' into 'out'.
void TpmIppAesEncrypt(const uint8_t* in, uint8_t* out, void* keySchedule)
{
    tpmKeyScheduleAES* schedule = keySchedule;
    //
    if(IPP.ippsAESEncryptECB(in, out, 16, (const IppsAESSpec*)schedule->context)
       != ippStsNoErr)
        FAIL(FATAL_ERROR_CRYPTO);
}

//*** TpmIppAesDecrypt()
// Decrypts the one block at 'in' into 'out'.
void TpmIppAesDecrypt(const uint8_t* in, uint8_t* out, void* keySchedule)
{
    tpmKeyScheduleAES* schedule = keySchedule;
    //
    if(IPP.ippsAESDecryptECB(in, out, 16, (const IppsAESSpec*)schedule->context)
       != ippStsNoErr)
        FAIL(FATAL_ERROR_CRYPTO);
}

//*** TpmIppSymCheck()
// Checks that the key schedule the TPM keeps is as large as the library's
// context for a key.
BOOL TpmIppSymCheck(void)
{
    int size;
    //
    return IPP.ippsAESGetSize(&size) == ippStsNoErr && size <= IPP_AES_CONTEXT_SIZE;
}
