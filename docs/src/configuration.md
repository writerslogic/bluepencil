# Configuration

bluepencil looks for `bluepencil.toml` in the current directory and each parent directory, using the first one it finds. Pass `--config PATH` to use a specific file. Globs in `project.files` are resolved relative to the config file.

Every setting is optional. Run `bluepencil init` for a commented template.

| Section | Keys |
| --- | --- |
| `[project]` | `files` |
| `[echoes]` | `window`, `min_length`, `include_names`, `ignore` |
| `[repeats]` | `min`, `max`, `count` |
| `[rhythm]` | `run`, `tolerance`, `long` |
| `[starters]` | `run` |
| `[tics]` | `words` |
| `[filter]` | `sensory`, `cognitive`, `distancing`, `in_quotes`; see [Word lists](lexicons.md) |
| `[hedges]` | `hedges`, `filler`, `intensifiers`, `pacing`, `in_quotes` |
| `[cliches]` | `idioms`, `fiction`, `essay_corporate`, `redundancies`, `ai_slop`, `idioms_in_quotes` |
| `[tags]` | `flag`, `mild_bookisms` |
| `[lexicon]` | `filter`, `hedges`, `cliches`, `stopwords`, `not_adverbs`, `ignore`, `files` |
| `[check]` | see [Thresholds](thresholds.md) |
| `[continuity]` | `ignore` |
| `[[dismiss]]` | `passage`, `rules`; see [Dismissing findings](#dismissing-findings) |
| `[model]` | `provider`, `model`, `effort`, `api_key_env`, `max_findings`, `timeout_secs`, `fallback`, `base_url`; see [Model providers](output.md#model-providers) |

Command-line options override config values. `bluepencil config` prints the merged result and the file it came from.

## Dismissing findings

When a finding is wrong, or right but you mean it, quote the passage:

```toml
[[dismiss]]
passage = "She was taken from them in the night."
rules = ["passive"]
```

Every command that lists or counts findings then skips the ones that begin in that passage, wherever it appears. Case, line breaks, emphasis marks, and straight or curly quotation marks don't matter. If you rewrite the passage, the findings come back. Leave out `rules` to dismiss everything in the passage. Rule names are the ones printed beside each finding. Editors and the browser do not read this file.
