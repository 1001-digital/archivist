#!/bin/sh
# Sourced by both the local package builder and the isolated CI signer.

mac_verify_signature() (
  app=$1
  # Match Rune's MacCertificate::DeveloperId policy for this team, including
  # its notarization requirement when verifying the final archive.
  req="anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate leaf[subject.OU] = \"$ARCHIVIST_MAC_TEAM_ID\""
  codesign --verify --strict "-R=$req" "$app/Contents/MacOS/ipfs"
  req="$req and identifier \"art.1001.archivist\""
  if [ "$2" = final ]; then req="$req and notarized"; fi
  codesign --verify --strict --deep "-R=$req" "$app"
  for target in "$app/Contents/MacOS/ipfs" "$app"; do
    details=$(codesign --display --verbose=4 "$target" 2>&1)
    printf '%s\n' "$details" | grep -Fxq "TeamIdentifier=$ARCHIVIST_MAC_TEAM_ID"
    printf '%s\n' "$details" | grep -Eq '^CodeDirectory .*flags=.*runtime'
    printf '%s\n' "$details" | grep -q '^Timestamp='
  done
)

mac_notarize() (
  work=$1
  shift
  receipt="$work/notarization.plist"
  if ! xcrun notarytool submit "$work/submit.zip" --keychain-profile "$ARCHIVIST_NOTARY_PROFILE" "$@" \
      --wait --timeout 45m --no-progress --output-format plist > "$receipt" ||
      [ "$(plutil -extract status raw "$receipt")" != Accepted ]; then
    echo "Notarization failed. Inspect the submission using notarytool log." >&2
    plutil -p "$receipt" >&2 || true
    exit 1
  fi
  echo "Accepted submission $(plutil -extract id raw "$receipt")"
)

mac_sign_package() (
  app=$1 work=$2 archive=$3
  printf '%s\n' "$ARCHIVIST_MAC_TEAM_ID" | grep -Exq '[A-Z0-9]{10}' || {
    echo "Expected a ten-character Apple team ID." >&2
    exit 1
  }
  set --
  if [ -n "${ARCHIVIST_MAC_KEYCHAIN:-}" ]; then set -- --keychain "$ARCHIVIST_MAC_KEYCHAIN"; fi
  for target in "$app/Contents/MacOS/ipfs" "$app"; do
    codesign --force --timestamp --options runtime --sign "$ARCHIVIST_MAC_SIGN_IDENTITY" "$@" "$target"
  done
  mac_verify_signature "$app" submitted

  ditto -c -k --keepParent "$app" "$work/submit.zip"
  mac_notarize "$work" "$@"
  xcrun stapler staple "$app"

  # Verify what a user gets after unpacking the final, stapled ZIP.
  ditto -c -k --keepParent "$app" "$archive"
  ditto -x -k "$archive" "$work/verify"
  verified="$work/verify/Archivist.app"
  mac_verify_signature "$verified" final
  xcrun stapler validate "$verified"
  spctl --assess --type execute --verbose "$verified"
)
