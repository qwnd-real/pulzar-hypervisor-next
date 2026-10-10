"""Function-level disassembly of hv-core.efi using .pdata for boundaries.

Usage:
  python fn.py <efi> find-bytes HEX            -> RVAs where the byte pattern occurs in .text
  python fn.py <efi> func RVA_HEX              -> the .pdata range containing RVA and its disassembly
  python fn.py <efi> range START_HEX END_HEX   -> linear disassembly of [start, end)
  python fn.py <efi> callers RVA_HEX           -> direct call/jmp sites targeting RVA
  python fn.py <efi> pdata                     -> every .pdata function range
"""
import struct, sys
from capstone import Cs, CS_ARCH_X86, CS_MODE_64

data = open(sys.argv[1], 'rb').read()
pe = struct.unpack_from('<I', data, 0x3c)[0]
nsec = struct.unpack_from('<H', data, pe + 6)[0]
optsz = struct.unpack_from('<H', data, pe + 20)[0]
opt = pe + 24
# PE32+ data directories start at opt+112; exception directory is index 3.
exc_rva, exc_size = struct.unpack_from('<II', data, opt + 112 + 8 * 3)
sections = []
sec = opt + optsz
for i in range(nsec):
    off = sec + 40 * i
    name = data[off:off + 8].rstrip(b'\0').decode()
    vsize, va, rsize, raw = struct.unpack_from('<IIII', data, off + 8)
    sections.append((name, va, vsize, raw, rsize))


def rva_to_off(rva):
    for name, va, vsize, raw, rsize in sections:
        if va <= rva < va + max(vsize, rsize):
            return raw + rva - va
    raise ValueError(hex(rva))


def pdata():
    out = []
    if exc_rva == 0:
        return out
    off = rva_to_off(exc_rva)
    for i in range(exc_size // 12):
        b, e, u = struct.unpack_from('<III', data, off + 12 * i)
        out.append((b, e, u))
    return out


text = next(s for s in sections if s[0] == '.text')
md = Cs(CS_ARCH_X86, CS_MODE_64)
md.detail = False


def disasm(start, end):
    off = rva_to_off(start)
    return list(md.disasm(data[off:off + (end - start)], start))


def containing(rva):
    for b, e, u in pdata():
        if b <= rva < e:
            return b, e, u
    return None


def main():
    cmd = sys.argv[2]
    if cmd == 'find-bytes':
        pat = bytes.fromhex(sys.argv[3])
        name, va, vsize, raw, rsize = text
        code = data[raw:raw + rsize]
        i = code.find(pat)
        while i >= 0:
            print(hex(va + i), containing(va + i))
            i = code.find(pat, i + 1)
    elif cmd == 'pdata':
        for b, e, u in pdata():
            print('%#010x %#010x %6d' % (b, e, e - b))
    elif cmd == 'func':
        rva = int(sys.argv[3], 16)
        b, e, u = containing(rva)
        print('function %#x..%#x (%d bytes)' % (b, e, e - b))
        for ins in disasm(b, e):
            mark = ' <==' if ins.address == rva else ''
            print('%#010x: %-22s %s %s%s' % (ins.address, ins.bytes.hex(), ins.mnemonic, ins.op_str, mark))
    elif cmd == 'range':
        s, e = int(sys.argv[3], 16), int(sys.argv[4], 16)
        for ins in disasm(s, e):
            print('%#010x: %-22s %s %s' % (ins.address, ins.bytes.hex(), ins.mnemonic, ins.op_str))
    elif cmd == 'callers':
        target = int(sys.argv[3], 16)
        name, va, vsize, raw, rsize = text
        for ins in md.disasm(data[raw:raw + rsize], va):
            if ins.mnemonic in ('call', 'jmp') and ins.op_str.startswith('0x'):
                try:
                    if int(ins.op_str, 16) == target:
                        print('%#010x %s %s' % (ins.address, ins.mnemonic, containing(ins.address)))
                except ValueError:
                    pass


if __name__ == '__main__':
    main()
