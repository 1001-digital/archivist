#!/bin/bash
# Verify the tag object itself. Checking the commit alone accepts unsigned tags.
set -euo pipefail
: "${ARCHIVIST_TAG_SIGNERS:?Missing SSH allowed signers}"
[[ "${GITHUB_REF_PROTECTED:-}" == true && "${GITHUB_REF:-}" == "refs/tags/$GITHUB_REF_NAME" ]]
[[ "$GITHUB_REF_NAME" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]
remote="https://github.com/$GITHUB_REPOSITORY.git"
git fetch --quiet --depth=1 --no-tags "$remote" "$GITHUB_REF"
tag=$(git rev-parse --verify 'FETCH_HEAD^{tag}')
[[ "$(git rev-parse "$tag^{commit}")" == "$GITHUB_SHA" && "$(git rev-parse HEAD)" == "$GITHUB_SHA" ]]
[[ "$(git cat-file tag "$tag" | sed -n '3p')" == "tag $GITHUB_REF_NAME" ]]
[[ "$(git ls-remote "$remote" refs/heads/main | cut -f1)" == "$GITHUB_SHA" ]] || {
  echo "Release tags must point at the current main commit." >&2
  exit 1
}
signers=$(mktemp)
trap 'rm -f "$signers"' EXIT
printf '%s\n' "$ARCHIVIST_TAG_SIGNERS" > "$signers"
git -c gpg.ssh.allowedSignersFile="$signers" verify-tag "$tag"
