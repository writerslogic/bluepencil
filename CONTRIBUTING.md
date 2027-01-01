# Contributing

Use stable Rust with rustfmt and Clippy. Before opening a pull request, run:

```sh
cargo fmt --all --check
cargo clippy --locked -p bluepencil --all-targets --all-features -- -D warnings
cargo nextest run --locked -p bluepencil --all-targets --all-features
cargo nextest run --locked -p bluepencil --no-default-features --lib --test library
cargo nextest run --locked -p bluepencil --no-default-features --features harper --lib --test library
cargo nextest run --locked -p bluepencil-web --lib
cargo test --locked -p bluepencil --all-features --doc
```

The Node and WASM adapters are private build artifacts, not crates.io publications. Build them to verify consumer contracts.

CI checks the core and the language server on Rust 1.89. Use Rust 1.96 or newer for the optional Harper integration. Check `deny.toml` when changing Harper. The exception for its ZIP dependency covers the unused weirpack reader only. Keep manuscript imports on ZIP 9 or newer.

Keep changes focused on mechanical prose analysis. Add regression cases for behavior changes, including Unicode offsets. Preserve lexicon provenance and browser asset licenses. Do not commit private manuscripts, caches, generated binaries, or internal reports.

## Licensing of contributions

This project is released under the AGPL-3.0 and also under commercial licenses; see [COMMERCIAL-LICENSE.md](COMMERCIAL-LICENSE.md). By submitting a contribution you license it to WritersLogic, Inc. under the Apache License 2.0, so it can be released under both, and you confirm you have the right to do so.

## Release

The workspace version is authoritative. The npm and VS Code versions must match it; `tests/cli/version_sync.rs` enforces this.

Only a pushed version tag starts publication. Ordinary pushes run CI.

- **crates.io:** publishes the root `bluepencil` package through trusted publishing after tests.
- **npm:** `release-node.yml` builds the five supported native targets, assembles one allowlisted tarball, installs that exact artifact on every target, records its SHA-256, and publishes the same file with trusted publishing and provenance. The package is `bluepencil-node`. Configure trusted publishing for it on npmjs.com with workflow `release-node.yml`.
- **GitHub release:** `release.yml` attaches the VS Code extension and generated notes. No per-platform archives or installers are built; the CLI installs with `cargo install bluepencil`.
- **VS Code Marketplace, playground:** each keeps its own workflow.

Before yanking any legacy crate, migrate Narrative Lens and WritersLogic to `bluepencil` and rerun their integration checks.
