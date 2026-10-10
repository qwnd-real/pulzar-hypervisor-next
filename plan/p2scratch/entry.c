#include <stdint.h>
int TpmPlatformPowerOn(void);
void TpmPlatformExecute(uint32_t, unsigned char*, uint32_t*, unsigned char**);
void TpmPlatformConfigure(const void*);
void EnclaveEntry(void) { TpmPlatformConfigure(0); TpmPlatformPowerOn(); TpmPlatformExecute(0,0,0,0); for(;;) __asm__ volatile("hlt"); }
