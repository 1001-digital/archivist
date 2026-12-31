#!/bin/sh
# Provision the same pinned wheels on developer Macs and fresh CI runners.
# Run on the signing runner before importing any credentials.
set -eu
cd "$(dirname "$0")/../.."
venv=.build/dmg
requirements=scripts/release/dmg-requirements.txt
if [ -x "$venv/bin/python" ] && cmp -s "$requirements" "$venv/installed.txt"; then
  exit 0
fi
python=${PYTHON:-python3}
if ! "$python" -I -c 'import sys; sys.exit(sys.version_info < (3, 11))'; then
  # Macs with Command Line Tools may have only Python 3.9 on PATH.
  if [ -z "${PYTHON:-}" ] && command -v uv >/dev/null 2>&1; then
    python=$(uv python find --no-python-downloads '>=3.11' 2>/dev/null || true)
  else
    python=
  fi
  if [ -z "$python" ]; then
    echo 'Mac packaging requires Python 3.11 or newer. Set PYTHON to its executable.' >&2
    exit 1
  fi
fi
"$python" -I -m venv "$venv"
"$venv/bin/python" -I -m pip --isolated install --disable-pip-version-check \
  --only-binary=:all: --require-hashes -r "$requirements"
cp "$requirements" "$venv/installed.txt"
