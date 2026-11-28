#!/usr/bin/env bash
# Forward to the Tauri CLI. On macOS, attach a stable code-signing runner so
# Keychain access for the OpenAI key survives `tauri dev` rebuilds.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"

if [[ "$(uname -s)" == "Darwin" ]]; then
  # Resolve once up front so the first launch does not race identity creation.
  "$ROOT/scripts/macos-dev-signing-identity.sh" >/dev/null
  export CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER="$ROOT/scripts/macos-dev-runner.sh"
  export CARGO_TARGET_X86_64_APPLE_DARWIN_RUNNER="$ROOT/scripts/macos-dev-runner.sh"
fi

cd "$ROOT"
exec tauri "$@"
