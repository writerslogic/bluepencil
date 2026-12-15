# Command reference

Use `bluepencil <command> --help` for flags and defaults. The global `--json` flag prints machine-readable output for analysis commands. All measurements share the same parsed document.

## adverbs

Words ending in -ly, skipping common adjectives and nouns like early, family, and lonely.

```sh
bluepencil adverbs
```

### Options

- `--summary`

## agreement

Checks finite English subject–verb agreement. A finding points to the verb, identifies its subject, and offers one replacement when the clause supports it.

```sh
bluepencil agreement manuscript.md --json
bluepencil agreement scene.fountain --include-quotes
```

The default preserves dialogue, quotations, and Markdown block quotes. `--include-quotes` requests standard agreement in those passages. The JSON `replacement` applies to `finding.span` in the returned revision. [Coverage and measurements](quality.md#finite-agreement)

Use `--json --explain-byte <offset>` to inspect the readings at a UTF-8 byte offset, including readings that keep the text. `--min-margin <1–32>` changes the required advantage of a repair over its best competitor. The default is 6. `--strategy selective` enables local learned scoring where it can change the action. `--strategy incumbent` reproduces the original rules.

## arc

The manuscript's pacing shape: a profile per section (chapter, if you use headings for them) of word count, dialogue ratio, sentence rhythm, and style density (adverbs and passive voice per 1,000 words).

```sh
bluepencil arc chapters/*.md
```

Where `report` gives you one number for the whole manuscript, `arc` shows where the rhythm changes -- a slow, adverb-heavy stretch between two brisk, dialogue-driven ones is invisible in an aggregate but obvious chapter by chapter. Compare two points in the manuscript's history with `git diff` on `--json` output, or by running `arc` against an earlier revision with `git show <rev>:<path> | bluepencil arc -`.

## cast

Character name mentions per section (chapters, if you use headings for them), most-mentioned first.

```sh
bluepencil cast chapters/*.md
```

Uses the same `[continuity].ignore` list as `continuity` to drop names that aren't characters.

## check

Compares each file against the limits in `[check]` and exits with status 1 if any are exceeded, 2 on errors. See [Thresholds](thresholds.md).

```sh
bluepencil check
bluepencil check --since HEAD~1
```

### Options

- `--since GIT_REF` scope line-scoped rules (echoes, adverbs, filter, hedges, tics, passive,
  cliches, repeated openers, monotonous runs, long sentences) to lines changed since this git
  ref, rated against the word count of just those lines rather than the whole file. Rules that
  can't be meaningfully scoped to a diff (`overused`, `grade`, `mattr`, dialogue ratio) are
  skipped, noted in the output.

## cliches

Stock phrases: idioms, fiction clichés and physical tells, essay and business phrases, redundancies, and machine-prose phrasing, plus any you add under `[lexicon] cliches`. Idioms inside quotation marks are left alone, since characters speak in them. [Each list can be turned off](lexicons.md#turning-lists-on-and-off).

```sh
bluepencil cliches
```

### Options

- `--summary`

## completions

Prints a shell completion script.

```sh
bluepencil completions zsh > ~/.zfunc/_bluepencil
```

## config

Show the effective configuration: built-in defaults merged with the `bluepencil.toml` in use, and which file that was.

```sh
bluepencil config
bluepencil config --json
```

```text
# effective configuration from /home/me/novel/bluepencil.toml
[project]
files = ["chapters/*.md"]

[echoes]
window = 50
...
```

The output is valid TOML, so it doubles as a fully expanded starting point: redirect it to a file and edit from there. With `--json`, the result is an object with `path` (`null` when no file was found) and `config`.

## continuity

Character names that may be the same person spelled inconsistently, clustered across every
input file (so a spelling that drifted between chapter 3 and chapter 20 shows up even though
neither file alone looks wrong).

```sh
bluepencil continuity chapters/*.md
```

Clusters two proper nouns when they're a single-letter edit apart (`Sara`/`Sarah`), or two
edits apart for names over 7 letters. Names of 3 letters or fewer never cluster, since at that
length an edit usually produces a different real name (`Jon`/`Ron`) rather than a typo. Two names
that are both common in English (`Jane`/`June`) cluster only when they sound alike. Possessives,
plurals, adjectives (`India`/`Indian`), and Roman numerals are not variants.

If a flagged pair is genuinely two different characters, add the name to `[continuity].ignore`
in `bluepencil.toml` so it stops clustering:

```toml
[continuity]
ignore = ["Sara"]
```

### Scope

This checks spelling and capitalization consistency only. It does not track physical
descriptions, timelines, geography, objects, character knowledge, or plot setups/payoffs —
those need a human (or an LLM) reading the manuscript for continuity, not a deterministic
lexical scan.

## count

Words, characters, sentences, paragraphs, and estimated reading time, per file with a total row.

```sh
bluepencil count chapters/*.md
```

## dialogue

How much of the text is dialogue, per file and per section. Markdown and plain text use quotation marks; Fountain uses its dialogue blocks.

```sh
bluepencil dialogue
```

## echoes

A content word that reappears within a window of words. Names and places are skipped unless `--names` is set.

```sh
bluepencil echoes --window 30 --summary
```

### Options

- `--window N`
- `--min-length N`
- `--names`
- `--summary` group by word

## filter

Filter words such as felt, saw, noticed, and realized, which place a character between the reader and the experience. Dialogue, nouns ("a quick look"), descriptions ("the hall smelled of wool"), and speech tags ("observed Holmes") are left alone. [Sensory, cognitive, and distancing words can be turned off separately](lexicons.md#turning-lists-on-and-off).

```sh
bluepencil filter
```

### Options

- `--summary`

## freq

Word frequency across all inputs. Common function words are excluded unless you pass `--all`.

```sh
bluepencil freq -n 50 --min-length 4
```

### Options

- `--all` include function words
- `--min-length N`

## hapax

Words used exactly once across all inputs. Useful for spotting typos and one-off word choices.

```sh
bluepencil hapax
```

## hedges

Hedges (sort of, perhaps), filler (just, of course), intensifiers (really, very), and pacing crutches (suddenly), each under its own rule name. [Each can be turned off](lexicons.md#turning-lists-on-and-off).

```sh
bluepencil hedges --summary
```

### Options

- `--summary`

## histogram

Distribution of sentence lengths, paragraph lengths, or sentences per paragraph as a terminal bar chart.

```sh
bluepencil histogram --of paragraphs --width 10 --cap 200
```

### Options

- `--of sentences|paragraphs|paragraph-sentences`
- `--width N` bucket width
- `--cap N` values at or above this share the last bucket

## init

Writes a commented starter `bluepencil.toml` in the current directory.

```sh
bluepencil init
```

### Options

- `--force` overwrite an existing file
- `--genre <novel|essay|screenplay>` start from a genre-tuned preset instead of the generic template

## join

Concatenate manuscript files into one, in the order given.

```sh
bluepencil join chapters/*.md --out manuscript.md
```

### Options

- `--out PATH` write to this file instead of stdout

## nominal

Nominalizations: a weak verb plus a noun where a single stronger verb would do, such as "make a decision" instead of "decide". Matched against a bundled list of common patterns.

```sh
bluepencil nominal
```

### Options

- `--summary` group by phrase

## outline

The heading tree with word counts per section, so lopsided chapters and scenes stand out.

```sh
bluepencil outline manuscript.md
```

## overused

Words used far more often than in general English usage, compared against [a bundled frequency baseline](https://github.com/writerslogic/bluepencil/blob/main/data/english-frequency.md) blended from subtitles, books, news, and web text.

```sh
bluepencil overused --min-ratio 3 --min-count 3
```

### Options

- `--min-ratio N` flag a word once it's used at least this many times more than baseline (default `3.0`)
- `--min-count N` ignore words seen fewer than this many times (default `3`)

## passive

Passive voice constructions (a form of "be" plus a past participle), such as "the door was opened" rather than "she opened the door". States ("she was tired", "the room was filled with smoke") and intransitive verbs ("he was gone") are left out unless "by" follows.

```sh
bluepencil passive
```

### Options

- `--summary` group by word

## pov

Passages that drift from the document's dominant point of view (first, second, or third person). Dialogue is excluded: a character addressing someone as "you" doesn't change the narrator's person.

```sh
bluepencil pov --run 3
```

Classified by which set of personal pronouns (`I`/`we`, `you`, `he`/`she`/`they`) appears most in a sentence's narration; a sentence with none, or a tie, is left unclassified. When first-person sentences recur in at least three separate stretches and make up a tenth of those classified, the narrator is first person, and passages about other people are not drift.

### Options

- `--run N` flag runs of at least this many consecutive sentences in a non-dominant point of view (default `3`)

## profile

Values for a chart of the text, one point per sentence, paragraph, section, or file, in order.

```sh
bluepencil profile novel.md
bluepencil profile chapter.md --by sentence --json
```

| Value | Meaning |
| --- | --- |
| `lexical_diversity` | MATTR: the mean share of different words in each 50-word window that ends in the unit. A window reaches back into earlier sentences and paragraphs, so a short unit is measured in context. Absent before the 50th word. |
| `sentence_length` | Words per sentence. |
| `reading_ease`, `grade` | Flesch reading ease, and the Flesch-Kincaid grade. |
| `modifiers`, `adjectives`, `adverbs` | Shares of words that are adjectives or adverbs: those the English Web Treebank tags so most often, and otherwise `-ly` adverbs and adjective endings such as *-ous* and *-able*. |
| `pauses` | Commas, semicolons, colons, and dashes per 100 words. |
| `valence` | The mean VADER sentiment of the sentences, from -1 (negative) to 1 (positive). |

Each JSON point also gives its `span` (byte range), `lines`, the index of its first `paragraph`, and its `totals`: the counts behind the values. Totals add up, so a program can merge the points of several files into chapters or a whole book and compute the same values. The Rust library offers the same through `analysis::profile`, and `ProfileValues::normalized` places each value between 0 and 1 on a fixed range: the middle nine tenths of the sentences or paragraphs of 24 published novels.

### Options

- `--by sentence|paragraph|section|file`: the unit of each point, `paragraph` by default.

## progress

Word count change per file since a git commit, tag, or date, useful for tracking daily or weekly output.

```sh
bluepencil progress --since HEAD~10
bluepencil progress chapters/*.md --since 2026-09-01 --until HEAD~5
```

### Options

- `--since REF` earlier commit, tag, or date (e.g. `HEAD~10`, `2026-09-01`) to compare from
- `--until REF` later commit to compare to; defaults to the current working tree

Requires running inside a git repository. `--until` bounds both endpoints to history, which lets it report on a file that was renamed or deleted since `--since` as long as every input is a literal path (no globs, no stdin).

## readability

Flesch reading ease, Flesch-Kincaid grade, Gunning Fog, Coleman-Liau, and ARI for each section and the whole document.

```sh
bluepencil readability essay.md
```

## repeats

Repeated phrases of several words. Shorter phrases that only occur inside a longer repeat are folded into it.

```sh
bluepencil repeats --min 2 --max 5 --locations
```

### Options

- `--min`, `--max` phrase length in words
- `--count N` minimum occurrences
- `--locations` list every occurrence

## report

Every metric in one summary, with a per-file table when there are several inputs.

```sh
bluepencil report --html report.html
```

### Options

- `--html PATH` also write a standalone HTML report
- `--trend-since GIT_REF` add a word-count and style-flag trend chart to the HTML report,
  sampled from git history since this commit, tag, or date (requires `--html`)
- `--trend-points N` number of points to sample between `--trend-since` and `HEAD` (default 8)
- `--no-cache` skip reading and writing the per-file analysis cache

### Caching

`report` caches each file's computed metrics in a `.bluepencil-cache/` directory next to
`bluepencil.toml` (or the current directory, if there's no config file), keyed on the file's
content and the config settings that affect analysis. An unchanged file is served from the
cache instead of reanalyzed; a changed file, or a config change, invalidates it automatically.
The directory is gitignored on creation and safe to delete at any time.

## rhythm

A sparkline of sentence lengths, flagging runs of similar-length sentences and sentences that run long.

```sh
bluepencil rhythm --bars chapter.md
```

### Options

- `--run N`, `--tolerance N`, `--long N` override `[rhythm]` settings
- `--bars` prints one bar per sentence with its line number

## schema

Prints the JSON Schema for a command's `--json` output.
Schemas use JSON Schema Draft 2020-12.

```sh
bluepencil schema count
```

Available schemas cover `adverbs`, `arc`, `cast`, `check`,
`cliches`, `config`, `continuity`, `count`, `dialogue`, `echoes`, `filter`, `freq`,
`hedges`, `histogram`, `nominal`, `outline`, `overused`, `passive`, `pov`, `profile`, `progress`,
`readability`, `repeats`, `report`, `rhythm`, `speakers`, `starters`, `tags`,
`stylometry`, `tense`, `tics`, `unique`, and `wdiff`.

## speakers

Who speaks and how much, where attribution can be inferred from a nearby dialogue tag. Dialogue with no tag or no nearby name is counted under `(unattributed)`.

```sh
bluepencil speakers
```

## split

Split a manuscript into one file per heading at the given level.

```sh
bluepencil split manuscript.md --level 1
```

Writes numbered, slugified files (`01-chapter-one.md`, `02-chapter-two.md`, ...) into a directory named after the input file, or the path given with `--out`. Text before the first heading is kept as `00-preamble.md`.

### Options

- `path` the manuscript to split
- `--level N` heading level to split at, `1` = `#`, `2` = `##`, ... (default `1`)
- `--out PATH` directory to write the split files into

## starters

The most common sentence and paragraph openers, and runs of consecutive sentences that start with the same word.

```sh
bluepencil starters --run 2
```

### Options

- `--run N`

## stylometry

Habits of style, per file and overall. These describe a manner of writing. None of them is a score, and there is no value to aim for.

- Lengths of words, sentences, and paragraphs, and how much sentence length varies.
- The share of function words, and contractions and punctuation per 1,000 words.
- Vocabulary richness, from measures that hold steady across lengths (MTLD, HD-D, Yule's K, MATTR) to classic ones that fall as a text grows (type-token ratio and its root, corrected, and log forms, Simpson's D, Honoré's R, Sichel's S, Brunet's W, and the shares of words used once and twice).
- How often words of each length from 1 to 15 letters occur, Mendenhall's characteristic curve.
- The shares of letters, capitals, digits, and punctuation, and the entropy of the letters.
- Typography: curly quotes, dash and ellipsis characters, double spaces, and characters outside ASCII.
- Modal verbs and connectives per 1,000 words.
- How much of the text is in quotation marks, with sentence length, word length, and contractions measured separately for narration and dialogue.
- How sentences open: with a pronoun, an article, a conjunction, a fronted phrase or clause, an -ing word, or an -ly adverb.

```sh
bluepencil stylometry chapters/*.md
bluepencil stylometry novel.md --min-words 2000
bluepencil stylometry novel.txt --window 5000
bluepencil stylometry novel.md --chart --json
```

It also compares files, or the sections of a single file, and lists them furthest from the others first, with the words behind each difference. A file with fewer than three sections long enough is read in windows of about 3,000 words, which end at paragraph breaks and are named by their lines.

The distance is Cosine Delta (Smith and Aldridge, 2011), averaged over each other part. It compares the 100 most frequent words, leaving character names out, and the 300 most frequent three-character sequences, punctuation and spacing included. A part is marked as standing out when its distance lies further above the others' than chance would put any of them one time in fifty, if distances were normally distributed. That bound falls as parts are added: about 5.7 standard deviations among 6 parts, 4.0 among 12, and 3.7 among 20. With three parts it is so high that a mark is rare.

A part that stands out may have another narrator, may have been written at another time, or may be in a different mode, such as a letter or a dream. Without a mark, the order says little. The benchmark below shows how often the mark is right.

| Measure | Meaning |
| --- | --- |
| `mtld` | Words before the vocabulary starts to repeat: the mean length of a stretch whose type-token ratio stays at 0.72 or above (McCarthy and Jarvis, 2010). Comparable across lengths. |
| `yule_k` | Yule's characteristic constant. Higher means more repetition. Nearly independent of length. |
| `hdd` | HD-D: the expected share of different words in a random sample of 42 (McCarthy and Jarvis, 2007). Comparable across lengths. |
| `dialogue` | Share of words inside quotation marks. A sentence counts as dialogue when most of its words are quoted. |

### Options

- `--top N`: the number of most frequent words to compare, 100 by default. Three times as many character sequences are compared.
- `--features words|characters|both`: what to compare, `both` by default.
- `--window N`: compare runs of about N words instead of sections.
- `--min-words N`: leave out files, sections, or windows shorter than this, 1,000 by default.
- `--chart`: place each passage of about 500 words beside human and AI-written stories, as described below.

### Chart

With `--chart`, each passage of about 500 words is placed on two habits: by default the share of words over six letters, and how much sentence length varies. The text output counts the passages nearer the human stories, nearer the ChatGPT stories, and outside both. The JSON output adds `chart.reference` and `chart.points`. The reference lists six `measures` (also commas and contractions per 1,000 words, words per sentence, and MTLD) and, in `pairs`, the two areas of every pair of them as density grids, with each pair's accuracy; `default` names the pair shown first. Each point gives its `lines`, its `values` on the six measures, and where it lies on each pair in `nearer` (`human`, `ai`, or `neither`). The browser playground draws the same chart and switches between the pairs.

The areas come from about 900 stories posted to r/WritingPrompts and 900 that ChatGPT wrote to the same prompts in 2023, from the Ghostbuster data (Verma et al., 2024, CC BY 3.0). On held-out stories, the default pair separates those kinds with an AUC of 0.99. On stories Claude wrote in 2023, which were never used to draw the areas, the AUC falls to 0.84, so other models and later ones may land among the human stories. Published fiction lies outside this data: 5% of the 500-word passages of 24 public-domain novels land nearer the ChatGPT stories on the default pair, and 22% of *Frankenstein*'s. Other pairs do worse: with contractions on one axis, up to 63% of the novels' passages land there, because their narration seldom contracts.

A passage near the ChatGPT stories writes with shorter words and more even sentences than most of the human stories. That is a habit of style, and plenty of people share it. The chart cannot show who or what wrote a text.

## tags

Dialogue tags, the attribution verb next to a line of dialogue ("she said", "Mara snapped"), separated by kind:

- **plain** -- `said`, `asked`, `whispered`, and other speech verbs
- **adverb** -- a plain tag qualified by an adverb ("she said softly")
- **showy** -- a said-bookism ("exclaimed", "snapped"), or a verb from a register listed in `[tags] flag`
- **thought** -- the line is thought, inside or outside quotation marks ("What now, she wondered.")
- **beat** -- an action punctuated as speech ("“Fine,” she shrugged"), reported only after a comma inside the closing quotation mark

```sh
bluepencil tags
```

No parser: a tag is a listed verb beside the quotation, in the same paragraph. Verbs such as snapped, barked, and returned count only when they directly follow or introduce the quoted words without an object of their own, so "He snapped the lid shut" and "The dog barked" are narration.

### Options

- `--summary` group by verb instead of location

## tense

Passages that drift from the document's dominant tense (past or present). Dialogue is excluded: a character speaking in a different tense than the narration is normal, not drift.

```sh
bluepencil tense --run 3
```

No POS tagger: a sentence is classified by past/present auxiliary verbs (`was`, `is`, `had`, `does`, ...) and regular `-ed` inflections, so a present-tense main verb with no auxiliary ("she walks") isn't detected.

### Options

- `--run N` flag runs of at least this many consecutive sentences in the non-dominant tense (default `3`)

## tics

Your personal crutch words and phrases from `[tics] words` in `bluepencil.toml`.

```sh
bluepencil tics --summary
```

### Options

- `--summary`

## unique

Lexical diversity. MATTR (moving-average type-token ratio) stays comparable across texts of different lengths, unlike raw TTR.

```sh
bluepencil unique --window 100
```

### Options

- `--window N` MATTR window in words

## wdiff

A word-level diff between two versions of the same text, with net words added and removed. Either argument can be `-` to read stdin, but not both.

```sh
bluepencil wdiff draft-1.md draft-2.md
```

Added words are wrapped in `{+...+}`, removed words in `[-...-]`.

