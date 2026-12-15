# English agreement lexical evidence

`agreement_lexicon.rs` lists observed word readings and present-tense verb pairs. The generator is [build_agreement_lexicon.py](../benchmarks/quality/build_agreement_lexicon.py). It reads only the training split of the treebank and uses no evaluation references.

- Universal Dependencies English Web Treebank, `en_ewt-ud-train.conllu` at `491be069d36e378f67c29f183699eea88308ea42`, CC BY-SA 4.0. The treebank contributors are credited by name upstream. [Attribution and treebank documentation](https://universaldependencies.org/treebanks/en_ewt/)
- GECToR, `data/verb-form-vocab.txt` at `3d41d2841512d2690cffce1b5ac6795fe9a0a5dd`, Apache-2.0. Only pairs from lemmas observed in the treebank are retained. [Verb-form inventory](https://github.com/grammarly/gector/blob/3d41d2841512d2690cffce1b5ac6795fe9a0a5dd/data/verb-form-vocab.txt)

The generated data is available under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). The engine code uses the repository's software license.

`agreement_role_weights.bin` uses the same English Web Treebank training split and license. It contains 4,096 signed, quantized weights for local finite-role scoring. The [training script](../benchmarks/quality/minimal_repair/train.py) records the data checksum and exports features through the Rust implementation used at inference time.
