# Quality and limits

bluepencil's deterministic rules are meant to surface passages for a writer to review. They do not score writing quality or decide what to change. Repeated words in dialogue, familiar expressions used literally, and deliberate rhythm can all be worth keeping.

## Reproducible rule check

[`benchmarks/quality/cases.json`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/cases.json) contains 22 labeled synthetic sentences for five rules. Run `BLUEPENCIL_BIN=target/debug/bluepencil node benchmarks/quality/run.mjs` after building the CLI. Version 0.3.0 finds all 11 positives and leaves all 11 controls clear. An earlier implementation flagged the literal “piece of cake” control.

The passive detector uses a verb pattern and a short list of common state adjectives. It can mistake an adjective for a passive construction or miss a passive without a nearby *be* verb. Cliché matching recognizes limited literal contexts with clear lexical cues.

Run `node benchmarks/quality/contextual.mjs` with a built Node addon to check 17 controlled cases. Echo, repeated starter, rhythm monotony, cliché, and repeated phrase have six positive cases and eleven controls altogether. The controls include parallel openings, quoted replies, dialect, and deliberate emphasis. The current version detects all six positives and leaves all eleven controls clear.

Pass the [IteraTeR human document test split](https://huggingface.co/datasets/wanyu/IteraTeR_human_doc/resolve/3b0bdabb090d04062ebc17e54ac889a64f5cb791/test.json) as the first argument to reuse the unchanged 51-document set. The script verifies its checksum and reports finding counts and overlap with independently annotated human edits. One fluency edit met the script's narrow lexical echo criterion and the engine missed it. The edit annotations capture editorial intent at broader spans. A finding outside an edited span has unknown usefulness. Fiction-specific precision, recall, and harmful false-positive rates remain unmeasured on independently annotated prose.

For author-relative lexical rates, pass `--author-reference` once per comparable reference file to `bluepencil overused`. The profile accepts at least three samples of 100 words each, weights each file equally, and compares the new prose with a conservative rate derived from the median and median absolute deviation. A word must occur in a majority of reference samples to be judged against that profile.

## Published novels

[`benchmarks/quality/fiction.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/fiction.py) runs the CLI over 24 novels from Project Gutenberg, 2.7 million words in all. It downloads the texts and checks them against pinned digests.

```sh
uv run --no-project benchmarks/quality/fiction.py target/release/bluepencil target/fiction
```

Rules were tuned on 16 of the novels. The other eight were run only to report a result. The table counts findings in those eight (653,000 words) before and after the changes in this release.

| Rule | Before | After |
| --- | ---: | ---: |
| agreement | 128 | 69 |
| continuity | 119 | 21 |
| tense | 140 | 133 |
| person | 4 | 4 |
| echoes | 17,355 | 11,219 |
| filter words | 12,896 | 7,896 |
| hedges | 6,723 | 3,706 |
| passive | 4,006 | 3,062 |
| overused | 10,562 | 7,833 |
| adverbs | 7,565 | 7,478 |
| clichés | 10 | 165 |
| nominalizations | 3 | 43 |

An edited novel should have almost no agreement errors or misspelled names, so most findings from those two rules are false alarms. For the style rules a lower count means less to read through. It does not show that the remaining findings are useful, because nobody has labeled them. Clichés and nominalizations rose because their lists grew.

The script compares each run with `fiction-baseline.json` and exits with an error when a rule gets noisier. After an intended change, record the new counts with `--update`.

## Stylometry

[`benchmarks/quality/stylometry.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/stylometry.py) builds books of twelve passages from one of the novels above. In half of them, one passage comes from a novel by another author. A good comparison ranks that passage furthest and marks it as standing out, and marks nothing in a book without one.

```sh
uv run --no-project benchmarks/quality/stylometry.py target/fiction target/release/bluepencil --split confirmation --size 3000
```

The table gives the results on the eight held-out novels. Before is this command's first version, Burrows's Delta on words alone, which marked nothing; the table applies the same four-deviation rule to its distances. Each passage size ran 56 books with an intruder and 56 without, or 49 of each at 3,000 words, where one novel was too short.

| Words per passage | Ranked first, before | Ranked first, after | Marked, after | Marked without an intruder, after |
| ---: | ---: | ---: | ---: | ---: |
| 1,500 | 61% | 70% | 27% | 9% |
| 3,000 | 69% | 82% | 45% | 2% |

The threshold rule was chosen on the development novels before these results were read. With 3 to 20 passages per book, development books without an intruder were marked in 2% to 7% of cases, and in up to 12% for eight passages of 3,000 words.

On the 16 development novels, the intruder ranked first in 66% and 85% of books, and was marked in 23% and 40%. A mark appeared in 4% and 6% of books without an intruder. Some of those marks are real changes of voice, such as the letters in an epistolary novel.

Several changes did not help, and were left out:

- Standardizing each part against only the others.
- Comparing only words found in at least half the parts.
- Dropping personal pronouns.
- Dropping quoted words cut the share ranked first by about half, because dialogue carries the author's habits too and its removal shortens the passages.

Other distances were tried on the same 100 words in a prototype on the development novels, with each one's mark set to 5% of books without an intruder. Burrows's, Eder's, and Argamon's quadratic Delta did as well as Cosine Delta, within a few points; Kilgarriff's chi-squared, Kullback-Leibler, and Jensen-Shannon divergence did worse. Labbé's intertextual distance and compression distance (LZMA) ranked the intruder first more often, 87% and 97% of books at 3,000 words against 77%, but they compare every word, so they also see that another novel has other names and subjects. With all but the 300 most common words hidden, their lead fell under three points, and compression distance marked 13% of intruders against Cosine Delta's 52%. A chapter set in another place is not a change of style, so neither was added.

### Human and AI-written stories

[`benchmarks/quality/style_reference.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/style_reference.py) draws the areas of the `stylometry --chart` and browser chart from the WritingPrompts part of the [Ghostbuster data](https://github.com/vivek3141/ghostbuster-data) (Verma et al., 2024, CC BY 3.0), pinned to one commit. Stories are split by prompt: 634 human and 633 ChatGPT stories to choose the measures and draw the areas, and 277 human and 273 ChatGPT stories held out. The 295 Claude stories were never used to choose or draw anything.

```sh
uv run --no-project --with numpy --with scipy python -I benchmarks/quality/style_reference.py target/release/bluepencil target/ghostbuster --novels target/fiction --write
```

The novel figures come from the binary's own `stylometry --chart` passages. After the chart measures change, run the command, rebuild, and run it again: the first run writes the areas without novel figures, and the reference test fails until the second fills them in.

Of 27 measures that do not depend on markup or typography, the pair with the best five-fold cross-validated AUC on the fitted stories was the share of words over six letters with the variation in sentence length (0.99). Paragraph and typography measures were left out because the human stories are plain text from a forum. The chart offers that pair first, and every pair of six readable measures, each with areas of its own drawn from the fitted stories alone. The grids are 32 by 32; on the held-out stories they score within 0.004 of the densities they sample.

Each row gives held-out AUC against human stories for ChatGPT and for Claude, never fitted, and the share of the chart's 5,295 passages of about 500 words from the 24 published novels above that land nearer the ChatGPT stories, with the highest share in any one novel.

| Pair | ChatGPT | Claude | Novels nearer ChatGPT | Most in one novel |
| --- | ---: | ---: | ---: | ---: |
| Long words, sentence variation (default) | 0.988 | 0.836 | 4.9% | 21.6% |
| Long words, words per sentence | 0.970 | 0.751 | 4.8% | 18.0% |
| Long words, contractions | 0.972 | 0.811 | 28.6% | 81.8% |
| Long words, commas | 0.980 | 0.697 | 16.4% | 52.2% |
| Long words, MTLD | 0.974 | 0.773 | 14.4% | 47.3% |
| Sentence variation, words per sentence | 0.976 | 0.739 | 1.4% | 9.2% |
| Sentence variation, contractions | 0.971 | 0.814 | 12.2% | 36.9% |
| Sentence variation, commas | 0.980 | 0.705 | 8.2% | 24.6% |
| Sentence variation, MTLD | 0.973 | 0.793 | 5.7% | 18.7% |
| Words per sentence, contractions | 0.936 | 0.695 | 34.6% | 70.8% |
| Words per sentence, commas | 0.937 | 0.507 | 31.2% | 55.4% |
| Words per sentence, MTLD | 0.905 | 0.611 | 30.3% | 46.2% |
| Contractions, commas | 0.963 | 0.697 | 63.5% | 97.6% |
| Contractions, MTLD | 0.946 | 0.828 | 63.0% | 99.6% |
| Commas, MTLD | 0.905 | 0.559 | 42.9% | 73.9% |

On the default pair, none of the passages land nearer the ChatGPT stories in seven of the novels, but 21.6% do in *Frankenstein*, 15.4% in *The Time Machine*, 15.3% in *The Age of Innocence*, and 12.6% in *Middlemarch*, all written long before any language model. Pairs with contractions, commas, or words per sentence separate forum writing from formal prose more than people from ChatGPT: much published fiction lands in the ChatGPT area, and the playground warns beside any pair where 15% or more of the novels' passages do. The stories are short, and from one site and one year of models. The chart describes how a passage reads against these two groups, not who wrote it.

## Chart values

`profile` adds three measures that need data of their own.

**Adjectives and adverbs.** [`build_modifier_lexicon.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/build_modifier_lexicon.py) lists the words the English Web Treebank training split tags ADJ or ADV more often than anything else. Words it never saw fall back to the `-ly` adverb rule and to six adjective endings (*-ous*, *-ful*, *-less*, *-able*, *-ible*, *-ical*), each an adjective in at least 85% of the rare training words that carry it; *-ive* (80%) and *-ish* (45%) were left out because they cost precision. On the held-out splits, against the treebank's own tags:

| Split | Precision | Recall | Density found | Density in the treebank |
| --- | ---: | ---: | ---: | ---: |
| Development | 0.922 | 0.816 | 12.9% | 14.6% |
| Test | 0.925 | 0.843 | 13.0% | 14.2% |

The endings raised recall on both splits (from 0.812 and 0.839) without lowering precision. The density runs about 1.5 points low, mostly from words such as *there*, *as*, and *out*, which are adverbs only in some uses. The treebank is web text, not fiction, so these figures are a guide.

**Valence.** `analysis::valence` ports VADER (Hutto and Gilbert 2014): its lexicon and its rules for boosters, negation, "but", capitals, and punctuation. [`valence_check.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/valence_check.py) compares it with the reference vaderSentiment 3.3.2 on 38,499 sentences from six of the novels: 98.8% of scores agree to three decimals, the correlation is 0.997, and 99.4% fall in the same class (positive, neutral, or negative at ±0.05). The rest differ because the port strips punctuation from words of two letters or fewer, so that "No," reads as *no*. VADER was built for social media posts; it reads words, not irony or context.

**Ranges.** [`profile_ranges.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/profile_ranges.py) gives the 5th and 95th percentiles of each value over 131,392 sentences of five or more words and 32,085 paragraphs of twenty or more in the 24 published novels. `ProfileValues::normalized` maps those ranges onto 0 to 1.

## Browser observations

The [browser writing desk](browser.md) analyzes documents up to 16 MiB and retrieves findings near the visible text. Its display limit applies to a buffered view, rather than the manuscript's beginning. Its contextual filters suppress conversational perception words, sensory descriptions such as “smelled of rain,” and narration patterns caused by dialogue. Tense and person observations require a strong manuscript-wide baseline. These choices have regression coverage in `crates/bluepencil-web/src/manuscript/tests.rs`; they do not establish precision on real manuscripts.

Browser integration checks cover synthetic manuscripts above the former size limit and at the 16 MiB boundary, observations near their endings, scrolling, type switches, charts and navigation, cancellation, and mobile errors. Run the [browser checks](https://github.com/writerslogic/bluepencil/blob/main/CONTRIBUTING.md#browser-writing-desk) to reproduce them. The chart describes sentence length, paragraph length, dialogue, and observation density; it does not measure narrative quality or infer scene pace.

A credible estimate of writer-facing precision will need a larger, consented set of real passages, multiple human annotators, a published labeling guide, and per-rule results. No claim about performance on real manuscripts is made from the synthetic fixture.

## Finite agreement

The current engine ranks competing subject and word-role readings against leaving the text unchanged. At the frozen threshold of 6, the shipping regression run recovered 148 of 543 annotated edits in Write & Improve documents, compared with 133 for the original rules. Syntax-verified harms on separate GUM controls fell from 13 to 6. The reports and runnable protocols cover all confirmation rounds, confidence thresholds, model ablations and edit replay. [Minimal repair study](../../benchmarks/quality/minimal_repair/README.md)

A later pass withholds corrections in literary syntax: nouns that share a spelling with a verb ("cast a glance"), unreal conditionals, coordinated subjects, and archaic forms. It was developed on novels and checked against the learner sets below, which had been used before, so these scores are retrospective. On BLiMP confirmation, detections fell from 2,942 to 2,913 of 5,400 at 97.6% precision. FCE kept all 19 exact repairs with 32 proposals instead of 34. CoNLL-2014 kept 20 exact repairs with annotator 0 and went from 22 to 20 with annotator 1, with 38 proposals instead of 44.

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
