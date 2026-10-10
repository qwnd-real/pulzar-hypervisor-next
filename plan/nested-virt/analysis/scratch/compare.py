"""Compare a function's instruction stream between the measured image and the line-table image.

Usage: python compare.py <efi_a> <start_a> <efi_b> <start_b> <length_b>
Prints whether mnemonic sequences match and the first divergence.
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


def ins(path, start, length):
    va, t = text(path)
    return list(md.disasm(t[start - va:start - va + length], start))


a = ins(sys.argv[1], int(sys.argv[2], 16), int(sys.argv[5]) + 64)
b = ins(sys.argv[3], int(sys.argv[4], 16), int(sys.argv[5]))
shift = int(sys.argv[2], 16) - int(sys.argv[4], 16)
same = 0
for x, y in zip(a, b):
    if x.mnemonic != y.mnemonic:
        print('diverge at a=%#x b=%#x: %s %s | %s %s' % (x.address, y.address, x.mnemonic, x.op_str, y.mnemonic, y.op_str))
        break
    same += 1
print('matching instructions:', same, 'of', len(b), 'shift', hex(shift))
