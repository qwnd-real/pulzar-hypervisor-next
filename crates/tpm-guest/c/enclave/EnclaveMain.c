//** Introduction
//
// Where the enclave starts, and what it does from then on: answer the request
// in the mailbox, if there is a new one, and halt until the hypervisor runs it
// again.
//
// A halt is how the enclave tells the hypervisor that it has nothing to do: the
// hypervisor intercepts it, and the enclave goes on after it the next time it is
// run. Nothing the image needs is set up but the stack: the hypervisor loads the
// image with its uninitialized data zeroed, maps the mailbox and the window, and
// starts the enclave at its entry point with the processor in long mode.

#include <stdint.h>

#include "Enclave.h"

#define STRING(x)  #x
#define EXPAND(x)  STRING(x)

// The mailbox, where the hypervisor maps it.
static EnclaveMailbox* const s_mailbox = (EnclaveMailbox*)ENCLAVE_MAILBOX;

__attribute__((noreturn)) void EnclaveMain(void);

//*** EnclaveEntry()
// The image's entry point: makes the stack and calls EnclaveMain(), leaving it
// the room for its arguments' registers that the calling convention has a
// caller leave.
__attribute__((naked, noreturn)) void EnclaveEntry(void)
{
    __asm__("movq $(" EXPAND(ENCLAVE_STACK_TOP) " - 32), %rsp\n\t"
            "callq EnclaveMain\n\t"
            "ud2");
}

// Logs a line through the hypervisor, which takes it from the mailbox before the
// call returns.
static void Log(const char* text, uint32_t size)
{
    if(size > sizeof(s_mailbox->log))
        size = sizeof(s_mailbox->log);
    for(uint32_t at = 0; at < size; at++)
        s_mailbox->log[at] = (uint8_t)text[at];
    s_mailbox->logSize = size;
    __asm__ volatile("vmmcall" : : "a"((uint64_t)ENCLAVE_CALL_LOG) : "memory");
}

//*** EnclaveMain()
// Answers requests for as long as the enclave runs.
__attribute__((noreturn)) void EnclaveMain(void)
{
    for(;;)
    {
        uint32_t sequence = __atomic_load_n(&s_mailbox->requestSequence, __ATOMIC_ACQUIRE);
        //
        if(sequence != s_mailbox->statusSequence)
        {
            EnclaveServe(s_mailbox,
                         (unsigned char*)ENCLAVE_CRB_WINDOW,
                         ENCLAVE_CRB_WINDOW_SIZE,
                         Log);
            __atomic_store_n(&s_mailbox->statusSequence, sequence, __ATOMIC_RELEASE);
        }
        __asm__ volatile("hlt" : : : "memory");
    }
}
