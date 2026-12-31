# Contributing to Archivist

Start with the [build instructions](README.md) for your platform. Rust and the pinned Rune revision are shared between the app and its release tools.

Run these checks before opening a pull request.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
scripts/kubo.sh
ARCHIVIST_KUBO="$PWD/.build/kubo/ipfs" cargo test --locked -- --include-ignored --skip example_metadata
node --test scripts/site/*.test.mjs
```

The test command includes local Kubo integration tests and skips live examples that depend on third-party hosts. For manual tests, use a temporary profile with `ARCHIVIST_HOME` and set `ARCHIVIST_OFFLINE=1` when testing offline.

Describe the behavior you changed, the platforms you exercised, and any remaining limitations. For interface changes, include a screenshot with sample data. Keep personal collections, API keys, and signing files out of commits. Report security issues [privately](SECURITY.md).
