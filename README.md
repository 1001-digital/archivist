# Archivist

Preserve digital art on your own IPFS node. Archivist is an open-source desktop app for macOS and Linux. Enter an Ethereum address or a simple `.eth` name to browse public ERC-721 and ERC-1155 holdings and pin available IPFS files locally. No wallet connection, signature, or API key is required to get started.

![Collections view with generated sample art](docs/collections.png)

Archivist builds on 1001.digital’s earlier IPFS desktop app. It has its own data directory, database, and [Kubo](https://github.com/ipfs/kubo) identity. The interface uses Rust and [Rune](https://github.com/anomalyco/rune). Artwork playback uses system WebKit.

[Downloads](https://archivist.1001.digital/#install) · [Website deployment](docs/website.md) · [Release guide](docs/release.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

Archivist’s original source code is available under the [MIT license](LICENSE). See the [artwork rights notice](ARTWORK.md) and [third-party notices](docs/third-party.md) for images, marks, fonts, and bundled dependencies.

## Install

The [Mac downloads](https://archivist.1001.digital/#macos) require macOS 13 or later. For the [Linux downloads](https://archivist.1001.digital/#linux), use a desktop distribution with glibc 2.39 or later and the WebKitGTK 4.1 runtime, such as Ubuntu 24.04. On older distributions such as Debian 12, [build from source](#build-and-verify) to link against your system libraries.

On macOS, open the disk image and drag **Archivist** onto **Applications**. Eject the disk image and open Archivist from Applications. For older ZIP downloads, unzip the app first. Local builds are ad hoc signed and unnotarized.

On Linux, extract the package and run `./install-for-me.sh` to install for your user and add a launcher. To keep it portable, run `./archivist` with `ipfs` beside it. The optional `./install-desktop-entry.sh` adds a launcher for that folder.

## Browse

1. Enter an address or ENS name and choose **Browse**. On your first sync, choose **Skip to library** or press Escape to browse while Archivist keeps working. **Show progress** in the status bar brings the loader back. **Stop** cancels the scan. Use **+ → Wallet** to add another account.
2. Choose a collection to open its gallery. The **Gallery** tab shows all visible works for the selected account. Use the magnifier to search by title, collection, token ID, contract or resolved CID.
3. Open an artwork and use the arrows to step through the gallery. If a token includes both an image and an animation, you can switch between them. Use **Expand artwork** to fill the current window. Choose the inward arrows at the top right or press Escape to restore the details. **Detach artwork** opens a separate viewer that follows your gallery selection. The **…** beside the title opens artwork options, including the full contract and token ID. Select the **Playback** row to review network access.
4. Use **All sources** to switch between wallets, pinned contracts and the complete archive. Refresh a saved account to update ownership and retry unavailable metadata. The archive retains previously saved works after a sale. Refresh checks the originally resolved address. Enter the ENS name again to resolve its current owner.

**Refresh** in the source menu reuses a complete account check for five minutes, including after a restart. After that it checks ownership and fetches metadata for new or incomplete works and tokens whose indexed URI changed. The first check of an older library uses saved artwork and records the current indexed URIs for future comparisons.

In Collections, Gallery, or Stats, click the refresh icon beside the selected account to open **Refresh options**. **Check now** skips the five-minute wait. **Force refresh** also rereads metadata for every included token. Use it for changes behind the same URL or when the index has no URI. These actions cover the account regardless of search filters. Removed collections stay excluded.

Hide and Remove apply across all sources. Collections are identified by contract address, including when names match.

- **Hide collection** removes the collection from browsing and keeps its pins. Choose **Manage → Show** to bring it back.
- **Remove** deletes all versions of that collection from the library and releases pins used only by those entries. It excludes the contract from future imports. Choose **Manage → Allow import** and refresh the account to bring it back. This does not affect ownership on Ethereum.

### Pin art without owning it

Choose **+ → Collection** and enter an Ethereum mainnet contract address. No wallet connection is needed. [View the contract form](docs/images/pin-contract.png).

- Leave **Token IDs** empty to review the contract. **Pin & sync collection** starts discovery in the background. Archivist checks for new mints on launch and every 24 hours while running. Future mints can increase storage use.
- Enter a single decimal ID, a list or ranges such as `42, 118, 200-250` to review only those works. Individual pins stay independent of collection sync and wallet ownership.

Use **All sources** to see each work once. Choose **All pinned artworks** or a specific pinned contract to narrow the view. Older manual imports keep their saved works. Choose **Manage → Sync entire collection** beside an import to opt in.

In **Activity**, check discovery and pin progress or retry a failed scan. Discovery depends on contract and index coverage. An external file can still require its original host. **Pause sync** keeps archived works and stops discovery until you resume. **Manage → Unpin collection** releases only works no longer needed by wallets or individual pins. IPFS files shared with other works or independent pins remain saved.

### Keyboard and navigation

Use Command on macOS and Ctrl on Linux for the shortcuts below.

| Action | Shortcut |
| --- | --- |
| Search the library | Command/Ctrl + F or K |
| Add an account | Command/Ctrl + N |
| Open Settings | Command/Ctrl + comma |
| Move between controls | Tab or Shift + Tab |
| Change tabs when the tab strip has focus | Left or Right |
| Step through artworks in the viewer | Left or Right |
| Toggle full screen in the detached viewer | Command/Ctrl + F |
| Restore an expanded view, close a dialog or go back | Escape |

Close the detached window or press Command/Ctrl + W to return the artwork to the main window. Escape exits full screen first, then returns the artwork to the main window.

In **Files**, select **Name** to reverse the sort order. Gallery keeps its own sort order. Click a file once to inspect it, or use the arrow keys and press Return. In **Stats**, use the arrow keys to reach a collection or an underlined count and press Return to open it.

## Pin a local file or folder

1. In **Files**, select **Pin…** and then **Choose files and folders…**. Select any mix of files and folders together, or drag them into **Files**. You don’t need an Ethereum account.
2. Review the selection and confirm once for the whole batch. **IPFS is public.** Anyone with a content ID (CID) can download the data and keep copies after you unpin it. Folders include nested files and their names. Use **Back** to change a picker selection or **Cancel** to dismiss a drop without adding anything to IPFS.
3. Archivist adds each item as a separate pin at the top level, even when you drop it inside an open folder. **Stop** leaves completed items in place. If an import fails, fix the problem and retry the remaining items.
4. Open an item in **Files** to copy its CID. For a folder, use the copy button beside its name. Check **Activity** for pin and sync status or to remove a pin.

Each pin saves a snapshot on the bundled node and syncs to connected nodes. You can move or delete the original. Pin again after edits to save a new snapshot. Identical content reuses the same pin. Removing a pin leaves the original and any copies held by others intact.

Folder imports include empty directories and skip entries whose names start with a dot. Choose regular files and folders without symbolic links or special files. Keep the selection separate from the Archivist data folder.

## Artwork and storage

| Source | Behavior |
| --- | --- |
| Onchain | Reads JSON data URIs, embedded images, raw SVG image data and HTML. Embedded bytes are saved locally by content hash. |
| IPFS | Resolves immutable CIDs, paths and gateway URLs through Kubo. Automatically queues metadata, media, nested IPFS references and companion directories for HTML and glTF. |
| Arweave | Resolves `ar://` and `arweave://` transaction IDs through `arweave.net`. Also accepts gateway URLs. |
| Web | Fetches public HTTP and HTTPS metadata. Resolves relative media URLs. Loads previews and full works on demand. |

Archivist reads token metadata for the whole account. An item without readable media stays in its collection. A mixed-source token can have web playback and local IPFS pins. Arweave and web media need their hosts to be available. They are never submitted to Kubo as CIDs. An IPFS pin does not guarantee offline playback of every external dependency.

**Stats** counts the latest visible version of each token for the selected account and search. Each work counts once by primary media source (animation first, then image). Broken means metadata was unavailable or unreadable, or it contained no supported media. Pending includes unresolved tokens and IPFS metadata waiting for a second attempt. If that attempt fails, the work moves to Broken under “IPFS metadata unavailable.” Archivist keeps trying to pin the metadata in the background and automatically restores the work when it becomes available. Stats uses saved data and does not test live links. Select a summary count or source bar to browse matching works. Select a count in a collection row to narrow the results to that collection. Use **Clear** to remove the category filter or **Stats** to return to the breakdown.

**Broken** shows the last known reason on each card. In **Stats → Broken by reason**, choose **Retry** beside a reason to retry that group across all pages. Select the reason itself to inspect the works first. A work leaves that group when it recovers or its reported reason changes. Choose **Retry metadata** on a card or in the viewer to fetch that token again. **Retry all broken** on Stats or in a Broken gallery includes all pages within the current account, search and collection filters. Retries use the contract’s current token URI and do not rescan ownership. Stop a running batch from the status bar. Completed batches are saved.

**Activity** shows collection scans, preservation counts and IPFS jobs. Use it to pause, resume, retry, or remove an entry. **Files** lists local files, directories and independent pins. Inspect JSON, copy CIDs or save a file to Downloads. **Expand HTML** enlarges a running preview without restarting it. Escape restores the preview, then returns to the file details on the next press. **Pin…** in Files also accepts a contract address for a manual import, including decimal token IDs and ranges. Manual imports have a review step.

Archivist runs its own local Kubo node. Under **Settings → IPFS nodes → Add node**, connect additional local or remote nodes to keep more copies of your pins. Remote connections require HTTPS. You can use a bearer token, Basic Auth or a custom API key. Archivist saves node credentials in the system keychain. See [Connect a Kubo node](docs/nodes.md) for private networks, access permissions and troubleshooting.

Choose **Save node** to apply node edits. The sync switches take effect immediately. Archivist retries unavailable files, repairs missing managed pins and preserves unrelated pins. Closing the window keeps the node running when the tray is available. Quit Archivist to stop the bundled node.

Use **Settings → Open data folder** to find `library.sqlite`, the `inline/` cache and the `kubo/` repository. Back them up with the app stopped. Protect the node identity and credentials in any saved RPC URL. Removing entries may leave cached bytes on disk. Unpinning makes unused IPFS blocks eligible for later garbage collection.

## Network and coverage

- Archivist queries EVM.NOW directly for account holdings. By default, the [Archivist relay](docs/ethereum.md) forwards collection lookups and read-only Ethereum calls to EVM.NOW. The relay can see your IP address and the public addresses or calls you look up. If the shared RPC is unavailable, Archivist can use PublicNode for that lookup. If the index is incomplete, Archivist can scan transfer logs and check ownership.
- Choose **RPC settings** on the welcome screen to set your own mainnet RPC URL or EVM.NOW RPC key before your first lookup. You can also use **Settings → Ethereum connections**. Changes made during a sync apply to the next lookup. Archivist saves the full URL locally. A separate EVM.NOW API key for collection discovery lasts for the session. Each override bypasses the relay for that service. Clear a field and save to restore its default.
- Providers may restrict historical queries. Index coverage, contract support, missing transfer events, unavailable hosts and peer availability can affect results. Account lookup supports simple ASCII `.eth` names with onchain address resolution. For NFTs held directly on the ENS .eth registrar, Archivist loads names and artwork from `metadata.ens.domains`.
- Metadata and media hosts can see your IP address. IPFS peers may observe requests and retrieve pinned content. Account imports include unsolicited tokens. Treat artwork and links as untrusted.
- Web downloads use standard ports, validate each redirect and filter non-public socket addresses. Executable art runs in an ephemeral WebKit view on a private loopback origin.
- Animations allow HTTPS from the start. Under **Playback**, **Isolated · No outside requests yet** describes activity observed in this session. The first detected external HTTPS request changes the hint to **Not isolated** without restarting playback. Other sites can see your IP address when contacted. Choose **Playback → Block HTTPS** to prevent external requests for the rest of the session. Manually changing permissions reloads the artwork. Still images and standalone HTML previews start with HTTPS blocked. Playback permissions are separate from discovery and fetching the primary media.
- Metadata reads are limited to 8 MiB, thumbnails to 16 MiB and web playback to 128 MiB. On macOS, the app can also make previews from local IPFS PNGs up to 160 MiB and 64 megapixels, and MP4s up to 32 MiB. IPFS supports byte-range playback of large media. HTML and companion files are limited to 64 MiB each. Image, audio, video and WebGL support depend on the platform. Pure Wayland uses a separate GTK artwork window.

## Build and verify

Use Rust 1.99 or later, Git, curl, a C/C++ toolchain, CMake, Perl with shasum and pkg-config. On macOS install Xcode command line tools. Building the Mac installer requires Python 3.11 or newer. Set `PYTHON` to its path if `python3` is older. The packaging script installs [pinned disk image tools](scripts/release/dmg-requirements.txt) in `.build/dmg/` on first use.

On Debian 12 install the Linux dependencies with

```sh
sudo apt install build-essential cmake pkg-config git curl perl zstd libwebkit2gtk-4.1-dev \
  libdbus-1-dev libxkbcommon-dev libxkbcommon-x11-0 libfontconfig1-dev mesa-vulkan-drivers \
  gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav
```

```sh
scripts/kubo.sh
cargo run --locked
scripts/package.sh
```

The Kubo script verifies a pinned release for macOS or Linux on arm64 or amd64. Packaging writes to `dist/`. The [release workflow](.github/workflows/release.yml) builds all four targets on semantic version tags. Manual workflow runs build artifacts without publishing a release.

Official macOS and per-user Linux installs support [signed Rune updates](docs/updates.md). In **Settings → Updates**, check manually or opt in to daily checks. Archivist asks before downloading and again before restarting. Older copies need one manual upgrade to an official build. Portable copies, development builds and internal previews require manual replacement.

Local builds never contact the update service. Stable releases require a signed, protected version tag and trusted signing credentials. See the [release guide](docs/release.md).

```sh
cargo fmt --check
cargo clippy --locked --all-features --all-targets -- -D warnings
cargo test --locked
cargo test --locked -- --include-ignored --skip example_metadata
cargo test --locked example_metadata -- --ignored
cargo build --locked --features smoke,snapshots
scripts/smoke.sh
target/debug/archivist --scene collections --theme light --size 1120x820 --scale 2 --snap docs/collections.png --at 0.6 --settle
```

Ignored offline tests use temporary Kubo repositories. The local HTTPS test also uses Python 3 and the OpenSSL command-line tools. The separate example tests contact live Ethereum, EVM.NOW, IPFS and Arweave services. The viewer smoke test requires a desktop and uses an isolated offline profile. Snapshot scenes use generated sample works.

| Environment variable | Purpose |
| --- | --- |
| `ARCHIVIST_HOME` | Select a separate data directory. |
| `ARCHIVIST_KUBO` | Select a Kubo binary. |
| `ARCHIVIST_OFFLINE` | Start bundled Kubo offline and skip automatic collection and update checks. Manual Ethereum and web requests still use the network. |
| `ARCHIVIST_WAYLAND` | Keep Wayland when XWayland is also available. |
| `ETH_RPC_URL` | Set the initial mainnet RPC URL for a new profile. Use the full endpoint URL here. |
| `EVMNOW_API_KEY` | Supply a personal EVM.NOW collection API key for this session. |

Rune is pinned in Cargo.toml. Notices for the bundled Lucide icons, model-viewer, Kubo and Rune are under `assets/`.
