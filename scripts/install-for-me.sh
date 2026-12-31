#!/bin/sh
# Run from the extracted Linux package, without sudo.
set -eu
umask 077
fail() { printf '%s\n' "$*" >&2; exit 1; }
case "$HOME" in /*) ;; *) fail "An absolute home directory is required.";; esac
case ${XDG_DATA_HOME:-} in /*) data=$XDG_DATA_HOME;; *) data="$HOME/.local/share";; esac
src=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd -P)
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

# Match Rune's writable-parent check on systems with a private group per user.
private_group() {
  uid=$(id -u)
  gid=$(id -g)
  [ "$uid" != 0 ] && [ "$gid" != 0 ] && [ "$(stat -c %g "$parent")" = "$gid" ] || return 1
  awk -F: -v uid="$uid" -v gid="$gid" '
    FILENAME == "/etc/passwd" {
      if ($3 == uid) { user = $1; users++ }
      if ($4 == gid) { primary++; if ($3 != uid) foreign++ }
      next
    }
    $3 == gid {
      groups++
      n = split($4, members, ",")
      for (i = 1; i <= n; i++)
        if (members[i] != "" && members[i] != user) foreign++
    }
    END { exit !(users == 1 && primary == 1 && groups == 1 && !foreign) }
  ' /etc/passwd /etc/group
}

check_files() {
  for file do
    if [ ! -f "$file" ] || [ -L "$file" ]; then
      fail "Extract the complete Archivist package. Missing or linked file: $file"
    fi
  done
}

check_files "$src/archivist" "$src/ipfs" "$src/archivist.svg" "$src/VERSION"

if [ "${0##*/}" = install-desktop-entry.sh ]; then
  # Preserve the portable launcher option for an extracted package.
  exe="$src/archivist"
  icon="$src/archivist.svg"
else
  if [ -e "$root" ] || [ -L "$root" ]; then fail "An existing $root will not be overwritten."; fi
  if [ ! -d "$src/licenses" ] || [ -L "$src/licenses" ]; then fail "Missing package licenses."; fi
  check_files "$src"/licenses/*.txt
  for path in "$HOME/.local/share" "$HOME/.local/state" "$HOME/.config" "$HOME/.cache" \
      "$data" "${XDG_CONFIG_HOME:-}" "${XDG_CACHE_HOME:-}" "${XDG_STATE_HOME:-}"; do
    case "$path" in /*) check_separate "$path";; esac
  done
  check_separate "$data/archivist"
  if [ -n "${ARCHIVIST_HOME:-}" ]; then check_separate "$ARCHIVIST_HOME"; fi
  mkdir -p -- "$parent"
  if [ -L "$parent" ] || [ "$(stat -c %u "$parent")" != "$(id -u)" ]; then
    fail "Expected a user-owned directory at $parent."
  fi
  mode=$(stat -c %a "$parent")
  if [ $((0$mode & 0002)) -ne 0 ] || { [ $((0$mode & 0020)) -ne 0 ] && ! private_group; }; then
    fail "Expected a private directory at $parent."
  fi
  stage=$(mktemp -d "$parent/.archivist.XXXXXXXX")
  install -d -m755 "$stage/bin" "$stage/licenses"
  install -m755 "$src/archivist" "$src/ipfs" "$stage/bin/"
  install -m644 "$src/VERSION" "$src/archivist.svg" "$stage/"
  install -m644 "$src"/licenses/*.txt "$stage/licenses/"
  installed_version=$("$stage/bin/archivist" --version) ||
    fail "Archivist could not start. Check the CPU architecture and required libraries. See https://github.com/1001-digital/archivist#install"
  [ "$installed_version" = "archivist $(cat "$stage/VERSION")" ] ||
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
# GIO checks argv[0] before decoding %% field escapes. Pass such paths as an argument.
prefix=
case "$exe" in *%*) prefix='/usr/bin/env ';; esac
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
Exec=${prefix}"$quoted"
Icon=$icon
Categories=Graphics;Viewer;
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
