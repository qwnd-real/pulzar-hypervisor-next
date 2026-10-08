//** Introduction
// The functions in this file are the low-level interface between the TPM code
// and the big number routines in the Intel cryptography primitives.
//
// A number is copied into the library's own number type for each operation and
// the result is copied back out. The library's numbers hold pointers into
// themselves and so are initialized in the memory they are used in; each
// function keeps the ones it needs on its stack, in storage large enough for
// any number the TPM handles and for the product of two.
//
// Nothing here allocates, and nothing keeps a number between calls.

#include <Ipp/BnIpp.h>

#ifdef MATH_LIB_IPP

//** The sizes of the library's key contexts

// Room for a key context of the library's RSA functions, and for the scratch
// space they work in, for a modulus of any size the TPM has. The library
// reports its sizes, and BnIppIntegerCheck() checks these against them.
#  define IPP_RSA_KEY_BYTES     4096
#  define IPP_RSA_SCRATCH_BYTES 24576

// The sizes of exponent that are taken to be public. The library has two ways
// to raise a number to a power under a modulus: one that takes the same time
// whatever the exponent, and one that is faster for an exponent with few bits.
// The TPM does not say which of its exponents are secret, but only the public
// exponents of an RSA key are short; every other exponent it uses, which are
// the private exponents of RSA keys and the numbers primality is tested with,
// is as long as the modulus.
#  define PUBLIC_EXPONENT_BITS 64

typedef struct
{
    _Alignas(16) uint8_t key[IPP_RSA_KEY_BYTES];
    _Alignas(16) uint8_t scratch[IPP_RSA_SCRATCH_BYTES];
} IppRsa;

//** Functions

//*** BnIppEmpty()
// Makes a number of the library that is zero, with room for any result.
IppsBigNumState* BnIppEmpty(IppBn* storage)
{
    IppsBigNumState* bn = (IppsBigNumState*)storage->context;
    //
    return IPP.ippsBigNumInit(IPP_BN_DIGITS, bn) == ippStsNoErr ? bn : NULL;
}

//*** BnIppLoad()
// Makes a number of the library with the value of 'value'.
IppsBigNumState* BnIppLoad(IppBn* storage, bigConst value)
{
    static const Ipp32u zero = 0;
    IppsBigNumState*    bn   = BnIppEmpty(storage);
    //
    if(bn == NULL)
        return NULL;
    // The digits of a word are its low half and then its high half, which is
    // the order of the bytes of a word on this processor.
    if(BnEqualZero(value))
        return IPP.ippsSet_BN(IppsBigNumPOS, 1, &zero, bn) == ippStsNoErr ? bn : NULL;
    return IPP.ippsSet_BN(IppsBigNumPOS,
                          (int)(2 * BnGetSize(value)),
                          (const Ipp32u*)BnGetArray(value),
                          bn)
                   == ippStsNoErr
               ? bn
               : NULL;
}

//*** BnIppStore()
// Stores the value of 'value' in 'bn'. If 'bn' is NULL it means that an output
// value pointer was NULL meaning that the results is simply to be discarded.
//  Return Type: BOOL
//      TRUE(1)         success
//      FALSE(0)        failure because the value will not fit
BOOL BnIppStore(bigNum bn, const IppsBigNumState* value)
{
    IppsBigNumSGN sign;
    int           bits;
    Ipp32u*       digits;
    //
    if(IPP.ippsRef_BN(&sign, &bits, &digits, value) != ippStsNoErr
       || sign != IppsBigNumPOS)
        return FALSE;
    if(bn != NULL)
    {
        // The library keeps the digits in words too, with the bits above the
        // value clear, so whole words are copied.
        crypt_uword_t words = BITS_TO_CRYPT_WORDS((crypt_uword_t)bits);
        crypt_uword_t i;
        //
        if(words > BnGetAllocated(bn))
            return FALSE;
        for(i = 0; i < words; i++)
            bn->d[i] = ((const crypt_uword_t*)digits)[i];
        BnSetTop(bn, words);
    }
    return TRUE;
}

