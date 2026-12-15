# Editors

Any editor that follows `file:line:column` can jump to results. In Vim, `:cexpr system('bluepencil echoes')` fills the quickfix list.

## VS Code

The [extension](https://marketplace.visualstudio.com/items?itemName=WritersLogic.bluepencil) bundles the engine as WebAssembly: open a Markdown, Fountain, LaTeX, or plain-text file and observations appear in the Problems panel as you type. **Check current file** reruns it; **Run report** shows counts and a review list. Install with `code --install-extension WritersLogic.bluepencil`, or a VSIX from the [latest release](https://github.com/writerslogic/bluepencil/releases/latest).

Set `bluepencil.cli.enable` to use an installed CLI with your `bluepencil.toml`. Set `bluepencil.lsp.enable` to use `bluepencil-lsp` (see [Getting started](getting-started.md)), which adds quick fixes (**Cmd+.**): correct subject–verb agreement, or remove a flagged adverb, filler, intensifier, or hedge where the sentence still stands without it. See the [extension README](https://github.com/writerslogic/bluepencil/tree/main/editors/vscode#readme) for settings and building from source.
