# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.11.2] - 2027-01-02

### Fixed

- The optional Graph integration now requires Narrative Graph 0.12.4. Refresh older cached reads to preserve location claims after a leading emoji.

### Changed

- Grammar and readability reuse requested Lens word ranges until the prose changes or the cache is cleared.

## [0.11.1] - 2027-01-02

### Fixed

- Narrative Graph 0.12.3 preserves speaker and name corrections beyond the first section. Refresh older cached reads. BluePencil checks Graph ranges against both masked prose and original text.
- Chinese nearby phrases respect the opt-in character echo setting.

### Added

- Rust, Node and browser sessions can request revision-bound grammar and spelling checks while Graph evidence is pending.
- Rust callers can share cancellation with the reader and apply language-specific phrase lists and passive forms to an existing document.

## [0.11.0] - 2027-01-02

### Added

- 106 stock and redundant phrases that the bundled lists lacked.
- `analysis::mixups`: words and set phrases written for one they sound like ("its a pity", "free reign").
- `analysis::numerals`: digits that count things in prose that spells such numbers out.
- The global `usage` diagnostic reports both checks in sessions and in `review --all`.
- Retained sessions can accept a revision-bound Graph read, replace it after a correction or withdraw it. Names, speech and speaker coverage are reported separately. A partial long read includes its gaps.
- Selected measurements include UTF-8 ranges, editor blocks and counts, nearby repetition, rhythm, raw readability totals, and named BluePencil and Lens scoring methods. SMOG reports the 30 sampled sentences when available.
- Optional diagnostics cover transitions, pronoun openings, alliteration, vague words, sticky sentences and unclear speakers. Chinese character echoes and excluding dialogue from echoes are opt-in.
- Local grammar and spelling support project words and parsed repetitions. The optional `harper` feature adds English editor marks and suggestions on Rust 1.96 or newer without requiring Graph.

### Changed

