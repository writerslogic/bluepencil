# Contributing

Use stable Rust with rustfmt and Clippy. Before opening a pull request, run:

```sh
cargo fmt --all --check
cargo clippy --all-targets --features explain,lsp -- -D warnings
cargo test --all-targets --features explain,lsp
cargo check --no-default-features
```

The Node and WASM adapters are private build artifacts, not crates.io publications. Build them to verify consumer contracts.

Keep changes focused on mechanical prose analysis. Add regression cases for behavior changes, including Unicode offsets. Preserve lexicon provenance and browser asset licenses. Do not commit private manuscripts, caches, generated binaries, or internal reports.

## Release

The workspace version is authoritative. The npm and VS Code versions must match it; `tests/version_sync.rs` enforces this.

Only a pushed version tag starts publication. Ordinary pushes run CI.

- **crates.io:** publishes the root `bluepencil` package through trusted publishing after tests.
- **npm:** `release-node.yml` builds the five supported native targets, assembles one allowlisted tarball, installs that exact artifact on every target, records its SHA-256, and publishes the same file with trusted publishing and provenance. Configure trusted publishing for `release-node.yml`, and confirm the maintainer owns the npm package name before tagging.
- **GitHub releases, CLI installers, Homebrew, VS Code, playground:** each keeps its own workflow.

Before deprecating `bluepencil-node` or yanking any legacy crate, migrate the downstream consumers (Narrative Lens, StoryLogic) to `bluepencil` and rerun their integration checks. npm has previously rejected the name `bluepencil` as too similar to an unrelated package, so verify registry acceptance before tagging.
