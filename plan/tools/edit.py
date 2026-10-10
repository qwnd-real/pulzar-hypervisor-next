"""Exact-substring edits that keep a file's line endings.

usage: edit.py FILE <<< python-literal list of (old, new) pairs
"""
import sys, ast
p = sys.argv[1]
pairs = ast.literal_eval(sys.stdin.read())
raw = open(p, 'rb').read().decode('utf-8')
crlf = '\r\n' in raw
s = raw.replace('\r\n', '\n')
for old, new in pairs:
    n = s.count(old)
    if n != 1:
        sys.exit(f"{p}: expected one match, found {n}:\n{old}")
    s = s.replace(old, new)
if crlf:
    s = s.replace('\n', '\r\n')
open(p, 'wb').write(s.encode('utf-8'))
