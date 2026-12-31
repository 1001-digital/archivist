#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
case $(uname -m) in arm64|aarch64) arch=arm64;; x86_64) arch=amd64;; *) exit 2;; esac
pkg="archivist-linux-$arch"
dist=${OUT_DIR:-dist}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp/Test Home" ARCHIVIST_HOME="$tmp/profile" ARCHIVIST_OFFLINE=1
export XDG_DATA_HOME="$HOME/custom data"
unset XDG_CONFIG_HOME XDG_CACHE_HOME XDG_STATE_HOME
mkdir "$HOME" "$tmp/update"
tar -xzf "$dist/$pkg.tar.gz" -C "$tmp"
tar --zstd -xf "$dist/$pkg.tar.zst" -C "$tmp/update"
portable="$tmp/$pkg"
root="$HOME/.local/lib/archivist"
entry="$XDG_DATA_HOME/applications/art.1001.archivist.desktop"
"$portable/install-desktop-entry.sh"
grep -Fx "Exec=\"$portable/archivist\"" "$entry"
test ! -e "$root"

# Refuse both directions of overlap, including an alias that points into the install.
ln -s "$root" "$tmp/alias"
for profile in "$root" "$root/child" "$tmp/alias/child" "$HOME/.local/lib"; do
  if ARCHIVIST_HOME="$profile" "$portable/install-for-me.sh"; then exit 1; fi
  test ! -e "$root"
done
"$portable/install-for-me.sh"
if "$portable/install-for-me.sh"; then exit 1; fi
grep -Fx "Exec=\"$root/bin/archivist\"" "$entry"
grep -Fx "Icon=$root/archivist.svg" "$entry"
grep -Ex '\{"schema":1,"channel":"stable","installed_at":[0-9]+,"xdg_registered":true,"installed_icons":\[\]\}' "$root/install.json"
test ! -e "$tmp/update/install.json"
diff -r --exclude=install.json "$root" "$tmp/update"
version=$(cat "$root/VERSION")
test "$version" = "${RELEASE_VERSION:-$version}"
for tree in "$root" "$tmp/update"; do
  for binary in archivist ipfs; do
    test -x "$tree/bin/$binary"
    cmp "$tree/bin/$binary" "$portable/$binary"
  done
  test "$("$tree/bin/archivist" --version)" = "archivist $version"
  test "$(RUNE_STAGE_WARM=1 "$tree/bin/archivist" --version)" = "archivist $version (stable)"
  "$tree/bin/ipfs" version | grep -F 0.43.2
done
test ! -e "$ARCHIVIST_HOME"
