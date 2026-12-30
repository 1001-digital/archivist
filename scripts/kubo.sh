#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
case $(uname -m) in arm64|aarch64) arch=arm64;; x86_64) arch=amd64;; *) exit 2;; esac
os=$(uname -s | tr '[:upper:]' '[:lower:]')
file=kubo_v0.43.2_${os}-${arch}.tar.gz
mkdir -p .build
cd .build
if [ ! -f "$file" ]; then
  curl -fsSL --retry 2 --max-time 180 "https://github.com/ipfs/kubo/releases/download/v0.43.2/$file" -o "$file.part"
  mv "$file.part" "$file"
fi
grep "  $file$" ../scripts/kubo.sha256 | shasum -a 256 -c -
tar -xzf "$file" kubo/ipfs
kubo/ipfs version
