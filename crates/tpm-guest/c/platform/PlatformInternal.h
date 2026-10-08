//** Introduction
//
// What the parts of the platform ask of each other: each keeps its own state,
// and each is put back to how it is at power on by the call that is its own.

#ifndef PLATFORM_INTERNAL_H
#define PLATFORM_INTERNAL_H

#include "TpmPlatform.h"

// Where the platform gets its time and entropy from, as chosen by the caller.
extern TpmPlatformSources PlatformSources;

// Erases the memory the TPM keeps its state in, as a power cycle does.
void PlatformNvErase(void);

// Starts the TPM's clock at zero, as a power cycle does, and records that the
// clock was reset and stopped.
void PlatformClockReset(void);

// Forgets what the entropy source last produced.
void PlatformEntropyReset(void);

#endif  // PLATFORM_INTERNAL_H
