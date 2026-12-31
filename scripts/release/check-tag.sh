#!/bin/bash
set -euo pipefail
current=$(gh api --method GET "repos/$GITHUB_REPOSITORY/commits" \
  -f sha="$GITHUB_REF" -f per_page=1 --jq '.[0].sha')
if [[ "$current" != "$GITHUB_SHA" ]]; then
  echo "The tag moved during the build. Refusing to publish." >&2
  exit 1
fi
