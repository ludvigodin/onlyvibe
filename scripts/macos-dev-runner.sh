#!/usr/bin/env bash
# Cargo target runner for macOS `tauri dev`: sign with a stable identity, then exec.
# Cargo invokes: <runner> <binary> [args...]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="${1:-}"
if [[ -z "$BIN" ]]; then
  echo "macos-dev-runner: missing binary path" >&2
  exit 1
fi
shift

IDENTITY="$("$ROOT/scripts/macos-dev-signing-identity.sh")"
# Identifier must stay stable so Keychain ACL matches across rebuilds.
codesign --force --sign "$IDENTITY" \
  --identifier com.onlyvibe.desktop \
  --timestamp=none \
  "$BIN" >/dev/null

exec "$BIN" "$@"
