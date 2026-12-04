# BluePencil

<img align="left" width="96" src="assets/logo.png" alt="WritersLogic BluePencil logo">

Mechanical prose analysis from **WritersLogic**. Measure readability, repetition, rhythm, sentence openings, dialogue, passive voice, tense, surface POV, and configurable editorial observations. Analysis runs locally.

[Browser playground](https://writerslogic.github.io/bluepencil/) · [Guide](https://writerslogic.github.io/bluepencil/docs/introduction.html)

```sh
cargo install bluepencil
bluepencil report manuscript.md
bluepencil check manuscript.md --json
bluepencil agreement manuscript.md
cargo add bluepencil --no-default-features
cargo install bluepencil --no-default-features --features lsp --bin bluepencil-lsp
```

```rust
use bluepencil::{Document, Format};
let document = Document::parse("draft.txt", "The river was cold.", Format::Plain);
assert_eq!(document.word_count(), 4);
```

The `bluepencil` library is the authoritative engine. `Document` owns source bytes, normalized prose, paragraphs, sentences, words, and source spans. Parse once and pass it to functions in `analysis`. Byte spans are UTF-8; `location` supplies editor positions.

With no default features the library excludes CLI, network, document archives, language servers, and native bindings. `cli` is the default; `imports` adds document import; `graph` uses the published Narrative Graph extraction engine; `lsp` adds the language server. Optional `explain` adds provider-backed notes on mechanical findings.

Narrative Graph extracts entities and dialogue. BluePencil measures. Narrative Lens interprets. WARM retrieves. StoryLogic orchestrates. No higher-order narrative reasoning belongs in this library. Graph-enabled consumers can pass an existing `Arc<narrative_graph::DocumentAnalysis>` to `Document::with_graph`; evidence must use the masked prose returned by `parse::parse`, with UTF-8 byte offsets. Without `graph`, only explicitly structured Fountain dialogue is available.

The next npm distribution is `bluepencil`, containing all five supported native targets in one tarball, CommonJS, ESM, TypeScript, and a browser WASM subpath. Registry acceptance of the canonical name must be confirmed before release; existing `bluepencil-node` installations remain supported until consumers migrate. See [contribution and release instructions](CONTRIBUTING.md).

Licensed under MIT OR Apache-2.0. Bundled lexicon and browser asset notices remain alongside their data.

For continuous analysis, retain an `AnalysisEngine`. `replace(base_revision, byte_span, replacement)` validates edits, returns immediate invalidations and offset relocations, and supersedes pending work. `advance` and native `advance_for` resume the same queue, prioritizing visible paragraphs before contextual and global checks. Selected diagnostics, depth, evidence extraction, source admission and estimated retained-memory budgets are caller-controlled. Apply deltas in sequence; use `(revision, sequence)` to reject stale responses. `snapshot` returns current findings and rule assessment states. An empty pending queue does not imply every selected rule was assessed: depth or missing evidence can leave rules unassessed.

Use half-open UTF-8 spans for edits and findings. Position helpers use one-based lines and UTF-16 columns. Replay removals, paragraph relocations, and additions in that order. A relocation applies to both the finding and its related span. Recover from a sequence gap with a snapshot. The Node worker can omit events from superseded requests.

With the `graph` feature, attach an `Arc<DocumentAnalysis>` from Narrative Graph using `set_evidence` and the revision used to produce it. Extract against the document's masked `prose` so byte spans align. Set `extract_evidence: false` to supply evidence explicitly. A source edit that changes the masked prose detaches the old evidence. BluePencil checks the revision and span bounds. The caller supplies the source association because Narrative Graph 0.3.1 carries no source identity in its result. Its extraction call runs synchronously in the evidence stage. The other queued diagnostic stages resume in bounded token or occurrence batches.

The engine interns normalized words, updates frequencies through edits, reuses exact paragraphs across moves, retains sentence-bounded n-gram occurrences, and propagates echo windows until context converges. Requested counts and readability use composable summaries updated through insertions and deletions. Plain text and syntax-free Markdown paragraph edits use local segmentation. Formatting changes conservatively rebuild the markup mask and reuse unchanged tokens. UTF-8/UTF-16 positions share an incrementally maintained sparse index. Native deadlines and cancellation are cooperative between work units; upstream extraction and whole-manuscript diagnostics can overrun one budget. For orchestrated applications, set `extract_evidence: false` and supply revision-matched Narrative Graph evidence through `set_evidence`.

Node's `AnalysisSession` runs on a dedicated worker; browser/editor workers can use the equivalent WASM session. The playground and LSP retain the same engine across edits. Existing stateless functions remain suitable for batch use. No performance target is established by these contracts; the deferred measurement harness is `cargo run --release --no-default-features --example performance -- 1000000 100 5` (add `--features graph` to include automatic extraction). Use a native allocation profiler alongside the harness for allocation volume.
