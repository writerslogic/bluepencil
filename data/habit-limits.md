# Limits for word habits

`habit_limits.rs` holds, for each word that the adverb, filter, and hedge rules flag, how often it may be flagged in a million words before `review` calls it a habit. It contains no text.

A limit is the highest of three numbers:

- the word's rate in the novel that uses it second most, of the 24 public-domain novels listed in [`fiction-books.tsv`](../benchmarks/quality/fiction-books.tsv), from [Project Gutenberg](https://www.gutenberg.org/);
- twice its rate in 841 modern amateur stories taken together, so that words the novels date from before, such as "maybe" and "okay", do not count as habits in ordinary use;
- 20.

An adverb that is not listed has a limit of 20. The stories are in the [Ghostbuster data](https://github.com/vivek3141/ghostbuster-data) (Vivek Verma, Eve Fleisig, Nicholas Tomlin, and Dan Klein, "Ghostbuster: Detecting Text Ghostwritten by Large Language Models", NAACL 2024, CC BY 3.0) and listed in [`drafts.tsv`](../benchmarks/quality/precision/drafts.tsv).

[`habit_limits.rs`](../examples/habit_limits.rs) regenerates the file; [quality.md](../docs/src/quality.md) says how well the findings held up.
