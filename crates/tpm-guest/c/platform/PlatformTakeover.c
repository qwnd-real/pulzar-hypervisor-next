//** Introduction
//
// Making the TPM the one the machine's own was, as far as the operating system
// can tell: the same banks of registers, the values firmware measured into them,
// and hierarchies that are enabled and authorized as the machine's TPM had them
// when firmware handed it over.
//
// Each of these is done the way firmware would do it to a TPM of its own: by
// commands with the authorization of the platform hierarchy, which is empty until
// this TPM is locked down. The one exception is the registers' values, which no
// command sets, and which are written where the TPM keeps them.

#include "Tpm.h"

#include <platform_interface/platform_to_tpm_interface.h>

#include "PlatformInternal.h"

// The commands made here, and what the TPM answers them with. The command buffer
// holds the platform's new authorization while it is being set, and is erased
// once it has been.
static BYTE s_command[MAX_COMMAND_SIZE];
static BYTE s_response[MAX_RESPONSE_SIZE];

// The size of the header of a command or response: tag, size and code.
#define HEADER_SIZE 10

#define ARRAY_LENGTH(array) (sizeof(array) / sizeof((array)[0]))

// A command as it is being written.
typedef struct
{
    BYTE* cursor;
    INT32 left;
} Writer;

// Starts a command in the command buffer. Its size is filled in when it is run.
static Writer StartCommand(TPM_ST tag, TPM_CC code)
{
    Writer writer = {s_command, sizeof(s_command)};
    UINT32 size   = 0;
    //
    UINT16_Marshal(&tag, &writer.cursor, &writer.left);
    UINT32_Marshal(&size, &writer.cursor, &writer.left);
    UINT32_Marshal(&code, &writer.cursor, &writer.left);
    return writer;
}

// Appends the authorization of the platform hierarchy, by the password 'auth'.
static void AuthorizeAsPlatform(Writer* writer, TPM2B_AUTH* auth)
{
    TPM_RH platform = TPM_RH_PLATFORM;
    TPM_RH password = TPM_RS_PW;
    UINT16 noNonce  = 0;
    BYTE   noFlags  = 0;
    UINT32 areaSize = sizeof(password) + sizeof(noNonce) + sizeof(noFlags)
                      + sizeof(auth->t.size) + auth->t.size;
    //
    UINT32_Marshal(&platform, &writer->cursor, &writer->left);
    UINT32_Marshal(&areaSize, &writer->cursor, &writer->left);
    UINT32_Marshal(&password, &writer->cursor, &writer->left);
    UINT16_Marshal(&noNonce, &writer->cursor, &writer->left);
    BYTE_Marshal(&noFlags, &writer->cursor, &writer->left);
    TPM2B_AUTH_Marshal(auth, &writer->cursor, &writer->left);
}

// Runs the command written so far and returns the response code.
static TPM_RC Run(Writer* writer)
{
    UINT32 size         = (UINT32)(writer->cursor - s_command);
    UINT32 responseSize = sizeof(s_response);
    BYTE*  response     = s_response;
    //
    UINT32_TO_BYTE_ARRAY(size, &s_command[2]);
    TpmPlatformExecute(size, s_command, &responseSize, &response);
    if(responseSize < HEADER_SIZE)
        return TPM_RC_FAILURE;
    return BYTE_ARRAY_TO_UINT32(&response[6]);
}

// Runs TPM2_Startup or TPM2_Shutdown, whichever 'code' is, of the kind that
// forgets the state the TPM was in.
static TPM_RC RunClear(TPM_CC code)
{
    Writer writer = StartCommand(TPM_ST_NO_SESSIONS, code);
    TPM_SU clear  = TPM_SU_CLEAR;
    //
    UINT16_Marshal(&clear, &writer.cursor, &writer.left);
    return Run(&writer);
}

// Restarts the TPM, as a reset of the machine does, so that what is only taken up
// when the TPM starts is.
static TPM_RC Restart(void)
{
    TPM_RC result = RunClear(TPM_CC_Shutdown);
    //
    if(result != TPM_RC_SUCCESS)
        return result;
    if(PlatformSetJump(&PlatformFailure) != 0)
        return TPM_RC_FAILURE;
    _TPM_Init();
    if(g_inFailureMode)
        return TPM_RC_FAILURE;
    return RunClear(TPM_CC_Startup);
}

