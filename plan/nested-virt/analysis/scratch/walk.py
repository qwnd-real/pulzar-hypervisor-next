"""Walk one execution path through the measured image, given branch decisions.

Usage: python walk.py <annotated_listing> <start_hex> <stop_hex[,stop_hex...]> <decisions_file> [--quiet]

<annotated_listing> is the output of annotate.py for the function containing the
path (its instruction stream is the measured image's).  <decisions_file> holds
lines "ADDR T|F  # comment" for conditional branches (T = taken).  The walk stops
at the first stop address, at an undecided conditional branch (printing it), at
a return, or after 5000 instructions.  Direct calls are counted as one
instruction of the path and listed; their callees are not entered.
"""
import re, sys

listing = {}
order = []
for line in open(sys.argv[1], encoding='utf-8'):
    addr = int(line[:10], 16)
    rest = line[10:]
    asm, _, frames = rest.partition('|')
    asm = asm[25:].strip()
    listing[addr] = (asm, frames.strip())
    order.append(addr)
index = {a: i for i, a in enumerate(order)}

start = int(sys.argv[2], 16)
stops = {int(x, 16) for x in sys.argv[3].split(',')}
decisions = {}
for line in open(sys.argv[4]):
    line = line.split('#', 1)[0].strip()
    if not line:
        continue
    a, d = line.split()
    decisions[int(a, 16)] = d.upper() == 'T'
quiet = '--quiet' in sys.argv

cond = re.compile(r'^j(?!mp)[a-z]+ ')
pc = start
path = []
while len(path) < 5000:
    if pc in stops:
        break
    if pc not in listing:
        print('LEFT LISTING at %#x' % pc)
        break
    asm, frames = listing[pc]
    path.append((pc, asm, frames))
    mnem = asm.split()[0]
    if cond.match(asm):
        target = int(asm.split()[1], 16)
        if pc not in decisions:
            print('UNDECIDED %#x %s' % (pc, asm))
            print('   ', frames[:300])
            nxt = order[index[pc] + 1]
            print('    fall-through %#x: %s | %s' % (nxt, listing[nxt][0], listing[nxt][1][:200]))
            print('    target       %#x: %s | %s' % (target, listing.get(target, ('?', ''))[0], listing.get(target, ('', '?'))[1][:200]))
            break
        pc = target if decisions[pc] else order[index[pc] + 1]
        continue
    if mnem == 'jmp':
        op = asm.split()[1]
        if op.startswith('0x'):
            pc = int(op, 16)
            continue
        print('INDIRECT JMP at %#x %s' % (pc, asm))
        break
    if mnem == 'ret':
        break
    pc = order[index[pc] + 1]

if not quiet:
    for a, asm, frames in path:
        print('%#010x %-48s | %s' % (a, asm, frames[:160]))
counts = {
    'instructions': len(path),
    'calls': sum(1 for p in path if p[1].startswith('call')),
    'locked/xchg': sum(1 for p in path if p[1].startswith('lock') or p[1].startswith('xchg')),
    'fences': sum(1 for p in path if p[1].split()[0] in ('mfence', 'lfence', 'sfence')),
    'gs loads': sum(1 for p in path if 'gs:' in p[1]),
    'push/pop': sum(1 for p in path if p[1].split()[0] in ('push', 'pop')),
    'cond branches': sum(1 for p in path if cond.match(p[1])),
}
print('SUMMARY', counts, 'ended at %#x' % pc)
for a, asm, frames in path:
    if asm.startswith('call') or asm.startswith('lock') or asm.startswith('xchg') or 'gs:' in asm or asm.split()[0] in ('mfence', 'lfence', 'sfence', 'clgi', 'stgi', 'vmrun', 'vmload', 'vmsave', 'sti', 'cli', 'rdmsr', 'wrmsr', 'rdtsc', 'hlt'):
        print('  NOTABLE %#010x %-40s | %s' % (a, asm, frames[:200]))
