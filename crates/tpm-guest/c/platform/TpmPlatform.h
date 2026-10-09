//** Introduction
//
// The platform the TPM runs on, which is what the TPM asks of whatever runs it:
// time, entropy, memory to keep its state in, and a way to stop when it fails.
//
// This TPM keeps nothing across boots. Its memory is a block in RAM that is
// erased when it is powered on, so every boot manufactures a TPM of its own and
// nothing survives it.
//
// The functions here are the entry points of the TPM, to be called one at a
// time: it keeps its state in globals, and runs on whichever processor it is
// handed.

#ifndef TPM_PLATFORM_H
#define TPM_PLATFORM_H

#include <stdint.h>

// Where the TPM's time and entropy come from, if not from the processor, and
// where it learns that the command it is running is to stop.
//
// The processor's own time and entropy are its time-stamp counter, counting at
// a rate the caller knows and gives, and its hardware random number generators.
// A member that is null selects the processor's. The counter given must never go
// backwards.
//
// The flag that cancels a command is the caller's: it is set by whatever wants
// the command running stopped, and cleared by it before the next command starts.
// A command that sees it set at one of the points where the TPM looks fails with
// TPM_RC_CANCELED. Without a flag, no command is ever canceled.
typedef struct
{
    uint64_t (*ticks)(void);   // a counter that never goes backwards
    uint64_t ticksPerSecond;   // how fast it counts, and the rate of the processor's
    int32_t (*entropy)(unsigned char* buffer, uint32_t amount);  // as _plat__GetEntropy()
    const volatile uint32_t* cancel;  // nonzero while the command is to stop
} TpmPlatformSources;

// Chooses where the TPM's time and entropy come from, and its cancel flag. The
// processor's time needs the rate its counter runs at, so this is called before
// the TPM is powered on, and is the only call that may be made before it.
void TpmPlatformConfigure(const TpmPlatformSources* sources);

// What came of powering the TPM on: whether it is running, or the step that it
// failed at.
typedef enum
{
    TPM_PLATFORM_RUNNING = 0,        // the TPM is running
    TPM_PLATFORM_NO_CRYPTOGRAPHY,    // the processor cannot run the cryptography
    TPM_PLATFORM_NOT_MANUFACTURED,   // a TPM could not be manufactured
    TPM_PLATFORM_NOT_INITIALIZED,    // the TPM went into failure mode as it started
    TPM_PLATFORM_NOT_STARTED         // the TPM did not accept TPM2_Startup
} TpmPlatformStatus;

// Powers the TPM on: erases the memory it keeps its state in, manufactures a TPM
// in it, initializes it and starts it with TPM2_Startup(TPM_SU_CLEAR), as
// firmware does before it hands the TPM to anything else.
TpmPlatformStatus TpmPlatformPowerOn(void);

// Runs one command. 'response' points to the buffer the response is to be
// written to, and 'responseSize' holds the size of that buffer; on return they
// are the response and its length. A TPM in failure mode answers with the
// response failure mode has, and one that fails while running the command goes
// into failure mode and answers with that.
void TpmPlatformExecute(uint32_t        requestSize,   // IN: command buffer size
                        unsigned char*  request,       // IN: command buffer
                        uint32_t*       responseSize,  // IN/OUT: response buffer size
                        unsigned char** response       // IN/OUT: response buffer
);

// Whether the TPM is in failure mode.
int TpmPlatformFailed(void);

// What the functions below return: a response code of the TPM, which is zero for
// success.
typedef uint32_t TpmPlatformResult;

// Makes the banks of registers the ones in 'selection', a TPML_PCR_SELECTION as
// the TPM marshals it, and every other bank empty, and restarts the TPM, which is
// when an allocation takes effect. A bank that is selected with no registers
// need not be one this TPM implements.
TpmPlatformResult TpmPlatformAllocatePcrs(const unsigned char* selection, uint32_t size);

// Sets registers to the values in 'values', the parameters of a response to
// TPM2_PCR_Read, which no command can set them to. Nothing is written unless
// every value can be.
TpmPlatformResult TpmPlatformImportPcrs(const unsigned char* values, uint32_t size);

// Gives the platform hierarchy an authorization no one knows, and enables the
// hierarchies 'enables' says are, a TPMA_STARTUP_CLEAR as the TPM marshals it.
TpmPlatformResult TpmPlatformLockdown(const unsigned char* enables, uint32_t size);

#endif  // TPM_PLATFORM_H
