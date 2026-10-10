import re,sys,collections
t=open('.tmp/phase6/asm/symbols.txt',encoding='utf-8',errors='replace').read()
procs=re.findall(r"S_[LG]PROC32 \[size = \d+\] `([^`]*)`\s*\n\s*parent = \d+, end = \d+, addr = 0001:(\d+), code size = (\d+)",t)
names={0x140001000+int(a):n for n,a,s in procs}
for f in sys.argv[1:]:
    s=open(f).read()
    calls=collections.Counter()
    for m in re.finditer(r"call[q]?\s+(?:\*)?(0x[0-9a-f]+|[^\n]+)",s):
        tgt=m.group(1).strip()
        try: calls[names.get(int(tgt,16),tgt)]+=1
        except ValueError: calls[tgt]+=1
    locks=len(re.findall(r"\block\b",s)); xchg=len(re.findall(r"\bxchg",s))
    frame=re.search(r"sub\s+\$(0x[0-9a-f]+), %rsp",s)
    pushes=len(re.findall(r"^\s*[0-9a-f]+:\s+pushq",s[:2000],re.M))
    print(f"== {f}: frame {frame.group(1) if frame else '-'} pushes {pushes} locked {locks} xchg {xchg} rep {len(re.findall('rep ',s))}")
    for n,c in calls.most_common(): print(f"   {c:3} {n}")
