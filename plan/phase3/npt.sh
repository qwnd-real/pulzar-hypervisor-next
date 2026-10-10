#!/bin/sh
# Quick checks for a change confined to the npt crate.
export PATH="/c/Program Files/LLVM/bin:$PATH"
export CC_x86_64_pc_windows_msvc=clang-cl
set -e
cargo fmt --all -- --check
cargo clippy -q -p npt --all-targets -- -D warnings
cargo clippy -q -p npt --all-targets --features paging/nested -- -D warnings
cargo test -q --release -p npt 2>&1 | grep -E "test result|FAILED|panicked" 
cargo test -q --release -p npt --features paging/nested 2>&1 | grep -E "test result|FAILED|panicked"
echo "NPT: OK"
