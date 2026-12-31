#!/bin/bash
set -euo pipefail
cd dist
for file in archivist-linux-{amd64,arm64}.tar.{gz,zst} archivist-macos-{amd64,arm64}.{zip,dmg}; do
  sha256sum "$file" | cmp - "$file.sha256"
  cat "$file.sha256"
done
