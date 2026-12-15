# Quality and limits

The rules surface passages for a writer to review. They do not score writing or decide what to change: repetition in dialogue, a literal idiom, or a deliberate rhythm can all be worth keeping. No rule's precision has been measured on independently labeled fiction.

## Rule checks

- `node benchmarks/quality/run.mjs` (with `BLUEPENCIL_BIN` set) runs 22 labeled sentences for five rules.
- `node benchmarks/quality/contextual.mjs` (with the Node addon built) runs 20 cases (7 positives, 13 controls) for echoes, starters, rhythm, clichés, and repeats; the controls include parallel openings, quoted replies, and dialect.

Both pass in full.

## Published novels

[`fiction.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/fiction.py) runs the CLI over 24 pinned Project Gutenberg novels (2.7 million words) and fails when a rule gets noisier than `fiction-baseline.json`; record intended changes with `--update`.

```sh
uv run --no-project benchmarks/quality/fiction.py target/release/bluepencil target/fiction
```

Rules were tuned on 16 novels. Findings in the other eight (653,000 words), before and after this release:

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

Edited novels have almost no agreement errors or misspelled names, so most findings of those two rules are false alarms. For style rules, fewer findings means less to read, not that the rest are useful. Clichés and nominalizations rose because their lists grew.

## Stylometry

[`stylometry.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/stylometry.py) builds twelve-passage books from one novel, half with one passage from another author. On the eight held-out novels:

| Words per passage | Intruder ranked first | Intruder marked | Marked without an intruder |
| ---: | ---: | ---: | ---: |
| 1,500 | 70% | 27% | 9% |
| 3,000 | 82% | 45% | 2% |

Burrows's, Eder's, and Argamon's Delta did about as well as Cosine Delta; chi-squared, Kullback-Leibler, and Jensen-Shannon did worse. Labbé's distance and compression distance ranked intruders first more often only because they also see different names and subjects; with all but the 300 most common words hidden, their lead fell under three points.

### Human and AI-written stories

[`style_reference.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/style_reference.py) draws the chart areas from the WritingPrompts part of the [Ghostbuster data](https://github.com/vivek3141/ghostbuster-data) (Verma et al., 2024, CC BY 3.0), split by prompt: about 630 human and 630 ChatGPT stories to fit, 277 and 273 held out. Claude's 295 stories were never used to fit. Novel figures use 5,295 passages of about 500 words from the 24 novels.

| Pair | AUC, ChatGPT | AUC, Claude | Novel passages nearer ChatGPT | Worst novel |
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

Pairs with contractions, commas, or words per sentence mostly separate forum writing from formal prose, and the playground warns on any pair where 15% or more of novel passages land in the ChatGPT area. On the default pair, 21.6% of *Frankenstein* does. The stories are short and from one site and one year of models.

To regenerate, run the script with `--write`, rebuild, and run it again so the novel figures fill in:

```sh
uv run --no-project --with numpy --with scipy python -I benchmarks/quality/style_reference.py \
  target/release/bluepencil target/ghostbuster --novels target/fiction --write
```

## Profile values

- **Adjectives and adverbs** come from words the English Web Treebank tags ADJ or ADV most often ([`build_modifier_lexicon.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/build_modifier_lexicon.py)), then `-ly` and six adjective endings. Held-out precision is 0.92 and recall 0.82–0.84; density reads about 1.5 points low. The treebank is web text, not fiction.
- **Valence** ports VADER. Against vaderSentiment 3.3.2 on 38,499 novel sentences ([`valence_check.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/valence_check.py)), 98.8% of scores agree to three decimals. VADER reads words, not irony.
- **Ranges** for `ProfileValues::normalized` are the 5th and 95th percentiles over sentences and paragraphs of the 24 novels ([`profile_ranges.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/profile_ranges.py)).

## Agreement

Agreement compares possible subjects and word roles against leaving the text unchanged, and suggests a repair only when it wins by the margin (default 6). It abstains in literary syntax: noun–verb homographs ("cast a glance"), unreal conditionals, coordinated subjects, and archaic forms. On whole Write & Improve learner documents it recovered 148 of 543 annotated agreement edits, against 133 for the original rules, while syntax-verified harmful suggestions on GUM prose fell from 13 to 6. On the BLiMP agreement set it reached 96.7% precision, with fewer false alerts than LanguageTool at matched recall; neural taggers led on some natural-writing sets.

[`agreement_eval.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/agreement_eval.py) scores the CLI on FCE, BLiMP, and CoNLL-2014 under the digests in `agreement-protocol.json`. The full study, with external-tool comparisons, ablations, and edit-replay timings, is in the repository history at [`4c33fde`](https://github.com/writerslogic/bluepencil/tree/4c33fde/benchmarks/quality).