//*** TpmPlatformAllocatePcrs()
// Makes the banks of registers the ones in 'selection', a TPML_PCR_SELECTION as
// the TPM marshals it, and every other bank empty. A bank that is selected with
// no registers need not be one this TPM implements; one that is selected with
// some must be. The TPM is restarted, which is when an allocation takes effect,
// and every register starts again from its initial value.
//  Return Type: TPM_RC
//      TPM_RC_SUCCESS      the banks are allocated
//      TPM_RC_SIZE         'selection' is not a list of selections
//      TPM_RC_VALUE        a selection has a register this TPM does not have
//      TPM_RC_HASH         a bank this TPM does not implement has registers
//      other               what the TPM answered a command with
TPM_RC TpmPlatformAllocatePcrs(const unsigned char* selection, uint32_t size)
{
    TPML_PCR_SELECTION allocation = gp.pcrAllocated;
    TPM2B_AUTH         noAuth     = {{0}};
    BYTE*              cursor     = (BYTE*)selection;
    INT32              left       = (INT32)size;
    UINT32             count;
    UINT32             i, j;
    Writer             writer;
    TPM_RC             result;
    //
    if(size > INT32_MAX || UINT32_Unmarshal(&count, &cursor, &left) != TPM_RC_SUCCESS)
        return TPM_RC_SIZE;
    // Every bank the TPM implements is in its allocation, as it was manufactured.
    for(j = 0; j < allocation.count; j++)
        MemorySet(allocation.pcrSelections[j].pcrSelect, 0, PCR_SELECT_MAX);
    for(i = 0; i < count; i++)
    {
        TPMI_ALG_HASH hash;
        BYTE          sizeofSelect;
        BYTE          select[PCR_SELECT_MAX] = {0};
        BYTE          any                    = 0;
        //
        if(UINT16_Unmarshal(&hash, &cursor, &left) != TPM_RC_SUCCESS
           || BYTE_Unmarshal(&sizeofSelect, &cursor, &left) != TPM_RC_SUCCESS
           || left < sizeofSelect)
            return TPM_RC_SIZE;
        for(j = 0; j < sizeofSelect; j++)
        {
            if(j < PCR_SELECT_MAX)
                select[j] = cursor[j];
            else if(cursor[j] != 0)
                return TPM_RC_VALUE;
            any |= cursor[j];
        }
        cursor += sizeofSelect;
        left -= sizeofSelect;
        for(j = 0; j < allocation.count && allocation.pcrSelections[j].hash != hash; j++)
            ;
        if(j == allocation.count)
        {
            if(any != 0)
                return TPM_RC_HASH;
            continue;
        }
        MemoryCopy(allocation.pcrSelections[j].pcrSelect, select, PCR_SELECT_MAX);
    }
    if(left != 0)
        return TPM_RC_SIZE;
    for(j = 0; j < allocation.count; j++)
        allocation.pcrSelections[j].sizeofSelect = PCR_SELECT_MAX;

    writer = StartCommand(TPM_ST_SESSIONS, TPM_CC_PCR_Allocate);
    AuthorizeAsPlatform(&writer, &noAuth);
    TPML_PCR_SELECTION_Marshal(&allocation, &writer.cursor, &writer.left);
    result = Run(&writer);
    if(result != TPM_RC_SUCCESS)
        return result;
    // The response's parameters start, after their size, with whether the
    // allocation was made.
    if(s_response[HEADER_SIZE + sizeof(UINT32)] != YES)
        return TPM_RC_NO_RESULT;
    return Restart();
}

//*** TpmPlatformImportPcrs()
// Sets registers to the values in 'values', which are the parameters of a
// response to TPM2_PCR_Read: an update counter, which is ignored, the registers
// read, and their values in the order the selection lists them. Nothing is
// written unless every value is one this TPM can take.
//  Return Type: TPM_RC
//      TPM_RC_SUCCESS      the registers are set
//      TPM_RC_SIZE         'values' is not a response to TPM2_PCR_Read, or a value
//                          is not the size of a digest of its bank
//      TPM_RC_PCR          a register is not allocated
//      TPM_RC_FAILURE      the TPM is in failure mode
//      other               what the selection or the values failed to unmarshal
//                          with
TPM_RC TpmPlatformImportPcrs(const unsigned char* values, uint32_t size)
{
    TPML_PCR_SELECTION selection;
    TPML_DIGEST        digests;
    UINT32             counter;
    BYTE*              cursor = (BYTE*)values;
    INT32              left   = (INT32)size;
    TPM_RC             result;
    UINT32             i;
    int                write;
    //
    if(size > INT32_MAX)
        return TPM_RC_SIZE;
    if(g_inFailureMode || PlatformSetJump(&PlatformFailure) != 0)
        return TPM_RC_FAILURE;
    result = UINT32_Unmarshal(&counter, &cursor, &left);
    if(result == TPM_RC_SUCCESS)
        result = TPML_PCR_SELECTION_Unmarshal(&selection, &cursor, &left);
    // A list of digests as a command takes it has at least two, which a response
    // need not.
    if(result == TPM_RC_SUCCESS)
        result = UINT32_Unmarshal(&digests.count, &cursor, &left);
    if(result == TPM_RC_SUCCESS && digests.count > ARRAY_LENGTH(digests.digests))
        result = TPM_RC_SIZE;
    for(i = 0; i < digests.count && result == TPM_RC_SUCCESS; i++)
        result = TPM2B_DIGEST_Unmarshal(&digests.digests[i], &cursor, &left);
    if(result != TPM_RC_SUCCESS)
        return result;
    if(left != 0)
        return TPM_RC_SIZE;
    // The values are checked in a first pass and written in a second.
    for(write = FALSE; write <= TRUE; write++)
    {
        UINT32 next = 0;
        //
        for(i = 0; i < selection.count; i++)
        {
            TPMS_PCR_SELECTION* bank = &selection.pcrSelections[i];
            UINT16              digestSize = CryptHashGetDigestSize(bank->hash);
            UINT32              pcr;
            //
            for(pcr = 0; pcr < bank->sizeofSelect * 8u; pcr++)
            {
                BYTE* target;
                //
                if((bank->pcrSelect[pcr / 8] & (1 << (pcr % 8))) == 0)
                    continue;
                if(next == digests.count || digests.digests[next].t.size != digestSize)
                    return TPM_RC_SIZE;
                target = GetPcrPointer(bank->hash, pcr);
                if(target == NULL)
                    return TPM_RC_PCR;
                if(write)
                    MemoryCopy(target, digests.digests[next].t.buffer, digestSize);
                next++;
            }
        }
        if(next != digests.count)
            return TPM_RC_SIZE;
    }
    return TPM_RC_SUCCESS;
}

