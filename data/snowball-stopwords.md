# Stop word evidence for other languages

`snowball-stopwords.txt` holds the stop word lists of the [Snowball](https://snowballstem.org) project for Spanish (`es`), French (`fr`), German (`de`), Portuguese (`pt`), Italian (`it`), Dutch (`nl`), Swedish (`sv`), Russian (`ru`) and Indonesian (`id`), from `algorithms/<language>/stop.txt` in [snowball-website](https://github.com/snowballstem/snowball-website) at `ed09f7645f5728fac15e95df5c10917f1fbde76a`. Copyright (c) 2001 Dr Martin Porter and (c) 2002 Richard Boulton, distributed under the 3-clause BSD license in [snowball-LICENSE](snowball-LICENSE), which must accompany copies.

Changes: the `|` comments were removed, words lowercased and sorted, duplicates dropped, and the one source line holding two words (Indonesian `pada kepada`) split in two. Snowball ships no list for Turkish, Polish, Arabic or Hindi, so those languages have none here.

[stopwords.rs](../src/lexicon/stopwords.rs) selects a list by the primary subtag of `AnalysisConfig::language`. The English list in `stopwords.txt` is written by hand.
