# Archivist

A native Ethereum art browser for macOS and Linux. Enter an Ethereum address or a simple `.eth` name to browse public ERC-721 and ERC-1155 holdings. No wallet connection, signature, or API key is required to get started.

![Collections view with generated sample art](docs/collections.png)

Archivist is a separate app derived from [IPFS Desktop](https://github.com/1001-digital/ipfs-app/tree/cdd90c0). It has its own data directory, database, and [Kubo](https://github.com/ipfs/kubo) identity. The interface uses Rust and [Rune](https://github.com/anomalyco/rune). Artwork playback uses system WebKit.

## Browse

Open **Archivist.app** on macOS. Local builds are ad hoc signed and unnotarized. On Linux, extract the package and run `./archivist` with `ipfs` beside it. Run `./install-desktop-entry.sh` to add a launcher for that folder.

1. Enter an address or ENS name and choose **Browse**. Collections appear as the account is indexed. The status bar shows progress and lets you stop the scan. Use **+** or the primary shortcut modifier with N to add another account.
2. Choose a collection to open its gallery. The **Gallery** tab shows all visible works for the selected account. Use the magnifier to search by title, collection, token ID, contract or resolved CID.
3. Open an artwork and use the arrows to step through the gallery. If a token includes both an image and an animation, you can switch between them. The viewer can pop out into a separate window. Escape takes you back.
4. Use the account menu to switch accounts or see the complete archive. Refresh a saved account to update ownership, retry unavailable metadata and discover new versions. The archive retains previously saved works after a sale. Refresh checks the originally resolved address. Enter the ENS name again to resolve its current owner.

The menu beside a collection applies across all saved accounts. Collections are identified by contract address, including when names match.

- **Hide collection** removes the collection from browsing and keeps its pins. Choose **Manage → Show** to bring it back.
- **Remove** deletes all versions of that collection from the library and releases pins used only by those entries. It excludes the contract from future imports. Choose **Manage → Allow import** and refresh the account to bring it back. This does not affect ownership on Ethereum.

## Artwork and storage

| Source | Behavior |
| --- | --- |
| Onchain | Reads JSON data URIs, embedded images, raw SVG image data and HTML. Embedded bytes are saved locally by content hash. |
| IPFS | Resolves immutable CIDs, paths and gateway URLs through Kubo. Automatically queues metadata, media, nested IPFS references and companion directories for HTML and glTF. |
| Arweave | Resolves `ar://` and `arweave://` transaction IDs through `arweave.net`. Also accepts gateway URLs. |
| Web | Fetches public HTTP and HTTPS metadata. Resolves relative media URLs. Loads previews and full works on demand. |

Archivist reads token metadata for the whole account. An item without readable media stays in its collection. A mixed-source token can have web playback and local IPFS pins. Arweave and web media need their hosts to be available. They are never submitted to Kubo as CIDs. An IPFS pin does not guarantee offline playback of every external dependency.

**Activity** lists only works with IPFS jobs. Use it to pause, resume, retry, or remove an entry. **Files** lists local files, directories and independent pins. Inspect JSON, copy CIDs or save a file to Downloads. The pin control in Files also accepts a contract address for a manual import, including decimal token IDs and ranges. Manual imports have a review step.

The bundled node runs on loopback. An optional additional Kubo API such as `http://127.0.0.1:5001` can be set in **… → Settings**. Managed pins sync between connected nodes. The worker retries unavailable files, repairs missing managed pins and preserves unrelated pins. Closing the window keeps the node running when the tray is available. Quit Archivist to stop the bundled node.

Use **Settings → Open data folder** to find `library.sqlite`, the `inline/` cache and the `kubo/` repository. Back them up with the app stopped. Protect the node identity and credentials in any saved RPC URL. Removing entries may leave cached bytes on disk. Unpinning makes unused IPFS blocks eligible for later garbage collection.

## Network and coverage

- Account discovery uses the paginated EVM.NOW index, with a fallback to transfer logs and ownership checks. Ethereum calls use the configured mainnet RPC, initially `https://ethereum-rpc.publicnode.com`. Providers may restrict historical queries. Index coverage, contract support, missing transfer events, unavailable hosts and peer availability can affect results. ENS support covers simple ASCII `.eth` names with onchain address resolution.
- EVM.NOW and your RPC provider receive lookup requests. Metadata and media hosts can see your IP address. IPFS peers may observe requests and retrieve pinned content. Account imports include unsolicited tokens. Treat artwork and links as untrusted.
- Web downloads use standard ports, validate each redirect and filter non-public socket addresses. Executable art runs in an ephemeral WebKit view on a private loopback origin. Scripts cannot load external resources by default. Allowing HTTPS restarts the current work for that session. Playback settings are separate from discovery and fetching the primary media.
- Metadata reads are limited to 8 MiB, thumbnails to 16 MiB and web playback to 128 MiB. IPFS supports byte-range playback of large media. HTML and companion files are limited to 64 MiB each. Image, audio, video and WebGL support depend on the platform. Pure Wayland uses a separate GTK artwork window.

## Build and verify

Use Rust 1.99 or later, Git, curl, a C/C++ toolchain, CMake, Perl with shasum and pkg-config. On macOS install Xcode command line tools. On Debian 12 install the Linux dependencies with

```sh
sudo apt install build-essential cmake pkg-config git curl perl libwebkit2gtk-4.1-dev \
  libxkbcommon-dev libxkbcommon-x11-0 libfontconfig1-dev mesa-vulkan-drivers \
  gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav
```

```sh
scripts/kubo.sh
cargo run --locked
scripts/package.sh
```

The Kubo script verifies a pinned release for macOS or Linux on arm64 or amd64. Packaging writes to `dist/`. The [release workflow](.github/workflows/release.yml) builds all four targets on semantic version tags. Manual workflow runs build artifacts without publishing a release.

```sh
cargo fmt --check
cargo clippy --locked --all-features --all-targets -- -D warnings
cargo test --locked
cargo test --locked -- --include-ignored --skip example_metadata
cargo test --locked example_metadata -- --ignored
cargo build --locked --features smoke,snapshots
scripts/smoke.sh
target/debug/archivist --scene collections --snap collections.png --at 0.6 --settle
```

Ignored offline tests require Kubo and use temporary repositories. The separate example tests contact live Ethereum, EVM.NOW, IPFS and Arweave services. The viewer smoke test requires a desktop and uses an isolated offline profile. Snapshot scenes use generated sample works.

| Environment variable | Purpose |
| --- | --- |
| `ARCHIVIST_HOME` | Select a separate data directory. |
| `ARCHIVIST_KUBO` | Select a Kubo binary. |
| `ARCHIVIST_OFFLINE` | Start bundled Kubo offline for testing. Ethereum and web access are separate. |
| `ARCHIVIST_WAYLAND` | Keep Wayland when XWayland is also available. |
| `ETH_RPC_URL` | Set the initial mainnet endpoint for a new profile. |
| `EVMNOW_API_KEY` | Supply an optional index key for the session. |

Rune is pinned in Cargo.toml. Notices for the bundled Lucide icons, model-viewer, Kubo and Rune are under `assets/`.
