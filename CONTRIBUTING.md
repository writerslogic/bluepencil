# Contributing and releasing

Use stable Rust with rustfmt and Clippy. `cargo fmt --all --check`, `cargo test --all-targets --features explain,lsp`, and `cargo clippy --all-targets --features explain,lsp -- -D warnings` cover the engine, CLI, and LSP. Check `cargo check --no-default-features` separately. Build the private Node and WASM adapters to verify consumer contracts; they are never crates.io publications.

Keep changes focused on mechanical prose analysis. Add regression cases for behavior changes, including Unicode offsets. Preserve lexicon provenance and browser asset licenses. Do not commit private manuscripts, caches, generated binaries, or internal reports.

## Release

The workspace version is authoritative; npm and VS Code versions must match it. This consolidation is 0.3.0 because crate names, features, extraction behavior, and developmental commands change. `tests/version_sync.rs` enforces synchronization.

Only an explicitly pushed version tag starts publication. Ordinary pushes run CI. Release Node builds all five declared targets, assembles one allowlisted tarball, installs that exact artifact on every supported target, records SHA-256, and publishes that same file using npm trusted publishing and provenance. Configure trusted publishing for `release-node.yml`; registry acceptance/ownership of `bluepencil` must be verified by the maintainer before creating the tag. A 404 does not prove permission to publish a name. The previous README records npm rejecting this name as too similar to an unrelated package; registry support may be required. Never claim unrelated names.

The Rust release publishes only the root `bluepencil` package through crates.io trusted publishing after tests. Private adapters are build artifacts. GitHub releases, CLI installers, Homebrew, VS Code, and the playground retain their respective workflows.

Do not publish during consolidation. After the unified Rust/npm replacements are published and installed successfully, migrate Narrative Lens from `bluepencil-core = "0.2"` to `bluepencil = { version = "0.3", default-features = false }` and update imports. StoryLogic must make the same change if it consumes core directly. No active consumer sessions were available during consolidation. Inspect downstream lockfiles before any yanking; preserve resolvable old versions. Deprecate npm `bluepencil-node` and its five platform packages only after migration. Never unpublish artifacts. Keep registry inventory and release evidence in the private Git handoff.