#  if LIBRARY_COMPATIBILITY_CHECK

//*** BnMathLibraryCompatibilityCheck()
// Checks that the library reads a number the way the TPM stores one, by having
// it say the number back as the bytes the TPM made it from.
BOOL BnMathLibraryCompatibilityCheck(void)
{
    BYTE test[] = {0x1F, 0x1E, 0x1D, 0x1C, 0x1B, 0x1A, 0x19, 0x18, 0x17, 0x16, 0x15,
                   0x14, 0x13, 0x12, 0x11, 0x10, 0x0F, 0x0E, 0x0D, 0x0C, 0x0B, 0x0A,
                   0x09, 0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x00};
    BYTE back[sizeof(test)];
    BN_VAR(tpmTemp, sizeof(test) * 8);  // allocate some space for a test value
    IppBn            storage;
    IppsBigNumState* bn;
    //
    BnFromBytes(tpmTemp, test, sizeof(test));
    bn = BnIppLoad(&storage, tpmTemp);
    return bn != NULL
           && IPP.ippsGetOctString_BN(back, sizeof(back), bn) == ippStsNoErr
           && MemoryEqual(back, test, sizeof(test));
}

#  endif

//*** BnModMult()
// This function does a modular multiply. It first does a multiply and then a divide
// and returns the remainder of the divide.
//  Return Type: BOOL
//      TRUE(1)         success
//      FALSE(0)        failure in operation
LIB_EXPORT BOOL BnModMult(bigNum result, bigConst op1, bigConst op2, bigConst modulus)
{
    IppBn            op1Storage, op2Storage, modulusStorage;
    IppBn            productStorage, quotientStorage, remainderStorage;
    IppsBigNumState* a         = BnIppLoad(&op1Storage, op1);
    IppsBigNumState* b         = BnIppLoad(&op2Storage, op2);
    IppsBigNumState* m         = BnIppLoad(&modulusStorage, modulus);
    IppsBigNumState* product   = BnIppEmpty(&productStorage);
    IppsBigNumState* quotient  = BnIppEmpty(&quotientStorage);
    IppsBigNumState* remainder = BnIppEmpty(&remainderStorage);
    //
    GOTO_ERROR_UNLESS(a != NULL && b != NULL && m != NULL && product != NULL
                      && quotient != NULL && remainder != NULL);
    GOTO_ERROR_UNLESS(IPP.ippsMul_BN(a, b, product) == ippStsNoErr);
    GOTO_ERROR_UNLESS(IPP.ippsDiv_BN(product, m, quotient, remainder) == ippStsNoErr);
    return BnIppStore(result, remainder);
Error:
    return FALSE;
}

//*** BnMult()
// Multiplies two numbers
//  Return Type: BOOL
//      TRUE(1)         success
//      FALSE(0)        failure in operation
LIB_EXPORT BOOL BnMult(bigNum result, bigConst multiplicand, bigConst multiplier)
{
    IppBn            aStorage, bStorage, productStorage;
    IppsBigNumState* a       = BnIppLoad(&aStorage, multiplicand);
    IppsBigNumState* b       = BnIppLoad(&bStorage, multiplier);
    IppsBigNumState* product = BnIppEmpty(&productStorage);
    //
    GOTO_ERROR_UNLESS(a != NULL && b != NULL && product != NULL);
    GOTO_ERROR_UNLESS(IPP.ippsMul_BN(a, b, product) == ippStsNoErr);
    return BnIppStore(result, product);
Error:
    return FALSE;
}

