//** Introduction
// The elliptic curve functions of the TpmBigNum library, on the Intel
// cryptography primitives.
//
// The library describes each curve once, by a context for its field and a
// context for the curve over that field. Those are built when the TPM starts
// and are not changed by anything done with them afterwards, so a curve is
// something the TPM refers to and need not create, and has nothing to release.
// A point is converted to the library's form for the operation that uses it and
// converted back after, on the stack.
//
// The curves are those the TPM implements and the library has a curve of its
// own for, which are the NIST curves of 256 and 384 bits.

#include <stddef.h>

#include <Ipp/BnIpp.h>

#if defined(MATH_LIB_IPP) && ALG_ECC

//** The sizes of the library's contexts

// Room for the contexts of the curves, which the library reports and
// BnIppCurvesInit() checks these against, and for the contexts of a point and of
// one of its coordinates, which are made for each operation.
#  define IPP_FIELD_BYTES   1536
#  define IPP_CURVE_BYTES   3072
#  define IPP_SCRATCH_BYTES 3072
#  define IPP_POINT_BYTES   192
#  define IPP_ELEMENT_BYTES 80

// Each curve is held in a context that is made once.
struct IppCurve
{
    int digits;  // length of a coordinate, in 32-bit digits
    _Alignas(16) uint8_t field[IPP_FIELD_BYTES];
    _Alignas(16) uint8_t curve[IPP_CURVE_BYTES];
    _Alignas(16) uint8_t scratch[IPP_SCRATCH_BYTES];
};

typedef struct
{
    _Alignas(16) uint8_t context[IPP_POINT_BYTES];
} IppEcPoint;

typedef struct
{
    _Alignas(16) uint8_t context[IPP_ELEMENT_BYTES];
} IppElement;

#  if ECC_NIST_P256
static IppCurve nistP256;
#  endif
#  if ECC_NIST_P384
static IppCurve nistP384;
#  endif

// The curve with the identifier, or NULL if the TPM has none of that name.
static const IppCurve* FindCurve(TPM_ECC_CURVE curveId)
{
#  if ECC_NIST_P256
    if(curveId == TPM_ECC_NIST_P256)
        return &nistP256;
#  endif
#  if ECC_NIST_P384
    if(curveId == TPM_ECC_NIST_P384)
        return &nistP384;
#  endif
    return NULL;
}

// The contexts of a curve, as the library's functions take them.
static IppsGFpState* Field(const IppCurve* curve)
{
    return (IppsGFpState*)curve->field;
}

static IppsGFpECState* Curve(const IppCurve* curve)
{
    return (IppsGFpECState*)curve->curve;
}

//*** CurveInit()
// Builds the contexts of a curve, with the library's functions for it.
static BOOL CurveInit(IppCurve*                         curve,
                      int                               bits,
                      const IppsGFpMethod*              method,
                      __typeof__(&ippsGFpECInitStd256r1) initialize)
{
    int size;
    //
    curve->digits = bits / 32;
    if(IPP.ippsGFpGetSize(bits, &size) != ippStsNoErr || size > IPP_FIELD_BYTES
       || IPP.ippsGFpInitFixed(bits, method, Field(curve)) != ippStsNoErr)
        return FALSE;
    if(IPP.ippsGFpECGetSize(Field(curve), &size) != ippStsNoErr || size > IPP_CURVE_BYTES
       || initialize(Field(curve), Curve(curve)) != ippStsNoErr)
        return FALSE;
    return IPP.ippsGFpECScratchBufferSize(1, Curve(curve), &size) == ippStsNoErr
           && size <= IPP_SCRATCH_BYTES
           && IPP.ippsGFpECPointGetSize(Curve(curve), &size) == ippStsNoErr
           && size <= IPP_POINT_BYTES
           && IPP.ippsGFpElementGetSize(Field(curve), &size) == ippStsNoErr
           && size <= IPP_ELEMENT_BYTES;
}

