# Syllable evidence

`cmudict.dict` is the [CMU Pronouncing Dictionary](https://github.com/cmusphinx/cmudict) at `74790861f652b15e4ac49015a90074ad62a27690`, unmodified, SHA-256 `81917843c7f44ce2b094ac63873c2c7a4cf802040792c455ba3ca406891c3d22`. Copyright (C) 1993-2015 Carnegie Mellon University, distributed under the two-clause license in [cmudict-LICENSE](cmudict-LICENSE), which must accompany source and binary copies.

[build.rs](../build.rs) counts the vowels in each word's first pronunciation and keeps the words the spelling rules in [syllable_rules.rs](../src/text/syllable_rules.rs) miscount. `-ire` and `-our` words count the glide and final *r* as one syllable ("fire", "hour"). Entries in `syllable_exceptions.tsv` outrank both.
