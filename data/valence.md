# Valence evidence

`valence.tsv` holds the word and mean-valence columns of the VADER sentiment lexicon from [vaderSentiment](https://github.com/cjhutto/vaderSentiment) at `44fc044cd877310ee8278a0eadf34bcd50d41d06`: C. J. Hutto and Eric Gilbert, "VADER: A Parsimonious Rule-based Model for Sentiment Analysis of Social Media Text", ICWSM 2014. Copyright (c) 2016 C. J. Hutto, distributed under the MIT license in [valence-LICENSE](valence-LICENSE), which must accompany copies.

[valence.rs](../src/analysis/valence.rs) ports VADER's rules for boosters, negation, "but", capitals, and exclamation and question marks. It differs in two ways meant for fiction: curly quotes and apostrophes are read as straight ones and dashes separate words, and punctuation is stripped from every word, where VADER keeps it on words of two letters or fewer. [quality.md](../docs/src/quality.md) reports its agreement with the reference implementation.
