#!/bin/bash
# Publish only the validated assets after checking the exact GitHub draft.
set -euo pipefail
export GH_REPO="${GITHUB_REPOSITORY:?}"
tag="v${RELEASE_VERSION:?}"
[[ "$GITHUB_REF_NAME" == "$tag" ]] || { echo "Release version mismatch." >&2; exit 1; }
scripts/release/check-tag.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
files=(archivist-linux-{amd64,arm64}.tar.{gz,zst} archivist-macos-{amd64,arm64}.{zip,dmg}
       latest.json NOTES.txt SHA256SUMS SHA256SUMS.sig archivist.pem)
# Always compare against GitHub's latest alias, even after a manual promotion.
count=$(gh release list --exclude-drafts --exclude-pre-releases --limit 1 --json tagName --jq length)
previous=
if [[ "$count" != 0 ]]; then
  previous=$(gh release view --json tagName --jq .tagName)
  if [[ "$previous" != "$tag" ]]; then
    gh release download "$previous" --pattern latest.json --dir "$work"
    python3 scripts/release/release.py advance dist "$work/latest.json"
  fi
fi

# Retry a failed publishing job only if every previously uploaded byte matches.
if [[ "$previous" != "$tag" ]]; then
  drafts=$(gh release list --limit 100 --json tagName,isDraft --jq '.[] | select(.isDraft) | .tagName')
  if ! grep -Fxq "$tag" <<<"$drafts"; then
    gh release create "$tag" --verify-tag --draft --title "Archivist $tag" \
      --notes-file dist/NOTES.txt "${files[@]/#/dist/}"
  fi
fi
gh release download "$tag" --dir "$work/draft"
for file in "${files[@]}"; do cmp "dist/$file" "$work/draft/$file"; done
[[ $(find "$work/draft" -type f | wc -l) -eq ${#files[@]} ]] ||
  { echo "Unexpected release files." >&2; exit 1; }
python3 scripts/release/release.py verify "$work/draft"
scripts/release/check-tag.sh
if [[ "$previous" != "$tag" ]]; then
  gh release edit "$tag" --verify-tag --draft=false --latest
fi
gh release view "$tag" --json isImmutable,isDraft,isPrerelease --jq \
  '.isImmutable and (.isDraft | not) and (.isPrerelease | not)' | grep -Fx true
