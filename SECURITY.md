# Security

Report security issues through [GitHub private vulnerability reporting](https://github.com/1001-digital/archivist/security/advisories/new). Include the Archivist version, operating system, installation method, and a minimal example using public or synthetic data. Keep credentials, private IPFS keys, and personal library data out of reports.

## What to expect

- Archivist reads public Ethereum data. It never needs a seed phrase, private wallet key, or transaction signature.
- The bundled IPFS node is a network service. Anyone with a content identifier may request pinned files while the node is online. Unpinning cannot recall other copies.
- Artwork can include interactive content. Keep the system WebKit runtime and your operating system up to date. Review network access from the artwork viewer.
- Official builds verify updates against the release key in the installed app. Checks are opt-in. A local build, a portable folder, or an installation managed by another package manager may require manual updates.

Use the [release guide](docs/release.md) to verify a download. Report unexpected signing keys or a failed verification before opening the package.
