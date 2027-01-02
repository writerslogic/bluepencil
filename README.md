<img src="https://raw.githubusercontent.com/writerslogic/bluepencil/main/assets/logo.png" alt="BluePencil logo" width="100" align="left" />

### BluePencil
Mechanical prose analysis that runs locally.

<br clear="left"/>

[![CI](https://img.shields.io/github/actions/workflow/status/writerslogic/bluepencil/ci.yml?branch=main&label=CI)](https://github.com/writerslogic/bluepencil/actions/workflows/ci.yml)
[![OpenSSF Scorecard](https://img.shields.io/ossf-scorecard/github.com/writerslogic/bluepencil)](https://securityscorecards.dev/viewer/?uri=github.com/writerslogic/bluepencil)
[![crates.io](https://img.shields.io/crates/v/bluepencil.svg)](https://crates.io/crates/bluepencil)
[![npm](https://img.shields.io/npm/v/bluepencil-node.svg)](https://www.npmjs.com/package/bluepencil-node)
[![License](https://img.shields.io/badge/license-AGPL--3.0-blue)](#license)

[CLI](#cli) • [Library](#library) • [Playground](https://writerslogic.github.io/bluepencil/) • [Guide](https://writerslogic.github.io/bluepencil/docs/introduction.html) • [Contributing](#contributing)

---

BluePencil, from **WritersLogic**, reports readability, repetition, rhythm, sentence openings, dialogue, passive voice, tense, surface POV, and configurable editorial observations.

## CLI

```sh
cargo install bluepencil
bluepencil report manuscript.md
bluepencil check manuscript.md --json
bluepencil agreement manuscript.md
```

## Library

```rust
use bluepencil::{Document, Format};

let document = Document::parse("draft.txt", "The river was cold.", Format::Plain);
assert_eq!(document.word_count(), 4);
```

Parse once, then pass the `Document` to functions in `analysis`. Spans are half-open UTF-8 byte ranges. Use `Document::mechanical` for local checks without extraction. With `graph`, use `Document::parse_by_chapter` for name and speech ranges or `Document::parse` for speaker attribution.

For an editor, keep an `AnalysisEngine` across edits. Request counts, sentence ranges, readability and repetition with `selected_measurements`. To share an existing Graph read, disable automatic extraction and use `expect_graph`, `supply_graph` and `clear_graph`. Check coverage before treating an empty finding list as a clean result.

| Feature | Adds |
| --- | --- |
| `cli` (default) | Command-line interface |
| `imports` | Document archive import |
| `graph` | Narrative Graph 0.12.3 names, spoken ranges, supported speakers and English part-of-speech tags |
| `graph-serde` | Serialized full, partial and names-and-dialogue inputs |
| `harper` | Optional English writing marks and spelling suggestions on Rust 1.96 or newer, independent of Graph |
| `lsp` | Language server: `cargo install bluepencil --no-default-features --features lsp` |
| `explain` | Provider-backed notes on mechanical findings |

Use `cargo add bluepencil --no-default-features` for the engine alone. From JavaScript, install [`bluepencil-node`](https://www.npmjs.com/package/bluepencil-node) (Node and browser). For retained sessions that follow edits, see the [library guide](https://writerslogic.github.io/bluepencil/docs/library.html).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Report vulnerabilities as described in [SECURITY.md](SECURITY.md).

## License

AGPL-3.0-only, or a commercial license for software not released under the AGPL: see [COMMERCIAL-LICENSE.md](COMMERCIAL-LICENSE.md) or write to licensing@writerslogic.com. Versions up to 0.5.0 were released under Apache-2.0. Bundled lexicon and browser asset notices remain alongside their data.

## Security

[Report vulnerabilities through the security policy.](SECURITY.md)
