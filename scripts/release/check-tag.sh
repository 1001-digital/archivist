#!/bin/bash
# Verify the tag object itself. Checking the commit alone accepts unsigned tags.
set -euo pipefail
: "${ARCHIVIST_TAG_SIGNERS:?Missing SSH allowed signers}"
fail() { echo "$1" >&2; exit 1; }
[[ "${GITHUB_REF_PROTECTED:-}" == true && "${GITHUB_REF:-}" == "refs/tags/$GITHUB_REF_NAME" ]] ||
  fail "A protected tag is required."
[[ "$GITHUB_REF_NAME" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] ||
  fail "Expected a stable vX.Y.Z tag."
remote="https://github.com/$GITHUB_REPOSITORY.git"
git fetch --quiet --depth=1 --no-tags "$remote" "$GITHUB_REF"
tag=$(git rev-parse --verify 'FETCH_HEAD^{tag}')
[[ "$(git rev-parse "$tag^{commit}")" == "$GITHUB_SHA" && "$(git rev-parse HEAD)" == "$GITHUB_SHA" ]] ||
  fail "Tag target and checked-out commit must match the release event."
[[ "$(git cat-file tag "$tag" | sed -n '3p')" == "tag $GITHUB_REF_NAME" ]] ||
  fail "The signed tag name must match the release event."
if [[ ${1:-} == --current ]]; then
  [[ "$(git ls-remote "$remote" refs/heads/main | cut -f1)" == "$GITHUB_SHA" ]] || {
    echo "Release tags must point at the current main commit." >&2
    exit 1
  }
fi
signers=$(mktemp)
trap 'rm -f "$signers"' EXIT
printf '%s\n' "$ARCHIVIST_TAG_SIGNERS" > "$signers"
git -c gpg.ssh.allowedSignersFile="$signers" verify-tag "$tag"
