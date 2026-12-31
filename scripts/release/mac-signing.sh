#!/bin/bash
# Called only by the protected macOS signing job on a fresh runner.
set -euo pipefail
umask 077
: "${ARCHIVIST_MAC_CERT_B64:?}" "${ARCHIVIST_MAC_CERT_PASSWORD:?}"
: "${ARCHIVIST_NOTARY_KEY_B64:?}" "${ARCHIVIST_NOTARY_KEY_ID:?}" "${ARCHIVIST_NOTARY_ISSUER:?}"
work=$(mktemp -d "$RUNNER_TEMP/archivist.XXXXXXXX")
export ARCHIVIST_MAC_KEYCHAIN="$work/signing.keychain-db"
export ARCHIVIST_NOTARY_PROFILE=archivist-notary
password=$(openssl rand -hex 32)
trap 'security delete-keychain "$ARCHIVIST_MAC_KEYCHAIN" || true
      rm -f "$work/cert.p12" "$work/private.p8"
      rmdir "$work" || true' EXIT
security create-keychain -p "$password" "$ARCHIVIST_MAC_KEYCHAIN"
security set-keychain-settings -lut 5400 "$ARCHIVIST_MAC_KEYCHAIN"
security unlock-keychain -p "$password" "$ARCHIVIST_MAC_KEYCHAIN"
printf '%s' "$ARCHIVIST_MAC_CERT_B64" | base64 -D > "$work/cert.p12"
security import "$work/cert.p12" -k "$ARCHIVIST_MAC_KEYCHAIN" -P "$ARCHIVIST_MAC_CERT_PASSWORD" -T /usr/bin/codesign
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$ARCHIVIST_MAC_KEYCHAIN" >/dev/null
printf '%s' "$ARCHIVIST_NOTARY_KEY_B64" | base64 -D > "$work/private.p8"
xcrun notarytool store-credentials "$ARCHIVIST_NOTARY_PROFILE" --keychain "$ARCHIVIST_MAC_KEYCHAIN" \
  --key "$work/private.p8" --key-id "$ARCHIVIST_NOTARY_KEY_ID" --issuer "$ARCHIVIST_NOTARY_ISSUER"
unset ARCHIVIST_MAC_CERT_B64 ARCHIVIST_MAC_CERT_PASSWORD ARCHIVIST_NOTARY_KEY_B64
rm "$work/cert.p12" "$work/private.p8"
umask 022
scripts/package.sh
