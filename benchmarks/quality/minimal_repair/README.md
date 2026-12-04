# Constrained agreement repair in BluePencil

BluePencil now compares possible subjects and word roles before suggesting a finite English agreement edit. The default runs the sparse interpretation lattice at a minimum margin of 6. The deployed code recovered 148 of 543 annotated edits in whole Write & Improve documents, compared with 133 for the original rules. Independently annotated GUM prose exposed 6 syntax-verified harmful suggestions, down from 13. The learned scorer added no repairs at this operating point. [Frozen whole-document protocol](whole-protocol.json) · [Measured results](results.json)

## Interpretation and repair

A candidate is one inflectable word in the engine's existing sentence and paragraph representation. The lattice preserves finite readings with plausible subject heads, person, number and clause relation. It also preserves noun, modifier, imperative, bare-complement, infinitival, participial, past and irrealis readings when the context licenses them. Its terminals include keeping the source, replacing one word and leaving the reading unresolved. Stronger subject evidence comes from an explicit controller, a bounded modifier, a relative clause or a supported inversion. A proposed replacement must beat keeping the source and every distinct competing replacement by the configured margin. A repair changes one UTF-8 source span and preserves supported capitalization and apostrophe styles.

Quote protection follows author settings and document structure. Dialogue, explicit quotation marks, Markdown block quotes and Fountain cues are protected by default. An author can enable standard agreement in those passages. A collective subject, a possible noun compound or an unresolved clause boundary can support leaving the text alone. The engine uses this evidence without assigning a private intention to the writer.

The second probe adds a 4 KiB quantized logistic model for the lexical finite-role decision. It learns from human-annotated English Web Treebank training tokens using neighboring words and categories, context pairs and the target lemma. Target inflection is excluded as a feature. The training check uses a seeded instance split within EWT and measures role classification. The independent prose experiments measure repair decisions. The model changes finite and nominal support by opposite signed adjustments clipped to seven points. It leaves the grammar's candidate and edit inventory intact. [Model input and attribution](../../../data/agreement-lexicon.md) · [Universal Dependencies format](https://universaldependencies.org/format.html)

At a given threshold, the selective policy compares decisions at both ends of the adjustment interval. Every repair moves by the same amount, so the winning replacement is stable and its advantage over keeping the text is monotone. When both endpoints agree, the exact score cannot change the action. The always-scored comparison computes a model score at every admitted site under the same compatibility constraints. This permits a direct count of avoided calls and an exact action-equivalence check.

| Controlled feature | Context that needs a repair | Context that licenses keeping the source |
| --- | --- | --- |
| Imperative | “The report change promptly.” | “Report changes promptly.” |
| Governing head | “The keys, along with the map, was missing.” | “The key, along with the maps, was missing.” |
| Noun and verb | “She watch him.”, resolved by the learned scorer | “Her watch is broken.” |
| Mood | “I know she were here.” | “I wish she were here.” |
| Author preference | “The doors is locked.” in narration | The same words in protected dialogue |
| Nonfinite complement | “She sometimes help him.”, resolved by the learned scorer | “She can sometimes help him.” |

The lattice recovers repairs across paired adjuncts, question inversion and unmarked relatives that the original rules miss. It passes 22 of 25 controlled cases, up from 16. Both learned modes pass 24 by adding repairs for ambiguous lexical verbs. All four methods miss the invented “The barn house them during the winter.” The learned lexical prior favors the noun reading. [Controlled inputs](pairs.json)

## Natural writing confirmation

Earlier FCE, CoNLL, BLiMP and agreement-template evidence was development material. Each new round reserved untouched sources and recorded annotation rules, actual score cuts and selection criteria before evaluating repairs. The process retained failed rounds and used new data after each substantive revision.

| Confirmation round | Original exact matches | Lattice exact matches | Reference mismatches, original → lattice | Syntax-verified harm, original → lattice | Outcome |
| --- | ---: | ---: | ---: | ---: | --- |
| CWEB test and GUM test | 8 | 8 | 76 → 65 | 0 → 0 | CWEB mismatch reduction fell short of the 20% gate |
| GMEG Wiki, JFLEG and GUM dev | 14 | 11 | 33 → 21 | 5 → 0 | Lost three human-supported matches |
| Write & Improve A and GUM train | 133 | 142 | 240 → 208 | 13 → 6 | Passed the frozen accuracy gate |

