# Editors

Any editor that follows `file:line:column` can jump to results. In Vim, `:cexpr system('bluepencil echoes')` fills the quickfix list.

## VS Code

The [extension](https://marketplace.visualstudio.com/items?itemName=WritersLogic.bluepencil) bundles the engine as WebAssembly: open a Markdown, Fountain, LaTeX, or plain-text file and observations appear in the Problems panel as you type. It uses the nearest `bluepencil.toml`, so it lists what [`bluepencil review`](commands.md#review) does: the findings most likely to be worth your time. Set `confidence = 0` under `[review]` to see the rest. **Run report** shows counts and a review list. Install with `code --install-extension WritersLogic.bluepencil`, or a VSIX from the [latest release](https://github.com/writerslogic/bluepencil/releases/latest).

Quick fixes (**Cmd+.** or **Ctrl+.**) correct subject–verb agreement, or remove a flagged adverb, filler, intensifier, or hedge where the sentence still stands without it. **Dismiss … in this sentence** hides a finding you have decided to keep and [records it](configuration.md#dismissing-findings) in `bluepencil.toml`.

Set `bluepencil.lsp.enable` to use an installed `bluepencil-lsp` (see [Getting started](getting-started.md)), or `bluepencil.cli.enable` to run an installed CLI when you save. Both list the same findings as the bundled engine of the same version; the CLI offers no quick fixes. See the [extension README](https://github.com/writerslogic/bluepencil/tree/main/editors/vscode#readme) for settings and building from source.
