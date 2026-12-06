# BluePencil

<p align="center"><img src="https://raw.githubusercontent.com/writerslogic/bluepencil/main/assets/logo.png" width="96" alt="WritersLogic BluePencil logo"></p>

Mechanical prose analysis from **WritersLogic**: readability, repetition, rhythm, sentence openings, dialogue, passive voice, tense, surface POV, and configurable editorial observations. Analysis runs locally.

[Browser playground](https://writerslogic.github.io/bluepencil/) · [Guide](https://writerslogic.github.io/bluepencil/docs/introduction.html)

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

Parse once, then pass the `Document` to functions in `analysis`. Spans are UTF-8 byte ranges; `location` converts them to editor positions.

| Feature | Adds |
| --- | --- |
| `cli` (default) | Command-line interface |
| `imports` | Document archive import |
| `graph` | Narrative Graph entity and dialogue extraction |
| `lsp` | Language server: `cargo install bluepencil --no-default-features --features lsp` |
| `explain` | Provider-backed notes on mechanical findings |

Use `cargo add bluepencil --no-default-features` for the engine alone. From JavaScript, install [`bluepencil-node`](https://www.npmjs.com/package/bluepencil-node) (Node and browser). For retained sessions that follow edits, see the [library guide](https://writerslogic.github.io/bluepencil/docs/library.html).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Report vulnerabilities as described in [SECURITY.md](SECURITY.md).

## License

MIT OR Apache-2.0. Bundled lexicon and browser asset notices remain alongside their data.
