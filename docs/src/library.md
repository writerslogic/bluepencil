# Library and incremental sessions

The `bluepencil` crate is the analysis engine. `Document` owns the source bytes, normalized prose, paragraphs, sentences, words, and spans. Parse once and pass it to functions in `analysis`. Spans are half-open UTF-8 byte ranges; position helpers use one-based lines and UTF-16 columns.

Without default features the library excludes the CLI, network access, document archives, language servers, and native bindings. See the [feature table](https://github.com/writerslogic/bluepencil#library).

## Narrative Graph evidence

Narrative Graph extracts entities and dialogue; BluePencil measures. With the `graph` feature, pass an existing `Arc<narrative_graph::DocumentAnalysis>` to `Document::with_graph`. Evidence must be extracted from the masked prose returned by `parse::parse`, using UTF-8 byte offsets. Without `graph`, only explicitly structured Fountain dialogue is available.

## Word lists and rules

`Lexicons` holds the built-in lists. `extend` on `PhraseSet`, `Cliches`, `Filters` and `Hedges` reads each entry as a [pattern](lexicons.md#phrase-syntax). For phrases typed by a writer, use `extend_literal`, or `PhraseSet::from_literal` for a new set: no character has a special meaning, so `really?` matches the word and its question mark. Punctuation before the first word is dropped. Case, apostrophes, hyphens, and dashes still match loosely, and only whole words match. An entry without a letter or digit is an error.

`TagLexicon::speech_register` says whether a word is a speech verb, and how marked it is. It accepts every form of a listed verb ("whisper", "whispering") and listed phrases ("chimed in"), and returns `None` for anything else.

`Diagnostic::rules` lists the rule names that a check can report. Every rule belongs to exactly one check.

## Style measures and typical ranges

`stylometry::measure` takes whole documents. `stylometry::measure_paragraphs` takes a run of one document's paragraphs, so the document is parsed once and the work grows with the run alone:

```rust
use bluepencil::analysis::stylometry::{Place, TYPICAL, measure_paragraphs, value};

let style = measure_paragraphs(&doc, &doc.paragraphs[first..=last], &lexicons);
for range in TYPICAL {
    if range.place(&style) == Some(Place::Above) {
        println!("{} is high: {:?}", range.measure, value(&style, range.measure));
    }
}
```

`TYPICAL` holds the 5th percentile, median, and 95th percentile of 28 measures in published novels, and the words each needs before a comparison means anything. `place` returns `None` for a shorter text. Most measures need 200 words or more, and a paragraph of fiction is usually shorter, so to judge a paragraph, widen the run around it until it is long enough. `stylometry::passages` splits a document into runs of about a given number of words.

The novels date from 1813 to 1926, and one author can lie outside a range for most of a book. See [how the ranges were measured](quality.md#typical-ranges-in-published-fiction) before showing a writer that a value is unusual.

## Retained sessions

For continuous analysis, retain an `AnalysisEngine`.

- `replace(base_revision, byte_span, replacement)` validates the edit, returns immediate invalidations and offset relocations, and supersedes pending work.
- `advance` and native `advance_for` resume the queue, assessing visible paragraphs before contextual and global checks.
- `snapshot` returns current findings and rule assessment states. An empty queue does not mean every selected rule was assessed: depth, missing evidence or the prose's `language` can leave rules unassessed. In a language other than English only rhythm and starters are assessed, plus echoes and repeated phrases in the languages with a bundled stop word list (Spanish, French, German, Portuguese, Italian, Dutch, Swedish, Russian, Indonesian), where every word weighs the same as an echo because there is no frequency table for them, and in Chinese, Japanese, Thai, Lao, Khmer and Burmese, which put no spaces between words, none are.
- Apply deltas in sequence. Use `(revision, sequence)` to reject stale responses and recover from a gap with a snapshot.
- Replay removals, paragraph relocations, and additions in that order. A relocation applies to both the finding and its related span.

Diagnostics, depth, evidence extraction, source admission, and the retained-memory budget are caller-controlled.

With `graph`, attach evidence using `set_evidence` and the revision that produced it. Extract against the document's masked `prose`. Set `extract_evidence: false` to supply evidence explicitly. A source edit that changes the masked prose detaches the old evidence. BluePencil checks the revision and span bounds; the caller supplies the source association because Narrative Graph results carry no source identity. Extraction runs synchronously in the evidence stage. Narrative Graph 0.6 takes at most 1 MiB of text at once, so BluePencil reads names and dialogue from a longer document in parts: `Document::graph` stays empty, `Document::graph_error` holds the reason, and `Document::has_evidence` is true. Other stages resume in bounded token or occurrence batches.

## How updates stay cheap

- Normalized words are interned and frequencies update through edits.
- Exact paragraphs are reused across moves, and sentence-bounded n-gram occurrences are retained.
- Echo windows propagate until context converges.
- Counts and readability use composable summaries updated through insertions and deletions.
- Plain text and syntax-free Markdown paragraph edits use local segmentation. Formatting changes rebuild the markup mask conservatively and reuse unchanged tokens.
- UTF-8 and UTF-16 positions share an incrementally maintained sparse index.

Native deadlines and cancellation are cooperative between work units, so upstream extraction and whole-manuscript diagnostics can overrun a single budget.

## Bindings

Node's `AnalysisSession` runs on a dedicated worker. Browser and editor workers use the equivalent WASM session. The playground and language server retain one engine across edits. The Node worker may omit events from superseded requests. Stateless functions remain suitable for batch use.

## Performance

No performance target is established by these contracts. The measurement harness is:

```sh
cargo run --release --no-default-features --example performance -- 1000000 100 5
```

Add `--features graph` to include automatic extraction. Use a native allocation profiler alongside it to measure allocation volume.
