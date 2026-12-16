# Quality and limits

The rules surface passages for a writer to review. They do not score writing or decide what to change: repetition in dialogue, a literal idiom, or a deliberate rhythm can all be worth keeping. [Which findings are shown](#which-findings-are-shown) says how often each kind proved worth marking; no editor has checked those labels.

## Rule checks

- `node benchmarks/quality/run.mjs` (with `BLUEPENCIL_BIN` set) runs 22 labeled sentences for five rules.
- `node benchmarks/quality/contextual.mjs` (with the Node addon built) runs 23 cases (9 positives, 14 controls) for echoes, starters, rhythm, clichés, and repeats; the controls include parallel openings, quoted replies, and dialect.

Both pass in full.

## Published novels

[`fiction.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/fiction.py) runs the CLI over 24 pinned Project Gutenberg novels (2.7 million words) and fails when a rule gets noisier than `fiction-baseline.json`; record intended changes with `--update`.

```sh
uv run --no-project benchmarks/quality/fiction.py target/release/bluepencil target/fiction
```

Rules were tuned on 16 novels. Findings in the other eight (653,000 words), before and after this release:

| Rule | Before | After |
| --- | ---: | ---: |
| agreement | 128 | 46 |
| continuity | 119 | 21 |
| tense | 140 | 133 |
| person | 4 | 2 |
| echoes | 17,355 | 11,139 |
| filter words | 12,896 | 7,743 |
| hedges | 6,723 | 3,538 |
| passive | 4,006 | 3,062 |
| overused | 10,562 | 7,803 |
| adverbs | 7,565 | 6,442 |
| clichés | 10 | 197 |
| nominalizations | 3 | 43 |

Edited novels have almost no agreement errors or misspelled names, so most findings of those two rules are false alarms. For style rules, fewer findings means less to read, not that the rest are useful. Clichés and nominalizations rose because their lists grew.

## Which findings are shown

`review`, the language server, and the editors list a finding when its kind scores at least 20: about how many in a hundred of that kind an editor would be likely to mark. `--all`, or `confidence = 0` under `[review]`, lists everything. The other commands, `check`, and `report` count everything.

The scores come from 3,990 findings labeled useful, right but not useful, or wrong: 3,053 in the 24 novels and 937 in 429 short stories posted to a writing forum. With the rules and scores fixed at [`88f62bd`](https://github.com/writerslogic/bluepencil/commit/88f62bd), 1,120 findings in 412 more of those stories were labeled and measured once:

| | Per 1,000 words | Useful | Right | Harmful edit |
| --- | ---: | ---: | ---: | ---: |
| Shown, the text behind the scores | 4.4 | 47% | 95% | 1% |
| Shown, the other 412 stories | 4.1 | 41% | 92% | 3% |
| Hidden, the text behind the scores | 59.1 | 8% | 91% | 0% |
| Hidden, the other 412 stories | 62.9 | 12% | 95% | 1% |

`node benchmarks/quality/precision/precision.mjs measure drafts-confirmation` prints each kind, for the rules as they are now.

- **Expect about four in ten of the findings shown to be useful in a draft like these**, and fewer in an edited novel. The stories are by amateurs, mostly unrevised, and about 500 words long. No manuscript of a novel was measured.
- **About four in five useful findings are hidden**, because they sit among many more that are not. Echoes, adverbs, hedges, passives, monotony, and repeated phrases are hidden whole or almost whole: use `--all`, or their own commands, when you revise for one of them. No group of adverbs or echoes tried so far was useful often enough to show.
- Some words are shown only in the uses that were often useful. "Very tired" is shown, and "not very tired" is not; "she saw the door open" is shown, and "she felt" and "she knew" are not. Filter words are still the weakest common kind: 28% were useful in the 412 stories.
- Long sentences are shown from 46 words. Between 46 and 55 words, 18 of the 35 labeled in the stories were useful, but only 4 of the 44 in the novels, most of which are from the nineteenth century. In prose of that kind, expect more findings you would leave alone.
- **Agreement did badly in the 412 stories**: where the subject was a noun, 23 of 31 reports were false alarms, such as "the door handle" read as a verb. The rule has since stopped making ten of the false reports labeled in the stories and novels, and reports where the verb ends its phrase, as a noun would, are hidden. In all 841 stories, 26 of the 37 labeled reports that are still shown are right, but those stories are where the mistakes were found, so that figure is likely too high.
- **Claude, an AI model, gave all the labels**, and also wrote the rules and chose the scores, so the 412 stories are new text but not an independent judge. No editor has checked any of them. Only findings the rules report were labeled, so nothing here says what they miss. The [README](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/precision/README.md) has the instructions it followed.
- Findings in dialogue are marked down, partly because the labeling instructions say that what a character says is theirs to say badly.
- Shifts of person are hidden because the rule misfires where a book changes narrator, as in a collection of stories or a preface, and not because such shifts do not matter.

### What professional editors changed

The labels above are one reader's. [`edited_phrases.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/edited_phrases.py) asks a different question: when professional writers edited a passage, did they change what BluePencil marks? It reads the 199 test passages of the [LAMP corpus](https://github.com/salesforce/creativity_eval), literary paragraphs written by language models and edited by people:

```sh
uv run --no-project benchmarks/quality/edited_phrases.py target/release/bluepencil target/lamp
```

| | Per 1,000 words | Changed on their own | Changed with their sentence | Left alone | Chance, on their own |
| --- | ---: | ---: | ---: | ---: | ---: |
| Shown, before | 4.2 | 18% | 36% | 46% | 12% |
| Phrases added | 4.8 | 24% | 40% | 36% | 13% |
| Shown, now | 9.1 | 21% | 38% | 41% | 13% |
| Hidden, now | 45.4 | 14% | 34% | 52% | 11% |

Most short edits in the corpus fell on words that no rule marks. The last sections of `ai-slop.txt` and `cliche-fiction.txt` hold phrases those editors often changed and published novels seldom use, such as "a mix of", "a pang of", and "seemed to hold". They were chosen from the corpus's other 994 passages and then tested here once. Three longer forms, such as "a stark contrast", were added after that test so that the whole phrase is marked; the table includes them.

- **They matter most for prose drafted with a language model.** In the 841 stories people wrote, they add one finding in about 7,000 words.
- **The scores say little about what these editors changed**: findings that are shown did only somewhat better than hidden ones. A ranking learned from the edits did better on passages like these, but not on novels and articles revised by people, so it is not used.

### Word habits

A `habit` is a word that the adverb, filter, or hedge rules flag more often than its [limit](https://github.com/writerslogic/bluepencil/blob/main/data/habit-limits.md), by more than chance would explain. It needs a book, so it was measured apart from the rest, on twelve novels pinned before any of its findings there were read. Five are from 1956 to 1963, and none is behind the limits. [`habits.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/habits.py) fetches them and prints the findings beside their labels:

```sh
uv run --no-project benchmarks/quality/habits.py target/release/bluepencil target/habits --show
```

At [`52ce2ec`](https://github.com/writerslogic/bluepencil/commit/52ce2ec) it reported 32 habits in 864,000 words: 13 useful, 16 right but not useful, and 3 wrong. The three were "golly", twice, and a name, and no longer appear. These are edited books, and Claude gave the labels here too. A limit comes from whole books, so a habit in a short text may belong to one scene: of those found in passages of 1,000 words, the shortest it reads, half held for the whole book, and of those found in 20,000 words, nine in ten did.

### An earlier version

An earlier version was measured the same way on eight of the novels before they were used to set scores: 30% of what it showed was useful, against 40% in the sixteen behind its scores.

## Stylometry

[`stylometry.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/stylometry.py) builds twelve-passage books from one novel, half with one passage from another author. On the eight held-out novels:

| Words per passage | Intruder ranked first | Intruder marked | Marked without an intruder |
| ---: | ---: | ---: | ---: |
| 1,500 | 70% | 27% | 9% |
| 3,000 | 82% | 45% | 2% |

Burrows's, Eder's, and Argamon's Delta did about as well as Cosine Delta; chi-squared, Kullback-Leibler, and Jensen-Shannon did worse. Labbé's distance and compression distance ranked intruders first more often only because they also see different names and subjects; with all but the 300 most common words hidden, their lead fell under three points.

### Typical ranges in published fiction

[`typical_ranges.rs`](https://github.com/writerslogic/bluepencil/blob/main/examples/typical_ranges.rs) measures the 24 novels in 5,295 passages of about 500 words and takes the 5th and 95th percentiles of each measure, with every novel weighing the same. Library users read them from `stylometry::TYPICAL`.

By construction, a tenth of those passages lie outside a range with two ends. Shorter passages leave it more often by chance, so each measure also has a number of words it needs: the shortest length from which, at every length tested up to 8,000 words, at most 15% of passages lie outside. A passage counts as outside when a single mark or opening would put it there, so one ellipsis is never enough. The lengths were chosen on the 16 development novels; "Outside, confirmation" is the share on the other eight at that length. "Novel left out" compares each novel with ranges drawn from the other 23.

| Measure | 5% | Median | 95% | Words needed | Outside, confirmation | Novel left out | Worst novel |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `/word_length` | 3.807 | 4.217 | 4.627 | 250 | 16% | 11% | 65%, Adventures of Huckleberry Finn |
| `/long_words` | 0.089 | 0.158 | 0.223 | 250 | 17% | 11% | 68%, Adventures of Huckleberry Finn |
| `/function_words` | 0.535 | 0.608 | 0.674 | 300 | 12% | 11% | 40%, Moby-Dick |
| `/contractions` | 0.000 | 2.020 | 36.290 | 50 | 15% | 6% | 49%, Adventures of Huckleberry Finn |
| `/sentence_words/mean` | 9.255 | 17.963 | 34.667 | 200 | 23% | 11% | 68%, The Sun Also Rises |
| `/sentence_variation` | 0.452 | 0.679 | 1.035 | 300 | 17% | 10% | 40%, Mrs. Dalloway |
| `/mtld` | 58.570 | 89.316 | 127.802 | 200 | 15% | 11% | 43%, The Sun Also Rises |
| `/hdd` | 0.808 | 0.847 | 0.876 | 250 | 21% | 11% | 23%, The Sun Also Rises |
| `/yule_k` | 77.118 | 105.269 | 157.118 | 250 | 18% | 10% | 26%, The Sun Also Rises |
| `/vocabulary/mattr` | 0.759 | 0.807 | 0.845 | 300 | 17% | 11% | 48%, The Sun Also Rises |
| `/vocabulary/simpson_d` | 0.008 | 0.011 | 0.016 | 250 | 19% | 10% | 26%, The Sun Also Rises |
| `/characters/letter_entropy` | 4.115 | 4.162 | 4.201 | 400 | 11% | 10% | 20%, Great Expectations |
| `/openings/pronoun` | 0.100 | 0.326 | 0.542 | 400 | 9% | 10% | 50%, Moby-Dick |
| `/openings/article` | 0.000 | 0.091 | 0.250 | 150 | 12% | 5% | 12%, Frankenstein |
| `/openings/conjunction` | 0.000 | 0.067 | 0.217 | 200 | 11% | 5% | 29%, Moby-Dick |
| `/openings/fronted` | 0.000 | 0.077 | 0.222 | 200 | 10% | 5% | 20%, Moby-Dick |
| `/openings/ing` | 0.000 | 0.000 | 0.053 | 700 | 5% | 5% | 20%, Moby-Dick |
| `/openings/ly` | 0.000 | 0.000 | 0.053 | 700 | 5% | 5% | 15%, The Time Machine |
| `/punctuation/commas` | 37.773 | 70.707 | 106.719 | 400 | 8% | 11% | 64%, The Secret Garden |
| `/punctuation/semicolons` | 0.000 | 6.689 | 25.263 | 50 | 8% | 6% | 40%, Mrs. Dalloway |
| `/punctuation/colons` | 0.000 | 0.000 | 9.921 | 150 | 6% | 6% | 88%, Jane Eyre |
| `/punctuation/dashes` | 0.000 | 4.577 | 20.284 | 75 | 11% | 5% | 46%, Emma |
| `/punctuation/ellipses` | 0.000 | 0.000 | 2.020 | 700 | 7% | 5% | 37%, Dubliners |
| `/punctuation/questions` | 0.000 | 4.149 | 19.841 | 150 | 14% | 5% | 26%, The Sun Also Rises |
| `/punctuation/exclamations` | 0.000 | 2.252 | 15.094 | 100 | 9% | 5% | 18%, Moby-Dick |
| `/punctuation/parentheses` | 0.000 | 0.000 | 3.868 | 300 | 8% | 6% | 66%, Mrs. Dalloway |
| `/markers/modals` | 2.075 | 12.766 | 32.086 | 400 | 8% | 11% | 33%, The Great Gatsby |
| `/markers/connectives` | 0.000 | 1.468 | 5.882 | 200 | 5% | 5% | 22%, Pride and Prejudice |

The eight confirmation novels exceed 15% on several measures, most on words per sentence, where 17% of their 500-word passages lie outside as well: much of the difference is between authors, not lengths. One author can lie outside for most of a book, as Charlotte Brontë does with colons, so a value outside a range is unusual, not wrong.

The novels date from 1813 to 1926. Expect current fiction to use more contractions and fewer semicolons; the ranges have not been tested on it. They also include the confirmation novels, so do not use them to tune a rule that those novels then check.

Left out are measures that rise or fall with length, such as the type-token ratio and the share of words used once; the share of dialogue, which runs from none to all; the separate narration and dialogue voices, which many passages lack; and typography, which reflects the transcription.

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

Those figures predate later changes that stop the rule from reading a noun, an adjective, or the subject of another clause as its subject or verb ("a cheerful grin", "how much money do we need"). On 109,000 words of learners' writing used for development (FCE and W&I+LOCNESS), the rule now makes 112 reports, and 94 of them point at a real agreement error; before, 97 of 135 did. The annotators had marked 53 of the 94, and Claude judged the rest. Results on the BLiMP development sentences are unchanged. On the 16 development novels reports fell from 314 to 246, one for every 8,000 words; about half of those are false alarms, and most of the rest are dialect. Reports [in amateur stories](#which-findings-are-shown) are right more often than that, and less often than in learners' writing.

[`agreement_eval.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/agreement_eval.py) scores the CLI on FCE, BLiMP, and CoNLL-2014 under the digests in `agreement-protocol.json`. The full study, with external-tool comparisons, ablations, and edit-replay timings, is in the repository history at [`4c33fde`](https://github.com/writerslogic/bluepencil/tree/4c33fde/benchmarks/quality).
