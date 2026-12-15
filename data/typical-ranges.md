# Typical ranges of style measures

`typical_ranges.rs` holds the 5th percentile, median, and 95th percentile of each style measure over 5,295 passages of about 500 words, and the number of words a text needs before it can be compared with them. It contains no text.

The passages are the 24 public-domain novels listed in [`fiction-books.tsv`](../benchmarks/quality/fiction-books.tsv) with the digests of the texts, from [Project Gutenberg](https://www.gutenberg.org/).

[`typical_ranges.rs`](../examples/typical_ranges.rs) regenerates the file; [quality.md](../docs/src/quality.md) describes the method and results.
