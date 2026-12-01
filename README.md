# BluePencil

<img align="left" width="96" src="assets/logo.png" alt="WritersLogic BluePencil logo">

Mechanical prose analysis from **WritersLogic**. Measure readability, repetition, rhythm, sentence openings, dialogue, passive voice, tense, surface POV, and configurable editorial observations. Analysis runs locally.

[Browser playground](https://writerslogic.github.io/bluepencil/) · [Guide](https://writerslogic.github.io/bluepencil/docs/introduction.html)

```sh
cargo install bluepencil
bluepencil report manuscript.md
bluepencil check manuscript.md --json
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