//*** BnDiv()
// This function divides two bigNum values. The function returns FALSE if
// there is an error in the operation.
//  Return Type: BOOL
//      TRUE(1)         success
//      FALSE(0)        failure in operation
LIB_EXPORT BOOL BnDiv(
    bigNum quotient, bigNum remainder, bigConst dividend, bigConst divisor)
{
    IppBn            dividendStorage, divisorStorage, quotientStorage, remainderStorage;
    IppsBigNumState* a = BnIppLoad(&dividendStorage, dividend);
    IppsBigNumState* b = BnIppLoad(&divisorStorage, divisor);
    IppsBigNumState* q = BnIppEmpty(&quotientStorage);
    IppsBigNumState* r = BnIppEmpty(&remainderStorage);
    //
    if(BnEqualZero(divisor))
        FAIL(FATAL_ERROR_DIVIDE_ZERO);
    GOTO_ERROR_UNLESS(a != NULL && b != NULL && q != NULL && r != NULL);
    GOTO_ERROR_UNLESS(IPP.ippsDiv_BN(a, b, q, r) == ippStsNoErr);
    return BnIppStore(quotient, q) && BnIppStore(remainder, r);
Error:
    return FALSE;
}

#  if ALG_RSA
//*** BnGcd()
// Get the greatest common divisor of two numbers
//  Return Type: BOOL
//      TRUE(1)         success
//      FALSE(0)        failure in operation
LIB_EXPORT BOOL BnGcd(bigNum   gcd,      // OUT: the common divisor
                      bigConst number1,  // IN:
                      bigConst number2   // IN:
)
{
    IppBn            aStorage, bStorage, gcdStorage;
    IppsBigNumState* a = BnIppLoad(&aStorage, number1);
    IppsBigNumState* b = BnIppLoad(&bStorage, number2);
    IppsBigNumState* g = BnIppEmpty(&gcdStorage);
    //
    GOTO_ERROR_UNLESS(a != NULL && b != NULL && g != NULL);
    GOTO_ERROR_UNLESS(IPP.ippsGcd_BN(a, b, g) == ippStsNoErr);
    return BnIppStore(gcd, g);
Error:
    return FALSE;
}

//*** ModExpPublic()
// Raises 'base', which is below the modulus, to the power of the exponent, with
// the exponent public. The library's RSA public operation is exactly that.
static BOOL ModExpPublic(IppsBigNumState*       result,
                         const IppsBigNumState* base,
                         const IppsBigNumState* exponent,
                         const IppsBigNumState* modulus,
                         unsigned               modulusBits,
                         unsigned               exponentBits,
                         IppRsa*                rsa)
{
    IppsRSAPublicKeyState* key = (IppsRSAPublicKeyState*)rsa->key;
    int                    size;
    //
    return IPP.ippsRSA_GetSizePublicKey((int)modulusBits, (int)exponentBits, &size)
               == ippStsNoErr
           && size <= (int)sizeof(rsa->key)
           && IPP.ippsRSA_InitPublicKey((int)modulusBits, (int)exponentBits, key, size)
                  == ippStsNoErr
           && IPP.ippsRSA_SetPublicKey(modulus, exponent, key) == ippStsNoErr
           && IPP.ippsRSA_Encrypt(base, result, key, rsa->scratch) == ippStsNoErr;
}

//*** ModExpPrivate()
// Raises 'base', which is below the modulus, to the power of the exponent, with
// the exponent secret. The library's RSA private operation is exactly that,
// and takes as long for one exponent as for another of its size.
static BOOL ModExpPrivate(IppsBigNumState*       result,
                          const IppsBigNumState* base,
                          const IppsBigNumState* exponent,
                          const IppsBigNumState* modulus,
                          unsigned               modulusBits,
                          unsigned               exponentBits,
                          IppRsa*                rsa)
{
    IppsRSAPrivateKeyState* key = (IppsRSAPrivateKeyState*)rsa->key;
    int                     size;
    //
    return IPP.ippsRSA_GetSizePrivateKeyType1((int)modulusBits, (int)exponentBits, &size)
               == ippStsNoErr
           && size <= (int)sizeof(rsa->key)
           && IPP.ippsRSA_InitPrivateKeyType1((int)modulusBits, (int)exponentBits, key, size)
                  == ippStsNoErr
           && IPP.ippsRSA_SetPrivateKeyType1(modulus, exponent, key) == ippStsNoErr
           && IPP.ippsRSA_Decrypt(base, result, key, rsa->scratch) == ippStsNoErr;
}

