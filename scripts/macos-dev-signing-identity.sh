#!/usr/bin/env bash
# Resolve a stable macOS code-signing identity for local `tauri dev`.
# Prints the identity name on stdout. Creates "Walkvibe Dev" when nothing else fits.
#
# Why: ad-hoc signatures change every rebuild, so Keychain/TCC re-prompt. A stable
# identity keeps grants across cargo/tauri restarts.
set -euo pipefail

IDENTITY_NAME="${WALKVIBE_DEV_SIGNING_IDENTITY:-}"
PIN_FILE="${WALKVIBE_DEV_SIGNING_PIN:-$HOME/Library/Application Support/Walkvibe/dev-signing-identity}"
KEYCHAIN="${HOME}/Library/Keychains/login.keychain-db"
CREATED_NAME="Walkvibe Dev"

list_identities() {
  security find-identity -v -p codesigning 2>/dev/null || true
}

identity_exists() {
  local name="$1"
  list_identities | grep -F "\"${name}\"" >/dev/null
}

pin_identity() {
  local name="$1"
  mkdir -p "$(dirname "$PIN_FILE")"
  printf '%s\n' "$name" >"$PIN_FILE"
}

create_walkvibe_dev_identity() {
  local tmp key cert p12 conf p12_pass legacy_args=()
  tmp="$(mktemp -d)"
  key="${tmp}/walkvibe-dev.key"
  cert="${tmp}/walkvibe-dev.crt"
  p12="${tmp}/walkvibe-dev.p12"
  conf="${tmp}/openssl.conf"
  p12_pass="${WALKVIBE_DEV_P12_PASS:-walkvibe-dev}"

  cleanup() { rm -rf "$tmp"; }
  trap cleanup EXIT

  cat >"$conf" <<EOF
[req]
distinguished_name = req_distinguished_name
x509_extensions = v3_codesign
prompt = no

[req_distinguished_name]
CN = ${CREATED_NAME}

[v3_codesign]
basicConstraints = critical,CA:FALSE
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
EOF

  openssl req -x509 -newkey rsa:2048 -days 3650 -nodes \
    -keyout "$key" -out "$cert" -config "$conf" >/dev/null 2>&1

  if openssl pkcs12 -help 2>&1 | grep -q -- '-legacy'; then
    legacy_args=(-legacy)
  fi

  openssl pkcs12 "${legacy_args[@]}" -export \
    -out "$p12" -inkey "$key" -in "$cert" \
    -passout "pass:${p12_pass}" >/dev/null 2>&1

  security import "$p12" \
    -k "$KEYCHAIN" \
    -P "$p12_pass" \
    -T /usr/bin/codesign \
    -T /usr/bin/security >/dev/null

  # Allow codesign to use the key without a prompt on every rebuild.
  # May ask for the login keychain password once.
  security set-key-partition-list \
    -S apple-tool:,apple:,unsigned: \
    -s \
    "$KEYCHAIN" >/dev/null || {
      echo "warning: could not update key partition list; the first codesign may ask for your keychain password" >&2
    }

  trap - EXIT
  cleanup
}

resolve() {
  if [[ -n "$IDENTITY_NAME" ]]; then
    if identity_exists "$IDENTITY_NAME"; then
      printf '%s\n' "$IDENTITY_NAME"
      return
    fi
    echo "error: WALKVIBE_DEV_SIGNING_IDENTITY='${IDENTITY_NAME}' not found in the keychain" >&2
    exit 1
  fi

  if [[ -f "$PIN_FILE" ]]; then
    local pinned
    pinned="$(tr -d '\r\n' <"$PIN_FILE")"
    if [[ -n "$pinned" ]] && identity_exists "$pinned"; then
      printf '%s\n' "$pinned"
      return
    fi
  fi

  if identity_exists "$CREATED_NAME"; then
    pin_identity "$CREATED_NAME"
    printf '%s\n' "$CREATED_NAME"
    return
  fi

  local apple
  apple="$(list_identities | sed -n 's/.*"\(Apple Development: .*\)"/\1/p' | head -1 || true)"
  if [[ -n "$apple" ]]; then
    pin_identity "$apple"
    printf '%s\n' "$apple"
    return
  fi

  echo "Creating local code-signing identity \"${CREATED_NAME}\" (one-time)…" >&2
  create_walkvibe_dev_identity
  if ! identity_exists "$CREATED_NAME"; then
    echo "error: failed to create \"${CREATED_NAME}\" code-signing identity" >&2
    exit 1
  fi
  pin_identity "$CREATED_NAME"
  printf '%s\n' "$CREATED_NAME"
}

resolve
