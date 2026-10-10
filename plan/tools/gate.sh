#!/usr/bin/env bash
# Build, lint and format gates, both with and without the nested feature.
export PATH="/c/Program Files/LLVM/bin:$PATH" CC_x86_64_pc_windows_msvc=clang-cl
cd "$(dirname "$0")/../.."
fail=0
run() { echo "== $*"; out=$("$@" 2>&1); rc=$?; echo "$out" | grep -E "^(warning|error)" -A12 | head -80; echo "$out" | tail -1; [ $rc -ne 0 ] && fail=1; }
run cargo build -p hv-loader -p hv-core
run cargo build -p hv-loader -p hv-core --features hv-core/nested
run cargo clippy --all-targets
run cargo clippy --all-targets -p hv-core -p exits -p nested --features hv-core/nested
run cargo fmt --all -- --check
exit $fail
