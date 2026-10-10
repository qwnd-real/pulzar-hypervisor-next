"""Minimal PDB (MSF 7.0) reader: procedures, inline sites and C13 line tables.

Usage: python pdb.py <pdb> <efi> [procs|lines ADDR_HEX [ADDR_HEX]|find SUBSTR|inl ADDR_HEX]
Addresses are image-relative (RVA), as printed by disasm.py.
"""
import struct, sys


class Msf:
    def __init__(self, path):
        self.data = open(path, 'rb').read()
        magic = b'Microsoft C/C++ MSF 7.00\r\n\x1aDS\x00\x00\x00'
        assert self.data[:32] == magic, 'not an MSF 7.0 PDB'
        (self.bs, _fpm, _nb, dir_bytes, _u, map_addr) = struct.unpack_from('<6I', self.data, 32)
        nblocks = (dir_bytes + self.bs - 1) // self.bs
        dir_blocks = struct.unpack_from('<%dI' % nblocks, self.data, map_addr * self.bs)
        d = b''.join(self.block(b) for b in dir_blocks)[:dir_bytes]
        n = struct.unpack_from('<I', d, 0)[0]
        sizes = struct.unpack_from('<%dI' % n, d, 4)
        off = 4 + 4 * n
        self.streams = []
        for s in sizes:
            if s == 0xFFFFFFFF:
                self.streams.append(None)
                continue
            k = (s + self.bs - 1) // self.bs
            blocks = struct.unpack_from('<%dI' % k, d, off)
            off += 4 * k
            self.streams.append((s, blocks))

    def block(self, i):
        return self.data[i * self.bs:(i + 1) * self.bs]

    def stream(self, i):
        s, blocks = self.streams[i]
        return b''.join(self.block(b) for b in blocks)[:s]


def cstr(b, off):
    end = b.index(b'\0', off)
    return b[off:end].decode('utf-8', 'replace'), end + 1


def text_section(efi):
    data = open(efi, 'rb').read()
    pe = struct.unpack_from('<I', data, 0x3c)[0]
    nsec = struct.unpack_from('<H', data, pe + 6)[0]
    optsz = struct.unpack_from('<H', data, pe + 20)[0]
    sec = pe + 24 + optsz
    out = []
    for i in range(nsec):
        off = sec + 40 * i
        name = data[off:off + 8].rstrip(b'\0').decode()
        vsize, va = struct.unpack_from('<II', data, off + 8)
        out.append((name, va, vsize))
    return out


