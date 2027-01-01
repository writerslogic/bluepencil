# Configuration

bluepencil looks for `bluepencil.toml` in the current directory and each parent directory, using the first one it finds. Pass `--config PATH` to use a specific file. Globs in `project.files` are resolved relative to the config file.

Every setting is optional. Run `bluepencil init` for a commented template.

| Section | Keys |
| --- | --- |
| `[project]` | `files`, `language` |
| [`[echoes]`](#echoes) | `window`, `min_length`, `include_names`, `include_dialogue`, `character_echoes`, `ignore` |
| `[repeats]` | `min`, `max`, `count` |
| `[rhythm]` | `run`, `tolerance`, `long` |
| `[starters]` | `run` |
| `[tics]` | `words` |
| `[filter]` | `sensory`, `cognitive`, `distancing`, `in_quotes`; see [Word lists](lexicons.md) |
| `[hedges]` | `hedges`, `filler`, `intensifiers`, `pacing`, `in_quotes` |
| `[cliches]` | `idioms`, `fiction`, `essay_corporate`, `redundancies`, `ai_slop`, `idioms_in_quotes` |
| `[tags]` | `flag`, `mild_bookisms` |
| `[lexicon]` | `filter`, `hedges`, `cliches`, `stopwords`, `not_adverbs`, `ignore`, `files` |
| `[review]` | `confidence`; see [review](commands.md#review) |
| `[check]` | see [Thresholds](thresholds.md) |
| `[continuity]` | `ignore` |
| `[[dismiss]]` | `passage`, `rules`; see [Dismissing findings](#dismissing-findings) |
| `[cast]` | `complete`, `[[cast.characters]]` with `name`, `aliases`, `narrator`; see [Characters](#characters) |
| `[model]` | `provider`, `model`, `effort`, `api_key_env`, `max_findings`, `timeout_secs`, `fallback`, `base_url`; see [Model providers](output.md#model-providers) |

Command-line options override config values. `bluepencil config` prints the merged result and the file it came from.

## Language

`[project] language` is the prose's BCP 47 tag, such as `es`, `pt-BR` or `de`. It defaults to `en`. Spanish, French, German, Portuguese, Italian, Dutch, Swedish, Russian and Indonesian support echoes and repeated phrases using the language's stop words. Rhythm and starters run in other languages too, except Chinese, Japanese, Thai, Lao, Khmer and Burmese. Chinese supports [optional character echoes](#echoes).

Names and dialogue use Narrative Graph's reader for Spanish, Portuguese, Italian, German, French or Chinese, and its English reader otherwise.

`check` skips the limits the language leaves unmeasured and lists them under `unassessed` in JSON. `report` marks those metrics unavailable. Outside English, `readability` exits with an error by default. With `--json` it returns `unsupported_language` under `availability`.

The other English-only commands are `adverbs`, `filter`, `hedges`, `cliches`, `tics`, `passive`, `nominal`, `tense`, `pov`, `tags`, `agreement`, `profile`, `arc`, `stylometry` and `overused` without `--author-reference`. `count`, `freq`, `unique`, `hapax`, `dialogue`, `speakers`, `cast` and `continuity` run in any language.

## Echoes

The default window is 50 words, with a minimum word length of four characters. Dialogue is included and names are skipped. Use `ignore` to list words to leave alone. The same settings apply to `echoes`, `report` and `check`.

To look for echoes in Chinese narration, set the language and enable character pairs.

```toml
[project]
language = "zh"

[echoes]
character_echoes = true
include_dialogue = false
```

Character echoes use pairs of adjoining content characters. The window measures the distance between the starts of two nonoverlapping occurrences. Pairs have a fixed length, so `min_length` has no effect here.

## Dismissing findings

When a finding is wrong, or right but you mean it, quote the passage:

```toml
[[dismiss]]
passage = "She was taken from them in the night."
rules = ["passive"]
```

Every command that lists or counts findings then skips the ones that begin in that passage, wherever it appears. Case, line breaks, emphasis marks, and straight or curly quotation marks don't matter. If you rewrite the passage, the findings come back. Leave out `rules` to dismiss everything in the passage. Rule names are the ones printed beside each finding.

A `habit` is about the whole document, so dismissing it in any sentence that uses the word dismisses it until that sentence changes.

A kind you keep dismissing is listed less. After the first four, each entry that names a rule lowers that rule's [confidence](commands.md#review) across the project, and 20 more halve it. `review` and the editors then stop listing adverbs on speech tags after 14 dismissals, for instance, and *absolutely* or *utterly* after 30. To bring a kind back, remove entries or lower `confidence` under `[review]`. These numbers were chosen, not measured.

In VS Code, or an editor that runs `bluepencil-lsp`, the quick fix **Dismiss … in this sentence** adds the entry for you. It uses the nearest `bluepencil.toml`, or creates one in the workspace folder.

## Characters

List the characters, and Narrative Graph counts every name and alias of one as the same person when it reads who speaks. `speakers` then shows the name you gave.

```toml
[[cast.characters]]
name = "Elizabeth Bennet"
aliases = ["Elizabeth", "Lizzy", "Miss Eliza"]

[[cast.characters]]
name = "Ishmael"
narrator = true
```

- A capitalized alias matches where the text writes it that way. An alias in lower case, such as "the old man", matches the phrase however it is written.
- `narrator` marks the one character who tells the story as "I", so that their lines go to them.
- A name or alias can belong to only one character.
- `complete = true` under `[cast]` gives lines only to the characters listed. Set it only when the list includes everyone who speaks; otherwise the lines of anyone left out lose their speaker.

The list changes who speaks. It does not make a word Narrative Graph rejects as a name, such as "Sunday", count as one, so `echoes` can still report it.

## Editors

VS Code and `bluepencil-lsp` start from the folder of the document, not the current directory, and use the first `bluepencil.toml` there or above. They read it again when it changes. VS Code also watches the files in `[lexicon.files]`; other editors read those again when `bluepencil.toml` changes. While the file has a mistake in it, editors report the mistake and keep the last settings that worked. A document that has never been saved gets the defaults, and so does the browser playground.
