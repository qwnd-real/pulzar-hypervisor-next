import re,struct,sys
t=open('.tmp/phase6/asm/symbols.txt',encoding='utf-8',errors='replace').read()
procs=re.findall(r"S_[LG]PROC32 \[size = \d+\] `([^`]*)`\s*\n\s*parent = \d+, end = \d+, addr = 0001:(\d+), code size = (\d+)",t)
names={0x140001000+int(a):n for n,a,s in procs}
img='target/asm/x86_64-unknown-uefi/release/hv-core.efi'
data=open(img,'rb').read()
pe=struct.unpack_from('<I',data,0x3c)[0]; nsec=struct.unpack_from('<H',data,pe+6)[0]; opt=struct.unpack_from('<H',data,pe+20)[0]
secs=[struct.unpack_from('<8sIIII',data,pe+24+opt+40*i)[1:] for i in range(nsec)]
def rd(addr,n):
    rva=addr-0x140000000
    for vs,va,rs,raw in secs:
        if va<=rva<va+vs: return data[raw+rva-va:raw+rva-va+n]
def loc(a):
    try:
        p,l,line,col=struct.unpack('<QQII',rd(a,24)); return f"{rd(p,l).decode(errors='replace')}:{line}:{col}"
    except Exception: return '?'
for f in sys.argv[1:]:
    lines=open(f).read().splitlines()
    for i,l in enumerate(lines):
        m=re.search(r"call[q]?\s+(0x[0-9a-f]+)",l)
        if not m: continue
        n=names.get(int(m.group(1),16),'')
        if not re.search('panic|unwrap_failed|expect_failed',n): continue
        # find the last lea into r8 (location) before the call
        addrs=[int(x,16) for x in re.findall(r"#\s*(0x14[0-9a-f]+)", "\n".join(lines[max(0,i-8):i]))]
        locs=[loc(a) for a in addrs]
        print(f.split('/')[-1], n.split('::')[-1], [x for x in locs if x!='?' and '.rs' in x])
