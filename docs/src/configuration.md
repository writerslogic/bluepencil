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
| `[model]` | `provider`, `model`, `effort`, `api_key_env`, `max_findings`, `timeout_secs`, `fallback`, `base_url`; see [Output](output.md#editors-notes-with-explain) |

Command-line options override config values. `bluepencil config` prints the merged result and the file it came from.

## Dismissing findings

When a finding is wrong, or right but you mean it, quote the passage:

```toml
[[dismiss]]
passage = "She was taken from them in the night."
rules = ["passive"]
```

Every command that lists or counts findings then skips the ones that begin in that passage, wherever it appears. Case, line breaks, emphasis marks, and straight or curly quotation marks don't matter. If you rewrite the passage, the findings come back. Leave out `rules` to dismiss everything in the passage. Rule names are the ones printed beside each finding. Editors and the browser do not read this file.

## Model providers

Model-backed features run only when you invoke `--explain` (built with the `explain` feature). The default provider is `anthropic` with `ANTHROPIC_API_KEY`. To use another provider:

```toml
[model]
provider = "openai"
model = "gpt-5.2"
# Reads OPENAI_API_KEY from the environment.
```

Use `provider = "openrouter"` with an OpenRouter model ID and `OPENROUTER_API_KEY`. For another service exposing an OpenAI-compatible `/chat/completions` endpoint, use `provider = "compatible"`, set `base_url` to the service's `/v1` base, and set `model`. A compatible endpoint has no API key by default; set `api_key_env` if it requires one. Custom remote endpoints must use HTTPS; HTTP is accepted for loopback addresses only. Provider support for strict JSON Schema output varies by model, so choose a model that supports it.

The Anthropic-only `effort` and `fallback` settings do not apply to OpenAI-compatible requests. Keys are read from environment variables, never from this file. The selected provider receives the manuscript text or finding context sent by the command and may charge for the request.
