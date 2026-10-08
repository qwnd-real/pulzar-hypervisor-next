//** Introduction
//
// The memory the TPM keeps its state in.
//
// It is a block of RAM and nothing is ever written anywhere else, so what the
// TPM calls committing it is nothing to do, and what it calls power loss
// forgets everything. The TPM treats an erased cell as all ones.

#include "Tpm.h"

#include "PlatformInternal.h"

static unsigned char s_nv[NV_MEMORY_SIZE];
static int           s_nvIsAvailable;

// Whether a range lies within the memory.
static int InRange(unsigned int offset, unsigned int size)
{
    return offset <= NV_MEMORY_SIZE && size <= NV_MEMORY_SIZE - offset;
}

//*** PlatformNvErase()
// Erases the memory, as a power cycle does.
void PlatformNvErase(void)
{
    memset(s_nv, 0xff, sizeof(s_nv));
    s_nvIsAvailable = FALSE;
}

//***_plat__NVEnable()
// Enable NV memory. The memory is in RAM and always there; what is enabled is
// the TPM's use of it.
//  Return Type: int
//      0           if success
LIB_EXPORT int _plat__NVEnable(void*  platParameter,  // platform specific parameter
                               size_t paramSize       // size of parameter
)
{
    NOT_REFERENCED(platParameter);
    NOT_REFERENCED(paramSize);
    s_nvIsAvailable = TRUE;
    return 0;
}

//***_plat__GetNvReadyState()
// Check if NV is available
//  Return Type: int
//      0               NV is available
//      1               NV is not available due to write failure
LIB_EXPORT int _plat__GetNvReadyState(void)
{
    return s_nvIsAvailable ? NV_READY : NV_WRITEFAILURE;
}

//***_plat__NvMemoryRead()
// Function: Read a chunk of NV memory
//  Return Type: int
//      TRUE(1)         offset and size is within available NV size
//      FALSE(0)        otherwise; also trigger failure mode
LIB_EXPORT int _plat__NvMemoryRead(unsigned int startOffset,  // IN: read start
                                   unsigned int size,  // IN: size of bytes to read
                                   void*        data   // OUT: data buffer
)
{
    if(!InRange(startOffset, size))
        return FALSE;
    memcpy(data, &s_nv[startOffset], size);
    return TRUE;
}

//*** _plat__NvGetChangedStatus()
// This function checks to see if the NV is different from the test value. This is
// so that NV will not be written if it has not changed.
//  Return Type: int
//      NV_HAS_CHANGED(1)       the NV location is different from the test value
//      NV_IS_SAME(0)           the NV location is the same as the test value
//      NV_INVALID_LOCATION(-1) the NV location is invalid; also triggers failure mode
LIB_EXPORT int _plat__NvGetChangedStatus(
    unsigned int startOffset,  // IN: read start
    unsigned int size,         // IN: size of bytes to read
    void*        data          // IN: data buffer
)
{
    if(!InRange(startOffset, size))
        return NV_INVALID_LOCATION;
    return memcmp(&s_nv[startOffset], data, size) != 0;
}

//***_plat__NvMemoryWrite()
// This function is used to update NV memory.
//  Return Type: int
//      TRUE(1)         offset and size is within available NV size
//      FALSE(0)        otherwise; also trigger failure mode
LIB_EXPORT int _plat__NvMemoryWrite(unsigned int startOffset,  // IN: write start
                                    unsigned int size,  // IN: size of bytes to write
                                    void*        data   // OUT: data buffer
)
{
    if(!InRange(startOffset, size))
        return FALSE;
    memcpy(&s_nv[startOffset], data, size);
    return TRUE;
}

//***_plat__NvMemoryClear()
// Function is used to set a range of NV memory bytes to the erased state, which
// is all ones.
LIB_EXPORT int _plat__NvMemoryClear(unsigned int startOffset,  // IN: clear start
                                    unsigned int size  // IN: number of bytes to clear
)
{
    if(!InRange(startOffset, size))
        return FALSE;
    memset(&s_nv[startOffset], 0xff, size);
    return TRUE;
}

//***_plat__NvMemoryMove()
// Function: Move a chunk of NV memory from source to destination. The ranges
// may overlap.
LIB_EXPORT int _plat__NvMemoryMove(unsigned int sourceOffset,  // IN: source offset
                                   unsigned int destOffset,  // IN: destination offset
                                   unsigned int size  // IN: size of data being moved
)
{
    if(!InRange(sourceOffset, size) || !InRange(destOffset, size))
        return FALSE;
    memmove(&s_nv[destOffset], &s_nv[sourceOffset], size);
    return TRUE;
}

//***_plat__NvCommit()
// The memory is the only copy there is, so there is nothing to write it to.
//  Return Type: int
//  0       NV write success
LIB_EXPORT int _plat__NvCommit(void)
{
    return 0;
}

//***_plat__TearDown
// Notifies the platform that TPM_TearDown was called. What the TPM keeps is
// erased at the next power on, and nothing else is kept.
LIB_EXPORT void _plat__TearDown(void)
{
}
