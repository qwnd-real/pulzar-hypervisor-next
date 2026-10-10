#!/usr/bin/env bash
# Gives every modified or new text file the working copy's CRLF endings.
cd "$(dirname "$0")/../.."
git status --porcelain --untracked-files=all | awk '{print $NF}' | grep -E '\.(rs|toml|lock|md|s|ld|cfg)$' | while read -r f; do
  [ -f "$f" ] && python .tmp/tools/crlf.py "$f"
done
