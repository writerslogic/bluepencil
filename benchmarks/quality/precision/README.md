# Precision labels

`development.tsv` and `confirmation.tsv` hold up to 100 findings for each rule from each half of the novels in [`fiction-books.tsv`](../fiction-books.tsv), drawn evenly across the books in an order set by a hash. The confirmation half takes up to 60 that are shown by default and 40 that are not, mixed together. Offsets are UTF-16 units of the pinned text. [`precision.mjs`](precision.mjs) draws, shows, and records them, and `measure SPLIT` prints what they say of each rule and score. It reads only labels of findings the rules still report: the rules changed after the development half was labeled, to drop 122 findings labeled wrong and later 51 more of agreement.

**Claude, an AI model, gave every label, alone and nearly always once.** No editor has checked them, and no second reader has measured how far another would agree. The first 42 `pacing` findings of the development half were read again: two records of their labels disagreed on 12, each time 1 against 2, and a third reading settled them. Trust the line between 0 and the rest more than the line between 1 and 2. The labeler saw the passage and the rule, never a confidence score. The first confidence scores came from the development half. The confirmation half was labeled after those were fixed, at `abd7e9f`, and measured once. Later scores and rules use both halves, so neither tests them.

The confirmation labels test the scores on new books, not on a new reader. The labeler had also designed the scores, so knew which features raise them (narration, length, a run of four sentences), and went back to notes and labels from the development half to judge like cases alike. For `long-sentence` and `nominal`, the labeler left a second list of labels beside the one recorded here. The two disagree on 20 of 143 findings, 18 of them 1 against 2. The list here was entered before anything was measured, and stands.

The novels date from 1813 to 1926 and went through editing. A draft has more to mark, so labels in the novels say how the rules compare and how often they are simply wrong. They do not say how useful a rule is on a manuscript. Only what a rule reports is labeled, so nothing here measures what the rules miss.

`development-echoes.tsv` holds 116 more echoes in the narration of the development novels, drawn evenly across three distances and three levels of word rarity, because echoes are the most frequent rule. It is not a fair sample of the rule: use it to compare those groups.

## Drafts

`drafts-development.tsv` and `drafts-confirmation.tsv` hold labels for findings in 841 stories that people posted to the WritingPrompts forum on Reddit, listed in `drafts.tsv` with their digests. They come from the [Ghostbuster data](https://github.com/vivek3141/ghostbuster-data) (Vivek Verma, Eve Fleisig, Nicholas Tomlin, and Dan Klein, "Ghostbuster: Detecting Text Ghostwritten by Large Language Models", NAACL 2024, CC BY 3.0). [`drafts.mjs`](drafts.mjs) fetches the stories into `target/drafts`; nothing here holds their text. They are short, about 500 words in the middle of the range, and mostly unrevised. They are modern and unedited, which the novels are not, but they are not chapters of a book.

The rules and scores were fixed at `88f62bd`, using every other set here, before the confirmation drafts were labeled, and measured on them once. What the labeler could not avoid knowing is which words score well, since the words themselves show it. One label was found wrong afterwards and left as it was: "The instructions I were given" is an error, and the label says the rule was wrong to report it. Agreement then changed because of these labels, so no untouched drafts are left, and a claim about a later version needs new text.

## Labels

Read the passage as an editor would read a page of a new novel, without giving credit for the author's name.

- **2, useful.** The rule is right about the words, and an editor might well mark this place.
- **1, right but not useful.** The words are what the rule says, but they do their job here: deliberate, in a character's voice, part of the period's idiom, or too slight to mention.
- **0, wrong.** The words are not what the rule says, or the rule should not speak here at all, as in a table of contents.

An `h` after the label means that the edit the rule offers would damage the sentence: its sense, its grammar, or a word it needs.

When in doubt between two labels, the lower one is given.

| Rule | 2 | 1 | 0 |
| --- | --- | --- | --- |
| `adverb` | Repeats the verb or the context, or props up a vague verb | Adds something the sentence needs | Not an adverb of manner or degree here |
| `adverbial-tag` | The line already says how it is spoken | The adverb adds something the line does not | Not attached to a speech tag |
| `ai-prose`, `cliche-*` | The stock phrase is used as one, in narration | A character's idiom, or played with | The literal sense, or different words |
| `dialogue-beat` | An action that cannot produce speech is punctuated as a tag | The verb can carry speech | Not a tag |
| `dialogue-tag` | The verb calls attention to itself | The verb tells something the line does not | Not a speech tag |
| `echo` | A reader would hear the word twice and think it careless | A needed term, parallel phrasing, or a word too plain to notice | Another sense, a name, or a label |
| `filler`, `hedge`, `intensifier`, `pacing` | The sentence is as good or better without it | It changes the sense or makes the voice | Another sense of the word |
| `filter` | The thing perceived could stand alone | The act of perceiving or thinking is the point | Not perception or thought |
| `long-sentence` | Hard to follow, or several sentences run together | Long and clear | Not one sentence |
| `monotony` | The run reads flat | Even lengths that do not read flat, or a pattern | Not prose sentences |
| `nominal` | The single verb would serve | The noun is needed | Not a nominalization |
| `passive` | Naming who acts would be clearer or stronger | The receiver matters more, or who acts is unknown or plain | Not a passive |
| `pov-drift`, `tense-drift` | A shift that an editor would query | A real shift with a plain reason, such as a letter or an aside | No shift |
| `redundancy` | A word can go | Kept for emphasis or rhythm | Nothing is said twice |
| `repeated-phrase` | A turn of phrase a reader would notice coming back | Ordinary words that happen to recur, or a refrain | Not a phrase a writer chose, such as a heading |
| `repeated-starter` | The repeated opening reads as a habit | Repeated for effect, or too plain to notice | Not consecutive sentences of prose |
| `subject-verb-agreement` | An error in the narrator's standard English | Nonstandard on purpose: dialect, voice, or older usage | The text is right |
