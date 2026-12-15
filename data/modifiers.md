# Modifier evidence

`modifiers.tsv` lists the words that the training split of the Universal Dependencies English Web Treebank (`en_ewt-ud-train.conllu` at `491be069d36e378f67c29f183699eea88308ea42`) tags ADJ or ADV more often than anything else. It also lists, with a dash, the words the treebank tags otherwise that the rules for unseen words would catch: the `-ly` adverb rule, and adjective endings such as *-ous*, *-ful*, and *-able*. The treebank contributors are credited by name upstream. [Attribution and treebank documentation](https://universaldependencies.org/treebanks/en_ewt/)

The generated data is available under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). [build_modifier_lexicon.py](../benchmarks/quality/build_modifier_lexicon.py) regenerates it and measures it on the held-out development and test splits.