//*** TpmPlatformLockdown()
// Gives the platform hierarchy an authorization no one knows, and enables the
// hierarchies 'enables' says are, a TPMA_STARTUP_CLEAR as the TPM marshals it.
// The TPM starts with every hierarchy enabled and the platform's authorization
// empty; afterwards nothing that needs the platform's authorization can be done
// again.
//  Return Type: TPM_RC
//      TPM_RC_SUCCESS      the TPM is locked down
//      TPM_RC_SIZE         'enables' is not a TPMA_STARTUP_CLEAR
//      other               what the TPM answered a command with
TPM_RC TpmPlatformLockdown(const unsigned char* enables, uint32_t size)
{
    // The hierarchies other than the platform's, and the bit of each.
    static const struct
    {
        TPMI_RH_ENABLES    hierarchy;
        TPMA_STARTUP_CLEAR bit;
    } others[] = {{TPM_RH_OWNER, TPMA_STARTUP_CLEAR_shEnable},
                  {TPM_RH_ENDORSEMENT, TPMA_STARTUP_CLEAR_ehEnable},
                  {TPM_RH_PLATFORM_NV, TPMA_STARTUP_CLEAR_phEnableNV}};
    TPM2B_AUTH         noAuth = {{0}};
    TPM2B_AUTH         newAuth;
    BYTE*              cursor = (BYTE*)enables;
    INT32              left   = (INT32)size;
    TPMA_STARTUP_CLEAR state;
    Writer             writer;
    TPM_RC             result = TPM_RC_SUCCESS;
    size_t             i;
    //
    if(size != sizeof(state) || UINT32_Unmarshal(&state, &cursor, &left) != TPM_RC_SUCCESS)
        return TPM_RC_SIZE;
    for(i = 0; i < ARRAY_LENGTH(others) && result == TPM_RC_SUCCESS; i++)
    {
        TPMI_RH_ENABLES hierarchy = others[i].hierarchy;
        TPMI_YES_NO     no        = NO;
        //
        if((state & others[i].bit) != 0)
            continue;
        writer = StartCommand(TPM_ST_SESSIONS, TPM_CC_HierarchyControl);
        AuthorizeAsPlatform(&writer, &noAuth);
        UINT32_Marshal(&hierarchy, &writer.cursor, &writer.left);
        BYTE_Marshal(&no, &writer.cursor, &writer.left);
        result = Run(&writer);
    }
    if(result != TPM_RC_SUCCESS)
        return result;

    newAuth.t.size = CryptRandomGenerate(CONTEXT_INTEGRITY_HASH_SIZE, newAuth.t.buffer);
    writer         = StartCommand(TPM_ST_SESSIONS, TPM_CC_HierarchyChangeAuth);
    AuthorizeAsPlatform(&writer, &noAuth);
    TPM2B_AUTH_Marshal(&newAuth, &writer.cursor, &writer.left);
    result = Run(&writer);
    if(result == TPM_RC_SUCCESS
       && (state & TPMA_STARTUP_CLEAR_phEnable) == 0)
    {
        TPMI_RH_ENABLES platform = TPM_RH_PLATFORM;
        TPMI_YES_NO     no       = NO;
        //
        writer = StartCommand(TPM_ST_SESSIONS, TPM_CC_HierarchyControl);
        AuthorizeAsPlatform(&writer, &newAuth);
        UINT32_Marshal(&platform, &writer.cursor, &writer.left);
        BYTE_Marshal(&no, &writer.cursor, &writer.left);
        result = Run(&writer);
    }
    MemorySet(&newAuth, 0, sizeof(newAuth));
    MemorySet(s_command, 0, sizeof(s_command));
    return result;
}
