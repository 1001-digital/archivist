# Archivist website and downloads

[archivist.1001.digital](https://archivist.1001.digital/) is a Cloudflare Worker with static assets. The HTML, responsive CSS, JavaScript, Figma assets and self-hosted fonts live under [web](../web). The app and website share a repository and release metadata. A website deployment uploads only the Worker and static assets.

## Preview and deploy the website

Run from the repository root with Node.js 22 or newer and Wrangler 4. The site has no build step.

```sh
node --test scripts/site/*.test.mjs
wrangler dev --local
```

Check the hero, features, installer links, release notes, FAQ and footer at 390px and 1440px. The page uses the supplied Newsreader, Inter and IBM Plex Mono styles. Font licenses ship under `web/fonts/`. The Figma artwork filenames are content hashes and can be cached indefinitely. Use a new filename if an image changes.

```sh
wrangler whoami
wrangler deploy --dry-run
wrangler deploy
curl -fsSI https://archivist.1001.digital/
```

Deploy from the 1001.digital account. The [Wrangler configuration](../wrangler.jsonc) publishes only the `web/` directory and the [Worker](../scripts/site/worker.mjs). The [custom domain](https://developers.cloudflare.com/workers/configuration/routing/custom-domains/) handles DNS and TLS. The site uses the stable feed for the version and constructs the four package URLs from fixed filenames on its own origin.

The same Worker serves the [Ethereum relay](ethereum.md) under `/evm/`. Keep its credentials in Worker secrets. Website assets and release jobs do not need access to them.

## Download recommendations

The [platform detector](../web/platform.mjs) runs locally in the browser. When it can identify a supported operating system and processor, the main button links to the matching installer from the verified release and the download list marks it as recommended. Visitors can always pick another build. Downloads require a click.

If the browser only reveals the operating system, the button leads to that system’s options with instructions for checking the processor. A Mac can report `MacIntel` even on Apple silicon. Mobile devices, unsupported systems and unrecognized browsers get the full list. Check the fallback by disabling client hints and confirm that all four links still work.

## Refresh the link preview

The homepage includes static Open Graph and X card tags. The [preview renderer](../scripts/site/render-previews.cjs) uses the homepage headline, fonts, Collections view and app mark to generate `web/og.png` and `web/apple-touch-icon.png`. Both files are checked in. Only regenerating them needs Playwright.

```sh
npm install --prefix .build/social --no-save playwright@1.65.0
.build/social/node_modules/.bin/playwright install chromium
NODE_PATH="$PWD/.build/social/node_modules" node scripts/site/render-previews.cjs
node --test scripts/site/*.test.mjs
```

Inspect both images and check the title, description and image alt text in `web/index.html` before deploying.

## Public downloads from GitHub

The [release workflow](release.md) publishes the four installers, four update packages and signed metadata together as an immutable GitHub Release. The [Worker](../scripts/site/worker.mjs) routes `/archivist` and `/archivist/*` before static assets. Keep those routes and the public `ARCHIVIST_UPDATE_PUBLIC_KEY` variable in [wrangler.jsonc](../wrangler.jsonc). Normal releases need no bucket, GitHub token in the Worker or site redeployment.

- `/archivist/` takes visitors to `/#install`. Before the first release, the stable feed returns 404 and the four download links remain disabled.
- `/archivist/changelog.json` lists up to ten recent stable releases from the public GitHub Releases API. The Worker requests five minutes of edge caching. The [changelog](../web/changelog.js) renders the notes as plain text with UTC publication dates and links to the full history on GitHub. This endpoint is independent of download verification and disabled for R2 origins.
- `/archivist/stable/latest.json` reads [GitHub’s latest asset](https://docs.github.com/en/repositories/releasing-projects-on-github/linking-to-releases) and checks the feed identity. The [GitHub adapter](../scripts/site/github.mjs) verifies `SHA256SUMS.sig` with the configured Ed25519 public key and matches the exact feed bytes against the signed `latest.json` digest. It serves the verified feed with `Cache-Control: no-store`.
- `/archivist/releases/VERSION/FILENAME` maps only the allowed release filenames to GitHub tag `vVERSION`. The Worker follows redirects internally, restricts destinations to the project’s release paths and GitHub asset hosts, and streams packages with single-range support. These files are immutable. Installed apps verify their own Rune targets. For manual downloads use [the signed checksum list](verify.md).

Keep response bytes intact on all feed and package paths. Disable browser challenges, redirects, HTML rewriting and cache rules that override freshness there. The app rejects redirected downloads.

Deploy the Worker and assets before tagging the first DMG release. The Worker sets `X-Archivist-Mac-Installer: dmg` when the signed checksum list includes both Mac disk images. The website keeps the ZIP instructions and links for older releases. The optional R2 publisher sets equivalent metadata on the stable object when it promotes a release. The Rune feed body stays unchanged.

## Check public downloads

Run these checks after deployment. Before the first publication, expect a 404 for the feed. Once a stable release exists, expect a direct 200 and a version matching GitHub's latest release.

```sh
origin=https://archivist.1001.digital
curl -fsS "$origin/release-key.txt"
curl -sSI "$origin/archivist/stable/latest.json"
gh release view --repo 1001-digital/archivist --json tagName,isImmutable
```

Compare the key fingerprint with [the pinned copy](verify.md). Check the installer header and confirm the four download links, the verification link for that tag and an older app’s update offer. The publishing job runs `python3 scripts/release/release.py live dist` with the signed files and matching build variables to check the feed and all 11 versioned objects.

If the feed returns 502, check the deployed public key, GitHub asset availability and the detached signature. Missing or invalid metadata can block the feed even if individual packages are accessible. Never post temporary redirect URLs from GitHub in issue reports. For a failed live check after publication, follow [release recovery](release.md#retry-and-recovery).

## Optional R2 origin

Use this only for an explicitly operator-managed installation. A `RELEASES` binding takes precedence over GitHub for all release paths. This mode serves stored objects directly, including the standalone download page at `/archivist/`. The [operator’s publisher](../scripts/release/release.py) validates and promotes the feed. A new GitHub release will not refresh this bucket. If your installation has no corresponding GitHub tags, point the [website verification link](../web/downloads.js) at `/archivist/#verify`.

1. Provision a dedicated private bucket and [bind it to the Worker](https://developers.cloudflare.com/r2/api/workers/workers-api-reference/) as `RELEASES`. Keep public bucket access off. Deploy the binding only for the chosen operator origin. The Worker uses only read operations.
2. On the publishing machine configure a dedicated AWS CLI profile with [bucket-scoped R2 credentials](https://developers.cloudflare.com/r2/api/tokens/) for object reads and writes. Keep the signing seed off this machine. Transfer the approved [operator release](release.md#optional-operator-publication) into `dist/`. Set `RELEASE_VERSION`, `ARCHIVIST_UPDATE_SEQUENCE`, `ARCHIVIST_UPDATE_PUBLIC_KEY` and `ARCHIVIST_UPDATE_ORIGIN` exactly as used for signing.
3. Set the account ID and bucket name for the [R2 S3 endpoint](https://developers.cloudflare.com/r2/examples/aws/aws-cli/), verify the release and publish only after approval.

```sh
export AWS_PROFILE=archivist-releases AWS_REGION=auto
export AWS_ENDPOINT_URL_S3="https://$CLOUDFLARE_ACCOUNT_ID.r2.cloudflarestorage.com"
export ARCHIVIST_RELEASE_BUCKET=archivist-releases
cargo build --locked --target-dir target --manifest-path scripts/release/Cargo.toml
python3 scripts/release/release.py verify dist
ARCHIVIST_PUBLISH_STABLE=true python3 scripts/release/release.py publish dist
python3 scripts/release/release.py live dist
```

For the initial publication to an intentionally empty channel only, prefix the publish command with `ARCHIVIST_FIRST_RELEASE=true`. The publisher checks the previous feed, uploads immutable objects, reads the bytes back over HTTPS, and conditionally replaces the stable feed last. If interrupted, inspect the current feed before retrying with identical artifacts. Preserve both the last version and sequence when changing backends.
