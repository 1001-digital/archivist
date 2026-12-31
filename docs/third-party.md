# Third-party notices

The [Archivist license](../LICENSE) covers the project's own code. Third-party components retain their original terms. See [ARTWORK.md](../ARTWORK.md) for the website artwork and marks.

## What goes into a desktop package

[scripts/notices.py](../scripts/notices.py) assembles the flat `licenses/` directory in the Linux archives and the macOS app's `Contents/Resources/`. Keep that directory with the binaries. To inspect the notices independently of a release build, run these commands from the repository root.

```sh
cargo fetch --locked --target host-tuple
python3 -B scripts/test_notices.py
python3 scripts/notices.py .build/licenses
```

Only the fetch step needs network access. To review another architecture, substitute its Rust target triple for `host-tuple` in the fetch command and add `--target <triple>` to the last command. The script reads locked Cargo metadata and selects normal dependencies from the target's Cargo tree. It groups identical notices, preserves the upstream text and rejects missing notices and ambiguous package sources.

When updating dependencies, review license changes and nested assets as well as running the tests. The generator collects top-level notices plus explicitly reviewed exceptions. It cannot infer terms for new embedded assets or audit a prebuilt executable's own dependencies.

## Components and source

- [Rune](https://github.com/anomalyco/rune) uses the [MIT license](../assets/Rune-LICENSE). The generator also includes Rune's third-party notices, accessibility notices, SVG license and the OFL notices for its embedded Inter and IBM Plex Mono fonts from the locked checkout.
- [Lucide](https://lucide.dev/license) icons carry the [Lucide and Feather notices](../assets/icons/LICENSE).
- The package uses the [MIT option](../assets/kubo/LICENSE-MIT) for the unmodified [Kubo 0.43.2 executable](https://github.com/ipfs/kubo/releases/tag/v0.43.2). The pinned archive digests are in [scripts/kubo.sha256](../scripts/kubo.sha256).
- [option-ext 0.2.0](https://static.crates.io/crates/option-ext/option-ext-0.2.0.crate) is unmodified. Its MPL 2.0 license and source download link are included in `Rust-dependencies.txt`.
- The initial sync screen uses the website's bundled Newsreader font. Its [OFL notice](../web/fonts/newsreader-LICENSE.txt) ships in both desktop packages and web assets.

## Embedded 3D viewer

[model-viewer.min.js](../assets/model-viewer/model-viewer.min.js) matches the [@google/model-viewer 4.4.0 npm distribution](https://www.npmjs.com/package/@google/model-viewer/v/4.4.0). Its [Apache license](../assets/model-viewer/LICENSE) and [component notices](../assets/model-viewer/THIRD_PARTY_NOTICES.txt) ship together. When upgrading, inspect the package's `dist/model-viewer.min.js.map` and [upstream lockfile](https://github.com/google/model-viewer/blob/adc877c66f97e1498d8b19a8850976aee3d0197f/package-lock.json). Check the helper libraries under Three.js examples as well. The current bundle includes Lit, Three.js, gainmap-js, fflate, meshoptimizer, ktx-parse and zstddec with Zstandard. The notice file preserves license texts from the respective npm packages. Update the bundle digest in [the test](../scripts/test_notices.py) after reviewing the new notices.

## Rust archives without a license file

Some locked crates declare a license in their manifests but omit the full text from the published archive. The [supplements](../assets/rust) are matched by exact crate version.

- [const-str](https://github.com/Nugine/const-str/blob/a549b512ced97f5ec6569823dbce08916cd611f3/LICENSE) and [match-lookup](https://github.com/mriise/smol-base-x/blob/d524fb7c1e6ec08ca043f1f2011802791f010189/%20LICENSE) use their repository license texts at the revisions recorded in their crate archives.
- base256emoji, base45 and cid declare MIT. Their supplement includes the MIT terms, project links and the attributions supplied in the manifests and cid README.
- ethabi, ethereum-types, fixed-hash, primitive-types and uint use the Apache 2.0 option. The supplement includes the Parity Technologies source notices and Apache 2.0 text.
