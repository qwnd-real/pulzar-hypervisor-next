"""Applies the (old, new) pairs in a spec file to one file, keeping its line endings.

usage: apply.py SPEC.py FILE
"""
import sys
ns = {}
exec(open(sys.argv[1], encoding='utf-8').read(), ns)
p = sys.argv[2]
raw = open(p, 'rb').read().decode('utf-8')
crlf = '\r\n' in raw
s = raw.replace('\r\n', '\n')
for old, new in ns['pairs']:
    n = s.count(old)
    if n != 1:
        sys.exit(f"{p}: expected one match, found {n}:\n{old}")
    s = s.replace(old, new)
if crlf:
    s = s.replace('\n', '\r\n')
open(p, 'wb').write(s.encode('utf-8'))
