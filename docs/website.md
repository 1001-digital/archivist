# Archivist website and downloads

[archivist.1001.digital](https://archivist.1001.digital/) is a Cloudflare Worker with static assets. The HTML, responsive CSS, JavaScript, Figma assets and self-hosted fonts live under [web](../web). The app and website share a repository and release metadata. Deploying the website never uploads the repository, development builds, signing material or a new release.

## Preview and deploy the website

Run from the repository root with Node.js and Wrangler 4. The site has no build step.

```sh
node --test scripts/site/*.test.mjs
wrangler dev --local
```

Check the hero, features, installer links, FAQ and footer at 390px and 1440px. The page uses the supplied Newsreader, Inter and IBM Plex Mono styles. Font licenses ship under `web/fonts/`. The Figma artwork filenames are content hashes and can be cached indefinitely. Use a new filename if an image changes.

```sh
wrangler whoami
wrangler deploy --dry-run
wrangler deploy
curl -fsSI https://archivist.1001.digital/
```

Deploy from the 1001.digital account. The [Wrangler configuration](../wrangler.jsonc) publishes only the `web/` directory and the [Worker](../scripts/site/worker.mjs). The [custom domain](https://developers.cloudflare.com/workers/configuration/routing/custom-domains/) handles DNS and TLS. The site uses the stable feed for the version and constructs the four package URLs from fixed filenames on its own origin.

## Refresh the link preview

The homepage includes static Open Graph and X card tags. The [preview renderer](../scripts/site/render-previews.cjs) uses the homepage headline, fonts, Collections view and app mark to generate `web/og.png` and `web/apple-touch-icon.png`. Both files are checked in. Only regenerating them needs Playwright.

```sh
npm install --prefix .build/social --no-save playwright@1.65.0
.build/social/node_modules/.bin/playwright install chromium
NODE_PATH="$PWD/.build/social/node_modules" node scripts/site/render-previews.cjs
node --test scripts/site/*.test.mjs
```

Inspect both images and check the title, description and image alt text in `web/index.html` before deploying.

## Activate public downloads

Before the first release, the Worker has no release storage binding. The feed returns 404, the landing page shows the availability message and the four download links are disabled. The app’s manual download URL, `/archivist/`, redirects to the install section.

1. Approve a dedicated private Cloudflare R2 bucket for releases. Keep public bucket access off. Add a binding to the top level of `wrangler.jsonc` using the actual bucket name, then redeploy the Worker. Keep this binding in the configuration on future deployments.

   ```json
   "r2_buckets": [{ "binding": "RELEASES", "bucket_name": "archivist-releases" }]
   ```

2. Give the release operator [S3 API credentials scoped to this bucket](https://developers.cloudflare.com/r2/api/tokens/) with Object Read & Write. Use a dedicated local AWS CLI profile. Store credentials outside this repository. The website code only reads the allowlisted release objects. It never uses the publisher's credentials.
3. Build, sign and verify the four official targets following the [release guide](release.md). All builds and the signer must use `ARCHIVIST_UPDATE_ORIGIN=https://archivist.1001.digital`. Confirm that all targets use the same release version, positive increasing sequence and public key. Publish the release key fingerprint separately.
4. On the publishing machine, set the public key, version and sequence to those of the approved build. Keep the signing seed off this machine. Configure the [R2 endpoint](https://developers.cloudflare.com/r2/examples/aws/aws-cli/) using a dedicated profile and the actual account ID. The following example assumes the approved archives and signed metadata are in `dist/`.

   ```sh
   export AWS_PROFILE=archivist-releases AWS_REGION=auto
   export AWS_ENDPOINT_URL_S3="https://${CLOUDFLARE_ACCOUNT_ID}.r2.cloudflarestorage.com"
   export ARCHIVIST_RELEASE_BUCKET=archivist-releases
   export ARCHIVIST_UPDATE_ORIGIN=https://archivist.1001.digital
   cargo build --locked --target-dir target --manifest-path scripts/release/Cargo.toml
   python3 scripts/release/release.py verify dist
   ```

5. After release approval, run the publisher. Set `ARCHIVIST_FIRST_RELEASE=true` only for intentional bootstrap of an empty channel. Omit that variable from every subsequent publication.

   ```sh
   ARCHIVIST_FIRST_RELEASE=true ARCHIVIST_PUBLISH_STABLE=true python3 scripts/release/release.py publish dist
   ```

6. Confirm that the website offers all four packages, that `/archivist/#verify` opens the checksum instructions and that installed apps see the same version. Check interrupted downloads and rollbacks before expanding distribution.

The publisher uploads versioned objects first, verifies their exact bytes through the Worker and promotes the signed feed last with an [atomic conditional write](https://developers.cloudflare.com/r2/api/s3/api/). Clients require direct HTTPS responses for the feed and packages. Cloudflare challenges, HTML rewriting, redirects or other response transformations on these routes can break verification.
