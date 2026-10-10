"""Disassemble hv-core.efi from a virtual address for N instructions."""
import struct, sys
from capstone import Cs, CS_ARCH_X86, CS_MODE_64
data = open(sys.argv[1], 'rb').read()
pe = struct.unpack_from('<I', data, 0x3c)[0]
nsec = struct.unpack_from('<H', data, pe + 6)[0]
optsz = struct.unpack_from('<H', data, pe + 20)[0]
sec = pe + 24 + optsz
for i in range(nsec):
    off = sec + 40 * i
    if data[off:off+8].rstrip(b'\0') == b'.text':
        vsize, va, rsize, raw = struct.unpack_from('<IIII', data, off + 8)
addr = int(sys.argv[2], 16); count = int(sys.argv[3])
md = Cs(CS_ARCH_X86, CS_MODE_64)
code = data[raw + addr - va: raw + addr - va + count * 15]
for n, ins in enumerate(md.disasm(code, addr)):
    if n >= count: break
    print(f'{ins.address:#010x}: {ins.mnemonic} {ins.op_str}')