- BluePencil 0.11.0 uses Narrative Graph 0.12.2. Standalone chapter reads reuse existing word boundaries for name and speech ranges. English part-of-speech checks reuse those boundaries and omit grammatical feature strings.
- Speaker attribution still uses a separate full read. Speaker IDs require a supported turn. Interrupted speech retains separate pieces and a shared reporting span. Raw confidence may be absent. Speaker corrections refresh dependent observations while preserving local findings.
- `check` computes the measures needed for configured limits. `check --since` uses one Git diff, skips files with no added or modified lines before reading them and continues to skip whole-document limits.
- Incremental edits reuse word facts and paragraph-level usage counts. The repetition index stores longer phrases only when their shortest tracked prefix repeats. Removing the first paragraph no longer shifts every later occurrence of a repeated phrase.
- The voice-sensitive part of `usage` remains incomplete while speech is unavailable. CLI and editor reports identify unavailable checks and insufficient samples. Standalone clients can still use automatic extraction. Bare `set_evidence` calls require caller-verified inputs.
- Default English grammar suggestions favor common adjacent-letter transpositions. The raw dictionary search retains its distance, frequency and lexical ordering.
- **Rust callers must update token access.** `Document` stores source and prose as `DocumentText` and yields borrowed `SentenceRef` and `WordRef` values from compact tokens. Replace `p.sentences` with `doc.sentences_in(p)`. See the [Rust migration guide](docs/src/library.md#reading-text-and-tokens-in-011).
- **Delta consumers must apply `suffix_shift` when present.** This single shift covers uniform moves. Explicit owner moves in `relocated` take precedence. In Rust, call `delta.relocate` on each survivor after removals and before additions. See [replaying deltas](docs/src/library.md#retained-sessions).
- Rust callers using exhaustive config literals should include the new echo settings or use `..Default::default()`. Exhaustive `Diagnostic` matches need `Usage` and the six opt-in variants. `dialogue_tags::Attribution` adds `turn`, `reporting` and `supplied`.
- Editor dismissals require a current finding. Language clients should return the complete command supplied by `textDocument/codeAction`, including its opaque publication ID. An obsolete command leaves the project configuration unchanged.

### Fixed

- Reading a completed Node session no longer triggers another empty update. Browser clients can request a bounded first batch of findings and still receive the complete filtered count when analysis finishes.
- Repetition checks respect explicit editor block boundaries, including when a block contains a hard line break. Combining marks and joiners stay with their words in Lens readability counts.

## [0.10.0] - 2026-12-28

### Changed

- Require Narrative Graph 0.11.0, which names speakers with newly fitted models. Some lines that
  `speakers` counted as `(unattributed)` now name a speaker with a low chance of being right; they
  count under `guessed lines`, and Node gives the chance in `speakerConfidence`.
- Reading a 127,000-word novel takes about a fifth longer (about 210 ms instead of 173 ms), and
  95% of edits are fully analyzed within 14 ms instead of 12 ms.
- **Breaking in Rust:** the re-exported `narrative_graph::DialogueLine` has a new field,
  `possible_speakers`, and `ReaderEvidence` has a new field, `answers`.

## [0.9.0] - 2026-12-23

### Changed

- Require Narrative Graph 0.9.1.
- Validate the structured Narrative Graph evidence retained for the current
  prose revision, including voice role evidence ranges.

## [0.8.0]

### Changed

- Require Narrative Graph 0.8.1 and read English with its part-of-speech tagger, which the `graph` feature turns on. An `-ly` word it reads as an adjective or a name ("a kindly star", "Mr. Fernly") is no longer an adverb finding. An agreement repair is withdrawn when the word follows a determiner, number, preposition, adjective or verb and the tagger reads it as something other than a verb ("Setting sail to the rising wind"). After a noun or a pronoun the agreement rule still decides alone, since an agreement error misleads the tagger too ("The boy flirt"). In the 24 novels and 841 drafts: 181 fewer adverb findings, mostly names, adjectives and hyphenated nouns, and 9 fewer agreement reports; the 8 of those that were labeled were all wrong, and no labeled adverb or agreement finding that was right is lost.

## [0.7.0]

### Added

- `[project] language`, `AnalysisConfig::language` and Node's `language` take the prose's BCP 47 tag, such as `es` or `pt-BR`; the default is `en`. In another language only the rules that can read it run: rhythm and starters, plus echoes and repeated phrases in Spanish, French, German, Portuguese, Italian, Dutch, Swedish, Russian and Indonesian, which use that language's Snowball stop words (BSD 3-Clause). Chinese, Japanese, Thai, Lao, Khmer and Burmese put no spaces between words, so none run.
- `check` lists the limits a language leaves unmeasured, under `unassessed` in JSON, and `report` shows them as `n/a`. Commands built on English word lists, grammar or calibration, such as `adverbs`, `readability` and `profile`, stop with an error in another language.
- Names and dialogue are read with Narrative Graph's reader for the language, so a German noun is not taken for a name.

### Changed

- `AnalysisConfig` has a new public field, `language`; code that builds it field by field needs `..Default::default()`.
- Sentences end at 。！？．︒︕︖ ؟ । ॥ without a following space; French spaced guillemets stay with their sentence; „“ „” ‚‘ «» ‹› 「」『』 are read as quotes; ZWNJ, ZWJ and the Hebrew maqaf stay inside words, and bidi controls and tatweel are dropped from word keys.
- Echoes drop a stop word elided before an apostrophe (French l', d', qu'; Italian dell', nell').
- In Fountain, a single period before a letter or digit forces a scene heading in any language; ". " and "..." no longer do.
- Require Narrative Graph 0.7.4.

## [0.6.1]

### Changed

- Require Narrative Graph 0.7.3. Chapters, and texts over its size limit, are read with its names-and-dialogue reader, which skips events and relations. Output is unchanged; on one core `report` on *Moby-Dick* takes 382 ms instead of 486, and the editors finish an edit in about 13 ms instead of 16 (p95).

## [0.6.0]

### Added

- `bluepencil review` lists the findings the editors show, in reading order. Each kind has a confidence: how many in a hundred were worth marking in novels and amateur stories. Kinds below `[review] confidence` (default 20) are left out and counted on the last line; `--all` lists them too.
- `review` and the editors report a `habit` once, at its first use: a word that the adverb, filter, or hedge rules flag far more often in your document than in published novels. The document needs at least 1,000 words.
- A kind of finding you keep dismissing in a project is listed less, and after enough dismissals not at all.
- VS Code's bundled engine uses the nearest `bluepencil.toml` and the word lists it names, and offers the language server's quick fixes.
- The quick fix **Dismiss … in this sentence**, in VS Code and the language server, records a finding you have decided to keep in `bluepencil.toml`.
- `cliches` reports more stock phrases, such as "pang of" and "seemed to hold". Professional editors often changed them, and published novels seldom use them.
- Library: `review` chooses and ranks findings, `fixes` builds quick fixes, `dismiss` applies dismissals, and `config`, behind the new `config` feature, reads `bluepencil.toml`.
- Library: `stylometry::TYPICAL` holds typical ranges of 28 style measures in published novels, `measure_paragraphs` measures part of a document, and `passages` splits one into runs of a given length.
- `[cast]` in `bluepencil.toml` lists the characters, their aliases, and the narrator. `speakers` counts every name of a character as one speaker and shows the name given, and `complete = true` gives lines only to the characters listed.
- Library: `Cast`, `Document::parse_with_cast`, `Document::parse_by_chapter_with_cast`, and `AnalysisConfig::cast` give Narrative Graph the characters.
- Node: `analyzeDialogue`, `sectionArc`, and an analysis session's configuration take a `cast`, and each attribution carries `speakerConfidence`.
- Library: `PhraseSet::from_literal` and `extend_literal` take phrases exactly as written, `Diagnostic::rules` lists the rules a check can report, and `TagLexicon::speech_register` looks up a speech verb in any form.

### Changed

- Licensed under the GNU Affero General Public License 3.0 only (`AGPL-3.0-only`), or under a commercial license from WritersLogic, Inc. for software not released under the AGPL (see `COMMERCIAL-LICENSE.md`). Versions 0.5.0 and earlier stay under Apache-2.0. Contributions are accepted under Apache-2.0 to WritersLogic, Inc. so both licenses can be offered.
- Editors show only the findings most likely to be worth your time. Echoes, adverbs, hedges, passives, most filter words, and long sentences under 46 words are hidden; set `confidence = 0` under `[review]` to list everything.
- The CLI, the language server, VS Code, and the browser engine share one set of defaults. Repeated phrases need four to six words and three uses, and shifts of tense or person need at least 12 sentences that show one, 80% of them in the main tense or person.
- `adverbs` reports adverbs of manner and degree, and leaves out those that say when, how often, or how sure, such as "recently", "usually", and "certainly".
- `bluepencil.cli.commands` in VS Code defaults to `review`.
- Require Narrative Graph 0.7.2 (`narrative-graph = "0.7.2"`). `Document::graph` and `Document::with_graph` take its `DocumentAnalysis`, whose public types gain fields, such as `confidence` on `DialogueLine` and `CharacterMention`, and no longer implement `Eq`; callers that build one by struct literal must supply the new fields.
- `speakers` counts a line whose speaker is a guess apart from the rest, under `guessed lines` and `guessed words` (`guessed_lines` and `guessed_words` in `--json`), so `lines` and `words` count only the rest. A guess is a speaker Narrative Graph rates less than 85% likely; by Narrative Graph's measurement, speakers at or above that bar are right about nine times in ten.
- Library: `dialogue_tags::Attribution` gains `speaker_confidence`, Narrative Graph's chance that `speaker` is right.
- Library: `AnalysisConfig` gains `echo_ignore`, and `lexicon::user::parse_list`, which takes the text of a word list, replaces `read_list`, which took its path.
- Narrative Graph 0.7 reads names and speakers differently, so findings and speaker counts can change. Words such as "chapter", "oh", and "English" no longer count as names, so `echoes` and `overused` can report them.
- After an edit, names and dialogue are read again only in the chapters that changed: a novel as long as *Moby-Dick* is ready in hundredths of a second instead of most of a second. On several cores, `report` on it takes about half the time.

### Fixed

- `agreement` makes fewer false reports. It no longer takes nouns, adjectives, or another clause's words for its subject or verb, and it leaves alone a verb after "who", "which", or "that" when a plural noun stands earlier ("the waves of wind that tear"), counts such as "there were a dozen", and what someone sees, hears, or feels happen ("feel her voice touch").
- Filter words, hedges, and fillers used in another sense are left alone, such as "he looked tired", "he had just left", and "would rather not".
- Fewer quick fixes damage the sentence they change.
- A sentence can end in "no.", "sun.", or "said I."
- `echoes` no longer reports a word that repeats from one heading or contents line to the next, such as "chapter" in a plain-text contents list.
- `echoes` and `overused` treat a name with a possessive ending as the name, so they no longer report "Elizabeth's".
- VS Code checks a file when it opens, rather than at the first scroll, edit, or save.

## [0.5.0]

### Added

- `[[dismiss]]` in `bluepencil.toml` hides findings in a quoted passage until the passage changes.
- HTML and LaTeX files are read as formats of their own, with exact locations, in the CLI, the language server, the Node and browser packages, and VS Code (LaTeX). `Format` gains `Html` and `Latex` and is now non-exhaustive, so a `match` on it needs a wildcard arm.
- The CLI reads EPUB, OpenDocument (`.odt`), and RTF files.
- `bluepencil stylometry` measures habits of style: lengths, function words, contractions, punctuation, vocabulary richness (MTLD, Yule's K, HD-D), narration and dialogue separately, and how sentences open. It also compares chapters, or windows of a file without chapters, by Cosine Delta on words and character sequences, and marks only the ones that stand out beyond chance.
- `bluepencil stylometry --chart` and the playground's **Human or AI style** chart place each 500-word passage beside human and ChatGPT-written stories from the Ghostbuster data (CC BY 3.0), on any pair of six measures, with each pair's measured accuracy and how often published novels land near the ChatGPT stories.
- `bluepencil profile` and `analysis::profile` give chart values per sentence, paragraph, section, or file: lexical diversity (MATTR), sentence length, Flesch reading ease and grade, adjective and adverb density, pauses, and sentiment valence (a port of VADER). Each point carries its byte range and totals that merge into chapters or books, and `ProfileValues::normalized` scales values against published novels.
- The language server offers quick fixes: apply a subject–verb agreement correction, or remove an adverb, filler, intensifier, or hedge where the sentence still stands without it.
- `Document::has_evidence` tells whether names and dialogue have been read, and `Document::readable` returns the text to quote from.

### Changed

- BluePencil is licensed under Apache-2.0 alone. Versions up to 0.4.0 remain available under MIT or Apache-2.0.
- The single cliché list is now five that can be turned on and off in `[cliches]`: idioms, fiction, essay and business, redundancies, and machine-prose phrasing. Findings report `cliche-idiom`, `cliche-fiction`, `cliche-essay`, `redundancy`, or `ai-prose`; `cliche` remains for phrases you add. Idioms inside quotation marks are left alone.
- Hedge findings report `hedge`, `filler`, `intensifier`, or `pacing`, and `[hedges]` and `[filter]` switch parts of their lists. Both skip dialogue by default. `filter` also skips nouns, sensory descriptions, and speech tags.
- Phrase entries accept pronoun slots, verb inflections, alternatives, filler words, and optional punctuation. Matching spans line breaks, typographic punctuation, and whole words only. An invalid entry in `bluepencil.toml` is now an error. `from_list`, `extend`, and `from_tsv` on the Rust phrase sets return a `Result`.
- `tags` separates thought and mispunctuated action beats from speech (`dialogue-beat`), and expressive verbs count only beside a quotation. `[tags]` can flag whole registers of speech verb.
- Syllable counts come from the CMU Pronouncing Dictionary, compiled at build time, so readability scores change slightly. `syllable_exceptions.tsv` is now a short list of overrides.
- `overused` compares against 50,000 words from wordfreq instead of 15,000 from Google Books. `Lexicons::english_frequency` is an `EnglishFrequency` rather than a map.
- Passive findings leave out states, intransitive verbs, and adjectives that no verb is behind ("unfinished", "inexperienced").
- `continuity` no longer reports plurals, possessives, adjectives, Roman numerals, or two common names that sound different. `name_variants` takes the lexicons.
- Echoes of common words must fall closer together than echoes of distinctive ones.
- `overused` leaves out character names.
- The HTML report has section navigation, light and dark themes, sortable flags, and a filter for findings. Selecting a flag shows its findings.
- The report lists the best example of each kind first, from the passages with the most findings and from different parts of the manuscript.
- `--explain` sends the surrounding passage and facts about the manuscript with each finding, and samples a long list evenly instead of stopping at the beginning.
- Language server and VS Code diagnostics name the kind of finding and say why it matters.
- `report` measures each file once and runs about three times faster, so it no longer writes `.bluepencil-cache/` or touches `.gitignore`. `--no-cache` is still accepted and does nothing. `repeats` runs about five times faster and `continuity` twice as fast on two dozen novels.
- Files from writing apps are parsed several at once, and commands that do not need names or dialogue skip that work for them too.
- The Node package keeps the built-in word lists between calls instead of rebuilding them each time.
- Rust: `Format::from_name` reads a format name such as `markdown`.
- Rust: `analysis::style::diagnostic` names the rule family of a finding and `analysis::ranked` adds up and orders counts. `PhraseSet::find`, `NominalizationSet::find`, and `PhraseMatch` are gone; use `analysis::style::find`.

### Fixed

- The VS Code extension's bundled engine shows subject–verb agreement findings, as the language server and playground do. With `bluepencil.cli.enable` set, scrolling no longer replaces the CLI's findings with the bundled engine's.
- Word imports keep text stored in CDATA sections.
- Markdown lines with more than one HTML comment no longer count the later comments as prose, and long runs of unclosed brackets, or of notes in Fountain, are read in milliseconds instead of seconds.
- Word imports keep characters written as XML entities, such as `&`, `<`, and `>`, and treat `*`, `_`, and `<` in the text as prose instead of markup. Documents over 64 MiB are rejected instead of cut off.
- Commands that do not use character names or dialogue, such as `count`, `readability`, `profile`, `rhythm`, and the word lists, run about ten times faster on long manuscripts. Other commands read several files at once, and `report` also measures them at once.
- The editor engine no longer leaves echoes marked incomplete forever after an edit discards evidence that was supplied while extraction is off. When Narrative Graph refuses a text for a reason other than its length, the rules that need its evidence are now withdrawn, as they are when the refusal is already known.
- Manuscripts over 1 MiB are read in parts, so dialogue and character names are recognized in them again. 0.4.0 skipped the rules that need them in the analysis engine, and the CLI treated all dialogue as narration. `Document::graph` stays empty and `Document::graph_error` still holds the reason.
- `tense` and `pov` ignore every quotation, not only the ones attributed as dialogue.
- Scrivener imports keep curly quotes, dashes, and paragraph breaks. Before, `\'92` and the like were lost, and dialogue with them.
- Narration is recognized as first person when a tenth of its classified sentences are, so first-person novels no longer report their third-person sentences as drift.
- `report` adds up a phrase repeated in several files instead of listing it once per file.
- `stylometry` prints the same digits on every run.
- Report excerpts keep the flagged words when a long sentence is shortened, and no longer cut words in half.
- Sentence openings such as "The" and "When" no longer count as character names.
- Subject–verb agreement makes far fewer wrong suggestions in literary prose.

## [0.4.0]

### Changed

- Require Narrative Graph 0.5 (`narrative-graph = "0.5"`). `Document::graph` and `Document::with_graph` take its `DocumentAnalysis`, which gains locks, transfers, attributes, propositions and proposition links; callers that build one by struct literal must supply the new fields.
- Narrative Graph 0.5 changes its heuristic output, so entities, dialogue attribution and proposition keys can differ from 0.3.1 on the same text, and findings that depend on graph evidence may change.
- Narrative Graph 0.5 rejects text over 1 MiB. `Document::parse` and the analysis engine no longer panic on it: `Document::graph_error` holds the reason, and the rules that need graph evidence are skipped for that document while the mechanical rules still run.

## [0.3.1]

### Security

- Update serde_json to 1.0.157 (RUSTSEC-2026-0649, RUSTSEC-2026-0650).

### Breaking consolidation (0.3.0)

- One public Rust library/CLI package, `bluepencil`; private Node and WASM build adapters.
- One npm tarball with all five native targets, ESM/CommonJS declarations and browser WASM.
- Optional published Narrative Graph 0.3.1 extraction with reusable precomputed evidence.
- Remove developmental `facts`, `voice`, and `scenes`; gate line-editing provider notes behind `explain`.
- Minimal library consumers use `default-features = false`; LSP uses the `lsp` feature.
- Consolidated command documentation and release instructions. Legacy registry artifacts are not retired here.


### Added

- Retained analysis sessions for Rust, Node, WASM, and the language server, with revisioned byte edits and progressively assessed rules.
- Author-specific word frequency baselines for `overused --author-reference`. Each reference text contributes equally.
- A manuscript-sized browser editor with inline highlights, type switches, explanations above the text, and findings that follow the visible passage.
- A manuscript chart with independently selectable sentence length, paragraph length, dialogue share, finding density, and sentence variation; zoom to the visible passage or navigate from a chart node to the text.
- Background analysis with progress and cancellation for text files up to 16 MiB, plus repeated phrases, wordy constructions, dialogue tags, and conservative tense/person observations in the browser.

### Changed

- `bluepencil-node` carries the workspace version instead of its own. A test fails CI when the npm package, its lockfile, the generated `index.js`, or the VS Code extension disagree with `Cargo.toml`, and `release-node.yml` publishes on every release tag. `bluepencil-node@0.2.0` was published from `main` after 0.2.0 and includes the analysis fixes below.

### Fixed

- Echo diagnostics use quotation, emphasis punctuation, parallel sentence openings, and section boundaries. Literal uses of “piece of cake” after food preparation or consumption verbs pass the cliché check.
- Large browser manuscripts prioritize the visible passage. Repetition analysis yields in batches and shares repeated finding messages.
- Manuscript charts use separate aligned tracks with labeled scales, chapter-aware detail, and sentence or paragraph samples when following the visible passage. Explicit detail choices no longer disappear behind a 250-node cap. The editor uses more width on large displays.
- Repetition and rhythm runs now stop at headings. Person-shift runs no longer combine different grammatical persons. Browser filters suppress conversational perception words and sensory descriptions, and large-document results are retrieved throughout the text.
- Mobile import errors remain visible; the editor supports undo and downloading revisions.

## [0.2.0] - 2026-10-25

### Added

- `bluepencil-node`: native Node.js bindings for `bluepencil-core`, published to npm as `bluepencil-node` (`checkStyle`, `findEchoes`, `findRepeats`, `analyzeRhythm`, `sentenceStarters`, `analyzeDialogue`, `sectionArc`, `report`). First working release is `bluepencil-node@0.1.1`; 0.1.0's darwin-arm64 binary never reached the registry.
- A private browser writing desk, served from the project Pages root, with focused findings and a marked passage view.
- Native Scrivener, Final Draft, and Tinderbox import, plus Pages import on macOS with Pages installed. Ulysses import is available but has only synthetic fixture coverage so far.
- OpenAI, OpenRouter, and OpenAI-compatible model providers alongside Anthropic for opt-in model-backed commands.
- A bundled WebAssembly engine for the VS Code extension and a reusable GitHub Action for prose review.
- Revision-aware HTML reports, a measured quality fixture, and documentation for the new formats and workflows.

### Fixed

- The `init` templates now live inside the `bluepencil` crate, so `cargo install bluepencil` builds from the crates.io package. The crates.io 0.1.0 release carries this fix and is otherwise identical to the tagged release.
- Native import edge cases and report cache behavior found in real-file and regression checks.
- Updated the ZIP and TLS dependency chain to versions without the advisories reported by `cargo deny`.

## [0.1.0] - 2026-10-01

### Added

- Markdown, Fountain, and plain text parsing with offset-preserving markup removal.
- Sentence splitting that handles abbreviations, initials, ellipses, and dialogue punctuation.
- Commands: `count`, `outline`, `histogram`, `rhythm`, `freq`, `unique`, `hapax`, `repeats`, `echoes`, `starters`, `tics`, `filter`, `hedges`, `adverbs`, `cliches`, `passive`, `overused`, `readability`, `dialogue`, `report`, `check`, `wdiff`, `split`, `join`, `init`, `completions`.
- JSON output for every command and a standalone HTML report.
- `bluepencil.toml` configuration with project globs, custom word lists, and CI thresholds.
- `[check.severity]` to downgrade a threshold to a non-failing warning.
- `bluepencil check --since <git-ref>` to scope location-based rules to changed lines.
- Word (`.docx`) input, a language server (`bluepencil-lsp`), and a VS Code extension.
- Commands: `nominal`, `tags`, `speakers`, `cast`, `tense`, `pov`, `arc`, `progress`, `config`, `schema`.
- Model-backed commands `facts` (continuity ledger), `voice` (character voice consistency), and `scenes` (scene audit), and an `--explain` flag on the word-list commands and `echoes`. Each sends the text to the Claude API, is off unless asked for, and pins every cited quote back to a real `file:line:column`. Configured under `[model]`.

[Unreleased]: https://github.com/writerslogic/bluepencil/compare/v0.11.2...HEAD
[0.11.2]: https://github.com/writerslogic/bluepencil/releases/tag/v0.11.2
[0.11.1]: https://github.com/writerslogic/bluepencil/releases/tag/v0.11.1
[0.11.0]: https://github.com/writerslogic/bluepencil/releases/tag/v0.11.0
[0.10.0]: https://github.com/writerslogic/bluepencil/releases/tag/v0.10.0
[0.9.0]: https://github.com/writerslogic/bluepencil/releases/tag/v0.9.0
[0.8.0]: https://github.com/writerslogic/bluepencil/releases/tag/v0.8.0
[0.7.0]: https://github.com/writerslogic/bluepencil/releases/tag/v0.7.0
[0.6.1]: https://github.com/writerslogic/bluepencil/releases/tag/v0.6.1
[0.6.0]: https://github.com/writerslogic/bluepencil/releases/tag/v0.6.0
[0.5.0]: https://github.com/writerslogic/bluepencil/releases/tag/v0.5.0
[0.4.0]: https://github.com/writerslogic/bluepencil/releases/tag/v0.4.0
[0.3.1]: https://github.com/writerslogic/bluepencil/releases/tag/v0.3.1
[0.2.0]: https://github.com/writerslogic/bluepencil/releases/tag/v0.2.0
[0.1.0]: https://github.com/writerslogic/bluepencil/releases/tag/v0.1.0
