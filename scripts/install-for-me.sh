#!/bin/sh
# Run from the extracted Linux package, without sudo.
set -eu
umask 077
fail() { printf '%s\n' "$*" >&2; exit 1; }
case "$HOME" in /*) ;; *) fail "An absolute home directory is required.";; esac
case ${XDG_DATA_HOME:-} in /*) data=$XDG_DATA_HOME;; *) data="$HOME/.local/share";; esac
src=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
parent="$HOME/.local/lib"
root="$parent/archivist"
entry=
stage=
trap 'if [ -n "$stage" ]; then rm -rf -- "$stage"; fi
      if [ -n "$entry" ]; then rm -f -- "$entry"; fi' EXIT

# Rune rejects installs that contain user data or live inside an XDG data tree.
# Compare both lexical and physical paths, including missing path components.
check_separate() {
  for flags in -ms -m; do
    dest=$(realpath "$flags" -- "$root")
    profile=$(realpath "$flags" -- "$1")
    case "$dest/" in "$profile/"* ) fail "Install directory overlaps $1.";; esac
    case "$profile/" in "$dest/"* ) fail "Install directory overlaps $1.";; esac
    [ "$profile" != / ] || fail "Install directory overlaps $1."
  done
}

if [ "${0##*/}" = install-desktop-entry.sh ]; then
  # Preserve the portable launcher option for an extracted package.
  exe="$src/archivist"
  icon="$src/archivist.svg"
else
  [ ! -e "$root" ] && [ ! -L "$root" ] || fail "An existing $root will not be overwritten."
  for path in "$HOME/.local/share" "$HOME/.local/state" "$HOME/.config" "$HOME/.cache" \
      "$data" "${XDG_CONFIG_HOME:-}" "${XDG_CACHE_HOME:-}" "${XDG_STATE_HOME:-}"; do
    case "$path" in /*) check_separate "$path";; esac
  done
  check_separate "${ARCHIVIST_HOME:-$data/archivist}"
  mkdir -p -- "$parent"
  [ ! -L "$parent" ] && [ "$(stat -c %u "$parent")" = "$(id -u)" ] ||
    fail "Expected a user-owned directory at $parent."
  [ $((0$(stat -c %a "$parent") & 0022)) -eq 0 ] ||
    fail "Other users can write to $parent. Choose a private home directory."
  stage=$(mktemp -d "$parent/.archivist.XXXXXXXX")
  install -d -m755 "$stage/bin" "$stage/licenses"
  install -m755 "$src/archivist" "$src/ipfs" "$stage/bin/"
  install -m644 "$src/VERSION" "$src/archivist.svg" "$stage/"
  install -m644 "$src"/licenses/*.txt "$stage/licenses/"
  [ "$("$stage/bin/archivist" --version)" = "archivist $(cat "$stage/VERSION")" ] ||
    fail "The package does not match the advertised version."
  "$stage/bin/ipfs" version >/dev/null || fail "The bundled IPFS executable could not run."
  printf '{"schema":1,"channel":"stable","installed_at":%s,"xdg_registered":true,"installed_icons":[]}\n' \
    "$(date +%s)" >"$stage/install.json"
  chmod 644 "$stage/install.json"
  exe="$root/bin/archivist"
  icon="$root/archivist.svg"
fi

# Desktop Exec applies both string escaping and argument quoting.
case "$exe" in *[[:cntrl:]]*) fail "The launcher path contains a control character.";; esac
quoted=$(printf %s "$exe" | sed 's/\\/\\\\\\\\/g; s/["$`]/\\\\&/g; s/%/%%/g')
icon=$(printf %s "$icon" | sed 's/\\/\\\\/g')
apps="$data/applications"
mkdir -p -- "$apps"
launcher="$apps/art.1001.archivist.desktop"
[ ! -d "$launcher" ] || fail "An existing directory blocks $launcher."
entry=$(mktemp "$apps/.archivist.XXXXXXXX")
cat > "$entry" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Archivist
Exec="$quoted"
Icon=$icon
Categories=Network;Utility;
Terminal=false
DESKTOP
chmod 644 "$entry"
if [ -n "$stage" ]; then
  mv -Tn -- "$stage" "$root"
  [ ! -e "$stage" ] || fail "Another installer already created $root."
  stage=
fi
mv -T -- "$entry" "$launcher"
entry=
printf 'Archivist launcher installed for %s\n' "$exe"