//***BnModExp()
// Do modular exponentiation using bigNum values. The conversion from a bignum_t to
// a bigNum is trivial as they are based on the same structure
//  Return Type: BOOL
//      TRUE(1)         success
//      FALSE(0)        failure in operation
LIB_EXPORT BOOL BnModExp(bigNum   result,    // OUT: the result
                         bigConst number,    // IN: number to exponentiate
                         bigConst exponent,  // IN:
                         bigConst modulus    // IN:
)
{
    IppBn            numberStorage, exponentStorage, modulusStorage;
    IppBn            quotientStorage, reducedStorage, resultStorage;
    IppRsa           rsa;
    IppsBigNumState* base         = BnIppLoad(&numberStorage, number);
    IppsBigNumState* power        = BnIppLoad(&exponentStorage, exponent);
    IppsBigNumState* m            = BnIppLoad(&modulusStorage, modulus);
    IppsBigNumState* out          = BnIppEmpty(&resultStorage);
    unsigned         modulusBits  = BnSizeInBits(modulus);
    unsigned         exponentBits = BnSizeInBits(exponent);
    //
    GOTO_ERROR_UNLESS(base != NULL && power != NULL && m != NULL && out != NULL);
    // The library works in the Montgomery representation, which needs a modulus
    // that is odd. Every modulus the TPM raises numbers to powers under is a
    // prime or the product of two.
    GOTO_ERROR_UNLESS(!BnEqualZero(modulus) && !BnIsEven(modulus));
    if(BnEqualZero(exponent))
    {
        // Anything to the power of zero is one, except when there is no room
        // for one below the modulus.
        if(result != NULL)
            BnSetWord(result, BnEqualWord(modulus, 1) ? 0 : 1);
        return TRUE;
    }
    // The library takes a base that is below the modulus.
    if(BnUnsignedCmp(number, modulus) >= 0)
    {
        IppsBigNumState* quotient = BnIppEmpty(&quotientStorage);
        IppsBigNumState* reduced  = BnIppEmpty(&reducedStorage);
        //
        GOTO_ERROR_UNLESS(quotient != NULL && reduced != NULL);
        GOTO_ERROR_UNLESS(IPP.ippsDiv_BN(base, m, quotient, reduced) == ippStsNoErr);
        base = reduced;
    }
    if(exponentBits <= PUBLIC_EXPONENT_BITS)
        GOTO_ERROR_UNLESS(
            ModExpPublic(out, base, power, m, modulusBits, exponentBits, &rsa));
    else
        GOTO_ERROR_UNLESS(
            ModExpPrivate(out, base, power, m, modulusBits, exponentBits, &rsa));
    return BnIppStore(result, out);
Error:
    return FALSE;
}
#  endif  // ALG_RSA

//*** BnModInverse()
// Modular multiplicative inverse
//  Return Type: BOOL
//      TRUE(1)         success
//      FALSE(0)        failure in operation
LIB_EXPORT BOOL BnModInverse(bigNum result, bigConst number, bigConst modulus)
{
    IppBn            numberStorage, modulusStorage, inverseStorage;
    IppBn            quotientStorage, reducedStorage;
    IppsBigNumState* a       = BnIppLoad(&numberStorage, number);
    IppsBigNumState* m       = BnIppLoad(&modulusStorage, modulus);
    IppsBigNumState* inverse = BnIppEmpty(&inverseStorage);
    //
    GOTO_ERROR_UNLESS(a != NULL && m != NULL && inverse != NULL);
    GOTO_ERROR_UNLESS(!BnEqualZero(modulus));
    // The library takes a number that is below the modulus.
    if(BnUnsignedCmp(number, modulus) >= 0)
    {
        IppsBigNumState* quotient = BnIppEmpty(&quotientStorage);
        IppsBigNumState* reduced  = BnIppEmpty(&reducedStorage);
        //
        GOTO_ERROR_UNLESS(quotient != NULL && reduced != NULL);
        GOTO_ERROR_UNLESS(IPP.ippsDiv_BN(a, m, quotient, reduced) == ippStsNoErr);
        a = reduced;
    }
    // A number with no inverse, which includes zero, is refused by the library.
    GOTO_ERROR_UNLESS(IPP.ippsModInv_BN(a, m, inverse) == ippStsNoErr);
    return BnIppStore(result, inverse);
Error:
    return FALSE;
}

