# Releasing Archivist

The [release workflow](../.github/workflows/release.yml) builds macOS and Linux for ARM64 and x86-64. It runs offline integration tests, checks the packaged executables and verifies the archives.

**Public distribution is off by default.** A manual run builds test artifacts only. A version tag creates a GitHub Release in this repository. A prerelease or a tag with build metadata never promotes stable. No hosting or signing secrets are needed for these internal builds.

## Release options

The [website](website.md) is deployed separately. The app can check for updates automatically regardless of how the release is signed and published.

- **Operator-managed releases** work with the current private repository on GitHub Free. Build from the same reviewed commit on the four target platforms, following the private rehearsal below with the production origin and public key. Keep the production seed on a trusted signing machine. Sign only official builds after reviewing their provenance, macOS notarization and versions. Transfer the signed output to the publishing machine and follow the [Cloudflare R2 instructions](website.md#activate-public-downloads). Record each sequence and use a strictly higher one for the next release, including a future switch to CI.
- **Automated releases** use the protected GitHub workflow and AWS setup below. The private organization's current plan lacks the required [tag rulesets](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/about-rulesets) and [deployment reviewers](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/review-deployments). Keep the gates in place. If moving to CI, check that its run number exceeds the previous public sequence and that the publishing backend serves the configured origin. The AWS OIDC job is specific to AWS. R2 requires its own publishing credentials.

## Check the release tools locally

Run from the repository root with Rust 1.99 or newer and Python 3.9 or newer. The signing helper has a separate lockfile and uses the same Rune revision as the app. Keep those revisions together when upgrading Rune.

```sh
cargo build --locked --target-dir target --manifest-path scripts/release/Cargo.toml
python3 -B scripts/release/test_release.py
```

The tests use disposable keys, tiny packages and a simulated object store. They exercise real Rune signatures, invalid manifests, stale promotions, failed downloads and concurrent writes without publishing anything.

To rehearse with packages, gather all six archives from the **same build** in an empty directory such as `dist`. Use both values of `ARCH`, `arm64` and `amd64`, for each row.

| Archive | Use |
| --- | --- |
| `archivist-macos-ARCH.zip` | First install and in-app update |
| `archivist-linux-ARCH.tar.gz` | First install, including `install-for-me.sh` |
| `archivist-linux-ARCH.tar.zst` | Managed in-app update |

The following commands sign a local rehearsal with a throwaway key. Use a disposable copy of the archives because signing replaces any existing release metadata.

```sh
testdir=$(mktemp -d)
export ARCHIVIST_UPDATE_PUBLIC_KEY=$(target/debug/archivist-sign keygen "$testdir/seed")
export ARCHIVIST_UPDATE_ORIGIN=https://downloads.example.org
export RELEASE_VERSION=1.2.3 ARCHIVIST_UPDATE_SEQUENCE=42
printf '%s\n' 'Private update rehearsal' > "$testdir/notes.txt"
ARCHIVIST_UPDATE_SIGNING_KEY=$(cat "$testdir/seed") \
  python3 scripts/release/release.py sign dist "$testdir/notes.txt"
python3 scripts/release/release.py verify dist
```

The generated `latest.json` contains four signed Rune schema 1 targets. The detached Ed25519 signature `SHA256SUMS.sig` covers the checksum list for all six packages, the versioned feed, `NOTES.txt` and `archivist.pem`. Verify with OpenSSL 3 or later and compare the public key fingerprint against a trusted independent source.

```sh
cd dist
openssl pkey -pubin -in archivist.pem -outform DER | openssl dgst -sha256
openssl pkeyutl -verify -rawin -pubin -inkey archivist.pem -sigfile SHA256SUMS.sig -in SHA256SUMS
shasum -a 256 -c SHA256SUMS
```

## Rehearse an upgrade privately

Use an isolated machine or VM and a private HTTPS host with a trusted certificate. Use a disposable update key and a dedicated origin for the entire rehearsal. Keep the public workflow disabled. The steps above sign a feed. To exercise the app, both builds also need to contain the matching public key and origin.

1. On each target, export `ARCHIVIST_OFFICIAL=1`, `ARCHIVIST_UPDATE_ORIGIN` and `ARCHIVIST_UPDATE_PUBLIC_KEY`. For macOS, provide a Developer ID signing identity in `ARCHIVIST_MAC_SIGN_IDENTITY`, its `ARCHIVIST_MAC_TEAM_ID` and a configured `ARCHIVIST_NOTARY_PROFILE`. Keep the update signing seed off build machines.
2. Package an initial version with `RELEASE_VERSION=1.2.2 ARCHIVIST_UPDATE_SEQUENCE=41 scripts/package.sh`. Install the macOS app in a writable Applications directory or use `./install-for-me.sh` from the extracted Linux package. Use a fresh profile and test data. Record its library tag, Kubo peer ID and a sample pinned CID.
3. Package version `1.2.3` with sequence `42`. Collect the six archives, sign and verify them as above, and serve the files at `/archivist/releases/1.2.3/` on the test host. Copy the signed `latest.json` to `/archivist/stable/latest.json` last.
4. On the first build, use **Settings → Updates**. Check that the download waits for approval and that an unfinished pin, another profile or unsaved connection changes prevent restarting. Restart and confirm the installed version, library tag, peer ID, pinned contents and desktop launcher.
5. Repeat with a disposable profile for the [failure cases](updates.md#rollout). A failed restart should bring back the previous build with an error message. Check that only one local Kubo process owns that profile.

## Configure automated distribution with GitHub and AWS

Complete the [private upgrade rehearsal](updates.md#rollout) and approve the public binaries, host and licenses before enabling the channel. The release job publishes the curated notes from the tagged commit. It never uses the private GitHub changelog for the site.

1. Choose a dedicated HTTPS download hostname backed by an S3 bucket. Serve `/archivist/index.html` at `/archivist/`. Preserve object bytes and Cache-Control headers. Use direct 200 responses for every artifact and feed request. Redirects fail verification.
2. Protect release tags against unauthorized creation, changes and deletion. Pre-create the three protected GitHub environments below, restrict deployments to protected release tags and require trusted reviewers. Keep `archivist-builds` free of secrets. It runs ordinary builds.
3. Generate the production key on a trusted machine with `target/debug/archivist-sign keygen /secure/path/new-seed`. The command prints only the base64 public key and creates a new mode-0600 seed file. Back up the seed securely. Place the base64 seed only in the signing environment. Publish the SHA-256 fingerprint of the DER public key through an independent 1001-controlled channel.
4. Configure the repository variables and environment inputs below. Enable publication last.

| Repository variable | Value |
| --- | --- |
| `ARCHIVIST_UPDATE_ORIGIN` | Lowercase HTTPS origin such as `https://downloads.example.org`, without a path, port or trailing slash |
| `ARCHIVIST_UPDATE_PUBLIC_KEY` | Standard base64 for the 32-byte Ed25519 public key embedded in official apps |
| `ARCHIVIST_MAC_TEAM_ID` | Expected Apple Developer Team ID |
| `ARCHIVIST_PUBLISH_STABLE` | Exactly `true` enables official builds and promotion for protected stable tag pushes |

| Protected environment | Inputs |
| --- | --- |
| `archivist-mac-signing` | Secrets `ARCHIVIST_MAC_CERT_B64` (base64 Developer ID Application PKCS#12), `ARCHIVIST_MAC_CERT_PASSWORD`, `ARCHIVIST_NOTARY_KEY_B64` (base64 App Store Connect team API private key). Variables `ARCHIVIST_MAC_SIGN_IDENTITY`, `ARCHIVIST_NOTARY_KEY_ID` and `ARCHIVIST_NOTARY_ISSUER`. |
| `archivist-signing` | Secret `ARCHIVIST_UPDATE_SIGNING_KEY` containing the 32-byte Rune signing seed in standard base64. |
| `archivist-publishing` | Variables `ARCHIVIST_RELEASE_BUCKET`, `ARCHIVIST_AWS_REGION`, `ARCHIVIST_AWS_ROLE_ARN`. Set `ARCHIVIST_FIRST_RELEASE=true` only for an intentional first publication, then remove it. |

The hosting job exchanges GitHub’s OIDC token for a short-lived AWS role. Restrict its audience to `sts.amazonaws.com` and its subject to `repo:1001-digital@70171842/archivist@1517376357:environment:archivist-publishing`. This repo uses [immutable OIDC subjects](https://docs.github.com/en/actions/reference/security/oidc). Verify the prefix with `gh api repos/1001-digital/archivist/actions/oidc/customization/sub` before provisioning the role. Allow reading the stable index, writing `archivist/index.html`, `archivist/stable/latest.json` and `archivist/releases/*`, and no deletes. Ensure an absent index returns `NoSuchKey` on bootstrap. S3 may need limited bucket listing permission to distinguish missing objects from denied access. Require conditional writes for releases and the stable index in the bucket policy. Keep the bucket private behind the approved HTTPS origin.

## Publish and recover

1. Review the release commit, including `docs/releases/VERSION.txt` with curated UTF-8 plain text up to 1,000 characters. For `v1.2.3`, use `docs/releases/1.2.3.txt`. Tag a newer stable version on that commit. The workflow embeds the normalized version, `ARCHIVIST_OFFICIAL=1` and the positive workflow run number as `ARCHIVIST_UPDATE_SEQUENCE`.
2. Approve the signing environments after reviewing the tag. macOS uses a temporary keychain, hardened runtime, notarization and stapling. The feed signer runs separately after the four builds pass. GitHub retains the six packages and signed metadata.
3. Approve hosting after checking the exact GitHub Release assets. The publisher verifies the signed candidate and existing index, then requires both a newer version and a higher sequence. It uploads only the allowlisted files below `/archivist/releases/VERSION/`, reads every file back over HTTPS, and checks its length and digest. The version-independent download page follows the stable index. The last write conditionally replaces that index using its previous ETag, or creates it only on approved bootstrap.
4. Check the download page, key fingerprint and all four update offers in disposable profiles.

On interrupted publication, rerun the failed publishing job against the same immutable GitHub assets. Existing versioned objects must match byte for byte. A stale version, unexpected key, inaccessible index, redirect, damaged file or concurrent update stops promotion. A completed index write followed by a lost network response can appear as a failed job. Check the destination before retrying.

For a bad release, ship a corrected higher version with a higher sequence. Preserve the run-number history when moving workflows. Key rotation needs a separately reviewed transition release trusted by the old key and a verifier capable of authenticating the previous index. Changing the signing secret alone fails verification.
