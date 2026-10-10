"""Exact replacements: edit.py FILE SPEC, where SPEC holds blocks
<<<OLD
...
===
...
>>>
"""
import sys

path, spec = sys.argv[1], sys.argv[2]
text = open(path, encoding="utf-8").read()
blocks = open(spec, encoding="utf-8").read().split("<<<OLD\n")[1:]
for block in blocks:
    old, rest = block.split("\n===\n", 1)
    new = rest.rsplit("\n>>>", 1)[0]
    count = text.count(old)
    if count != 1:
        sys.exit(f"{path}: {count} matches for:\n{old[:200]}")
    text = text.replace(old, new)
open(path, "w", encoding="utf-8", newline="").write(text)
print(f"{path}: {len(blocks)} edits")
