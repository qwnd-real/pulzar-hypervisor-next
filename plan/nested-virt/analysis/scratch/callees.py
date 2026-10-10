"""Name the direct-call targets of call sites in the measured image by looking
at the same call site in the line-table image.

Usage: python callees.py <measured_efi> <lines_efi> <procs_file> <shift_hex> ADDR...
  shift = measured - lines for the function holding the call sites.
Prints measured site, measured target, lines target and the lines proc name.
"""
import struct, sys
from capstone import Cs, CS_ARCH_X86, CS_MODE_64


def text(path):
    d = open(path, 'rb').read()
    pe = struct.unpack_from('<I', d, 0x3c)[0]
    n = struct.unpack_from('<H', d, pe + 6)[0]
    o = struct.unpack_from('<H', d, pe + 20)[0]
    for i in range(n):
        off = pe + 24 + o + 40 * i
        name = d[off:off + 8].rstrip(b'\0').decode()
        vs, va, rs, raw = struct.unpack_from('<IIII', d, off + 8)
        if name == '.text':
            return va, d[raw:raw + vs]


md = Cs(CS_ARCH_X86, CS_MODE_64)
va_a, A = text(sys.argv[1])
va_b, B = text(sys.argv[2])
procs = []
for l in open(sys.argv[3]):
    a, s, n = l.split(None, 2)
    procs.append((int(a, 16), int(s), n.strip()))
shift = int(sys.argv[4], 16) if not sys.argv[4].startswith('-') else -int(sys.argv[4][1:], 16)


def one(t, addr):
    va, code = t
    return next(md.disasm(code[addr - va:addr - va + 16], addr))


for s in sys.argv[5:]:
    site = int(s, 16)
    ia = one((va_a, A), site)
    ib = one((va_b, B), site - shift)
    tb = int(ib.op_str, 16) if ib.op_str.startswith('0x') else None
    name = '?'
    if tb is not None:
        for a, size, n in procs:
            if a <= tb < a + max(size, 1):
                name = n + ('' if a == tb else ' +%#x' % (tb - a))
                break
    print('%#x %s %s | lines %s %s -> %s' % (site, ia.mnemonic, ia.op_str, ib.mnemonic, ib.op_str, name))
