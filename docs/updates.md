# Distributing and updating Archivist

**Proposed design.** Publish signed builds on a static HTTPS download site. Official direct installs check for updates, show what changed and let the user choose when to restart. Use Rune’s updater for macOS and Linux. A system package manager owns updates for any copy it installs.

For example, publishing `v1.2.0` would put the new packages on the download site. Someone running `1.1.0` would see the offer on their next check. Pushing a commit to `main` would have no effect on installed copies.

## What users see

1. Download Archivist for their OS and processor. On macOS, move **Archivist.app** into Applications. On Linux, choose **Install for me** to get a per-user installation and desktop entry. Existing builds need this one manual upgrade to acquire the updater.
2. On the second interactive launch, ask **Check for updates automatically?** Explain the daily check and make the setting reversible. Always offer **Check for updates** beside the installed version in **Settings → Updates** on eligible builds. This works independently of **Save connections**.
3. When a release is available, mark the settings gear and add a tray entry. Show the version, release notes, size, **Download update** and **Later**. Keep the current view open. After verification, offer **Restart and update** or **Later**. Closing a window never grants restart permission.
4. If work is active, explain what must finish. For example, “Pinning 2 of 4 items. You can restart when pinning finishes.” Keep the verified update ready. A later restart still requires a click.

Run checks off the UI thread. Spread daily checks with a small random delay and back off after failures. A manual check shows progress and the result inline. Disable background checks in development, offline, headless, test and helper processes. Fetch one shared feed without identifiers, addresses, CIDs, paths or node information. The host still sees ordinary network metadata, including the IP address.

## Distribution

The [release workflow](../.github/workflows/release.yml) already tests four builds, packages Kubo with each, verifies checksums and creates a GitHub Release on a version tag. The source repository is private. [GitHub Releases require repository read access](https://docs.github.com/en/repositories/releasing-projects-on-github/about-releases).

Keep GitHub as the internal release record. For public distribution, publish only approved binaries, licenses, checksums, curated release notes and update metadata to a separate static bucket behind a 1001-controlled HTTPS domain. Keep private commit history and GitHub credentials out of downloads. For a closed pilot, use authenticated downloads and manual installation until a public channel is approved.

| Example path under the download host | Purpose |
| --- | --- |
| `/archivist/` | Installation instructions and all four downloads |
| `/archivist/releases/1.2.0/` | Immutable packages and notes for that version |
| `/archivist/stable/latest.json` | Small, frequently revalidated index with signed targets |

### Who installs the update?

| Installation | Behavior |
| --- | --- |
| Official, writable macOS app | Replace the whole signed app bundle, including `ipfs`. |
| Official per-user Linux installation | Replace the managed directory under `~/.local/lib/archivist`, keeping the launcher path stable. |
| Portable archive, read-only location or unrecognized install | Offer **View downloads**. Never overwrite an arbitrary folder or request elevated privileges. |
| Future APT, Flatpak or other managed package | Show **Managed by your package manager**. Leave checks and installation to that manager. |

The conventional macOS option is [Sparkle](https://sparkle-project.org/documentation/customization/). Linux packages commonly update through [APT](https://manpages.debian.org/stable/apt/apt-secure.8.en.html) or [Flatpak](https://docs.flatpak.org/en/latest/using-flatpak.html). For Archivist’s direct builds, [`rune-update` at our pinned Rune revision](https://github.com/anomalyco/rune/tree/79f486732d8f0e331b8d553b360a0a2c7720dbeb/crates/rune-update) provides a shared feed reader, verification, staging, restart and recovery. This lets us keep one release process and one settings UI. Keep the download page usable independently.

## Release procedure

1. Tag a reviewed commit, for example `v1.2.0`. Use the normalized tag as the packaged version, including `VERSION`, the updater and a side-effect-free `archivist --version`. Preserve the numeric Mac bundle build number. Manual builds and prereleases never advance stable.
2. Extend [packaging](../scripts/package.sh). Sign the bundled executable and Mac app with Developer ID, enable hardened runtime, notarize, staple the ticket to the app and verify the final ZIP. Ad hoc signing remains for development. Follow [Apple’s notarization guidance](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution).
3. Keep the Linux tarball for first installs. Sign the checksum list and publish verification instructions with the release key fingerprint in a separate trusted location. Include `bin/archivist`, `bin/ipfs`, resources and licenses in the managed install and full `.tar.zst` update. Write Rune’s `install.json` receipt during installation. Verify the installer copies Kubo and preserves executable permissions. Keep install and profile paths disjoint, including custom `ARCHIVIST_HOME` paths.
4. Use Rune’s schema 1 manifest tools in a protected signing job. Sign each final target with an Ed25519 key held separately from the hosting credentials. Bind app, artifact, channel, increasing release sequence, version, platform, byte length and SHA-256. Embed the verification key in the app. Plan key rotation through a release trusted by the previous key.
5. Upload immutable artifacts first. Fetch and verify all four from the destination. Serialize promotion and reject a stale build before atomically replacing the stable index last. A failed build leaves the last working index available.

| Workflow build | Rune update target | Update payload |
| --- | --- | --- |
| `macos-arm64` | `darwin-aarch64` | ZIP |
| `macos-amd64` | `darwin-x86_64` | ZIP |
| `linux-arm64` | `linux-arm64-zst` | tar.zst |
| `linux-amd64` | `linux-x64-zst` | tar.zst |

Accept only newer stable versions and enforce Rune’s persisted sequence checks. Restrict downloads and redirects to approved HTTPS origins. Rune’s [target signatures](https://github.com/anomalyco/rune/blob/79f486732d8f0e331b8d553b360a0a2c7720dbeb/crates/rune-update/src/trust.rs) exclude notes, URLs and the required flag. Render bounded plain text and keep restart policy local. Verify the staged package, architecture and version before replacement. On macOS also check the expected signing team and bundle identifier.

## Safe restart and recovery

- **Before quitting**, check disk space, outstanding scans, imports, exports, pin writes and unsaved settings. Defer if another profile is running from the same installation. Block new work during handoff. Route the update through Rune’s quit consent and [Archivist shutdown](../src/app.rs). Wait for the old process and profile lock to clear before the replacement accesses the library. Stop only the app-owned daemon.
- **At launch**, verify the catalog, resolved files, library ownership tag and expected Kubo peer identity before resuming reconciliation. Preserve the active profile, pins, inline data, login settings and external node configuration. An unavailable external node must not block startup.
- **For the first release**, allow only backward-compatible SQLite, serialized catalog and Kubo formats. Keep [Kubo’s automatic migrations disabled](../src/kubo.rs). A format change needs its own tested migration and recovery path with a [WAL-safe SQLite backup](https://www.sqlite.org/backup.html) and an offline repository backup where applicable.
- **On failure**, keep the existing version on verification or staging errors. Restore the previous app and bundled Kubo together on failed startup. Stop retry loops and offer manual recovery. For a bad published release, withdraw the offer and issue a corrected higher version and sequence. Never silently downgrade a profile.

## Rollout

Start with two private test releases and throwaway profiles. Test all four targets, including interrupted downloads, bad signatures, stale feeds, wrong architecture, a busy pin batch, insufficient space, failed relaunch and successful rollback. Confirm the same library, peer ID, pinned contents and desktop launcher survive the upgrade.

Ship the download page and manual checks first. Enable in-app installation after those tests pass. Public distribution requires a chosen hostname, protected signing credentials and an explicit decision to make the binaries public.