//*** BnIppCurvesInit()
// Builds the contexts of the curves, which checks that the memory kept for them
// is as large as the library asks for.
BOOL BnIppCurvesInit(void)
{
    BOOL ok = TRUE;
    //
#  if ECC_NIST_P256
    ok = ok
         && CurveInit(
             &nistP256, 256, IPP.ippsGFpMethod_p256r1(), IPP.ippsGFpECInitStd256r1);
#  endif
#  if ECC_NIST_P384
    ok = ok
         && CurveInit(
             &nistP384, 384, IPP.ippsGFpMethod_p384r1(), IPP.ippsGFpECInitStd384r1);
#  endif
    return ok;
}

//** Points

// Makes the coordinate of a point an element of the field, from the number the
// TPM holds it as. The library refuses a value that is not in the field.
static IppsGFpElement* ElementLoad(IppElement*      storage,
                                   bigConst         value,
                                   const IppCurve*  curve)
{
    static const Ipp32u zero    = 0;
    IppsGFpElement*     element = (IppsGFpElement*)storage->context;
    //
    if(BnEqualZero(value))
        return IPP.ippsGFpElementInit(&zero, 1, element, Field(curve)) == ippStsNoErr
                   ? element
                   : NULL;
    return IPP.ippsGFpElementInit((const Ipp32u*)BnGetArray(value),
                                  (int)(2 * BnGetSize(value)),
                                  element,
                                  Field(curve))
                   == ippStsNoErr
               ? element
               : NULL;
}

// Stores an element of the field in a number of the TPM's.
static BOOL ElementStore(bigNum value, const IppsGFpElement* element, const IppCurve* curve)
{
    // The longest coordinate, in the digits the library keeps it as.
    Ipp32u        digits[2 * BYTES_TO_CRYPT_WORDS(MAX_ECC_KEY_BYTES)] = {0};
    crypt_uword_t words = (crypt_uword_t)curve->digits / 2;
    crypt_uword_t i;
    //
    if(words > BnGetAllocated(value) || (size_t)curve->digits > sizeof(digits) / sizeof(digits[0])
       || IPP.ippsGFpGetElement(element, digits, curve->digits, Field(curve)) != ippStsNoErr)
        return FALSE;
    for(i = 0; i < words; i++)
        value->d[i] = ((crypt_uword_t)digits[2 * i + 1] << 32) | digits[2 * i];
    BnSetTop(value, words);
    return TRUE;
}

// Makes a point of the library from a point of the TPM's. The point is
// affine. A point that is not on the curve is refused.
static IppsGFpECPoint* PointLoad(IppEcPoint* storage, pointConst source, const IppCurve* curve)
{
    IppElement      xStorage, yStorage;
    IppsGFpElement* x     = ElementLoad(&xStorage, source->x, curve);
    IppsGFpElement* y     = ElementLoad(&yStorage, source->y, curve);
    IppsGFpECPoint* point = (IppsGFpECPoint*)storage->context;
    IppECResult     result;
    //
    if(x == NULL || y == NULL
       || IPP.ippsGFpECPointInit(x, y, point, Curve(curve)) != ippStsNoErr
       || IPP.ippsGFpECTstPoint(point, &result, Curve(curve)) != ippStsNoErr
       || result != ippECValid)
        return NULL;
    return point;
}

// Makes a point of the library that is the point at infinity.
static IppsGFpECPoint* PointEmpty(IppEcPoint* storage, const IppCurve* curve)
{
    IppsGFpECPoint* point = (IppsGFpECPoint*)storage->context;
    //
    return IPP.ippsGFpECPointInit(NULL, NULL, point, Curve(curve)) == ippStsNoErr ? point
                                                                                    : NULL;
}

