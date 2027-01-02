# Library and incremental sessions

BluePencil 0.11.2 supports Rust 1.89 for the core and language server. Use Rust 1.96 or newer with the optional `harper` feature. For a library that accepts Narrative Graph evidence, add this dependency to `Cargo.toml`.

```toml
[dependencies]
bluepencil = { version = "0.11.2", default-features = false, features = ["graph"] }
```

Omit `features` for mechanical analysis alone. The default `cli` feature includes `graph`, `imports` and `config`. Enable `graph-serde` for serialized Graph products (`GraphTransfer::into_input`) or `harper` for optional English writing checks. See the [feature table](https://github.com/writerslogic/bluepencil#library).

Use `Document::mechanical` to parse once without extraction. For plain text from an editor, `Document::with_blocks` and `AnalysisEngine::with_blocks` accept byte starts immediately after separator line feeds. Other line feeds remain hard breaks. In `"A\nB\nC"`, the starts `[4]` put A and B in one block and C in another.

Supplying block starts, even an empty list, selects editor sentence boundaries. A lowercase sentence can follow a period. A reporting clause such as `Élodie said.` stays with `“Go!”`. The editor count includes sentences made up of numbers alone. Lexical diagnostics and readability use sentences containing at least one word.

Use `replace_blocks(revision, span, replacement, starts)` for structural edits. The new starts are relative to the replacement. Passing `"\n"` and `[1]` turns a line feed into a separator even if the text stays identical. This advances the revision. Ordinary `replace` treats inserted line feeds as hard breaks.

## Reading text and tokens in 0.11

`doc.source` keeps the original text. `doc.prose` masks markup while preserving byte offsets. Both use `bluepencil::document::DocumentText`. You can still pass `&doc.source` where Rust expects `&str`, borrow explicitly with `doc.source.as_str()` or get an owned string with `String::from(&doc.source)`. Cloning the field shares its buffer.

A `Span` is a half-open UTF-8 byte range. `position` counts Unicode characters and `utf16_position` counts UTF-16 units, both with one-based lines and columns. `byte_offset` converts a UTF-16 position back to bytes.

Paragraphs store a flat sequence of tokens. Replace loops over `p.sentences` with `doc.sentences_in(p)`, or use `doc.words_in(p)` to visit all words in the paragraph. Both yield views with absolute UTF-8 byte offsets in the document.

```rust
use bluepencil::{Document, Format};

fn main() {
    let doc = Document::mechanical("scene", "Rain fell.\n\nMara waited.", Format::Plain);
    for p in &doc.paragraphs {
        for sentence in doc.sentences_in(p) {
            for word in sentence.words {
                println!("{} at byte {}", doc.text(word.span), word.span.start);
            }
        }
    }
}
```

For the whole document, `doc.sentences()` and `doc.words()` yield `SentenceRef` and `WordRef` by value. Use `doc.sentence(p, i)` for a zero-based index below `p.sentence_count()`. For a source byte, `doc.sentence_at(byte)` returns `None` in gaps between sentences.

Pass `sentence.words` to helpers as `Words<'_>`. This copyable iterator uses `at(i)` in place of `[i]`, `get(i)` for optional access and `slice(range)` for a subrange. Pass each `WordRef` by value to `doc.stem(word)` or `doc.syllables(word)`. Use `word.lower` for the normalized spelling. Compare `word.sym` values (`u32`) only within one document revision. Edits can recycle symbols, so keep the spelling for comparisons across revisions or documents.

For standalone text, `bluepencil::text::tokenize::words` and `bluepencil::text::sentence::split` still return owned `Vec<Word>` and `Vec<Sentence>`. Reuse the views when you already have a document.

## Narrative Graph evidence

The `graph` feature re-exports Narrative Graph 0.12.4. Discard older cached reads, even with the same schema number. Use `GraphKey::PRODUCER` (`narrative-graph@0.12.4`) for a read from the matching version. Speaker and mention corrections use absolute byte spans across sections. `Document::parse_by_chapter` and automatic chapter reads in `AnalysisEngine` reuse BluePencil's word boundaries to request `NamesAndSpeech`. BluePencil translates each chapter's name and speech ranges to document bytes. An interrupted quotation keeps its spoken pieces separate. Oversized chapters use Graph's long reader and retain any coverage gaps.

For speaker attribution, use `Document::parse` or supply a full Graph read. The optional `UnclearSpeaker` diagnostic requests a full read when automatic extraction is enabled. English agreement and adverb checks reuse sentence word boundaries with `tag_without_features`, which returns part-of-speech tags without grammatical feature strings.

If your application schedules extraction, disable automatic reads and register each request before dispatch. Keep the returned stamp, key and exact masked prose together until the result arrives.

```rust
use bluepencil::{
    AnalysisConfig, AnalysisEngine, Format, GraphInput, GraphKey, GraphScope,
    Lexicons, narrative_graph,
};
use std::sync::Arc;

fn main() -> Result<(), &'static str> {
    let config = AnalysisConfig { extract_evidence: false, ..Default::default() };
    let mut engine = AnalysisEngine::new(
        "scene.md", "# One\n\nMara said, “Hello.”", Format::Markdown, config, Lexicons::shared(),
    )?;
    let key = GraphKey {
        producer: GraphKey::PRODUCER.into(),
        schema: 1,
        format: engine.document().format,
        language: engine.config().language.clone(),
        projection: "scene-7/blocks-1".into(),
        options: "default-en".into(),
        context: "initial".into(),
        segmentation: "single-scene".into(),
        scope: GraphScope::Full,
    };
    let request = engine.expect_graph(engine.graph_stamp(), key.clone())?;
    let prose = engine.document().prose.clone();
    let read = narrative_graph::analyze_document(&prose, &Default::default())
        .map_err(|_| "Graph read failed")?;
    let installed = engine.supply_graph(
        request.graph_stamp, &key, &prose, GraphInput::Full(Arc::new(read)),
    )?;
    let cleared = engine.clear_graph(installed.graph_stamp)?;
    assert_eq!(cleared.revision, installed.revision);
    assert_ne!(cleared.graph_stamp.generation, installed.graph_stamp.generation);
    Ok(())
}
```

Use stable identifiers for the source and block layout (`projection`), resolved reader settings including cast and models (`options`), incoming state and corrections (`context`), and section boundaries (`segmentation`). Match the document format and configured language exactly. The host must associate each result with its actual inputs. `supply_graph` checks the stamp, key, prose bytes, scope and evidence ranges before replacing anything.

Register a new request after any source edit, even if only masked markup changed. For a correction on unchanged text, register the revised key to retire the old evidence immediately. To withdraw a pending or installed read, use `clear_graph` as above. The generation changes at the same text revision, so a late response cannot restore the old evidence.

Read `engine.evidence_status()` for separate names, speech and speaker coverage. Each can be `Pending`, `Complete`, `Partial`, `Unsupported` or `Failed`. A `GraphInput::NamesAndDialogue` read requires `GraphScope::NamesAndDialogue` and leaves speakers pending. Even complete speaker coverage can include unknown speakers. Pass a long read as `GraphInput::from(long_read)` to preserve its gaps. Absence inside a gap is inconclusive.

For trusted, synchronous reads, `Document::with_graph` and `engine.set_graph_document(revision, graph)` accept a bare `Arc<DocumentAnalysis>`. The engine checks the text revision and ranges. A bare result carries no source or options identity, so the caller must verify which bytes and corrections produced it. Without `graph`, explicit Fountain dialogue remains available.

## Word lists and rules

`Lexicons` holds the built-in lists. `extend` on `PhraseSet`, `Cliches`, `Filters` and `Hedges` reads each entry as a [pattern](lexicons.md#phrase-syntax). For phrases typed by a writer, use `extend_literal`, or `PhraseSet::from_literal` for a new set: no character has a special meaning, so `really?` matches the word and its question mark. Punctuation before the first word is dropped. Case, apostrophes, hyphens, and dashes still match loosely, and only whole words match. An entry without a letter or digit is an error.

`TagLexicon::speech_register` says whether a word is a speech verb, and how marked it is. It accepts every form of a listed verb ("whisper", "whispering") and listed phrases ("chimed in"), and returns `None` for anything else.

`Diagnostic::rules` lists the rule names that a check can report. Every rule belongs to exactly one check. Add `Transitions`, `PronounOpenings`, `Alliteration`, `VagueWords`, `StickySentences` or `UnclearSpeaker` to `AnalysisConfig::diagnostics` to opt in to those checks.

`analysis::languages::find` applies caller-supplied filler, cliché and redundancy lists to existing sentence tokens. Build each list once with `PhraseSet::from_literal`. For passive voice, pass the auxiliary and participle forms to `Passive::Agent` or `Passive::German`. Omitted checks stay off.

## Style measures and typical ranges

`stylometry::measure` takes whole documents. `stylometry::measure_paragraphs` takes a slice of one document's paragraphs, so the document is parsed once and the work grows with the run alone.

```rust
use bluepencil::analysis::stylometry::{Place, TYPICAL, measure_paragraphs, value};
use bluepencil::{Document, Format, Lexicons};

fn main() {
    let doc = Document::mechanical("scene", "The tide turned.\n\nMara waited.", Format::Plain);
    let style = measure_paragraphs(&doc, &doc.paragraphs[..2], &Lexicons::shared());
    for range in TYPICAL {
        if range.place(&style) == Some(Place::Above) {
            println!("{} is high: {:?}", range.measure, value(&style, range.measure));
        }
    }
}
```

`TYPICAL` holds the 5th percentile, median, and 95th percentile of 28 measures in published novels, and the words each needs before a comparison means anything. `place` returns `None` for a shorter text. Most measures need 200 words or more, and a paragraph of fiction is usually shorter, so to judge a paragraph, widen the run around it until it is long enough. `stylometry::passages` splits a document into runs of about a given number of words.

The novels date from 1813 to 1926, and one author can lie outside a range for most of a book. See [how the ranges were measured](quality.md#typical-ranges-in-published-fiction) before showing a writer that a value is unusual.

## Retained sessions

For continuous analysis, retain an `AnalysisEngine`.

- `replace(base_revision, byte_span, replacement)` validates the edit, returns immediate invalidations and offset relocations, and supersedes pending work.
- `advance` and native `advance_for` resume the queue, assessing visible paragraphs before contextual and global checks.
- `snapshot` returns current findings and rule assessment states. Check for `Finalized` before interpreting an empty result. Depth, missing evidence or the prose's `language` can leave a check `Unassessed` or `Incomplete` even after the queue drains.
- Apply deltas in sequence. Use `(revision, sequence)` to reject stale responses and recover from a gap with a snapshot.
- Key findings by stable ID. Remove the IDs in `delta.removed`, call `delta.relocate(finding)` on each surviving `&mut TrackedFinding`, then insert the findings in `delta.added`.

When replaying serialized deltas, move both `finding.span` and its optional `related` span. An explicit `relocated` entry for the owner shifts both endpoints by `to - from` and overrides `suffix_shift`. Otherwise, if `suffix_shift` is present, compare each endpoint independently with `from_byte`, the old edit end in UTF-8 bytes. Add `shift` to the start if `start >= from_byte` and to the end if `end > from_byte`. A run crossing the edit keeps its start and moves its end.

Use `AnalysisConfig` to set diagnostics, depth, language, evidence extraction, source admission and the retained-memory budget. `Diagnostic::supports` reports default support for a BCP 47 language tag. For Chinese prose, opt in to adjacent character pairs with `character_echoes: true`. Set `echo_dialogue: false` to exclude spoken occurrences from echoes and nearby repeats.

## Selected measurements

`selected_measurements` reads the current revision without advancing the queue or invoking Graph. Omit `range` for the whole document. A selection must fall on UTF-8 boundaries in both source and masked prose. BluePencil measures it as a separate excerpt and returns absolute source ranges. Findings and speaker attributions retain document context.

```rust
use bluepencil::{AnalysisEngine, MeasurementRequest, SelectedMeasurements, Span};
use bluepencil::analysis::readability::ReadabilityMethod;

fn measure(engine: &AnalysisEngine, range: Span) -> Result<SelectedMeasurements, &'static str> {
    engine.selected_measurements(&MeasurementRequest {
        range: Some(range),
        readability: Some(ReadabilityMethod::BluePencil),
        sentences: true,
        editor: true,
        ..Default::default()
    })
}
```

`counts` always uses BluePencil's lexical policy. `editor` adds block and CJK counts. Word and sentence ranges follow the requested readability method. Keep the method with the scores. `BluePencil` joins compounds and counts alphanumeric characters. `Lens` uses alphabetic runs and characters, counts all polysyllables for Fog and rounds scores to two decimals. Combine raw totals only within a method.

Requesting whole-document Lens word ranges also makes them available to grammar checks on that revision. Rust callers can iterate the same ranges with `Document::alphabetic_words`.

Check the requested readability report's `availability` for `Complete`, `InsufficientSample` or `UnsupportedLanguage`. SMOG has its own availability and needs 30 eligible sentences. For nearby phrases set `repetition: true` and a positive `nearby_window` in words, then inspect `repetition_status`. In Chinese, enable `character_echoes` for nearby phrases. Whole-document repetition remains unavailable in Chinese. With `speech: true`, speech and attributions appear when `Document::complete_speech()` is true, including explicit Fountain dialogue.

## Grammar and spelling

`engine.grammar` borrows parse tokens. `engine.selected_grammar` takes an owned request and returns the current revision, sequence and language with up to 65,536 findings. Both work without Graph. Outside English, disable spelling and provide a parse for repetition. To share cancellation with the reader, use `CancellationToken::from_flag` with the same `Arc<AtomicBool>`.

With `harper`, retain one `analysis::harper::EnglishChecker` per worker. `engine.writing_marks` returns part-of-speech and grammar marks for an English block of at most 32 KiB, in UTF-8 bytes relative to that block. Call `engine.visible_grammar` again as speech or core findings change. It filters duplicates, releases only typing slips while speech is incomplete and rejects marks if the block text changed.

## How updates stay cheap

- Normalized words are interned and frequencies update through edits.
- Exact paragraphs are reused across moves, and sentence-bounded n-gram occurrences are retained.
- Echo windows propagate until context converges.
- Counts and readability use composable summaries updated through insertions and deletions.
- Plain text and syntax-free Markdown paragraph edits use local segmentation. Formatting changes rebuild the markup mask conservatively and reuse unchanged tokens.
- UTF-8 and UTF-16 positions share an incrementally maintained sparse index.

Native deadlines and cancellation are cooperative between work units, so upstream extraction and whole-manuscript diagnostics can overrun a single budget.

## Bindings

Node's `AnalysisSession` runs on a dedicated worker. Apply each returned delta and each worker event in sequence. A finding added just before an edit can survive it, even if the edit supersedes the remaining work. Browser and editor workers use the equivalent WASM session. The playground and language server retain one engine across edits. Stateless functions remain suitable for batch use.

## Performance

No performance target is established by these contracts. Run the measurement harness with the following command.

```sh
cargo run --release --no-default-features --example performance -- 1000000 100 5
```

Add `--features graph` to include automatic extraction. Use a native allocation profiler alongside it to measure allocation volume.
