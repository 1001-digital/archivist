#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
case $(uname -m) in arm64|aarch64) arch=arm64;; x86_64) arch=amd64;; *) exit 2;; esac
if [ -z "${ARCHIVIST_KUBO:-}" ]; then scripts/kubo.sh; fi
ipfs="${ARCHIVIST_KUBO:-.build/kubo/ipfs}"
"$ipfs" version | grep 0.43.2
cargo build --release --locked
bin="${CARGO_TARGET_DIR:-target}/release/archivist"
dist="${OUT_DIR:-dist}"
version="${RELEASE_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)}"
mkdir -p "$dist"
notices(){
  printf '%s\n' "$version" > "$1/VERSION"
  mkdir -p "$1/licenses"
  cp assets/Rune-LICENSE "$1/licenses/Rune.txt"
  cp assets/model-viewer/LICENSE "$1/licenses/model-viewer.txt"
  cp assets/icons/LICENSE "$1/licenses/lucide.txt"
  cp assets/kubo/LICENSE-MIT "$1/licenses/kubo.txt"
}
case $(uname -s) in
Darwin)
  app="$dist/Archivist.app"
  dst="$app/Contents"
  mkdir -p "$dst/MacOS" "$dst/Resources"
  cp native/Info.plist "$dst/"
  # Apple expects a numeric short version. Keep the full version in Resources.
  plutil -replace CFBundleShortVersionString -string "${version%%[-+]*}" "$dst/Info.plist"
  if [ -n "${GITHUB_RUN_NUMBER:-}" ]; then
    plutil -replace CFBundleVersion -string "$GITHUB_RUN_NUMBER" "$dst/Info.plist"
  fi
  cp "$bin" "$dst/MacOS/archivist"
  cp "$ipfs" "$dst/MacOS/ipfs"
  notices "$dst/Resources"
  set=.build/Archivist.iconset
  mkdir -p "$set"
  sips -s format png assets/archivist.svg --out .build/icon.png >/dev/null
  for size in 16 32 128 256 512;do
    sips -Z "$size" .build/icon.png --out "$set/icon_${size}x$size.png" >/dev/null
    sips -Z "$((size*2))" .build/icon.png --out "$set/icon_${size}x$size@2x.png" >/dev/null
  done
  iconutil -c icns "$set" -o "$dst/Resources/Archivist.icns"
  codesign --force --sign - "$dst/MacOS/ipfs"
  codesign --force --sign - "$app"
  codesign --verify --deep --strict --verbose "$app"
  ditto -c -k --keepParent "$app" "$dist/archivist-macos-$arch.zip"
  ;;
Linux)
  pkg="archivist-linux-$arch"
  dst="$dist/$pkg"
  mkdir -p "$dst"
  cp "$bin" "$dst/archivist"
  cp "$ipfs" "$dst/ipfs"
  cp assets/archivist.svg "$dst/"
  notices "$dst"
  cat >"$dst/install-desktop-entry.sh" <<'ENTRY'
#!/bin/sh
set -eu
cd "$(dirname "$0")"
dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mkdir -p "$dir"
cat > "$dir/art.1001.archivist.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Archivist
Exec="$PWD/archivist"
Icon=$PWD/archivist.svg
Categories=Network;Utility;
Terminal=false
DESKTOP
ENTRY
  chmod +x "$dst/install-desktop-entry.sh"
  tar -czf "$dist/$pkg.tar.gz" -C "$dist" "$pkg"
  ;;
esac
