#!/bin/bash
# Equality smoke: original c-builtin server vs this worktree's server.
# Writes SMOKE_PASS.md only when every reply is equal.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
cd "$HERE"
rm -f SMOKE_PASS.md
make -C src -j"$(nproc)" valkey-server >/dev/null
exec python3 smoke_cfast.py