class Pdb:
    def __init__(self, path, efi):
        self.msf = Msf(path)
        self.sections = text_section(efi)
        self.names = self.load_names()
        self.procs = []      # (rva, size, name, module)
        self.lines = []      # (rva, line, file)
        self.inlines = []    # (proc_rva, inlinee_id, annotations bytes, depth)
        self.load_dbi()
        self.ipi = self.load_ipi()

    def rva(self, seg, off):
        return self.sections[seg - 1][1] + off

    def load_names(self):
        info = self.msf.stream(1)
        off = 12 + 16
        strsz = struct.unpack_from('<I', info, off)[0]; off += 4
        strbuf = info[off:off + strsz]; off += strsz
        size, cap = struct.unpack_from('<II', info, off); off += 8
        nwords = struct.unpack_from('<I', info, off)[0]; off += 4
        present = struct.unpack_from('<%dI' % nwords, info, off); off += 4 * nwords
        ndel = struct.unpack_from('<I', info, off)[0]; off += 4 + 4 * ndel
        named = {}
        for i in range(cap):
            if present[i // 32] >> (i % 32) & 1:
                k, v = struct.unpack_from('<II', info, off); off += 8
                named[cstr(strbuf, k)[0]] = v
        self.named = named
        s = self.msf.stream(named['/names'])
        _sig, _ver, nbytes = struct.unpack_from('<III', s, 0)
        return s[12:12 + nbytes]

    def load_ipi(self):
        # IPI stream 4: LF_FUNC_ID (0x1601) / LF_MFUNC_ID (0x1602) names by type index.
        try:
            s = self.msf.stream(4)
        except Exception:
            return {}
        hdr = struct.unpack_from('<IIIII', s, 0)
        hsize, tbegin = hdr[1], hdr[2]
        off = hsize
        idx = tbegin
        out = {}
        while off < len(s):
            reclen, kind = struct.unpack_from('<HH', s, off)
            body = s[off + 4:off + 2 + reclen]
            if kind == 0x1601:
                out[idx] = cstr(body, 8)[0]
            elif kind == 0x1602:
                out[idx] = cstr(body, 8)[0]
            off += 2 + reclen
            idx += 1
        return out

    def load_dbi(self):
        dbi = self.msf.stream(3)
        (modsz,) = struct.unpack_from('<i', dbi, 24)
        off = 64
        end = off + modsz
        while off < end:
            (sym_stream,) = struct.unpack_from('<H', dbi, off + 34)
            sym_bytes, c11, c13 = struct.unpack_from('<III', dbi, off + 36)
            name, p = cstr(dbi, off + 64)
            _obj, p = cstr(dbi, p)
            off = (p + 3) & ~3
            if sym_stream == 0xFFFF:
                continue
            ms = self.msf.stream(sym_stream)
            self.load_symbols(ms[4:sym_bytes], name)
            self.load_c13(ms[sym_bytes + c11:sym_bytes + c11 + c13])

    def load_symbols(self, b, module):
        off = 0
        stack = []
        while off + 4 <= len(b):
            reclen, kind = struct.unpack_from('<HH', b, off)
            body = b[off + 4:off + 2 + reclen]
            if kind in (0x1110, 0x110F, 0x1147, 0x1146):
                size = struct.unpack_from('<I', body, 12)[0]
                coff, seg = struct.unpack_from('<IH', body, 28)
                name = cstr(body, 35)[0]
                rva = self.rva(seg, coff)
                self.procs.append((rva, size, name, module))
                stack.append(('proc', rva))
            elif kind == 0x114D:
                inlinee = struct.unpack_from('<I', body, 8)[0]
                proc = next((x[1] for x in reversed(stack) if x[0] == 'proc'), None)
                depth = sum(1 for x in stack if x[0] == 'inl')
                self.inlines.append((proc, inlinee, body[12:], depth))
                stack.append(('inl', inlinee))
            elif kind in (0x0006, 0x114E):  # S_END / S_INLINESITE_END
                if stack:
                    stack.pop()
            elif kind in (0x1103, 0x1105, 0x1106):  # block/other scopes with END
                stack.append(('blk', 0))
            off += 2 + reclen

    def load_c13(self, b):
        off = 0
        subs = []
        while off + 8 <= len(b):
            kind, length = struct.unpack_from('<II', b, off)
            subs.append((kind & 0x7FFFFFFF, b[off + 8:off + 8 + length]))
            off += 8 + ((length + 3) & ~3)
        checks = {}
        for kind, d in subs:
            if kind == 0xF4:
                o = 0
                while o + 6 <= len(d):
                    noff, csz = struct.unpack_from('<IB', d, o)
                    checks[o] = cstr(self.names, noff)[0]
                    o = (o + 6 + csz + 3) & ~3
        self.checks_last = checks
        for kind, d in subs:
            if kind == 0xF2:
                roff, rseg, flags, _csize = struct.unpack_from('<IHHI', d, 0)
                base = self.rva(rseg, roff)
                o = 12
                while o + 12 <= len(d):
                    nidx, nlines, bsize = struct.unpack_from('<III', d, o)
                    fname = checks.get(nidx, '?')
                    lo = o + 12
                    for i in range(nlines):
                        coff, bits = struct.unpack_from('<II', d, lo + 8 * i)
                        self.lines.append((base + coff, bits & 0xFFFFFF, fname))
                    o += bsize
        self.lines.sort()


def main():
    pdb = Pdb(sys.argv[1], sys.argv[2])
    cmd = sys.argv[3] if len(sys.argv) > 3 else 'procs'
    if cmd == 'procs':
        for p in sorted(pdb.procs):
            print('%#010x %6d %s' % (p[0], p[1], p[2]))
    elif cmd == 'find':
        for p in sorted(pdb.procs):
            if sys.argv[4] in p[2]:
                print('%#010x %6d %s' % (p[0], p[1], p[2]))
    elif cmd == 'lines':
        lo = int(sys.argv[4], 16)
        hi = int(sys.argv[5], 16) if len(sys.argv) > 5 else lo + 1
        for rva, line, f in pdb.lines:
            if lo <= rva < hi:
                print('%#010x %s:%d' % (rva, f, line))
    elif cmd == 'stats':
        print('procs', len(pdb.procs), 'lines', len(pdb.lines), 'inlines', len(pdb.inlines),
              'ipi', len(pdb.ipi), 'named', pdb.named)
    elif cmd == 'inl':
        target = int(sys.argv[4], 16)
        for proc, inlinee, ann, depth in pdb.inlines:
            if proc == target:
                print('  ' * depth + pdb.ipi.get(inlinee, hex(inlinee)))


if __name__ == '__main__':
    main()
