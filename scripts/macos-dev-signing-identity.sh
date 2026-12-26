#!/usr/bin/env bash
# Resolve a stable macOS code-signing identity for local `tauri dev`.
# Prints what `codesign --sign` needs on stdout: the certificate's SHA-1, or "-" for a plain local
# signature. Creates "OnlyVibe Dev" when nothing else fits.
#
# Why: ad-hoc signatures change every rebuild, so Keychain/TCC re-prompt. A stable
# identity keeps grants across cargo/tauri restarts.
#
# macOS blocks anything signed with a revoked certificate as malware, so those are skipped.
set -euo pipefail

IDENTITY_NAME="${ONLYVIBE_DEV_SIGNING_IDENTITY:-}"
PIN_FILE="${ONLYVIBE_DEV_SIGNING_PIN:-$HOME/Library/Application Support/OnlyVibe/dev-signing-identity}"
KEYCHAIN="${HOME}/Library/Keychains/login.keychain-db"
CREATED_NAME="OnlyVibe Dev"

list_identities() {
  security find-identity -v -p codesigning 2>/dev/null || true
}

identity_exists() {
  local name="$1"
  list_identities | grep -F "\"${name}\"" >/dev/null
}

# Only a clear "revoked" from Apple counts, so signing keeps working offline.
is_revoked() {
  local hash="$1" pem result
  pem="$(mktemp)"
  security find-certificate -a -Z -p 2>/dev/null | awk -v hash="$hash" '
    /^SHA-1 hash: / { keep = ($3 == hash) }
    /-----BEGIN/ { on = keep }
    on { print }
    /-----END/ { on = 0 }
  ' >"$pem"
  # macOS has no `timeout`; the alarm stops a check that hangs on a bad connection.
  result="$(perl -e 'alarm 10; exec @ARGV' \
    security verify-cert -c "$pem" -p codeSign -R ocsp -R require 2>&1 || true)"
  rm -f "$pem"
  [[ "$result" == *CERT_REVOKED* ]]
}

# Prints the SHA-1 of the first certificate with this name that is not revoked. A replaced
# certificate keeps its name, so the name alone can point at the revoked one.
usable_hash() {
  local name="$1" hash
  for hash in $(list_identities | grep -F "\"${name}\"" | awk '{ print $2 }'); do
    if ! is_revoked "$hash"; then
      printf '%s\n' "$hash"
      return
    fi
  done
  return 1
}

pin_identity() {
  local name="$1"
  mkdir -p "$(dirname "$PIN_FILE")"
  printf '%s\n' "$name" >"$PIN_FILE"
}

create_onlyvibe_dev_identity() {
  local tmp key cert p12 conf p12_pass legacy_args=()
  tmp="$(mktemp -d)"
  key="${tmp}/onlyvibe-dev.key"
  cert="${tmp}/onlyvibe-dev.crt"
  p12="${tmp}/onlyvibe-dev.p12"
  conf="${tmp}/openssl.conf"
  p12_pass="${ONLYVIBE_DEV_P12_PASS:-onlyvibe-dev}"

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
  local hash

  if [[ -n "$IDENTITY_NAME" ]]; then
    if hash="$(usable_hash "$IDENTITY_NAME")"; then
      printf '%s\n' "$hash"
      return
    fi
    if identity_exists "$IDENTITY_NAME"; then
      echo "error: Apple has revoked ONLYVIBE_DEV_SIGNING_IDENTITY='${IDENTITY_NAME}'" >&2
      exit 1
    fi
    echo "error: ONLYVIBE_DEV_SIGNING_IDENTITY='${IDENTITY_NAME}' not found in the keychain" >&2
    exit 1
  fi

  if [[ -f "$PIN_FILE" ]]; then
    local pinned
    pinned="$(tr -d '\r\n' <"$PIN_FILE")"
    if [[ -n "$pinned" ]] && identity_exists "$pinned"; then
      if hash="$(usable_hash "$pinned")"; then
        printf '%s\n' "$hash"
        return
      fi
      # The other certificates can belong to other teams, so do not switch to one unasked.
      echo "warning: Apple has revoked \"${pinned}\"; using a plain local signature instead." >&2
      echo "Keychain may ask for the OpenAI key again after each rebuild. To use another certificate, set ONLYVIBE_DEV_SIGNING_IDENTITY." >&2
      printf '%s\n' "-"
      return
    fi
  fi

  if hash="$(usable_hash "$CREATED_NAME")"; then
    pin_identity "$CREATED_NAME"
    printf '%s\n' "$hash"
    return
  fi

  local apple
  while IFS= read -r apple; do
    if [[ -n "$apple" ]] && hash="$(usable_hash "$apple")"; then
      pin_identity "$apple"
      printf '%s\n' "$hash"
      return
    fi
  done <<<"$(list_identities | sed -n 's/.*"\(Apple Development: .*\)"/\1/p')"

  echo "Creating local code-signing identity \"${CREATED_NAME}\" (one-time)…" >&2
  create_onlyvibe_dev_identity
  if ! hash="$(usable_hash "$CREATED_NAME")"; then
    echo "error: failed to create \"${CREATED_NAME}\" code-signing identity" >&2
    exit 1
  fi
  pin_identity "$CREATED_NAME"
  printf '%s\n' "$hash"
}

resolve
