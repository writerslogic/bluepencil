# Command reference

Use `bluepencil <command> --help` for flags and defaults. All measurements share the same parsed document.


## adverbs

Words ending in -ly, skipping common adjectives and nouns like early, family, and lonely.

```sh
bluepencil adverbs
```

### Options

- `--summary`

Add `--json` for machine-readable output.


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

Add `--json` for machine-readable output.


## cast

Character name mentions per section (chapters, if you use headings for them), most-mentioned first.

```sh
bluepencil cast chapters/*.md
```

Uses the same `[continuity].ignore` list as `continuity` to drop names that aren't characters.

Add `--json` for machine-readable output.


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

Add `--json` for machine-readable output.


## cliches

Stock phrases from the bundled list plus any you add under `[lexicon] cliches`.

```sh
bluepencil cliches
```

### Options

- `--summary`

Add `--json` for machine-readable output.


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
length an edit usually produces a different real name (`Jon`/`Ron`) rather than a typo.

If a flagged pair is genuinely two different characters, add the name to `[continuity].ignore`
in `bluepencil.toml` so it stops clustering:

```toml
[continuity]
ignore = ["Sara"]
```

Add `--json` for machine-readable output.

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

Add `--json` for machine-readable output.


## dialogue

How much of the text is dialogue, per file and per section. Markdown and plain text use quotation marks; Fountain uses its dialogue blocks.

```sh
bluepencil dialogue
```

Add `--json` for machine-readable output.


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

Add `--json` for machine-readable output.


## filter

Filter words such as felt, saw, noticed, and realized, which place a character between the reader and the experience.

```sh
bluepencil filter
```

### Options

- `--summary`

Add `--json` for machine-readable output.


## freq

Word frequency across all inputs. Common function words are excluded unless you pass `--all`.

```sh
bluepencil freq -n 50 --min-length 4
```

### Options

- `--all` include function words
- `--min-length N`

Add `--json` for machine-readable output.


## hapax

Words used exactly once across all inputs. Useful for spotting typos and one-off word choices.

```sh
bluepencil hapax
```

Add `--json` for machine-readable output.


## hedges

Hedges and intensifiers such as just, really, very, and sort of.

```sh
bluepencil hedges --summary
```

### Options

- `--summary`

Add `--json` for machine-readable output.


## histogram

Distribution of sentence lengths, paragraph lengths, or sentences per paragraph as a terminal bar chart.

```sh
bluepencil histogram --of paragraphs --width 10 --cap 200
```

### Options

- `--of sentences|paragraphs|paragraph-sentences`
- `--width N` bucket width
- `--cap N` values at or above this share the last bucket

Add `--json` for machine-readable output.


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

Add `--json` for machine-readable output.


## outline

The heading tree with word counts per section, so lopsided chapters and scenes stand out.

```sh
bluepencil outline manuscript.md
```

Add `--json` for machine-readable output.


## overused

Words used far more often than in general English usage, compared against a bundled frequency baseline.

```sh
bluepencil overused --min-ratio 3 --min-count 3
```

### Options

- `--min-ratio N` flag a word once it's used at least this many times more than baseline (default `3.0`)
- `--min-count N` ignore words seen fewer than this many times (default `3`)

Add `--json` for machine-readable output.


## passive

Passive voice constructions (a form of "be" plus a past participle), such as "the door was opened" rather than "she opened the door".

```sh
bluepencil passive
```

### Options

- `--summary` group by word

Add `--json` for machine-readable output.


## pov

Passages that drift from the document's dominant point of view (first, second, or third person). Dialogue is excluded: a character addressing someone as "you" doesn't change the narrator's person.

```sh
bluepencil pov --run 3
```

Classified by which set of personal pronouns (`I`/`we`, `you`, `he`/`she`/`they`) appears most in a sentence's narration; a sentence with none, or a tie, is left unclassified.

### Options

