#!/bin/bash
# Run locally. Keep credentials off the command line and out of the keychain.
set +x
set -euo pipefail
unset GH_DEBUG password certificate notary_key
export GH_HOST=github.com GH_PROMPT_DISABLED=1
repo=1001-digital/archivist
environment=archivist-mac-signing

fail() { echo "$1" >&2; exit 1; }
[[ $# = 3 ]] || fail "Usage: $0 DeveloperID.p12 AuthKey_KEYID.p8 ISSUER_ID"
[[ -f "$1" && -r "$1" && -s "$1" && -f "$2" && -r "$2" && -s "$2" ]] ||
  fail "Both the PKCS#12 and the team API key must be readable files."
[[ ${2##*/} =~ ^AuthKey_([A-Z0-9]{10,})\.p8$ ]] || fail "Use the downloaded AuthKey_KEYID.p8 filename."
key_id=${BASH_REMATCH[1]}
[[ $3 =~ ^[[:xdigit:]]{8}-[[:xdigit:]]{4}-[[:xdigit:]]{4}-[[:xdigit:]]{4}-[[:xdigit:]]{12}$ ]] ||
  fail "Expected an App Store Connect team issuer UUID."

api="repos/$repo/environments/$environment"
[[ $(gh api "repos/$repo" --jq '.full_name == "1001-digital/archivist" and .visibility == "public"') = true ]] ||
  fail "The public 1001-digital/archivist repository is required."
[[ $(gh api "$api" --jq '.name == "archivist-mac-signing" and
    .deployment_branch_policy.custom_branch_policies == true and
    .deployment_branch_policy.protected_branches == false') = true ]] ||
  fail "Create the protected archivist-mac-signing environment first."
[[ $(gh api "$api/deployment-branch-policies" --jq '.total_count == 1 and
    .branch_policies[0].type == "tag" and .branch_policies[0].name == "v*"') = true ]] ||
  fail "Restrict archivist-mac-signing to the v* tag policy only."

IFS= read -rs -p "Developer ID PKCS#12 password: " password </dev/tty
echo >&2
[[ -n "$password" ]] || fail "The PKCS#12 must be password protected."
identity=$(printf '%s' "$password" | xcrun swift "$(dirname "$0")/mac-identity.swift" "$1")
[[ $identity =~ ^[A-F0-9]{40}[[:space:]][A-Z0-9]{10}$ ]] || fail "Could not read the Developer ID identity."
xcrun notarytool history --key "$2" --key-id "$key_id" --issuer "$3" --output-format plist \
  >/dev/null 2>&1 || fail "Apple could not validate the team key and issuer. Check credentials and connectivity."

certificate=$(base64 < "$1" | tr -d '\n')
notary_key=$(base64 < "$2" | tr -d '\n')
(( ${#certificate} <= 49152 && ${#notary_key} <= 49152 )) || fail "File exceeds the GitHub secret size limit."
set_variable() {
  gh variable set "$1" --repo "$repo" --env "$environment" >/dev/null
}
set_secret() {
  gh secret set "$1" --repo "$repo" --env "$environment" >/dev/null 2>&1 ||
    fail "Could not set $1. Check your GitHub permissions and rerun this command."
}
printf '%s' "${identity##* }" | gh variable set ARCHIVIST_MAC_TEAM_ID --repo "$repo" >/dev/null
printf '%s' "${identity%% *}" | set_variable ARCHIVIST_MAC_SIGN_IDENTITY
printf '%s' "$key_id" | set_variable ARCHIVIST_NOTARY_KEY_ID
printf '%s' "$3" | set_variable ARCHIVIST_NOTARY_ISSUER
printf '%s' "$certificate" | set_secret ARCHIVIST_MAC_CERT_B64
printf '%s' "$password" | set_secret ARCHIVIST_MAC_CERT_PASSWORD
printf '%s' "$notary_key" | set_secret ARCHIVIST_NOTARY_KEY_B64
echo "Configured macOS signing for $repo."
