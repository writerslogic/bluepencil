# Library and incremental sessions

The `bluepencil` crate is the analysis engine. `Document` owns the source bytes, normalized prose, paragraphs, sentences, words, and spans. Parse once and pass it to functions in `analysis`. Spans are half-open UTF-8 byte ranges; position helpers use one-based lines and UTF-16 columns.

Without default features the library excludes the CLI, network access, document archives, language servers, and native bindings. See the [feature table](https://github.com/writerslogic/bluepencil#library).

## Narrative Graph evidence

Narrative Graph extracts entities and dialogue; BluePencil measures. With the `graph` feature, pass an existing `Arc<narrative_graph::DocumentAnalysis>` to `Document::with_graph`. Evidence must be extracted from the masked prose returned by `parse::parse`, using UTF-8 byte offsets. Without `graph`, only explicitly structured Fountain dialogue is available.

## Retained sessions

For continuous analysis, retain an `AnalysisEngine`.

- `replace(base_revision, byte_span, replacement)` validates the edit, returns immediate invalidations and offset relocations, and supersedes pending work.
- `advance` and native `advance_for` resume the queue, assessing visible paragraphs before contextual and global checks.
- `snapshot` returns current findings and rule assessment states. An empty queue does not mean every selected rule was assessed: depth or missing evidence can leave rules unassessed.
- Apply deltas in sequence. Use `(revision, sequence)` to reject stale responses and recover from a gap with a snapshot.
- Replay removals, paragraph relocations, and additions in that order. A relocation applies to both the finding and its related span.

Diagnostics, depth, evidence extraction, source admission, and the retained-memory budget are caller-controlled.

With `graph`, attach evidence using `set_evidence` and the revision that produced it. Extract against the document's masked `prose`. Set `extract_evidence: false` to supply evidence explicitly. A source edit that changes the masked prose detaches the old evidence. BluePencil checks the revision and span bounds; the caller supplies the source association because Narrative Graph results carry no source identity. Extraction runs synchronously in the evidence stage. Narrative Graph 0.5 rejects text over 1 MiB; `Document::graph_error` then holds the reason and the rules that need evidence are skipped for that document. Other stages resume in bounded token or occurrence batches.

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
