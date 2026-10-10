"""Apply exact-text replacements to one file: `edit.py FILE < SPEC`, where SPEC
holds blocks separated by lines '@@@@', alternating old and new text. Works on
LF and CRLF files alike; the file keeps its own line endings."""
import sys

path = sys.argv[1]
raw = open(path, encoding='utf-8', newline='').read()
crlf = '\r\n' in raw
text = raw.replace('\r\n', '\n')
spec = sys.stdin.buffer.read().decode('utf-8').replace('\r\n', '\n')
parts = spec.split('\n@@@@\n')
if parts[-1].endswith('\n'):
    parts[-1] = parts[-1][:-1]
if len(parts) % 2:
    sys.exit(f'odd number of blocks: {len(parts)}')
for old, new in zip(parts[0::2], parts[1::2]):
    if text.count(old) != 1:
        sys.exit(f'{path}: expected one match (found {text.count(old)}) for:\n{old[:300]}')
    text = text.replace(old, new)
if crlf:
    text = text.replace('\n', '\r\n')
open(path, 'w', encoding='utf-8', newline='').write(text)
print(f'{path}: {len(parts) // 2} replacements')
