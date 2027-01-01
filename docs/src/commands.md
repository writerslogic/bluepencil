# Command reference

Run `bluepencil <command> --help` for every flag and default. Analysis commands accept `--json`, and ranked lists accept `-n/--limit`. Word-list commands accept `--summary` to group findings by word.

## adverbs

Adverbs of manner and degree ending in -ly. Adjectives and nouns such as *early*, *family*, and *lonely* are skipped, and so are adverbs that say when, how often, or how sure: *recently*, *usually*, *certainly*.

```sh
bluepencil adverbs --summary
```

## agreement

Finite English subject–verb agreement. A finding points to the verb, names its subject, and offers one replacement when the clause supports it. Dialogue, quotations, and block quotes are left alone unless you pass `--include-quotes`.

```sh
bluepencil agreement manuscript.md --json
```

`--min-margin <1–32>` (default 6) sets how far a repair must beat its best competitor. `--strategy selective` adds local learned scoring; `--strategy incumbent` uses the original rules. `--json --explain-byte <offset>` lists the readings considered at a byte offset. See [Quality and limits](quality.md#agreement).

## arc

Per-section pacing: word count, dialogue ratio, sentence rhythm, and adverbs and passives per 1,000 words. Compare revisions with `git show <rev>:<path> | bluepencil arc -`.

```sh
bluepencil arc chapters/*.md
```

## cast

Character name mentions per section, most-mentioned first. Uses `[continuity].ignore`.

## check

Compares each file against `[check]` limits. Exits 1 when an error-level limit fails and 2 on a command error. `--json` lists limits the language or sample leaves unmeasured under `unassessed`. See [Thresholds and CI](thresholds.md).

```sh
bluepencil check --since HEAD~1
```

`--since GIT_REF` limits line-based rules to changed lines and rates them against those lines' word count. Whole-file rules (`overused`, `grade`, `mattr`, dialogue ratio) are skipped.

## cliches

Idioms, fiction clichés and physical tells, essay and business phrases, redundancies, and machine-prose phrasing, plus your `[lexicon] cliches`. Idioms in dialogue are skipped. [Each list can be turned off](lexicons.md#turning-lists-on-and-off).

## completions

Prints a shell completion script: `bluepencil completions zsh > "${fpath[1]}/_bluepencil"`.

## config

Prints the effective configuration, defaults merged with the `bluepencil.toml` in use, as valid TOML. With `--json`: `{ path, config }`.

## continuity

Names that may be one character spelled two ways, across every input file. Two names cluster when they are one edit apart (`Sara`/`Sarah`), or two apart for names over seven letters. Names of three letters or fewer never cluster, and two common names (`Jane`/`June`) cluster only when they sound alike. Possessives, plurals, adjectives (`India`/`Indian`), and Roman numerals are not variants. Add real distinct names to `[continuity] ignore`.

This checks spelling only, not descriptions, timelines, or plot.

## count

Words, characters, sentences, paragraphs, and reading time per file. Hyphenated compounds and contractions count as one word; headings, code, markup, and numbers written as digits are not counted, so totals can differ from a word processor's.

## dialogue

Share of the text in dialogue, per file and section. Fountain uses its dialogue blocks; other formats use quotation marks.

## echoes

A content word repeated within a window. Names are skipped unless `--names` or `[echoes] include_names` is set. Set `include_dialogue = false` to find echoes in narration alone. The intervening dialogue still counts toward the distance.

```sh
bluepencil echoes --window 30 --min-length 4 --summary
```

For Chinese, [enable character echoes](configuration.md#echoes) to find repeated pairs such as 山谷. Each file in `--json` gives its `distance_unit` as `words` or `characters`.

## filter

Filter words (*felt*, *saw*, *realized*) that put a character between the reader and the experience. Dialogue, nouns ("a quick look"), descriptions ("smelled of wool"), and speech tags are skipped. [Parts can be turned off](lexicons.md#turning-lists-on-and-off).

## freq

Word frequency across inputs, without function words unless `--all`.

```sh
bluepencil freq -n 50 --min-length 4
```

## hapax

Words used exactly once: typos and one-off choices.

## hedges

Hedges (*perhaps*), filler (*of course*), intensifiers (*very*), and pacing crutches (*suddenly*), each reported under its own rule. [Each can be turned off](lexicons.md#turning-lists-on-and-off).

## histogram

A terminal bar chart of sentence lengths, paragraph lengths, or sentences per paragraph.

```sh
bluepencil histogram --of paragraphs --width 10 --cap 200
```

## init

Writes a commented `bluepencil.toml`. `--genre novel|essay|screenplay` starts from a preset; `--force` overwrites.

## join

Concatenates files in the order given: `bluepencil join chapters/*.md --out manuscript.md`.

## nominal

Nominalizations such as "make a decision" where one verb would do.

## outline

The heading tree with word counts per section.

## overused

Words used far more often than in [general English](https://github.com/writerslogic/bluepencil/blob/main/data/english-frequency.md). Character names are skipped.

```sh
bluepencil overused --min-ratio 3 --min-count 3
```

`--author-reference FILE` (repeatable) compares against your own earlier prose instead. It needs at least three samples of 100 words; a word is judged only if it appears in most of them.

## passive

A form of *be* plus a past participle ("the door was opened"). States ("she was tired") and intransitive verbs ("he was gone") are skipped unless *by* follows.

## pov

Passages that drift from the dominant grammatical person. A sentence is classified by its most frequent narration pronouns; dialogue is ignored. Narration is first person when first-person sentences recur in three separate stretches and make up a tenth of those classified. `--run N` (default 3) sets the shortest run reported.

## profile

Chart values per `--by sentence|paragraph|section|file` (default `paragraph`):

| Value | Meaning |
| --- | --- |
| `lexical_diversity` | MATTR over the 50 words ending in the unit; absent before word 50 |
| `sentence_length` | Words per sentence |
| `reading_ease`, `grade` | Flesch reading ease and Flesch-Kincaid grade |
| `modifiers`, `adjectives`, `adverbs` | Share of words that are adjectives or adverbs |
| `pauses` | Commas, semicolons, colons, and dashes per 100 words |
| `valence` | Mean VADER sentiment, -1 to 1 |

Each JSON point carries its `span`, `lines`, first `paragraph`, and `totals`. Totals add, so points merge into chapters or books with the same values. In Rust, `analysis::profile` gives the same and `ProfileValues::normalized` scales each value to 0–1 against published novels.

## progress

Word count change per file since a commit, tag, or date. Requires a git repository.

```sh
bluepencil progress --since 2026-09-01 --until HEAD~5
```

`--until` reads both ends from history, so renamed or deleted files are reported when every input is a literal path.

## readability

Flesch reading ease, Flesch-Kincaid grade, Gunning Fog, Coleman-Liau and ARI per section and file for English prose. Syllable counts come from a short list of exceptions, the CMU Pronouncing Dictionary and spelling rules, in that order. The file's SMOG grade uses ten complete sentences each from the beginning, middle and end.

```sh
bluepencil readability --json chapters/07.md
```

Each file keeps its `document` and `sections` scores. Use the scores when `availability` is `complete`. The other values are `insufficient_sample` and `unsupported_language`. The `method` is `blue_pencil`, and `totals` gives the counts behind the scores.

Check `smog.availability` separately. With fewer than 30 eligible sentences, `smog.grade` is `null` even when the other scores are available. Each range in `smog.sampled_sentences` starts at UTF-8 byte `start` and stops before `end` in the [input text](formats.md).

## repeats

Phrases of four to six words that appear at least three times; shorter phrases inside a longer repeat are folded in. The flags below, or `[repeats]` in `bluepencil.toml`, change the limits.

```sh
bluepencil repeats --min 2 --max 5 --count 2 --locations
```

## report

Every metric in one summary, with a per-file table for several inputs. BluePencil calculates overall readability after adding up the words, sentences, syllables, alphanumeric characters and complex words across files. In `--json`, each summary includes `readability_method`, `readability_totals` and `readability_availability`. Read the scores in `readability` only when availability is `complete`.

```sh
bluepencil report --html report.html --trend-since v1.0
```

`--html` writes a self-contained page. `--trend-since` adds a trend chart sampled from git history (`--trend-points`, default 8).

## review

Every finding the editors show, in reading order, from the same engine, settings, and dismissals. Use it to see in a terminal or a script what VS Code and the language server list.

```sh
bluepencil review chapters/one.md --json
bluepencil review chapters/one.md --all
```

Findings are ranked by confidence: how many in a hundred of that kind were [worth marking](quality.md#which-findings-are-shown) in novels and amateur stories. Only those at or above `[review] confidence` (default 20) are listed, so echoes, adverbs, hedges, passives, and most filter words are left out, and the last line says how many. `--all` lists everything, or set `confidence = 0` to do the same in editors. `--json` gives each finding's `confidence`.

A kind you keep dismissing ranks lower in that project, until it is no longer listed: see [Dismissing findings](configuration.md#dismissing-findings).

In a document of 1,000 words or more, a word that the adverb, filter, or hedge rules flag far more often than published novels would is listed once, as a `habit`, at its first use: `"dryly" appears 16 times, more often than in 23 of 24 published novels`. Words that modern writers use more than those novels did, such as *just* and *maybe*, have [a higher limit](https://github.com/writerslogic/bluepencil/blob/main/data/habit-limits.md). A manuscript split over several files is counted one file at a time. The `report` command does not list habits.

It also leaves out what rarely helps while writing, such as echoes across a heading and repeated openers in dialogue, so counts can be lower than those of the separate commands.

## rhythm

A sparkline of sentence lengths, flagging runs of similar lengths and long sentences. `--bars` prints one bar per sentence. `--run`, `--tolerance`, and `--long` override `[rhythm]`.

## schema

Prints the JSON Schema (Draft 2020-12) of a command's `--json` output: `bluepencil schema count`.

## speakers

Who speaks and how much, by lines and words. A line is one speaking turn, even when a reporting tag interrupts it. In *“Be quiet,” said Nora. “Stay close.”* Nora has one line and four spoken words.

Named rows count only speakers supported by Narrative Graph. Characters in [`[cast]`](configuration.md#characters) appear under the name you gave. The `(unattributed)` row keeps guesses below 85% in `guessed_lines` and `guessed_words`, separate from other unresolved speech in `lines` and `words`.

In `--json`, `reported_lines` counts turns with a reporting tag, `supplied_lines` counts author corrections and `unknown_confidence_lines` counts turns without a measured probability. These counts can overlap. Each row's `coverage` describes the whole input. A complete read can still leave a speaker unknown. Incomplete files produce warnings on standard error even when the JSON array is empty.

## split

Splits a manuscript at headings of `--level N` (default 1) into numbered files (`01-chapter-one.md`) in a directory named after it, or `--out`. Text before the first heading goes to `00-preamble.md`.

## starters

The most common sentence and paragraph openers, and runs of sentences opening with the same word (`--run N`).

## stylometry

Habits of style per file and overall. None of them is a score.

- Word, sentence, and paragraph lengths, and sentence-length variation
- Function words, contractions, punctuation, modal verbs, and connectives
- Vocabulary richness: MTLD, HD-D, Yule's K, MATTR, and the classic type-token family
- Word-length curve, character shares, letter entropy, and typography
- Narration and dialogue measured separately
- How sentences open

```sh
bluepencil stylometry chapters/*.md
bluepencil stylometry novel.txt --window 5000
```

It also ranks files or sections by Cosine Delta over the 100 most frequent words (names excluded) and 300 most frequent character trigrams, and marks a part only when its distance stands out beyond chance (about one false mark in fifty). A file with fewer than three long sections is read in windows of about 3,000 words. A marked part may have another narrator, date, or mode, such as letters.

Options: `--top N` (default 100), `--features words|characters|both`, `--window N`, `--min-words N` (default 1,000), `--chart`.

### Chart

`--chart` places each 500-word passage on two measures, by default the share of words over six letters and sentence-length variation, against areas drawn from human and ChatGPT stories in the [Ghostbuster data](quality.md#human-and-ai-written-stories). JSON adds `chart.reference` (six measures and a density grid per pair) and `chart.points` (each passage's values and whether it lies nearer `human`, `ai`, or `neither`).

The default pair separates held-out stories with an AUC of 0.99 for ChatGPT but 0.84 for Claude, and puts 5% of passages from published novels nearer ChatGPT. The chart describes style; it cannot show who or what wrote a text.

## tags

Dialogue tags by kind: **plain** (*said*), **adverb** ("said softly"), **showy** (a said-bookism or a register in `[tags] flag`), **thought** ("she wondered"), and **beat** (an action punctuated as speech: "“Fine,” she shrugged"). Verbs such as *snapped* count only beside the quotation without an object, so "He snapped the lid shut" is narration. `--summary` groups by verb.

## tense

Passages that drift from the dominant past or present tense, ignoring dialogue. Sentences are classified by auxiliaries and `-ed` forms, so a bare present verb ("she walks") is missed. `--run N` (default 3).

## tics

Your own crutch words from `[tics] words`.

## unique

Lexical diversity as MATTR (`--window N`). Unlike unique words divided by total words, which falls as a text grows, MATTR averages over a sliding window, so texts of different lengths compare.

## wdiff

A word-level diff of two versions, marking `{+added+}` and `[-removed-]`. Either argument may be `-` for stdin.

## Retired commands

BluePencil retired the developmental commands `facts`, `scenes` and `voice` in 0.3.0. For the current list of prose checks, run `bluepencil --help`.
