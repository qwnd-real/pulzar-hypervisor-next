"""Disassemble a range of the measured image and attribute each instruction to
source through the line-table image (same instruction stream, shifted).

Usage: python annotate.py <measured_efi> <lines_efi> <start_measured_hex> <length> <shift_hex>
  shift = measured_address - lines_address for this function.
Output: one line per instruction: address, bytes, text, innermost frame, full inline chain.
"""
import os, struct, subprocess, sys
from capstone import Cs, CS_ARCH_X86, CS_MODE_64

SYMBOLIZER = r'C:\Program Files\LLVM\bin\llvm-symbolizer.exe'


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


def short(path):
    path = path.replace('\\', '/')
    if 'index.crates.io' in path:
        return path.split('index.crates.io', 1)[1].split('/', 1)[1]
    for key in ('/crates/', '/library/'):
        if key in path:
            return path.split(key, 1)[1]
    return path


def main():
    measured, lines = sys.argv[1], sys.argv[2]
    start, length = int(sys.argv[3], 16), int(sys.argv[4])
    shift = int(sys.argv[5], 16) if not sys.argv[5].startswith('-') else -int(sys.argv[5][1:], 16)
    va, t = text(measured)
    md = Cs(CS_ARCH_X86, CS_MODE_64)
    insns = list(md.disasm(t[start - va:start - va + length], start))
    query = '\n'.join(hex(i.address - shift) for i in insns) + '\n'
    out = subprocess.run([SYMBOLIZER, '--obj=' + os.path.abspath(lines), '--inlining',
                          '--relative-address', '--functions=short'],
                         input=query, capture_output=True, text=True,
                         cwd=os.path.dirname(os.path.abspath(lines))).stdout
    blocks = out.strip('\n').split('\n\n')
    for ins, block in zip(insns, blocks):
        rows = block.strip().split('\n')
        frames = []
        for k in range(0, len(rows) - 1, 2):
            fn = rows[k].strip()
            loc = short(rows[k + 1].strip())
            loc = loc.rsplit(':', 1)[0]  # drop column
            frames.append('%s@%s' % (fn, loc))
        print('%#010x %-24s %-44s | %s' % (ins.address, ins.bytes.hex(), (ins.mnemonic + ' ' + ins.op_str)[:44],
                                            ' <- '.join(frames)))


if __name__ == '__main__':
    main()
