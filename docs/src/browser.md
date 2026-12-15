# The browser writing desk

[Open the writing desk](../) to edit and analyze prose locally. Paste text or open a UTF-8 Markdown, Fountain, HTML, LaTeX, or plain-text file up to 16 MiB. Analysis runs in a background worker with progress and cancellation; nothing is uploaded.

## Observations

Highlights mark observations near the visible passage and update as you scroll. Toolbar groups switch each type on or off:

| Group | Observations |
| --- | --- |
| Repetition | Echoes, repeated phrases, repeated openings |
| Style | Wordiness, clichés and idioms, redundancies, generic phrasing, passives, filter words, hedges, filler, intensifiers, adverbs |
| Rhythm | Long sentences, runs of similar lengths |
| Dialogue | Expressive and adverb-modified tags |
| Narrative | Possible tense and person shifts |

Click a highlight to open its explanation; the arrows move between nearby observations. `Alt+Enter` inspects the observation at the cursor and `Escape` closes it. At most 1,000 observations are drawn at once; the rest stay available as you scroll.

Perception words in dialogue and sensory descriptions ("smelled of rain") are not flagged. Dialogue does not count toward rhythm or opening runs, and runs stop at headings. Repeated phrases need three occurrences. Tense and person shifts need a baseline held by at least 80% of twelve or more narration sentences.

## Analysis chart

**Analysis chart** plots sentence length, paragraph length, dialogue share, finding density per 1,000 words, and sentence-length variation. **Tracks** gives each its own scaled row; **Overlay** compares shapes.

- **Entire manuscript** samples each detected chapter four, eight, or sixteen times, or the whole text at 128 to 512 points.
- **Visible passage + buffer** follows the editor, one point per sentence or paragraph.

Hover or use the slider to read a point; click to jump there. These are measurements, not a score for pace.

**Human or AI style** plots 500-word passages against areas drawn from human and ChatGPT stories. **Across** and **Up** choose two of six measures, and the legend gives each pair's accuracy and how often published novels land in the ChatGPT area. See [`stylometry --chart`](commands.md#chart) for its limits; it cannot show who wrote a text.

## Editing

Undo covers edits and sample replacements. **Download** saves the text; the page never writes back to an opened file. For writing-app formats, project settings, and reports, use the [CLI](getting-started.md).
