#!/bin/sh
# Run against the ad-hoc ZIP on the build runner, before protected signing.
set -eu
archive=${1:?Pass the macOS ZIP to test}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export ARCHIVIST_HOME="$tmp/test profile" ARCHIVIST_OFFLINE=1
python3 -I scripts/release/mac-stage.py "$archive" "$tmp/package"
app="$tmp/package/Archivist.app/Contents"
version=$(cat "$app/Resources/VERSION")
test "$("$app/MacOS/archivist" --version)" = "archivist $version"
test "$("$app/MacOS/ipfs" version)" = 'ipfs version 0.43.2'
test ! -e "$ARCHIVIST_HOME"

# An unexpected file must fail the signing runner's preflight.
tampered="$tmp/$(basename "$archive")"
cp "$archive" "$tampered"
python3 -I - "$tampered" <<'PY'
import sys, zipfile
with zipfile.ZipFile(sys.argv[1], "a") as archive:
    archive.writestr("Archivist.app/Contents/MacOS/unexpected", b"unexpected")
PY
if python3 -I scripts/release/mac-stage.py "$tampered" "$tmp/rejected" 2>"$tmp/error"; then
  echo "Accepted an unexpected executable in the signing input." >&2
  exit 1
fi
grep -q 'Unexpected macOS archive contents' "$tmp/error"

# Test the notary decision without credentials, network access or signing.
. scripts/release/mac-package.sh
ARCHIVIST_NOTARY_PROFILE=test
xcrun() {
  printf '{"status":"%s","id":"offline"}\n' "$status"
  return "$exit_code"
}
exit_code=0
for status in Invalid 'In Progress'; do
  if mac_notarize "$tmp/submit.zip" 2>"$tmp/error"; then exit 1; fi
done
status=Accepted
mac_notarize "$tmp/submit.zip" >/dev/null
exit_code=1
if mac_notarize "$tmp/installer.dmg" 2>"$tmp/error"; then exit 1; fi
echo "macOS package and offline notarization checks passed"
