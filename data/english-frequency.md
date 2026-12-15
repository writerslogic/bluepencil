# English word frequency evidence

`english_frequency.tsv` lists the 50,000 most frequent lowercased English word forms and their Zipf scores: log10 of occurrences per billion words, rounded to two decimals. The generator is [build_english_frequency.py](../benchmarks/quality/build_english_frequency.py). It reads only the pinned word list below, checks that list's checksum, and prints the checksum of its output. [build.rs](../build.rs) compiles the result into a lookup table.

- `wordfreq` English (`en`, `large`) list by Robyn Speer, version `3.1.1`, wheel SHA-256 `4b1c6ecffc6198be3396d5cf871c4423ca71c907c231348d352dd54d62b97473`, CC BY-SA 4.0. Blended from Wikipedia, subtitles, news, books, web text, Twitter and Reddit. [Corpus sources](https://github.com/rspeer/wordfreq#sources-and-supported-languages), [license and credits](https://github.com/rspeer/wordfreq#license)
- The blend includes the SUBTLEX word lists, which are [freely available](http://crr.ugent.be/programs-data/subtitle-frequencies) data by Marc Brysbaert et al.: Brysbaert & New (2009), *Behavior Research Methods* 41, 977–990; van Heuven, Mandera, Keuleers & Brysbaert (2014), *Quarterly Journal of Experimental Psychology* 67, 1176–1190.

Changes: forms other than `a`–`z` with an inner apostrophe were dropped, and the rest were sorted by word. Output SHA-256: `0680b24793a4922d375293154237398a52a91f8391dce7ed401d423adc470333`.

wordfreq's data ends in 2021 and will [not be updated](https://github.com/rspeer/wordfreq/blob/master/SUNSET.md).

The generated data is available under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). Keep this notice and the header of the table with any copy. The engine code uses the repository's software license.