// Stores a point of the library in a point of the TPM's, which is the point at
// infinity if the library's is.
//  Return Type: BOOL
//      TRUE(1)         the point is finite
//      FALSE(0)        the point is at infinity, or could not be stored
static BOOL PointStore(bigPoint target, const IppsGFpECPoint* point, const IppCurve* curve)
{
    IppElement      xStorage, yStorage;
    IppsGFpElement* x = (IppsGFpElement*)xStorage.context;
    IppsGFpElement* y = (IppsGFpElement*)yStorage.context;
    IppECResult     result;
    //
    BnSetWord(target->z, 0);
    if(IPP.ippsGFpECTstPoint(point, &result, Curve(curve)) != ippStsNoErr
       || result != ippECValid
       || IPP.ippsGFpElementInit(NULL, 0, x, Field(curve)) != ippStsNoErr
       || IPP.ippsGFpElementInit(NULL, 0, y, Field(curve)) != ippStsNoErr
       || IPP.ippsGFpECGetPoint(point, x, y, Curve(curve)) != ippStsNoErr
       || !ElementStore(target->x, x, curve) || !ElementStore(target->y, y, curve))
        return FALSE;
    BnSetWord(target->z, 1);
    return TRUE;
}

// Whether a point of the library is the point at infinity.
static BOOL IsInfinity(const IppsGFpECPoint* point, const IppCurve* curve)
{
    IppECResult result;
    //
    return IPP.ippsGFpECTstPoint(point, &result, Curve(curve)) == ippStsNoErr
           && result == ippECPointIsAtInfinite;
}

// Multiplies a point by a scalar of the TPM's. The scalar need not be below
// the order of the curve, though the library asks for one that is.
static BOOL PointMultiply(IppsGFpECPoint*       result,
                          const IppsGFpECPoint* point,
                          bigConst              scalar,
                          const IppCurve*       curve,
                          bigConst              order)
{
    BN_MAX(reduced);
    IppBn            storage;
    IppsBigNumState* bn;
    //
    if(BnUnsignedCmp(scalar, order) >= 0)
    {
        if(!BnDiv(NULL, reduced, scalar, order))
            return FALSE;
        scalar = reduced;
    }
    // Any multiple of the order of the point is the point at infinity.
    if(BnEqualZero(scalar))
        return IPP.ippsGFpECSetPointAtInfinity(result, Curve(curve)) == ippStsNoErr;
    bn = BnIppLoad(&storage, scalar);
    return bn != NULL
           && IPP.ippsGFpECMulPoint(point, bn, result, Curve(curve), (Ipp8u*)curve->scratch)
                  == ippStsNoErr;
}

// Adds two points of the library.
static BOOL PointAdd(IppsGFpECPoint*       result,
                     const IppsGFpECPoint* left,
                     const IppsGFpECPoint* right,
                     const IppCurve*       curve)
{
    IppECResult comparison;
    //
    // Adding a point to the point at infinity leaves it as it was.
    if(IsInfinity(left, curve))
        return IPP.ippsGFpECCpyPoint(right, result, Curve(curve)) == ippStsNoErr;
    if(IsInfinity(right, curve))
        return IPP.ippsGFpECCpyPoint(left, result, Curve(curve)) == ippStsNoErr;
    // The library doubles a point when it is given the same point twice, and
    // adds two that are the same only if they are, in fact, the same.
    if(IPP.ippsGFpECCmpPoint(left, right, &comparison, Curve(curve)) != ippStsNoErr)
        return FALSE;
    if(comparison == ippECPointIsEqual)
        right = left;
    return IPP.ippsGFpECAddPoint(left, right, result, Curve(curve)) == ippStsNoErr;
}

//** Functions

//*** BnCurveInitialize()
// This function initializes the curve information structure. This structure
// points to the TPM-defined values for the curve and to the library's contexts
// for it.
//  Return Type: bigCurveData*
//      NULL        the TPM_ECC_CURVE is not valid or there was a problem in
//                  in initializing the curve data
//      non-NULL    points to 'E'
LIB_EXPORT bigCurveData* BnCurveInitialize(
    bigCurveData* E,       // IN: curve structure to initialize
    TPM_ECC_CURVE curveId  // IN: curve identifier
)
{
    const TPMBN_ECC_CURVE_CONSTANTS* C     = BnGetCurveData(curveId);
    const IppCurve*                  curve = FindCurve(curveId);
    //
    if(C == NULL || curve == NULL)
        return NULL;
    E->C     = C;
    E->curve = curve;
    return E;
}

