"""Locate VMRUN in hv-core.efi and disassemble the surrounding exit loop."""
import struct, sys
from capstone import Cs, CS_ARCH_X86, CS_MODE_64

path = sys.argv[1]
data = open(path, 'rb').read()
pe = struct.unpack_from('<I', data, 0x3c)[0]
nsec = struct.unpack_from('<H', data, pe + 6)[0]
optsz = struct.unpack_from('<H', data, pe + 20)[0]
base = struct.unpack_from('<Q', data, pe + 24 + 24)[0]
sec = pe + 24 + optsz
sections = []
for i in range(nsec):
    off = sec + 40 * i
    name = data[off:off+8].rstrip(b'\0').decode()
    vsize, va, rsize, raw = struct.unpack_from('<IIII', data, off + 8)
    sections.append((name, va, vsize, raw, rsize))
text = next(s for s in sections if s[0] == '.text')
name, va, vsize, raw, rsize = text
code = data[raw:raw+rsize]
needle = bytes([0x0f, 0x01, 0xd8])
hits = [i for i in range(len(code)) if code[i:i+3] == needle]
print('image base', hex(base), 'text va', hex(va), 'vmrun hits', [hex(va+h) for h in hits])
md = Cs(CS_ARCH_X86, CS_MODE_64)
before = int(sys.argv[2]) if len(sys.argv) > 2 else 400
after = int(sys.argv[3]) if len(sys.argv) > 3 else 1200
for h in hits:
    start = max(0, h - before)
    # resync: disassemble from start, but print only once aligned to hit
    for ins in md.disasm(code[start:h+after], va + start):
        print(f'{ins.address:#010x}: {ins.bytes.hex():<24} {ins.mnemonic} {ins.op_str}')
    print('-----')
