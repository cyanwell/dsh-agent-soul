#!/usr/bin/env bash
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
BIN_DIR="$(cd "$HERE/.." && pwd)/bin"
mkdir -p "$BIN_DIR"
(cd "$HERE" && cargo build --release)
cp "$HERE/target/release/always-on-engine" "$BIN_DIR/always-on-engine"
echo "Built and installed: $BIN_DIR/always-on-engine"