//*** BnCurveFree()
// The contexts of a curve are made when the TPM starts and are never changed,
// so there is nothing to release.
LIB_EXPORT void BnCurveFree(bigCurveData* E)
{
    NOT_REFERENCED(E);
}

//*** BnEccModMult()
// This function does a point multiply of the form R = [d]S
//  Return Type: BOOL
//      TRUE(1)         success
//      FALSE(0)        failure in operation; treat as result being point at infinity
LIB_EXPORT BOOL BnEccModMult(bigPoint            R,  // OUT: computed point
                             pointConst          S,  // IN: point to multiply by 'd' (optional)
                             bigConst            d,  // IN: scalar for [d]S
                             const bigCurveData* E)
{
    const IppCurve* curve = E->curve;
    IppEcPoint      sourceStorage, resultStorage;
    IppsGFpECPoint* source =
        PointLoad(&sourceStorage, S != NULL ? S : BnCurveGetG(E->C), curve);
    IppsGFpECPoint* result = PointEmpty(&resultStorage, curve);
    //
    if(source == NULL || result == NULL
       || !PointMultiply(result, source, d, curve, BnCurveGetOrder(E->C)))
    {
        BnSetWord(R->z, 0);
        return FALSE;
    }
    return PointStore(R, result, curve);
}

//*** BnEccModMult2()
// This function does a point multiply of the form R = [d]S + [u]Q
//  Return Type: BOOL
//      TRUE(1)         success
//      FALSE(0)        failure in operation; treat as result being point at infinity
LIB_EXPORT BOOL BnEccModMult2(bigPoint            R,  // OUT: computed point
                              pointConst          S,  // IN: optional point
                              bigConst            d,  // IN: scalar for [d]S or [d]G
                              pointConst          Q,  // IN: second point
                              bigConst            u,  // IN: second scalar
                              const bigCurveData* E   // IN: curve
)
{
    const IppCurve* curve = E->curve;
    IppEcPoint      firstStorage, secondStorage, productStorage, otherStorage, sumStorage;
    IppsGFpECPoint* first  = PointLoad(&firstStorage, S != NULL ? S : BnCurveGetG(E->C), curve);
    IppsGFpECPoint* second = PointLoad(&secondStorage, Q, curve);
    IppsGFpECPoint* product = PointEmpty(&productStorage, curve);
    IppsGFpECPoint* other   = PointEmpty(&otherStorage, curve);
    IppsGFpECPoint* sum     = PointEmpty(&sumStorage, curve);
    //
    if(first == NULL || second == NULL || product == NULL || other == NULL || sum == NULL
       || !PointMultiply(product, first, d, curve, BnCurveGetOrder(E->C))
       || !PointMultiply(other, second, u, curve, BnCurveGetOrder(E->C))
       || !PointAdd(sum, product, other, curve))
    {
        BnSetWord(R->z, 0);
        return FALSE;
    }
    return PointStore(R, sum, curve);
}

//** BnEccAdd()
// This function does addition of two points.
//  Return Type: BOOL
//      TRUE(1)         success
//      FALSE(0)        failure in operation; treat as result being point at infinity
LIB_EXPORT BOOL BnEccAdd(bigPoint            R,  // OUT: computed point
                         pointConst          S,  // IN: first point to add
                         pointConst          Q,  // IN: second point
                         const bigCurveData* E   // IN: curve
)
{
    const IppCurve* curve = E->curve;
    IppEcPoint      firstStorage, secondStorage, sumStorage;
    IppsGFpECPoint* first  = PointLoad(&firstStorage, S, curve);
    IppsGFpECPoint* second = PointLoad(&secondStorage, Q, curve);
    IppsGFpECPoint* sum    = PointEmpty(&sumStorage, curve);
    //
    if(first == NULL || second == NULL || sum == NULL || !PointAdd(sum, first, second, curve))
    {
        BnSetWord(R->z, 0);
        return FALSE;
    }
    return PointStore(R, sum, curve);
}

#endif  // MATH_LIB_IPP && ALG_ECC
