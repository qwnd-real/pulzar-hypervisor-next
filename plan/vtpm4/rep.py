"""Exact replacements honoring the file's newline style.
Usage: rep.py FILE SPEC  where SPEC holds blocks:
@@@ old
...
=== new
...
@@@ (next)
"""
import sys
path, spec = sys.argv[1], sys.argv[2]
s = open(path, newline='').read()
nl = '\r\n' if '\r\n' in s else '\n'
text = open(spec, newline='').read().replace('\r\n', '\n')
blocks = text.split('@@@ old\n')[1:]
for b in blocks:
    old, new = b.split('=== new\n')
    old = old[:-1] if old.endswith('\n') else old
    new = new[:-1] if new.endswith('\n') else new
    old = old.replace('\n', nl); new = new.replace('\n', nl)
    n = s.count(old)
    if n != 1:
        sys.exit(f"{path}: block matched {n} times:\n{old[:200]}")
    s = s.replace(old, new)
open(path, 'w', newline='').write(s)
print("ok", path)