The first revision strengthened guards around opaque boundaries, compound nouns and modifiers and added more subject paths. The second narrowed the noun guard when a finite relative or a direct object gives competing evidence, kept grammatical markers during adverb trimming and added a subject path across a reduced participial modifier. Its third-round gain was 23 exact repairs with 14 losses. The 95% paired writer/document bootstrap interval for the difference in exact matches was −3 to +21. The whole-document run evaluated 1,046 original learner documents from distinct writers and 85 GUM controls across eight prose genres. [CWEB](https://aclanthology.org/2020.emnlp-main.680/) · [GMEG](https://aclanthology.org/Q19-1032/) · [JFLEG](https://aclanthology.org/E17-2037/) · [Write & Improve](https://aclanthology.org/W19-4406/) · [GUM](https://universaldependencies.org/treebanks/en_gum/)

Two authored regression cases added after selection exposed gaps in the handling of relative *that* and nominalized adjectives inside a modifier. The shipping regression rerun used the same threshold and documents. W&I exact precision rose from 37.9% to 43.3% and exact recall from 24.5% to 27.3%. The shipping lattice gained 27 exact repairs and lost 12. It gained 16 lexical, 8 *have* or *do*, and 3 *be* repairs. It lost 6 lexical, 2 *have* or *do*, and 4 *be* repairs. The whole set yielded 211 reference mismatches, down from 240. [Frozen and shipping results](results.json)

CWEB and W&I use released edits with ERRANT agreement labels. The GMEG and JFLEG comparison requires two of four editors to support the same inflection edit. These aligned forms include cases of nominal ambiguity and editorial variation. For instance, a reference changed plural *data were* to singular *data was*, and a second changed plural agreement with a pop duo's name. Those reference losses have a different author-facing interpretation from failing to repair agreement with a singular relative antecedent. A mismatch remains unadjudicated unless independent syntax evidence establishes harm. The GUM harm checks require an aligned human-labeled token with a nonverbal role, marked mood or nonfinite form, or a clear pronoun agreement violation caused by the edit. Remaining suggestions were unadjudicated. Retrospective runs on CWEB and GMEG/JFLEG still show domain-dependent coverage losses. [Initial protocol](protocol.json) · [Second protocol](replication-protocol.json) · [ERRANT](https://aclanthology.org/P17-1074/)

## Operating points and ablations

The precision–recall and risk–coverage curves use actual integer margins 1, 3, 5, 6, 7, 8, 9, 10, 12, 16 and 32. Exact precision counts matching issued repairs and recall counts exact matches over every eligible reference span. Coverage counts emitted edits over the same admitted sites for all systems. Risk against the references counts exact mismatches per emitted edit. Syntax-verified harm divided by issued edits gives a separate lower bound on harmful-suggestion risk. Empty emissions have undefined risk. The original rules supply one operating point. [Curve points](curves.csv) · [Selective classification formulation](https://papers.neurips.cc/paper_files/paper/2017/hash/4a8423d5e91fda00bb7e46540e2b0cf1-Abstract.html)

![Precision–recall and risk–coverage on the whole-document confirmation set](curves.png)

Selective and always scoring produced identical actions at every tested cut. At margin 6 the selective policy invoked the model on 6 of 31,181 admitted sites, saving 99.98% of calls. Removing the model also produced identical actions at that margin. Before the integration fixes, selective scoring found two more reference repairs than the lattice at margin 5 with the same number of mismatches. The shipping rerun produced identical actions at margin 5 as well. The shipping lattice emitted 150 edits and recovered 66 reference repairs at margin 8, compared with 359 and 148 at margin 6. The loss in recall is material. The default remains the margin-6 lattice under the predeclared rule.

## Retained analysis and integration

The engine keeps findings by paragraph and recomputes changed paragraphs from the shared source representation. Quotation-state convergence can invalidate later paragraphs after an earlier edit. On-demand explanations give ranked roles, subject spans, number, person and actions in the requested revision. In Rust and WASM, callers can inspect a UTF-8 byte and apply an active finding by revision and ID. Node exposes the same operations through its worker in CJS and ESM. The CLI prints structured readings with `--json --explain-byte`. LSP diagnostics carry the governing subject in related information with UTF-16 positions.

A cumulative deterministic replay on the 185,323-word Standard Ebooks edition of *Great Expectations* preserves edits across 75 revisions. It includes mid-document insertions with multi-paragraph quotes, removals, UTF-8 replacements and new agreement contexts. Replay compares all projected findings and counts with fresh analysis and with a full-buffer replacement baseline that reuses unchanged tokenized paragraphs. It checks original byte spans, obsolete repair rejection and cancellation. Markdown and Fountain replays exercise format-specific segmentation. [Replay implementation](../../../examples/performance/replay.rs) · [Source edition](https://standardebooks.org/ebooks/charles-dickens/great-expectations)

| Native policy and update path | Submission p95 | Completion p95 | Process peak RSS | Allocated across edits | Estimated text bytes moved |
| --- | ---: | ---: | ---: | ---: | ---: |
| Incumbent with deltas | 0.50 ms | 0.56 ms | 22.0 MiB | 6.89 MiB | 69.8 MiB |
| Lattice with deltas | 0.62 ms | 0.68 ms | 21.9 MiB | 6.89 MiB | 69.8 MiB |
| Lattice with full-buffer memoization | 4.98 ms | 5.03 ms | 26.1 MiB | 532 MiB | 218 MiB |
| Fresh lattice parse | 42.16 ms | 78.48 ms | 32.4 MiB | 1,555 MiB | 146 MiB |

The lattice's p95 for a newly added local finding was 0.73 ms across emitting edits. All 75 plain-text, 7 Markdown and 7 Fountain revisions matched fresh and memoized analysis. The replay found zero stale suggestions and rejected 81 obsolete repair attempts. The p95 cancellation response was 9.1 microseconds across 20 trials. The process RSS includes the lexicon, model and benchmark buffers. The retained lattice estimate was 12.43 MiB. The text-movement estimate accounts for source and prose copies and suffix shifts. Allocation volume also counts other allocations and reallocations.

On the same trace, selective scoring made 4 model calls across edits versus 384 for always scoring. The initial analysis phase was 30.5 ms with selective scoring and 37.5 ms with always scoring. The 0.67 ms and 0.63 ms edit-completion p95 values were close. These timings measure a pinned native CPU workload on Linux WSL2. The verification also covered Rust 1.89, the CLI, LSP, the Node worker and strict types, and the WASM JavaScript binding. [Latency and memory measurements](results.json)

## Reproducing the study

Each protocol contains source URLs and SHA-256 checksums. Store the source files under distinct input directories and keep the original basenames specified by each protocol. The three GUM files use the same local name in different input directories. The scorer verifies checksums before evaluation. The evaluated corpora stay outside the repository and the package. [Input locks](protocol.json) · [Replication input locks](replication-protocol.json) · [Whole-document input locks](whole-protocol.json)

```bash
root="$PWD"
work="$root/target/minimal-repair-reproduction"
export CARGO_TARGET_DIR="$work/build"
cargo build --locked --release -p bluepencil --bin bluepencil --example performance
export BLUEPENCIL_REPRO_BINARY="$CARGO_TARGET_DIR/release/bluepencil"
cat > "$work/incumbent" <<'SH'
#!/usr/bin/env bash
exec "$BLUEPENCIL_REPRO_BINARY" "${@:1:4}" --strategy incumbent "${@:5}"
SH
chmod +x "$work/incumbent"
uv run --no-project python benchmarks/quality/minimal_repair/whole_documents.py \
  "$BLUEPENCIL_REPRO_BINARY" "$work/incumbent" "$work/whole-inputs" \
  "$work/whole-scratch" "$work/whole.json"
uv run --no-project --with matplotlib python benchmarks/quality/minimal_repair/plot.py \
  "$work/whole.json" "$work/curves.png"
"$CARGO_TARGET_DIR/release/examples/performance" --agreement-replay \
  "$work/great-expectations.txt" retained 64 lattice cumulative
```

Use `evaluate.py --split pairs` for controlled cases, `evaluate.py --split test` for CWEB and `replicate.py` for GMEG and JFLEG. Each takes the candidate and incumbent executables and an isolated scratch directory. The confirmation manifests identify the original candidate versions. Authored regression cases exposed missing finite readings and a quantity guard that could cross a sentence boundary after the third selection. The final regression rerun records the deployed engine's measurements at the same threshold. [First freeze](freeze.json) · [Second freeze](replication-freeze.json) · [Third freeze](whole-freeze.json)

## Independent paper scope

The strongest research question is whether minimal repairs with explicit competing readings preserve user-relevant coverage while reducing harmful interventions. The corpus and incremental traces support separate, falsifiable claims about repair quality, invocation savings and editor responsiveness. The endpoint test proves action equivalence for this bounded score family. The runtime and corpus experiments measure its behavior in this implementation.

The observed recall improvement is modest and its interval includes zero. Coverage remains low, including on the whole-document corpus, and scores measure support margins. An independent paper needs a fresh set of complete native drafts, hard quote and dialect examples and blinded adjudication by multiple editors. Sample both unmatched suggestions and missed reference edits. Report disagreement and uncertain cases, compare against calibrated grammar baselines, and freeze the learned operating point prospectively. Measure useful suggestions and harm separately by genre, construction and author preference. That design would test whether the quality gains extend to authors beyond this sample and whether conditional scoring adds enough useful repairs to justify deployment.
