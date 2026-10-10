#!/bin/sh
# Quality gates for one commit: build (both feature sets), clippy, fmt, host tests.
export PATH="/c/Program Files/LLVM/bin:$PATH"
export CC_x86_64_pc_windows_msvc=clang-cl
cd /c/Users/qwnd/Documents/pulzar-hypervisor || exit 1
fail=0
out=$(cargo build -p hv-loader -p hv-core 2>&1); echo "$out" | grep -E "^(warning|error)" && fail=1
out=$(cargo build -p hv-loader -p hv-core --features hv-core/nested,hv-loader/nested 2>&1); echo "$out" | grep -E "^(warning|error)" && fail=1
out=$(cargo clippy --all-targets 2>&1); echo "$out" | grep -E -A12 "^(warning|error)" && fail=1
out=$(cargo clippy -p hv-loader -p hv-core --features hv-core/nested,hv-loader/nested 2>&1); echo "$out" | grep -E -A12 "^(warning|error)" && fail=1
cargo fmt --all -- --check >/dev/null 2>&1 || { echo "fmt: diff"; fail=1; }
out=$(cargo test --release -p nested -p svm -p vcpu -p inject -p exits -p partition -p npt -p memory -p emulate -p paging 2>&1); echo "$out" | grep -E "FAILED|panicked|^error" && fail=1
out2=$(cargo test --release -p paging -p npt --features paging/nested 2>&1); echo "$out2" | grep -E "FAILED|panicked|^error" && fail=1
echo "$out" | grep -E "^test result" | awk '{s+=$4} END {print "tests passed:", s}'
[ $fail -eq 0 ] && echo "GATES: OK" || echo "GATES: FAILED"
