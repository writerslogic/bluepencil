# Output

Locations print as `file:line:column`, which terminals and editors link. `--json` gives machine-readable output; `report --html PATH` writes a self-contained page that works offline.

## Editor's notes with `--explain`

`echoes` and the word-list commands (`tics`, `filter`, `hedges`, `adverbs`, `cliches`, `passive`, `nominal`) accept `--explain` in builds with the `explain` feature. Each finding goes to a language model with its paragraph, the narration's person and tense, and how often the rule fires, and comes back with a verdict, `fix`, `consider`, or `keep`, and a note:

```text
ch03.md:12:7  intensifier  very
    He was very tired by the time the train came.
    → fix: "very tired" is a flat intensifier here; "exhausted" or "asleep on his feet" does the work.
```

With `--json`, each explained finding has a `note`. At most `model.max_findings` (default 40) are explained per run, sampled evenly. `--explain` never changes what the commands find or what `check` scores.

### Model providers

The default is Anthropic, reading `ANTHROPIC_API_KEY`. Keys come only from the environment.

```toml
[model]
provider = "openai"        # OPENAI_API_KEY; or "openrouter" with OPENROUTER_API_KEY
model = "gpt-5.2"
```

For any OpenAI-compatible `/chat/completions` service, set `provider = "compatible"`, `base_url` to its `/v1` base, `model`, and `api_key_env` if it needs a key. Remote endpoints must use HTTPS; plain HTTP is allowed only on loopback. Choose a model that supports strict JSON Schema output. `effort` and `fallback` apply to Anthropic only. Providers may charge for requests.
