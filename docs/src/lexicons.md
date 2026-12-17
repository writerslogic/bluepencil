# Word lists

bluepencil ships with lists of function words, filter words, hedges, clichés, dialogue tags, and common -ly words that are not adverbs. You can extend or trim them in `bluepencil.toml`:

```toml
[lexicon]
filter = ["glanced"]
cliches = ["in the blink of an eye", "{have} {a} bone to pick"]
ignore = ["just"]

[lexicon.files]
tics = ["lists/tics.txt"]
```

List files have one word or phrase per line. Lines starting with `#` are comments.

## Turning lists on and off

Some lists have parts you can switch separately. Every part is on unless noted. Each rule name appears in JSON output and editor diagnostics, so interfaces can hide one kind without the others.

| Section | Key | Covers | Rule |
| --- | --- | --- | --- |
| `[cliches]` | `idioms` | General idioms, outside quotation marks | `cliche-idiom` |
| | `fiction` | Stock fiction phrases and physical tells ("her heart hammered in her chest") | `cliche-fiction` |
| | `essay_corporate` | Essay and business phrases | `cliche-essay` |
| | `redundancies` | Pleonasms ("added bonus") | `redundancy` |
| | `ai_slop` | Phrases common in machine-written prose | `ai-prose` |
| | `idioms_in_quotes` | Idioms in dialogue too; off by default | |
| `[filter]` | `sensory` | saw, heard, felt | `filter` |
| | `cognitive` | thought, realized | `filter` |
| | `distancing` | could see, began to | `filter` |
| | `in_quotes` | Filter words in dialogue too; off by default | |
| `[hedges]` | `hedges` | perhaps, sort of | `hedge` |
| | `filler` | of course, to be honest | `filler` |
| | `intensifiers` | very, utterly | `intensifier` |
| | `pacing` | suddenly | `pacing` |
| | `in_quotes` | Hedges in dialogue too; off by default | |
| `[tags]` | `mild_bookisms` | Milder said-bookisms (announced, pleaded) | `dialogue-tag` |
| | `flag` | Registers of speech verb to flag as well: `"core"`, `"neutral"`, `"delivery"`, `"emotion"`, `"phrasal"`; empty by default | `dialogue-tag` |

Your own `[lexicon]` entries always apply. `ignore` removes an entry, and also excuses an exact wording from an entry with slots: `ignore = ["bit his lip"]` leaves "bit her lip" flagged.

## Phrase syntax

Matching ignores case, treats typographic and plain apostrophes, hyphens, and dashes alike, and reads a line break as a space. It covers whole words only: "in the dark" does not match "in the darkness". An entry can hold slots:

| Syntax | Matches |
| --- | --- |
| `{poss}` `{subj}` `{obj}` `{refl}` | a possessive (my, her), subject (I, she), object (me, her), or reflexive (myself, herself) pronoun |
| `{whose}` | a possessive pronoun, "the", or a possessive noun ("Mara's") |
| `{a}` | "a" or "an", and at most one word after it |
| `{send}` | a verb in every form: send, sends, sent, sending |
| `{armor\|armour}` | any of the alternatives; an empty one makes the slot optional |
| `{verb:boil\|verb:run cold}` | verbs in every form, inside alternatives |
| `shivers?` | the last letter is optional |
| `...2` | up to two other words (`...` alone allows three, the most is five) |
| `,` | an optional comma, dash, or ellipsis |

For example, `heart ...2 {verb:hammer|verb:pound} in {whose} chest` matches "his heart was already pounding in his chest". An invalid entry is reported with the reason when bluepencil starts.

## Where the data comes from

[Stop words for nine other languages](https://github.com/writerslogic/bluepencil/blob/main/data/snowball-stopwords.md) come from the Snowball project under the BSD 3-Clause license ([notice](https://github.com/writerslogic/bluepencil/blob/main/data/snowball-LICENSE)). [Word frequencies](https://github.com/writerslogic/bluepencil/blob/main/data/english-frequency.md), [syllable counts](https://github.com/writerslogic/bluepencil/blob/main/data/cmudict.md), and the [agreement lexicon](https://github.com/writerslogic/bluepencil/blob/main/data/agreement-lexicon.md) are derived from pinned outside sources, with their licenses. The areas of the [stylometry chart](https://github.com/writerslogic/bluepencil/blob/main/data/style-reference.md) are derived from human and AI-written stories under CC BY 3.0. The [modifier list](https://github.com/writerslogic/bluepencil/blob/main/data/modifiers.md) and [valence lexicon](https://github.com/writerslogic/bluepencil/blob/main/data/valence.md) behind `profile` come from the English Web Treebank and VADER. The last phrases in the fiction and machine-prose lists come from edits by professional writers in the [LAMP corpus](https://github.com/salesforce/creativity_eval), under the [BSD 3-Clause license](https://github.com/writerslogic/bluepencil/blob/main/data/lamp-LICENSE). Everything is compiled in; nothing is downloaded at build time or run time. The other lists are written by hand. [`suggest_words.py`](https://github.com/writerslogic/bluepencil/blob/main/benchmarks/quality/suggest_words.py) compares some of them with Open English WordNet and a list of phrases language models overuse, and prints words to consider.
