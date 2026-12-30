#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
export ARCHIVIST_HOME="$dir" ARCHIVIST_OFFLINE=1
"${1:-target/debug/archivist}" --smoke > "$dir/log" 2>&1 || { cat "$dir/log"; exit 1; }
cat "$dir/log"
grep -q 'Viewer smoke passed' "$dir/log"
test ! -f "$dir/kubo/api"
