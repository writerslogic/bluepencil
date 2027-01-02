# Thresholds and CI

`bluepencil check` compares each file with the limits under `[check]`, prints each violation, and exits `0` when no error-level limit fails, `1` when one fails, and `2` on a command error.

Skipped limits do not fail a run. In `--json`, inspect `unassessed` for limits the language or sample could not support. For whole-file checks with `max_grade` set, a file with too little prose adds `grade` to `unassessed` and its name to `insufficient_grade_samples`. Both fields are omitted when empty.

| Key | Limit |
| --- | --- |
| `max_echoes_per_1k`, `max_adverbs_per_1k`, `max_filter_per_1k`, `max_hedges_per_1k`, `max_tics_per_1k`, `max_passive_per_1k`, `max_nominal_per_1k` | Findings per 1,000 words |
| `max_overused`, `max_cliches` | Total findings |
| `max_repeated_starter_runs`, `max_monotonous_runs` | Runs of same-opener or similar-length sentences |
| `max_sentence_words` | Longest sentence |
| `min_mattr` | Lexical diversity |
| `max_grade` | Flesch-Kincaid grade |
| `min_dialogue_ratio`, `max_dialogue_ratio` | Share of words in dialogue, 0 to 1 |

Every rule fails the run by default. Set a rule to `warn` to print it without failing; the key is the limit's name without `max_`/`min_` and `_per_1k`:

```toml
[check.severity]
adverbs = "warn"
```

## GitHub Actions

The bundled action annotates changed Markdown, Fountain, and plain-text files in a pull request (up to 25 notices) and writes a summary. It builds bluepencil from source, so the first run is slow; pin it to a release commit.

```yaml
on: pull_request
permissions:
  contents: read
jobs:
  prose:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0
      - uses: writerslogic/bluepencil/.github/actions/bluepencil@main
        with:
          base-sha: ${{ github.event.pull_request.base.sha }}
```

To gate on thresholds instead, run `cargo install bluepencil` and `bluepencil check`.

## pre-commit hook

```sh
#!/bin/sh
files=$(git diff --cached --name-only --diff-filter=ACM -- '*.md' '*.fountain')
[ -z "$files" ] || bluepencil check $files
```
