# Quality and limits

bluepencil's deterministic rules are meant to surface passages for a writer to review. They do not score writing quality or decide what to change. Repeated words in dialogue, familiar expressions used literally, and deliberate rhythm can all be worth keeping.

## Reproducible rule check

[`benchmarks/quality/cases.json`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/cases.json) contains 22 labeled synthetic sentences for five rules. Run `BLUEPENCIL_BIN=target/debug/bluepencil node benchmarks/quality/run.mjs` after building the CLI. Version 0.3.0 finds all 11 positives and leaves all 11 controls clear. An earlier implementation flagged the literal “piece of cake” control.

The passive detector uses a verb pattern and a short list of common state adjectives. It can mistake an adjective for a passive construction or miss a passive without a nearby *be* verb. Cliché matching recognizes limited literal contexts with clear lexical cues.

Run `node benchmarks/quality/contextual.mjs` with a built Node addon to check 17 controlled cases. Echo, repeated starter, rhythm monotony, cliché, and repeated phrase have six positive cases and eleven controls altogether. The controls include parallel openings, quoted replies, dialect, and deliberate emphasis. The current version detects all six positives and leaves all eleven controls clear.

Pass the [IteraTeR human document test split](https://huggingface.co/datasets/wanyu/IteraTeR_human_doc/resolve/3b0bdabb090d04062ebc17e54ac889a64f5cb791/test.json) as the first argument to reuse the unchanged 51-document set. The script verifies its checksum and reports finding counts and overlap with independently annotated human edits. One fluency edit met the script's narrow lexical echo criterion and the engine missed it. The edit annotations capture editorial intent at broader spans. A finding outside an edited span has unknown usefulness. Fiction-specific precision, recall, and harmful false-positive rates remain unmeasured on independently annotated prose.

For author-relative lexical rates, pass `--author-reference` once per comparable reference file to `bluepencil overused`. The profile accepts at least three samples of 100 words each, weights each file equally, and compares the new prose with a conservative rate derived from the median and median absolute deviation. A word must occur in a majority of reference samples to be judged against that profile.

## Browser observations

The [browser writing desk](browser.md) analyzes documents up to 16 MiB and retrieves findings near the visible text. Its display limit applies to a buffered view, rather than the manuscript's beginning. Its contextual filters suppress conversational perception words, sensory descriptions such as “smelled of rain,” and narration patterns caused by dialogue. Tense and person observations require a strong manuscript-wide baseline. These choices have regression coverage in `crates/bluepencil-web/src/manuscript/tests.rs`; they do not establish precision on real manuscripts.

Browser integration checks cover synthetic manuscripts above the former size limit and at the 16 MiB boundary, observations near their endings, scrolling, type switches, charts and navigation, cancellation, and mobile errors. Run the [browser checks](https://github.com/writerslogic/bluepencil/blob/main/CONTRIBUTING.md#browser-writing-desk) to reproduce them. The chart describes sentence length, paragraph length, dialogue, and observation density; it does not measure narrative quality or infer scene pace.

A credible estimate of writer-facing precision will need a larger, consented set of real passages, multiple human annotators, a published labeling guide, and per-rule results. No claim about performance on real manuscripts is made from the synthetic fixture.

## Finite agreement

The current engine ranks competing subject and word-role readings against leaving the text unchanged. At the frozen threshold of 6, the shipping regression run recovered 148 of 543 annotated edits in Write & Improve documents, compared with 133 for the original rules. Syntax-verified harms on separate GUM controls fell from 13 to 6. The reports and runnable protocols cover all confirmation rounds, confidence thresholds, model ablations and edit replay. [Minimal repair study](../../benchmarks/quality/minimal_repair/README.md)

### Prior agreement experiments

BluePencil checks finite English subject–verb agreement over the document's existing words and source spans. An inflectable verb becomes a candidate. A bounded clause analysis looks for a subject that licenses a different form, including through prepositional modifiers, relative clauses, and some explicit existential constructions. Attested word readings help establish number and expose ambiguous forms. Competing readings, modal and infinitival contexts, irrealis and mandative uses, and selected collective nouns can withhold a correction. A finding offers one source-span replacement and an adjacent or distant subject span as evidence. [Lexical data and attribution](../../data/agreement-lexicon.md)

By default the check preserves the author's dialogue and quotations. An author can request standard agreement within them using `--include-quotes` or `agreement_in_quotes`. The policy uses mechanical quote delimiters, Markdown block quotes, and Fountain cues. It leaves dialect interpretation to the writer. Recorded apostrophe styles and compatible capitalization carry into the replacement.

The retained engine composes quotation effects across paragraphs and recomputes dependent input states until they converge. An edit can therefore invalidate untouched prose inside a quotation while retaining findings and identities beyond its closing boundary. Ordinary edits inside literal Markdown and eligible Fountain lines take a local parsing path. Structural markup changes can require a full mask pass. Grammar work checks cancellation between units of at most 512 words. `status` reports processing completeness, and `work.agreement_candidates` and `work.agreement_abstained` report cumulative coverage across revisions.

### Evaluation design

FCE and six agreement families of BLiMP use fixed development and confirmation splits. Development preceded the first confirmation. After the FCE confirmation exposed imperative and noun-phrase errors, the final implementation adds finite-slot checks. CoNLL-2014's two official references provide an additional confirmation for that change. The final implementation's results on the original confirmation material are retrospective. [Protocol and hashes](../../benchmarks/quality/agreement-protocol.json), [FCE and W&I](https://www.cl.cam.ac.uk/research/nl/bea2019st/), [BLiMP](https://aclanthology.org/2020.tacl-1.25/), [CoNLL-2014](https://aclanthology.org/W14-1701/)

The span metric compares typed agreement detections at the target verb. The repair metric also requires the exact replacement from the reference. BLiMP pairs formed by changing the subject contribute to detection. Its one-prefix pairs supply the exact correction references, including some pairs that differ in tense as well as number. The learner all-edit score includes every annotated edit type. The scorer normalizes apostrophes, detokenizes M2, and compares exact spans and top replacements. These are local scores under that protocol. [Scorer](../../benchmarks/quality/agreement_eval.py)

Harper 3.3.0 and LanguageTool 6.9-SNAPSHOT use their default US English rules. LanguageTool runs locally with the December 1, 2026 open distribution. The two open, single-model taggers are DeepQuill GECToR at threshold 0.6 and Kotoshu grammar-en-cc v0.2.0 with four rounds and threshold 0.5. The ONNX adapter uses the published word-piece alignment and records unsupported tags and truncation. Model inputs, runtime, and alignment choices are recorded with the scores. [Harper release](https://github.com/Automattic/harper/releases/tag/v3.3.0), [LanguageTool server](https://dev.languagetool.org/http-server.html), [DeepQuill model](https://huggingface.co/deepquillapp/gector-grammar), [Kotoshu model](https://huggingface.co/kotoshu/grammar-en-cc)

Published results supply context for broader tasks. Fine-tuned Gemma 2 and optimized Qwen3-8B prompts evaluate general minimal-edit correction. Edit-level majority voting uses multiple decodes and has a different inference budget. JFLEG uses holistic fluency edits. Those scores belong to their respective evaluations. [Minimal-edit fine-tuning](https://aclanthology.org/2025.bea-1.9/), [Prompt optimization](https://aclanthology.org/2026.findings-emnlp.1049/), [Majority voting](https://aclanthology.org/2026.bea-1.60/), [JFLEG](https://aclanthology.org/E17-2037/)

### Results

On the fixed BLiMP confirmation set of 5,400 pairs, the initial candidate detected 3,042 errors at 96.7% precision. LanguageTool detected 2,035 at 96.8%. At their common 37.7% recall, expected false alerts per 1,000 clean items were 4.09 for BluePencil and 7.78 for LanguageTool, a 47% reduction. The paired 95% interval for the difference was −5.81 to −1.62 per 1,000. The final implementation's retrospective scores were 3,029 detections at 96.7% precision and 4.11 false alerts per 1,000 at matched recall. Its matched-recall differences were −17.60 per 1,000 against Kotoshu and −1.28 against DeepQuill. Harper detected one target, leaving a common recall too small for a meaningful comparison. The 1,200 paired bootstrap replicates resample the same item pairs and estimate uncertainty within the six fixed template families. Matching recall thins predictions analytically from the observed operating points.

| System | BLiMP exact repair F0.5 | FCE exact repair F0.5 | CoNLL-2014 ref. 0 / ref. 1 exact repair F0.5 |
| --- | ---: | ---: | ---: |
| BluePencil final | 70.9 | 43.8 | 34.0 / 29.5 |
| Harper | 0.1 | 7.1 | 0.0 / 0.0 |
| LanguageTool | 61.4 | 43.5 | 28.2 / 27.7 |
| DeepQuill | 21.1 | 36.9 | 40.5 / 30.2 |
| Kotoshu | 49.5 | 54.6 | 21.0 / 26.4 |

FCE yielded 19 exact repairs out of 89 gold agreement edits. Rechecking the original FCE confirmation after the finite-slot change reduced agreement alerts on 903 reference-clean sentences from three to zero at the same recall. The independent CoNLL-2014 follow-up preserved 18 exact repairs for each annotator while reducing total agreement proposals from 43 to 40. With annotator 0, BluePencil still gave three clean alerts and LanguageTool gave zero. Kotoshu led FCE, and DeepQuill had higher exact-repair recall on both CoNLL-2014 references. All-edit correction scores and per-family breakdowns are in the results. [Measured results](../../benchmarks/quality/agreement-results.json)

The first development candidate confused verbs inside relative clauses with the matrix verb and overread nominal fragments and interrogatives. It found 6 of 46 agreement errors and raised 13 clean alerts on FCE development. The selected candidate found 14 with zero clean alerts. A retrospective review of the original FCE confirmation identified nine clear failures involving commands, nouns and their number, or unjustified relative attachment. The finite-slot revision removed eight of those proposals. It still proposed pluralizing a noun in a title-like phrase. Other unresolved cases involve coordination, disrupted syntax, and a choice between changing the verb and changing the noun. This review measures those inspected failures. Meaning preservation across unseen manuscripts requires further human adjudication.

### Creative prose and ablations

The W&I story subset contains 55 complete learner narratives by 55 writers outside W&I development. Selection used openings before scoring and retained the corpus's independent editing labels. BluePencil repaired 3 of 6 annotated agreement errors, Kotoshu 6, DeepQuill 1, and Harper and LanguageTool 0. BluePencil offered 12 agreement suggestions in total. The small positive count limits inference. Prompt reuse and possible overlap with neural training data are uncontrolled. [Story selection and label projection](../../benchmarks/quality/agreement_story.py)

Sixty excerpts from five published works yielded six BluePencil agreement alerts, or 0.32 per 1,000 words. Enabling checking inside quotations raised the count to nine. Harper and LanguageTool each produced one agreement alert. These are alert-burden observations on published prose. The 2025 Standard Ebooks repair search surfaced four noun-number edits with verb homographs and zero verified finite agreement repairs. The positive creative evidence therefore comes from annotated learner narratives, with published fiction contributing alert counts. [Pinned author and work protocol](../../benchmarks/quality/agreement-protocol.json), [Standard Ebooks repair process](https://standardebooks.org/contribute/report-errors-upstream)

| Final implementation ablation | BLiMP detections / clean alerts | CoNLL-2014 ref. 0 detections / clean alerts |
| --- | ---: | ---: |
| Full | 3,029 / 33 | 19 / 3 |
| Adjacent subject | 1,910 / 951 | 22 / 20 |
| Suffix-based number | 2,787 / 707 | 16 / 14 |
| Accept the first conflicting reading | 3,029 / 33 | 19 / 6 |

The number ablation keeps the rest of the lexical evidence and replaces attested noun number with an `-s` heuristic. The conflict veto helped on CoNLL-2014 and had no measured effect on BLiMP. BluePencil abstained on 3,988 of 5,375 inflectable-word candidates on FCE and 6,505 of 13,624 on BLiMP. An offline exact-support ensemble that requires the CPU tagger to agree with the proposed edit raised FCE exact precision from 59.4% to 86.7% with Kotoshu and reduced recall from 21.3% to 14.6%. With DeepQuill on CoNLL-2014 ref. 0 it accepted 11 exact repairs with zero unmatched proposals, versus 18 exact repairs for the standalone engine. The ensemble costs include the tagger's entire forward pass and are reported separately.

### Edit replay and local resources

On a 1.02 MB prepared edition of *Great Expectations*, the retained engine processed the same 136 synthetic editing actions as the fresh engine and a whole-buffer reparse baseline that memoizes unchanged paragraphs. Actions included character typing, verb and Unicode substitutions, paragraph breaks, quotation changes, paste, and deletion. The timing includes the edit and finalized agreement diagnostics. A separate replay validated the emitted deltas, counts, readability and dialogue ranges. All 136 revisions for each of plain text, Markdown and Fountain matched fresh and memoized diagnostics with zero stale findings.

| Mode | p95 / p99 complete, ms | Rescanned bytes | Allocation calls | Allocation volume | Peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| Local retained edits | 0.95 / 1.53 | 131,676 | 15,801 | 8.3 MB | 21.8 MiB |
| Whole-buffer memoization | 12.35 / 14.51 | 137,361,847 | 532,710 | 1.00 GB | 29.0 MiB |
| Fresh analysis | 169.93 / 177.83 | 138,379,337 | 11,390,673 | 2.95 GB | 31.6 MiB |

Retained submission p95 was 0.87 ms. A two-core cancellation run issued requests after one work unit and a 250 µs interval. All twenty returned a cancelled status, with p95 and p99 at 1.15 ms. Rescanned bytes describe the segmentation window or mask pass and exclude copies of unchanged suffix bytes. The retained-state estimate was 12.4 MiB, including the shared document. Allocation volume counts the requested sizes of successful allocations and reallocations. Timing used a pinned Linux core on an Intel Core Ultra 9 185H.

On FCE the BluePencil CLI peaked at 14.8 MiB RSS for a batch of up to 1,000 passages. Harper peaked at 210 MiB for its CLI batches. Kotoshu and DeepQuill used 123 MiB and 244 MiB of ONNX weights, and their two-thread CPU processes peaked at 285 MiB and 870 MiB. LanguageTool's warm server peaked at approximately 1.21 GiB across its runs. These process figures include each runtime and its I/O, with workload and warmup differences recorded in the results. Agreement requires no runtime model download or accelerator in BluePencil. [Resource measurements](../../benchmarks/quality/agreement-results.json)

The evidence supports a local advantage on controlled finite agreement. BluePencil reduced matched-recall alerts against LanguageTool and both taggers on BLiMP and updated edited manuscripts faster than equivalent whole-buffer analysis. Learner and published-prose results show the remaining practical accuracy gaps. The higher-coverage taggers retain an advantage on parts of natural writing.

### Reproduce

Use the recorded archive checksums, model revisions, and edition manifests. Keep FCE and W&I under their non-commercial research terms. Download the official CoNLL-2014 test archive, Harper 3.3.0 native CLI, LanguageTool's dated standalone snapshot, both ONNX model directories with their tokenizers and labels, and the upstream GECToR `data/verb-form-vocab.txt`. Extract the archives under `work` and launch LanguageTool on loopback using Java 21. [Protocol](../../benchmarks/quality/agreement-protocol.json), [Checksums](../../benchmarks/quality/agreement-results.json), [CoNLL test archive](https://www.comp.nus.edu.sg/~nlp/conll14st/conll14st-test-data.tar.gz), [LanguageTool snapshots](https://languagetool.org/download/snapshots/), [Verb forms](https://github.com/grammarly/gector/blob/3d41d2841512d2690cffce1b5ac6795fe9a0a5dd/data/verb-form-vocab.txt)

```sh
work="$PWD/target/agreement-research"
java -Xms128m -Xmx2g -cp "$work/lt/LanguageTool-6.9-SNAPSHOT/languagetool-server.jar" \
  org.languagetool.server.HTTPServer --port 18081
```

```sh
cargo build --locked -p bluepencil --release --bin bluepencil --example performance
uv run --no-project benchmarks/quality/agreement_eval.py \
  --conll "$work/conll14st-test-data/noalt/official-2014.combined.m2" --annotator 0 \
  --verbs "$work/verb-form-vocab.txt" --out "$work/conll-rules" \
  --bluepencil target/release/bluepencil --harper "$work/harper-cli" \
  --languagetool http://127.0.0.1:18081/v2/check
uv run --locked --no-project --python 3.12 benchmarks/quality/agreement_tagger.py \
  kotoshu "$work/kotoshu" "$work/conll-rules/cases.jsonl" "$work/verb-form-vocab.txt" "$work/kotoshu-conll.json"
```

Pass `--predictions kotoshu=PATH` to reuse a completed model run. Use `deepquill` with the DeepQuill model files, and `--annotator 1` for the other CoNLL reference. Swap the corpus selector to `--m2` with FCE test M2, `--blimp` with the pinned BLiMP `data` directory, or `--fiction` with the generated story or fiction JSONL. `--dev` selects development data for FCE and BLiMP. The benchmark snapshots comparison inputs and emits scores and resource measurements into `--out`. Apply the initial patch with `git apply --unidiff-zero` in a scratch checkout to reproduce the original confirmation build. [Initial confirmation patch](../../benchmarks/quality/agreement-confirmation.patch)

```sh
uv run --no-project benchmarks/quality/agreement_story.py "$work/wi+locness" --out "$work/stories.jsonl"
uv run --no-project benchmarks/quality/agreement_fiction.py "$work/fiction" --phase test
uv run --no-project benchmarks/quality/agreement_fiction.py "$work/fiction" --phase dev
uv run --no-project benchmarks/quality/agreement_ablations.py "$work/ablations"
```

Run the ablation binaries through the same scorer with `--bluepencil`. Use `--bluepencil-quotes` for the quotation-policy ablation and `--gate RULE_PREDICTIONS:TAGGER_PREDICTIONS` for the separate exact-support ensemble. The fiction script reconstructs the replay text from the pinned edition. Run each replay mode separately on a pinned core, with two cores for the cancellation mode.

```sh
target/release/examples/performance --agreement-replay \
  "$work/fiction/charles-dickens_great-expectations.txt" retained 64
```

Replace `retained` with `memo`, `fresh`, `verify`, or `cancel` for the other measurements. `verify` also accepts `examples/novel/chapters/01-arrival.md` and `examples/screenplay/pilot.fountain`.
