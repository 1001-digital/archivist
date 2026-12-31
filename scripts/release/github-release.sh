#!/bin/bash
# Publish only the validated assets after checking the exact GitHub draft.
set -euo pipefail
export GH_REPO="${GITHUB_REPOSITORY:?}"
tag="v${RELEASE_VERSION:?}"
[[ "$GITHUB_REF_NAME" == "$tag" ]]
scripts/release/check-tag.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
previous=$(gh release list --exclude-drafts --exclude-pre-releases --limit 1 --json tagName --jq '.[0].tagName // empty')
if [[ -n "$previous" ]]; then
  gh release download "$previous" --pattern latest.json --dir "$work"
  python3 scripts/release/release.py advance dist "$work/latest.json"
fi

files=(archivist-linux-{amd64,arm64}.tar.{gz,zst} archivist-macos-{amd64,arm64}.zip
       latest.json NOTES.txt SHA256SUMS SHA256SUMS.sig archivist.pem)
gh release create "$tag" --verify-tag --draft --title "Archivist $tag" \
  --notes-file dist/NOTES.txt "${files[@]/#/dist/}"
gh release download "$tag" --dir "$work/draft"
for file in "${files[@]}"; do cmp "dist/$file" "$work/draft/$file"; done
[[ $(find "$work/draft" -type f | wc -l) -eq ${#files[@]} ]]
python3 scripts/release/release.py verify "$work/draft"
scripts/release/check-tag.sh
gh release edit "$tag" --verify-tag --draft=false --latest
gh release view "$tag" --json isImmutable,isDraft,isPrerelease --jq \
  '.isImmutable and (.isDraft | not) and (.isPrerelease | not)' | grep -Fx true
