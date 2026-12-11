#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
DLL="$ROOT/target/release/o3eq.dll"

if [[ ! -f "$DLL" ]]; then
  echo "error: release DLL not found at $DLL (run cargo build --release first)" >&2
  exit 1
fi

BUNDLES="$ROOT/target/release/bundles"
VST3_BIN_DIR="$BUNDLES/o3EQpro.vst3/Contents/x86_64-win"
VST3_OUT="$VST3_BIN_DIR/o3EQpro.vst3"
CLAP_OUT="$BUNDLES/o3EQpro.clap"

mkdir -p "$VST3_BIN_DIR"
cp -f "$DLL" "$VST3_OUT"
cp -f "$DLL" "$CLAP_OUT"

for f in "$VST3_OUT" "$CLAP_OUT"; do
  size=$(wc -c < "$f" | tr -d '[:space:]')
  echo "$f ($size bytes)"
done
