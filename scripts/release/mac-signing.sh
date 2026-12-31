#!/bin/bash
# Called only by the protected macOS signing job on a fresh runner. Do not
# build or execute anything from the transferred package on this machine.
set +x
set -euo pipefail
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
export -n ARCHIVIST_MAC_CERT_B64 ARCHIVIST_MAC_CERT_PASSWORD ARCHIVIST_NOTARY_KEY_B64
[[ $# = 1 && ${ARCHIVIST_OFFICIAL:-} = 1 ]] || {
  echo "Expected an official macOS build ZIP to sign." >&2
  exit 2
}
: "${RELEASE_VERSION:?}" "${GITHUB_RUN_NUMBER:?}" "${RUNNER_TEMP:?}"
: "${ARCHIVIST_MAC_TEAM_ID:?}" "${ARCHIVIST_MAC_SIGN_IDENTITY:?}"
: "${ARCHIVIST_MAC_CERT_B64:?}" "${ARCHIVIST_MAC_CERT_PASSWORD:?}"
: "${ARCHIVIST_NOTARY_KEY_B64:?}" "${ARCHIVIST_NOTARY_KEY_ID:?}" "${ARCHIVIST_NOTARY_ISSUER:?}"
. "$(dirname "$0")/mac-package.sh"
work=$(mktemp -d "$RUNNER_TEMP/archivist.XXXXXXXX")
ARCHIVIST_MAC_KEYCHAIN="$work/signing.keychain-db"
ARCHIVIST_NOTARY_PROFILE=archivist-notary
original_keychains=()
while IFS= read -r path; do
  original_keychains+=("$path")
done < <(security list-keychains -d user | sed -n 's/^[[:space:]]*"\(.*\)"[[:space:]]*$/\1/p')
cleanup() {
  if [[ -f "$ARCHIVIST_MAC_KEYCHAIN" ]]; then
    if (( ${#original_keychains[@]} )); then
      security list-keychains -d user -s "${original_keychains[@]}" || true
    fi
    security delete-keychain "$ARCHIVIST_MAC_KEYCHAIN" || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT
umask 022
python3 -I "$(dirname "$0")/mac-stage.py" "$1" "$work/stage"
umask 077
password=$(openssl rand -hex 32)
security create-keychain -p "$password" "$ARCHIVIST_MAC_KEYCHAIN"
security set-keychain-settings -lut 7200 "$ARCHIVIST_MAC_KEYCHAIN"
security unlock-keychain -p "$password" "$ARCHIVIST_MAC_KEYCHAIN"
# codesign --keychain restricts identity selection, but chain building uses
# the user search list. Fresh runners need the intermediate from the PKCS#12.
security list-keychains -d user -s "$ARCHIVIST_MAC_KEYCHAIN"
printf '%s' "$ARCHIVIST_MAC_CERT_B64" | base64 -D > "$work/cert.p12"
security import "$work/cert.p12" -k "$ARCHIVIST_MAC_KEYCHAIN" -P "$ARCHIVIST_MAC_CERT_PASSWORD" -T /usr/bin/codesign
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$ARCHIVIST_MAC_KEYCHAIN" >/dev/null
if ! security find-identity -v -p codesigning "$ARCHIVIST_MAC_KEYCHAIN" | grep -F "$ARCHIVIST_MAC_SIGN_IDENTITY" >/dev/null; then
  echo "No trusted signing identity. Check the certificate fingerprint and Developer ID intermediate." >&2
  security find-identity -p codesigning "$ARCHIVIST_MAC_KEYCHAIN" >&2
  exit 1
fi
printf '%s' "$ARCHIVIST_NOTARY_KEY_B64" | base64 -D > "$work/private.p8"
xcrun notarytool store-credentials "$ARCHIVIST_NOTARY_PROFILE" --keychain "$ARCHIVIST_MAC_KEYCHAIN" \
  --key "$work/private.p8" --key-id "$ARCHIVIST_NOTARY_KEY_ID" --issuer "$ARCHIVIST_NOTARY_ISSUER"
unset password ARCHIVIST_MAC_CERT_B64 ARCHIVIST_MAC_CERT_PASSWORD ARCHIVIST_NOTARY_KEY_B64
rm "$work/cert.p12" "$work/private.p8"
umask 022
mac_sign_package "$work/stage/Archivist.app" "$work" "$work/signed.zip"
mv "$work/signed.zip" "$1"
mv "$work/signed.dmg" "${1%.zip}.dmg"
