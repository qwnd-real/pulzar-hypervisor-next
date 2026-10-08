//** Introduction
//
// The table of functions of one generation of the Intel cryptography
// primitives.
//
// This file is compiled once per generation. The build gives it the header
// that renames every function of the library to the form that generation's
// symbols have, and the name its table is to go by, so that the same lines
// reach different code each time.

#include <Ipp/IppOps.h>

#ifndef IPP_TABLE
#  error the name of the table is given by the build
#endif

#define IPP_OPS_INITIALIZER(name) name,

const IppOps IPP_TABLE = {IPP_OPS(IPP_OPS_INITIALIZER)};
