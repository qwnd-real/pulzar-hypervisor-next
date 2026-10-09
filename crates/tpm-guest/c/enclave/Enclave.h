//** Introduction
//
// The TPM as a guest of its own: answering what the hypervisor asks of it
// through its mailbox.
//
// The hypervisor writes a request into the mailbox and runs the enclave; the
// enclave answers the request and halts, and the hypervisor reads the answer.
// The window is where the pages of the command response buffer interface are,
// which the guest drives the TPM through: a command's response is written into
// its buffer there, and the command is ended there.

#ifndef ENCLAVE_H
#define ENCLAVE_H

#include <stdint.h>

#include "EnclaveLayout.h"

// Logs one line of text: 'size' bytes at 'text', which are not kept after the
// call.
typedef void EnclaveLogger(const char* text, uint32_t size);

// Answers the request in 'mailbox', setting its status and, for a command,
// its response size, but not the sequence it answered: that tells the
// hypervisor the answer is complete, and is the caller's to publish. 'window' is
// 'windowSize' bytes. What the hypervisor would want to know that the status
// cannot say, such as how the TPM came to fail, is logged through 'log'.
void EnclaveServe(EnclaveMailbox* mailbox,
                  unsigned char*  window,
                  uint32_t        windowSize,
                  EnclaveLogger*  log);

#endif  // ENCLAVE_H
