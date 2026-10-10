#!/bin/bash
# Runs the definition-of-done gates; prints a line per gate.
cd /c/Users/qwnd/Documents/pulzar-hypervisor
export PATH="/c/Program Files/LLVM/bin:/c/NASM:$PATH" CC_x86_64_pc_windows_msvc=clang-cl
run() { local name="$1"; shift; if out=$("$@" 2>&1); then if echo "$out" | grep -q "^warning"; then echo "WARN $name"; echo "$out" | grep -A8 "^warning" | head -40; else echo "ok   $name"; fi; else echo "FAIL $name"; echo "$out" | tail -40; fi; }
run "build images" cargo build -p hv-loader -p hv-core
run "build nested" cargo build -p hv-loader -p hv-core --features hv-core/nested,hv-loader/nested
run "build vtpm" cargo build -p hv-loader -p hv-core --features hv-core/vtpm
run "build nested+vtpm" cargo build -p hv-loader -p hv-core --features hv-core/nested,hv-loader/nested,hv-core/vtpm
run "clippy all" cargo clippy --all-targets
run "clippy nested" cargo clippy -p hv-loader -p hv-core --features hv-core/nested,hv-loader/nested
run "clippy vtpm" cargo clippy -p hv-loader -p hv-core --features hv-core/vtpm
run "fmt" cargo fmt --all -- --check
for c in "$@"; do run "test $c" cargo test --release -p $c; done
