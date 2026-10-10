#!/bin/sh
# dis.sh NAME_REGEX -> disassembles matching procs into .tmp/phase6/asm/<safe>.s
export PATH="/c/Program Files/LLVM/bin:$PATH"
cd /c/Users/qwnd/Documents/pulzar-hypervisor
grep -E "$1" .tmp/phase6/asm/procs.txt | while read size addr name; do
  start=$((0x140001000 + addr)); stop=$((start + size))
  safe=$(echo "$name" | tr -c 'A-Za-z0-9_\n' '_' | cut -c1-80)
  llvm-objdump -d --no-show-raw-insn --start-address=$start --stop-address=$stop target/asm/x86_64-unknown-uefi/release/hv-core.efi > .tmp/phase6/asm/$safe.s
  echo "$size $name -> $safe.s"
done
