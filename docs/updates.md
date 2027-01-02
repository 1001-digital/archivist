# Distributing and updating Archivist

Archivist uses [Rune Update](../src/updates/) for official macOS and Linux builds distributed over HTTPS. Only official builds participate in the [stable channel](release.md). Pushing to `main` and running a manual preview leave installed copies unchanged.

## What users see

1. Install an official build. On macOS, open the DMG, drag **Archivist** into Applications and eject the disk image. On Linux, extract the tarball and run `./install-for-me.sh` to create a per-user installation and desktop entry. Older copies need this one manual upgrade.
2. On the second interactive launch, Archivist asks **Check for updates automatically?** Daily checks are opt-in. **Settings → Updates** shows the installed version, a daily check switch and a **Check for updates** button. Changes take effect independently of node and Ethereum settings.
3. When a release is available, a badge on Settings and a tray entry point to the version, release notes and download size. Choose **Download update** or **Later**. After verification, choose **Restart and update** or **Later**. Closing a window never grants restart permission.
4. You can restart during a sync. Archivist resumes pinning saved artwork after the update. You may need to repeat an interrupted scan or import. Wait for exports to finish and save or discard connection edits before restarting.

Checks run in the background. The app saves the choice and next check time in `updates/preferences.json` in the active profile. It spreads daily checks with a random delay and backs off after failures. Development, offline, headless, smoke and helper processes skip checks. Every client fetches the same feed. Requests exclude account identifiers, CIDs, paths and node information. The host sees ordinary network metadata, including the IP address.

## Distribution

The [release workflow](../.github/workflows/release.yml) packages Archivist and Kubo for four platforms. A protected, SSH-signed stable tag such as `v1.2.0` starts the release. Separate jobs build and test each package, sign and notarize the Mac apps, then sign the final update metadata. The publishing job checks the draft files against the signed build before making the [GitHub Release](https://github.com/1001-digital/archivist/releases) immutable and marking it latest.

The [website Worker](website.md) serves both the app and the download page from `https://archivist.1001.digital`. It follows GitHub’s temporary release redirects internally. Direct requests for the feed and packages must stay on the app’s trusted HTTPS origin. A website deployment alone never advances the release.

| Path on the download host | Purpose |
| --- | --- |
| `/archivist/` | Takes the browser to the installation section. |
| `/archivist/releases/1.2.0/FILENAME` | An immutable package, release note, checksum, key or manifest. |
| `/archivist/stable/latest.json` | The verified feed from GitHub’s latest release. |

The [release guide](release.md) covers the signing environments, tag checks, rehearsal and recovery. For a first install, follow [Verify a download](verify.md).

### Who installs the update?

| Installation | Behavior |
| --- | --- |
| Official, writable macOS app | Replace the whole signed app bundle, including `ipfs`. |
| Official per-user Linux installation | Replace the managed directory under `~/.local/lib/archivist`, keeping the launcher path stable. |
| Portable archive, read-only location or unrecognized install | Offer **View downloads**. Never overwrite an arbitrary folder or request elevated privileges. |
| Externally managed installation | Show **Managed by your package manager**. Leave checks and installation to that manager. |

### Packages and verification

| Workflow build | Rune update target | Update payload |
| --- | --- | --- |
| `macos-arm64` | `darwin-aarch64` | ZIP |
| `macos-amd64` | `darwin-x86_64` | ZIP |
| `linux-arm64` | `linux-arm64-zst` | tar.zst |
| `linux-amd64` | `linux-x64-zst` | tar.zst |

On macOS, the DMG installs the same signed and stapled app as the ZIP. Rune continues to download ZIP updates. Linux first installs use a `.tar.gz`. The installer writes an `install.json` receipt that Rune carries forward when replacing the managed directory with a `.tar.zst` update. Both managed layouts include the app, Kubo, resources and licenses. The installation and data directories must stay separate, including custom `ARCHIVIST_HOME` paths.

The Worker verifies the Ed25519 signature over `SHA256SUMS` with its configured public key and matches the exact stable feed bytes against the signed digest. The app independently verifies [Rune’s target signatures](https://github.com/anomalyco/rune/blob/79f486732d8f0e331b8d553b360a0a2c7720dbeb/crates/rune-update/src/trust.rs) with the key embedded at build time. They bind the app, artifact, channel, sequence, version, platform, byte length and SHA-256. The app also checks the exact target URL, limits notes to 1,000 characters of plain text and keeps restart consent local.

A candidate must be a newer stable version with a higher sequence than the installed build and pass Rune’s persisted sequence checks. The workflow run number is the release sequence. Before replacement, verify the staged package, architecture and version. macOS also checks the signing team and bundle identifier. A planned [key rotation](release.md#key-rotation) requires a transition that installed copies can authenticate.

## Safe restart and recovery

- **Before quitting**, check disk space, local node readiness, exports and unsaved settings. Defer if another profile is running from the same installation. Block new work during handoff. Route the update through Rune’s quit consent and [Archivist shutdown](../src/app.rs). Wait for the old process and profile lock to clear before the replacement accesses the library. Stop only the app-owned daemon.
- **At launch**, verify the catalog, resolved files, library ownership tag and expected Kubo peer identity before resuming reconciliation. Preserve the active profile, pins, inline data, login settings and all saved node connections. An unavailable external node must not block startup.
- **For the first release**, allow only backward-compatible SQLite, serialized catalog and Kubo formats. Keep [Kubo’s automatic migrations disabled](../src/kubo.rs). A format change needs its own tested migration and recovery path with a [WAL-safe SQLite backup](https://www.sqlite.org/backup.html) and an offline repository backup where applicable.
- **On failure**, keep the existing version on verification or staging errors. Restore the previous app and bundled Kubo together on failed startup. Stop retry loops and offer manual recovery. For a bad public release, follow [release recovery](release.md#retry-and-recovery) and issue a corrected higher version and sequence. Never silently downgrade a profile.

## Rollout

Start with two private test releases and throwaway profiles. Test all four targets, including interrupted downloads, bad signatures, stale feeds, wrong architecture, a busy pin batch, insufficient space, failed relaunch and successful rollback. Confirm the same library, peer ID, pinned contents and desktop launcher survive the upgrade.

Use a disposable key and private HTTPS host for [upgrade rehearsals](release.md#rehearse-an-upgrade-privately). After publication, confirm that the stable alias, all four installer links and older official clients agree on the new version.
