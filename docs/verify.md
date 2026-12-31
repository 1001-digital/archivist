# Verify an Archivist download

Start with the archive for your platform and the matching [GitHub release](https://github.com/1001-digital/archivist/releases). Save `SHA256SUMS`, `SHA256SUMS.sig`, and `archivist.pem` from that release in the same folder. Keep the original disk image, ZIP or tarball until verification finishes.

## 1. Check the release key

Use OpenSSL 3 or later. On macOS, `openssl version` may report LibreSSL. If you have Homebrew OpenSSL, run `export PATH="$(brew --prefix openssl@3)/bin:$PATH"` in your terminal first.

```sh
openssl pkey -pubin -in archivist.pem -outform DER | openssl dgst -sha256
```

Compare the result with the [fingerprint on the Archivist website](https://archivist.1001.digital/release-key.txt) and the fingerprint below. The repository also contains the [public verification key](archivist.pem).

```text
6e3765a2bbb2d61da4bf3f45c11969f033eb1198377c9f2080b45de8613b7ad7
```

## 2. Verify the signed checksum list

```sh
openssl pkeyutl -verify -rawin -pubin -inkey archivist.pem -sigfile SHA256SUMS.sig -in SHA256SUMS
```

Continue only if OpenSSL reports that the signature was verified successfully.

## 3. Check your archive

Choose the exact filename you downloaded.

| Platform | Filename |
| --- | --- |
| Mac with Apple silicon | `archivist-macos-arm64.dmg` |
| Mac with Intel | `archivist-macos-amd64.dmg` |
| Linux on Intel or AMD | `archivist-linux-amd64.tar.gz` |
| Linux on ARM64 | `archivist-linux-arm64.tar.gz` |

For releases that shipped only ZIPs on macOS, use the matching `.zip` filename. For example, to verify the Apple silicon DMG, run these commands in the download folder.

```sh
file=archivist-macos-arm64.dmg
awk -v file="$file" '$2 == file' SHA256SUMS | shasum -a 256 -c -
```

On Linux you can substitute `sha256sum -c -` for `shasum -a 256 -c -`. Confirm that the exact filename is followed by `OK`. If a check fails, leave the file unopened and [report the problem](../SECURITY.md).

Official Mac builds also carry a Developer ID signature and Apple notarization. Leave Gatekeeper enabled. Installed apps verify in-app updates against the public key embedded in the running version.
