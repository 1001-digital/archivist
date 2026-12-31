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
portable="$tmp/Archivist 100%"
mv "$tmp/$pkg" "$portable"
root="$HOME/.local/lib/archivist"
entry="$XDG_DATA_HOME/applications/art.1001.archivist.desktop"
test -z "$(find "$portable" "$tmp/update" ! -type d ! -type f -print -quit)"
"$portable/install-desktop-entry.sh"
grep -Fx "Exec=/usr/bin/env \"$tmp/Archivist 100%%/archivist\"" "$entry"
if command -v desktop-file-validate >/dev/null; then desktop-file-validate "$entry"; fi
test ! -e "$root"

# Refuse both directions of overlap, including an alias that points into the install.
ln -s "$root" "$tmp/alias"
for profile in "$root" "$root/child" "$tmp/alias/child" "$HOME/.local/lib"; do
  if ARCHIVIST_HOME="$profile" "$portable/install-for-me.sh"; then exit 1; fi
  test ! -e "$root"
done
ln -s "$root/child" "$XDG_DATA_HOME/archivist"
if "$portable/install-for-me.sh"; then exit 1; fi
unlink "$XDG_DATA_HOME/archivist"

# Neither a shared parent nor an incomplete package can replace the launcher.
mkdir -p "$HOME/.local/lib"
chmod 777 "$HOME/.local/lib"
if "$portable/install-for-me.sh"; then exit 1; fi
chmod 755 "$HOME/.local/lib"
mv "$portable/ipfs" "$tmp/ipfs"
if "$portable/install-for-me.sh"; then exit 1; fi
ln -s "$tmp/ipfs" "$portable/ipfs"
if "$portable/install-for-me.sh"; then exit 1; fi
unlink "$portable/ipfs"
mv "$tmp/ipfs" "$portable/ipfs"
# A loader error on an incompatible system is distinct from a stale binary.
mv "$portable/archivist" "$tmp/binary"
printf '#!/bin/sh\nexit 127\n' > "$portable/archivist"
if "$portable/install-for-me.sh" 2>"$tmp/error"; then exit 1; fi
grep -F 'Archivist could not start' "$tmp/error"
printf '#!/bin/sh\necho archivist 0.0.0-stale\n' > "$portable/archivist"
if "$portable/install-for-me.sh" 2>"$tmp/error"; then exit 1; fi
grep -F 'does not match the advertised version' "$tmp/error"
mv "$tmp/binary" "$portable/archivist"
test ! -e "$root"
grep -Fx "Exec=/usr/bin/env \"$tmp/Archivist 100%%/archivist\"" "$entry"

"$portable/install-for-me.sh"
if "$portable/install-for-me.sh"; then exit 1; fi
grep -Fx "Exec=\"$root/bin/archivist\"" "$entry"
grep -Fx "Icon=$root/archivist.svg" "$entry"
if command -v desktop-file-validate >/dev/null; then desktop-file-validate "$entry"; fi
grep -Ex '\{"schema":1,"channel":"stable","installed_at":[0-9]+,"xdg_registered":true,"installed_icons":\[\]\}' "$root/install.json"
test ! -e "$tmp/update/install.json"
diff -r --exclude=install.json "$root" "$tmp/update"
for notice in Archivist Newsreader Rune Rust-dependencies kubo lucide model-viewer model-viewer-third-party; do
  test -s "$root/licenses/$notice.txt"
done
version=$(cat "$root/VERSION")
test "$version" = "${RELEASE_VERSION:-$version}"
for tree in "$root" "$tmp/update"; do
  for binary in archivist ipfs; do
    test -x "$tree/bin/$binary"
    cmp "$tree/bin/$binary" "$portable/$binary"
  done
  test "$("$tree/bin/archivist" --version)" = "archivist $version"
  test "$(RUNE_STAGE_WARM=1 "$tree/bin/archivist" --version)" = "archivist $version (stable)"
  "$tree/bin/ipfs" version | grep -Fx 'ipfs version 0.43.2'
done
test ! -e "$ARCHIVIST_HOME"

# Mimic Rune carrying the receipt and replacing the tree, with a real offline pin.
export IPFS_PATH="$ARCHIVIST_HOME/kubo"
mkdir "$ARCHIVIST_HOME"
"$root/bin/ipfs" init --profile=test --empty-repo >/dev/null
peer=$("$root/bin/ipfs" config Identity.PeerID)
test -n "$peer"
cid=$("$root/bin/ipfs" --offline add -Q --pin "$root/archivist.svg")
cp "$root/install.json" "$tmp/update/"
mv "$root" "$tmp/previous"
mv "$tmp/update" "$root"
test "$("$root/bin/archivist" --version)" = "archivist $version"
test "$("$root/bin/ipfs" config Identity.PeerID)" = "$peer"
test "$("$root/bin/ipfs" --offline pin ls --type=recursive --quiet "$cid")" = "$cid"
"$root/bin/ipfs" --offline cat "$cid" | cmp - "$tmp/previous/archivist.svg"
grep -Fx "Exec=\"$root/bin/archivist\"" "$entry"
