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

// Where the TPM's time and entropy come from, if not from the processor.
//
// The processor's own are its time-stamp counter, counting at a rate the caller
// knows and gives, and its hardware random number generators. A member that is
// null selects the processor's. The counter given must never go backwards.
typedef struct
{
    uint64_t (*ticks)(void);   // a counter that never goes backwards
    uint64_t ticksPerSecond;   // how fast it counts, and the rate of the processor's
    int32_t (*entropy)(unsigned char* buffer, uint32_t amount);  // as _plat__GetEntropy()
} TpmPlatformSources;

// Chooses where the TPM's time and entropy come from. The processor's time
// needs the rate its counter runs at, so this is called before the TPM is
// powered on, and is the only call that may be made before it.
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

// Set while a command is running, by whatever wants it stopped, and cleared
// when the next command starts. A command that sees it set at one of the points
// where the TPM looks fails with TPM_RC_CANCELED.
extern volatile int TpmPlatformCancel;

#endif  // TPM_PLATFORM_H
