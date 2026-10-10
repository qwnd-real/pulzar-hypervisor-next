import sys

BACKSLASH = chr(92)
PIPE = chr(124)


def count(line):
    n = 0
    prev = ""
    for ch in line:
        if ch == PIPE and prev != BACKSLASH:
            n += 1
        prev = ch
    return n


lines = open(sys.argv[1], encoding="utf-8").read().split("\n")
inside = False
header = 0
header_line = 0
for number, line in enumerate(lines, 1):
    if line.startswith(PIPE):
        c = count(line)
        if not inside:
            inside = True
            header = c
            header_line = number
        elif c != header:
            print(number, c, header, header_line)
    else:
        inside = False
