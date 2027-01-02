# Releasing Archivist

The [release workflow](../.github/workflows/release.yml) turns a protected, SSH-signed tag on `main` into an immutable [GitHub Release](https://github.com/1001-digital/archivist/releases). GitHub hosts the archives. The [website Worker](website.md) serves the stable feed and downloads at `https://archivist.1001.digital`. Normal releases require no Cloudflare credentials or deployment.

Use **Actions → Release Archivist → Run workflow** to test a version without publishing. Manual runs build and test all four targets with updates disabled and ad hoc macOS signatures. Never promote preview archives.

## Speed up builds

Pushes to `main` run [checks](../.github/workflows/checks.yml). Changes to `Cargo.toml`, `Cargo.lock`, `.cargo/` or the release workflow also trigger a preview to populate the four dependency caches. After a long gap, run a manual preview on `main` before tagging to refresh missing caches. A cache miss triggers a full build automatically.

Only `main` saves [shared caches](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching). Each runner uses its own compiled dependencies keyed by Rust version, manifest, lockfile and Cargo configuration. Cargo uses its default parallelism. The workflow removes Archivist's build outputs before saving so each tag recompiles the app with its own release settings. Signing and publishing jobs never restore build caches.

## Mac disk images

Use Python 3.11 or newer for Mac packaging. Run `scripts/package.sh` to produce the DMG and ZIP in `dist/`. The first run uses [hash-pinned wheels](../scripts/release/dmg-requirements.txt) in a private virtual environment. CI installs these before it imports any signing credentials. Building and checking the image requires no running Finder or Apple Events permissions.

The [Figma background](https://www.figma.com/design/0WzxAwz7q6U9XxfEjTBQkF/Archivist?node-id=65-11379) exports as `assets/installer/background.png` and `background@2x.png`. Keep both exports at 640 × 380 points and omit the preview icons and title bar. [The disk image builder](../scripts/release/mac-dmg.py) uses a multi-resolution TIFF and positions Finder’s real app and Applications link over it. The check mounts the image read-only and compares the embedded bundle, images, Finder settings and link with the expected layout.

Deploy the [updated Worker and website](website.md) before the first release with disk images. The site still offers ZIPs until the stable release contains both DMGs.

## Configure the channel

1. Protect `main` and review release workflow changes. Enforce [tag rules](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/about-rulesets) for `v*`. Restrict creation to trusted releasers and prevent changes and deletion. Protect tag creation even if the workflow verifies signatures. A tag selects the code Actions runs.
2. Enable immutable releases in the public `1001-digital/archivist` repository before publishing. As an administrator, confirm `gh api repos/1001-digital/archivist/immutable-releases --jq .enabled` prints `true`. The publishing job checks the resulting release after publication.
3. Create these [GitHub environments](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments). Under **Selected branches and tags**, allow only the tag pattern `v*` with no branch rules. Configure trusted reviewers if a human approval gate is required. Review the exact tag and workflow before granting an approval.
4. Configure the repository variables below. Check that the release verification key agrees with [archivist.pem](archivist.pem), the [published fingerprint](verify.md) and [Wrangler](../wrangler.jsonc). Run `node --test scripts/site/*.test.mjs` to check the pinned files. Deploy the Worker and complete the [upgrade rehearsal](#rehearse-an-upgrade-privately) before enabling publication.

| Protected environment | Inputs |
| --- | --- |
| `archivist-mac-signing` | Secrets `ARCHIVIST_MAC_CERT_B64`, `ARCHIVIST_MAC_CERT_PASSWORD` and `ARCHIVIST_NOTARY_KEY_B64`. Variables `ARCHIVIST_MAC_SIGN_IDENTITY`, `ARCHIVIST_NOTARY_KEY_ID` and `ARCHIVIST_NOTARY_ISSUER`. |
| `archivist-signing` | Secret `ARCHIVIST_UPDATE_SIGNING_KEY` containing the 32-byte Ed25519 seed in standard base64. |
| `archivist-publishing` | No long-lived credentials. Only the release job receives `contents: write` for its `GITHUB_TOKEN`. |

| Repository variable | Value |
| --- | --- |
| `ARCHIVIST_TAG_SIGNERS` | Contents of a [Git SSH allowed signers file](https://git-scm.com/docs/git-config#Documentation/git-config.txt-gpgsshallowedSignersFile), one trusted principal and public key per line, such as `release ssh-ed25519 BASE64_PUBLIC_KEY`. |
| `ARCHIVIST_UPDATE_ORIGIN` | `https://archivist.1001.digital` with no trailing slash. |
| `ARCHIVIST_UPDATE_PUBLIC_KEY` | Standard base64 for the 32-byte Ed25519 public key embedded in official builds. |
| `ARCHIVIST_MAC_TEAM_ID` | Ten-character Apple Developer Team ID. |
| `ARCHIVIST_PUBLISH_STABLE` | Set to `true` last to enable protected stable tag pushes. |

For macOS, use a password-protected Developer ID Application certificate with its private key in a PKCS#12 file and an App Store Connect team API private key. On a trusted Mac with Xcode and an authenticated GitHub CLI, the [configuration helper](../scripts/release/configure-macos.sh) checks the repository and environment, prompts for the password, validates the identity and team key, and sets the macOS inputs including the repository team ID.

The helper also checks compatibility with the signing runner's `security import` command in memory. Some OpenSSL exports pass certificate validation but fail this check. Re-export the same identity from Keychain Access or use macOS `/usr/bin/openssl pkcs12 -export` with the certificate, private key and Apple intermediate. Keep the export password out of command arguments and shell history.

```sh
scripts/release/configure-macos.sh /secure/DeveloperID.p12 /secure/AuthKey_KEYID.p8 ISSUER_UUID
```

Keep the original Apple key filename. Keep the tag signing key, Apple credentials and updater seed separate. For a new channel, build the signer below and run `target/debug/archivist-sign keygen /secure/path/new-seed` on a trusted machine. It creates a new mode-0600 seed file and prints the public key. Back up the seed securely. Provide its contents only to `archivist-signing`. Distribute the SHA-256 fingerprint of the DER public key through an independent 1001-controlled channel. See [key rotation](#key-rotation) for an existing channel.

## Preflight and tag

1. Choose a strictly newer `X.Y.Z` version. Each decimal component must fit a `u32` with no leading zeros. Use `vX.Y.Z` for the Git tag and `X.Y.Z` for the release notes filename and installed version. Prerelease and build suffixes never promote stable.
2. Commit `docs/releases/X.Y.Z.txt` with nonempty plain UTF-8 release notes up to 1,000 characters. Check the [verification instructions](verify.md), [notices](third-party.md), signing configuration and the most recent stable version and sequence. The workflow run number becomes `ARCHIVIST_UPDATE_SEQUENCE` and must strictly increase. Check this especially after a workflow migration or an operator release.
3. Wait for checks on the reviewed `main` commit. Confirm the application packages and [update paths](updates.md#rollout) have been tested. Refresh the remote ref and use an authorized SSH signing key. The example assumes Git is configured for SSH signing with an allowed key and a local allowed signers file.

```sh
version=1.2.3
git fetch origin main &&
git show "origin/main:docs/releases/$version.txt" &&
git tag -s "v$version" origin/main -m "Archivist $version" &&
git verify-tag "v$version" &&
git push origin "refs/tags/v$version"
```

The [tag check](../scripts/release/check-tag.sh) verifies the remote annotated tag's name, signature and commit against the triggering SHA and the checkout. The initial check also requires the current tip of `main`. A signed commit with a lightweight tag is insufficient.

## What Actions publishes

1. Builders without signing keys test the app and bundled Kubo, check the Linux install and update layout, and test the staged macOS ZIPs. Every official build embeds the same version, run number, origin and public key.
2. Each Mac signing job starts as soon as its architecture's build passes. It validates the staged files, signs Kubo and the app with hardened runtime, then notarizes and staples the app. It verifies the ZIP, builds the DMG from that same app, signs and notarizes the disk image separately, staples it and checks Gatekeeper. The metadata signer waits for both verified Mac packages on each architecture and both Linux builds.
3. The [publisher](../scripts/release/github-release.sh) verifies the signed candidate and compares it with GitHub's designated latest stable release if one exists. It uploads 13 files to a draft, downloads and compares every file, verifies signatures again and rechecks the tag. Only then does it publish the draft as latest and confirm immutability.
4. The [live check](../scripts/release/release.py) retries the stable alias while GitHub catches up, then checks every versioned file against the build over HTTPS. Confirm the website offers all four installers and an older official app sees the expected update.

Each architecture (`arm64` and `amd64`) has four packages.

| Archive | Use |
| --- | --- |
| `archivist-macos-ARCH.dmg` | Drag-to-install disk image |
| `archivist-macos-ARCH.zip` | In-app update |
| `archivist-linux-ARCH.tar.gz` | First install with `install-for-me.sh` |
| `archivist-linux-ARCH.tar.zst` | Managed in-app update |

The other five files are `latest.json`, `NOTES.txt`, `archivist.pem`, `SHA256SUMS` and `SHA256SUMS.sig`. The detached signature covers the checksum list for all eight packages, the exact feed, notes and verification key. Rune also signs the four update targets individually.

## Retry and recovery

For stable tag pushes, the [runner retry workflow](../.github/workflows/retry-release.yml) can request up to three retries on the same release run. It retries only when every unsuccessful, non-skipped job has no assigned runner, no steps and GitHub’s explicit hosted runner allocation error. Successful packages and the update sequence are preserved. Manual reruns count toward the four-attempt limit.

Check the retry workflow before rerunning a job yourself. A cancelled release, a job that started, a different failure or a missing annotation requires manual review. The retry job runs on Ubuntu using the default branch and has no access to signing environments.

- Inspect the failed job and the release on GitHub first. For transient failures use [Re-run failed jobs](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/re-run-workflows-and-jobs) on the same run while the seven-day transfer artifacts remain available. This preserves the sequence and completed signing jobs.
- A matching draft can be reused. A partial or different draft fails byte comparison. Investigate any mismatch and resolve only the unpublished draft before retrying. Never move or recreate the signed tag.
- A failed live check may follow a successful publication. If the tag is already latest, a publishing retry compares all assets and repeats verification without editing the release. Check the [Worker](website.md#check-public-downloads) for routing and key mismatches.
- For a bad published build, expired artifacts or a stale sequence, prepare a corrected, higher version and sequence. Keep profile formats backward compatible. Turning off `ARCHIVIST_PUBLISH_STABLE` prevents future tag publications but leaves existing downloads available.

## Key rotation

For a planned updater key change, ship a transition release authenticated by the existing key. The current app, signer, previous-feed check and Worker each expect one key. Before switching, implement and test the transition trust policy across all four, including clients that skipped the transition build. Coordinate the protected secret, public variables, Worker, PEM and independently distributed fingerprint. Changing only the signing secret breaks verification. If a signing key is compromised, suspend publication, follow [security reporting](../SECURITY.md) and plan a trusted manual recovery route.

## Check the release tools locally

Use Rust 1.99 or newer, Python 3.9 or newer, Git with SSH signing support and OpenSSH. Keep the signer's separate lockfile pinned to the same Rune revision as the app. The tests use disposable keys, local tags and simulated GitHub and object storage.

```sh
cargo build --locked --target-dir target --manifest-path scripts/release/Cargo.toml
python3 -B scripts/release/test_release.py
python3 -B scripts/release/test_github.py
```

## Rehearse an upgrade privately

Use a private HTTPS host with a trusted certificate and disposable profiles. On the rehearsal signer, generate a throwaway key. Share only the public key and test origin with the builders.

```sh
testdir=$(mktemp -d)
export ARCHIVIST_UPDATE_PUBLIC_KEY=$(target/debug/archivist-sign keygen "$testdir/seed")
export ARCHIVIST_UPDATE_ORIGIN=https://downloads.example.org
```

1. Substitute the actual test origin. On each target set `ARCHIVIST_OFFICIAL=1`, `ARCHIVIST_UPDATE_PUBLIC_KEY` and `ARCHIVIST_UPDATE_ORIGIN`. macOS also needs `ARCHIVIST_MAC_SIGN_IDENTITY`, `ARCHIVIST_MAC_TEAM_ID` and a configured `ARCHIVIST_NOTARY_PROFILE`.
2. Run `RELEASE_VERSION=1.2.2 ARCHIVIST_UPDATE_SEQUENCE=41 scripts/package.sh`. Install the Mac app in Applications or run `./install-for-me.sh` on Linux. Record the library tag, Kubo peer ID and a sample pinned CID.
3. Repeat with version `1.2.3` and sequence `42`. Collect all eight new packages from the same commit in a clean `dist/` on the rehearsal signer. The following commands replace any old metadata there.

```sh
export RELEASE_VERSION=1.2.3 ARCHIVIST_UPDATE_SEQUENCE=42
printf '%s\n' 'Private update rehearsal' > "$testdir/notes.txt"
ARCHIVIST_UPDATE_SIGNING_KEY=$(cat "$testdir/seed") \
  python3 scripts/release/release.py sign dist "$testdir/notes.txt"
python3 scripts/release/release.py verify dist
```

Serve the 13 files under `/archivist/releases/1.2.3/` and copy `latest.json` to `/archivist/stable/latest.json` last. From the first build, use **Settings → Updates** and check the [rollout cases](updates.md#rollout). Keep rehearsal keys, versions and sequence numbers out of production.

## Optional operator publication

For an explicitly operator-managed installation, follow the same packaging and verification steps with the approved origin, key and increasing production version and sequence. Keep the update seed on the signing machine. Transfer the signed output to a separate publisher and use the [optional R2 procedure](website.md#optional-r2-origin). Record the last sequence and avoid running two competing publishers.
