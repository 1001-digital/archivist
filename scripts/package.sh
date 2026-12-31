#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
case $(uname -m) in arm64|aarch64) arch=arm64;; x86_64) arch=amd64;; *) exit 2;; esac
os=$(uname -s)
official=${ARCHIVIST_OFFICIAL:-0}
case "$official" in 0|1) ;; *) echo "Set ARCHIVIST_OFFICIAL to 0 or 1." >&2; exit 2;; esac
if [ "$official" = 1 ]; then
  : "${RELEASE_VERSION:?Set RELEASE_VERSION for official packaging}"
  : "${ARCHIVIST_UPDATE_ORIGIN:?Set the HTTPS update origin}"
  : "${ARCHIVIST_UPDATE_PUBLIC_KEY:?Set the update verification key}"
  : "${ARCHIVIST_UPDATE_SEQUENCE:?Set the release sequence}"
  if [ "$os" = Darwin ]; then
    : "${ARCHIVIST_MAC_SIGN_IDENTITY:?Developer ID Application identity required}"
    : "${ARCHIVIST_MAC_TEAM_ID:?Apple Developer team ID required}"
    : "${ARCHIVIST_NOTARY_PROFILE:?notarytool keychain profile required}"
  fi
fi
if [ -z "${ARCHIVIST_KUBO:-}" ]; then scripts/kubo.sh; fi
ipfs="${ARCHIVIST_KUBO:-.build/kubo/ipfs}"
"$ipfs" version | grep -Fx 'ipfs version 0.43.2'
version="${RELEASE_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)}"
export RELEASE_VERSION="$version"
cargo build --release --locked
bin="${CARGO_TARGET_DIR:-target}/release/archivist"
dist="${OUT_DIR:-dist}"
mkdir -p "$dist"
work=$(mktemp -d "$dist/.package.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
check_version(){
  actual=$(ARCHIVIST_HOME="$work/unused" "$1" --version)
  if [ "$actual" != "archivist $version" ] || [ -e "$work/unused" ]; then
    echo "Expected a side-effect-free archivist $version, got $actual" >&2
    exit 1
  fi
}
notices(){
  printf '%s\n' "$version" > "$1/VERSION"
  mkdir -p "$1/licenses"
  cp assets/Rune-LICENSE "$1/licenses/Rune.txt"
  cp assets/model-viewer/LICENSE "$1/licenses/model-viewer.txt"
  cp assets/icons/LICENSE "$1/licenses/lucide.txt"
  cp assets/kubo/LICENSE-MIT "$1/licenses/kubo.txt"
}
case "$os" in
Darwin)
  app="$work/Archivist.app"
  dst="$app/Contents"
  mkdir -p "$dst/MacOS" "$dst/Resources"
  cp native/Info.plist "$dst/"
  # Keep Apple's numeric fields separate from the full release version.
  plutil -replace CFBundleShortVersionString -string "${version%%[-+]*}" "$dst/Info.plist"
  plutil -replace ArchivistVersion -string "$version" "$dst/Info.plist"
  if [ -n "${GITHUB_RUN_NUMBER:-}" ]; then
    plutil -replace CFBundleVersion -string "$GITHUB_RUN_NUMBER" "$dst/Info.plist"
  fi
  cp "$bin" "$dst/MacOS/archivist"
  cp "$ipfs" "$dst/MacOS/ipfs"
  notices "$dst/Resources"
  set="$work/Archivist.iconset"
  mkdir -p "$set"
  # Use the wider, unshaded arch at small point sizes, including Retina.
  for size in 16 32 128 256 512;do
    src=assets/archivist-1024.png
    if [ "$size" -le 32 ]; then src=assets/archivist-compact.png; fi
    sips -Z "$size" "$src" --out "$set/icon_${size}x$size.png" >/dev/null
    sips -Z "$((size*2))" "$src" --out "$set/icon_${size}x$size@2x.png" >/dev/null
  done
  iconutil -c icns "$set" -o "$dst/Resources/Archivist.icns"
  if [ "$official" = 1 ]; then
    set --
    if [ -n "${ARCHIVIST_MAC_KEYCHAIN:-}" ]; then set -- --keychain "$ARCHIVIST_MAC_KEYCHAIN"; fi
    for target in "$dst/MacOS/ipfs" "$app"; do
      codesign --force --timestamp --options runtime --sign "$ARCHIVIST_MAC_SIGN_IDENTITY" "$@" "$target"
      identity=$(codesign --display --verbose=4 "$target" 2>&1)
      printf '%s\n' "$identity" | grep -Fx "TeamIdentifier=$ARCHIVIST_MAC_TEAM_ID"
      printf '%s\n' "$identity" | grep '^Authority=Developer ID Application:'
    done
    codesign --verify --deep --strict --verbose "$app"
    ditto -c -k --keepParent "$app" "$work/submit.zip"
    xcrun notarytool submit "$work/submit.zip" --keychain-profile "$ARCHIVIST_NOTARY_PROFILE" "$@" --wait
    xcrun stapler staple "$app"
  else
    codesign --force --sign - "$dst/MacOS/ipfs"
    codesign --force --sign - "$app"
  fi
  zip="archivist-macos-$arch.zip"
  ditto -c -k --keepParent "$app" "$work/$zip"
  ditto -x -k "$work/$zip" "$work/verify"
  verified="$work/verify/Archivist.app"
  codesign --verify --deep --strict --verbose "$verified"
  if [ "$official" = 1 ]; then
    xcrun stapler validate "$verified"
    spctl --assess --type execute --verbose "$verified"
  fi
  check_version "$verified/Contents/MacOS/archivist"
  "$verified/Contents/MacOS/ipfs" version | grep -Fx 'ipfs version 0.43.2'
  ditto "$app" "$dist/Archivist.app"
  mv "$work/$zip" "$dist/"
  ;;
Linux)
  pkg="archivist-linux-$arch"
  dst="$work/$pkg"
  mkdir "$dst"
  install -m755 "$bin" "$dst/archivist"
  install -m755 "$ipfs" "$dst/ipfs"
  install -m644 assets/archivist.svg "$dst/"
  notices "$dst"
  check_version "$dst/archivist"
  # Rune unpacks directly into the managed root and carries install.json forward.
  tar --zstd --format=ustar --owner=0 --group=0 --numeric-owner \
    --transform='s,^archivist$,bin/archivist,' --transform='s,^ipfs$,bin/ipfs,' \
    -cf "$work/$pkg.tar.zst" -C "$dst" archivist ipfs VERSION archivist.svg licenses
  install -m755 scripts/install-for-me.sh "$dst/"
  install -m755 scripts/install-for-me.sh "$dst/install-desktop-entry.sh"
  tar --owner=0 --group=0 --numeric-owner -czf "$work/$pkg.tar.gz" -C "$work" "$pkg"
  cp -R "$dst" "$dist/"
  mv "$work/$pkg.tar.gz" "$work/$pkg.tar.zst" "$dist/"
  ;;
esac
