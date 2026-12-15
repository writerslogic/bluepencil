# Stylometry chart reference

`style_reference.rs` holds the areas of the `bluepencil stylometry --chart` and playground chart: kernel density grids of two style measures, their means and deviations, and accuracy figures. It contains no story text.

It is derived from the WritingPrompts stories of the [Ghostbuster data](https://github.com/vivek3141/ghostbuster-data) at `86ebd72590556a81622986fab736ab9227a948af`: Vivek Verma, Eve Fleisig, Nicholas Tomlin, and Dan Klein, "Ghostbuster: Detecting Text Ghostwritten by Large Language Models", NAACL 2024. The data is licensed under [Creative Commons Attribution 3.0](https://creativecommons.org/licenses/by/3.0/). Changes: each story's paragraphs were normalized and measured, and the measures were reduced to density grids and summary figures.

[`style_reference.py`](../benchmarks/quality/style_reference.py) regenerates the file; [quality.md](../docs/src/quality.md) describes the method and results.