#  if ALG_RSA
//*** RsaContextsFit()
// Checks that the memory kept for an RSA key and its scratch space is large
// enough for the largest key the TPM has. The library gives the scratch space a
// key needs only once the key has a value, so the keys are given the largest
// there is, which is a number with every bit set.
static BOOL RsaContextsFit(void)
{
    static const Ipp32u ones[MAX_RSA_KEY_BITS / 32] = {[0 ... MAX_RSA_KEY_BITS / 32 - 1] =
                                                           0xFFFFFFFF};
    IppRsa              rsa;
    IppBn               storage;
    IppsBigNumState*    largest = BnIppEmpty(&storage);
    int                 size;
    int                 scratch;
    //
    return largest != NULL
           && IPP.ippsSet_BN(IppsBigNumPOS, MAX_RSA_KEY_BITS / 32, ones, largest) == ippStsNoErr
           && IPP.ippsRSA_GetSizePublicKey(MAX_RSA_KEY_BITS, MAX_RSA_KEY_BITS, &size)
                  == ippStsNoErr
           && size <= (int)sizeof(rsa.key)
           && IPP.ippsRSA_InitPublicKey(
                  MAX_RSA_KEY_BITS, MAX_RSA_KEY_BITS, (IppsRSAPublicKeyState*)rsa.key, size)
                  == ippStsNoErr
           && IPP.ippsRSA_SetPublicKey(largest, largest, (IppsRSAPublicKeyState*)rsa.key)
                  == ippStsNoErr
           && IPP.ippsRSA_GetBufferSizePublicKey(&scratch, (IppsRSAPublicKeyState*)rsa.key)
                  == ippStsNoErr
           && scratch <= (int)sizeof(rsa.scratch)
           && IPP.ippsRSA_GetSizePrivateKeyType1(MAX_RSA_KEY_BITS, MAX_RSA_KEY_BITS, &size)
                  == ippStsNoErr
           && size <= (int)sizeof(rsa.key)
           && IPP.ippsRSA_InitPrivateKeyType1(
                  MAX_RSA_KEY_BITS, MAX_RSA_KEY_BITS, (IppsRSAPrivateKeyState*)rsa.key, size)
                  == ippStsNoErr
           && IPP.ippsRSA_SetPrivateKeyType1(largest, largest, (IppsRSAPrivateKeyState*)rsa.key)
                  == ippStsNoErr
           && IPP.ippsRSA_GetBufferSizePrivateKey(&scratch,
                                                  (IppsRSAPrivateKeyState*)rsa.key)
                  == ippStsNoErr
           && scratch <= (int)sizeof(rsa.scratch);
}
#  endif  // ALG_RSA

//*** BnIppIntegerCheck()
// Checks that the storage the integer functions keep their numbers and keys in
// is as large as the library asks for.
BOOL BnIppIntegerCheck(void)
{
    int size;
    //
    if(IPP.ippsBigNumGetSize(IPP_BN_DIGITS, &size) != ippStsNoErr || size > IPP_BN_BYTES)
        return FALSE;
#  if ALG_RSA
    return RsaContextsFit();
#  else
    return TRUE;
#  endif
}

#endif  // MATH_LIB_IPP