- `--run N` flag runs of at least this many consecutive sentences in a non-dominant point of view (default `3`)

Add `--json` for machine-readable output.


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

Add `--json` for machine-readable output.


## readability

Flesch reading ease, Flesch-Kincaid grade, Gunning Fog, Coleman-Liau, and ARI for each section and the whole document.

```sh
bluepencil readability essay.md
```

Add `--json` for machine-readable output.


## repeats

Repeated phrases of several words. Shorter phrases that only occur inside a longer repeat are folded into it.

```sh
bluepencil repeats --min 2 --max 5 --locations
```

### Options

- `--min`, `--max` phrase length in words
- `--count N` minimum occurrences
- `--locations` list every occurrence

Add `--json` for machine-readable output.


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

Add `--json` for machine-readable output.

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

Add `--json` for machine-readable output.


## schema

Prints the JSON Schema for a command's `--json` output.
Schemas use JSON Schema Draft 2020-12.

```sh
bluepencil schema count
```

Available schemas cover `adverbs`, `arc`, `cast`, `check`,
`cliches`, `config`, `continuity`, `count`, `dialogue`, `echoes`, `filter`, `freq`,
`hedges`, `histogram`, `nominal`, `outline`, `overused`, `passive`, `pov`, `progress`,
`readability`, `repeats`, `report`, `rhythm`, `speakers`, `starters`, `tags`,
`tense`, `tics`, `unique`, and `wdiff`.


## speakers

Who speaks and how much, where attribution can be inferred from a nearby dialogue tag. Dialogue with no tag or no nearby name is counted under `(unattributed)`.

```sh
bluepencil speakers
```

Add `--json` for machine-readable output.


## split

Split a manuscript into one file per heading at the given level.

```sh
bluepencil split manuscript.md --level 1
```

Writes numbered, slugified files (`01-chapter-one.md`, `02-chapter-two.md`, ...) into a directory named after the input file, or the path given with `--out`.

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

Add `--json` for machine-readable output.


## tags

Dialogue tags, the attribution verb next to a line of dialogue ("she said", "Mara snapped"), separated into three buckets:

- **plain** -- `said`/`asked` and their inflections
- **adverb** -- a plain tag qualified by an adverb ("she said softly")
- **showy** -- a more expressive verb standing in for `said` ("exclaimed", "snapped")

```sh
bluepencil tags
```

No parser: a tag is whichever word from the bundled tag lists sits within a few words of the quote, in the same paragraph, so a verb further away or across a paragraph break isn't found.

### Options

- `--summary` group by verb instead of location

Add `--json` for machine-readable output.


## tense

Passages that drift from the document's dominant tense (past or present). Dialogue is excluded: a character speaking in a different tense than the narration is normal, not drift.

```sh
bluepencil tense --run 3
```

No POS tagger: a sentence is classified by past/present auxiliary verbs (`was`, `is`, `had`, `does`, ...) and regular `-ed` inflections, so a present-tense main verb with no auxiliary ("she walks") isn't detected.

### Options

- `--run N` flag runs of at least this many consecutive sentences in the non-dominant tense (default `3`)

Add `--json` for machine-readable output.


## tics

Your personal crutch words and phrases from `[tics] words` in `bluepencil.toml`.

```sh
bluepencil tics --summary
```

### Options

- `--summary`

Add `--json` for machine-readable output.


## unique

Lexical diversity. MATTR (moving-average type-token ratio) stays comparable across texts of different lengths, unlike raw TTR.

```sh
bluepencil unique --window 100
```

### Options

- `--window N` MATTR window in words

Add `--json` for machine-readable output.


## wdiff

A word-level diff between two versions of the same text, with net words added and removed. Either argument can be `-` to read stdin, but not both.

```sh
bluepencil wdiff draft-1.md draft-2.md
```

Added words are wrapped in `{+...+}`, removed words in `[-...-]`.

Add `--json` for machine-readable output.
