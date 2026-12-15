# Editors

Any editor that understands `file:line:column` can jump to results. In Vim, `:cexpr system('bluepencil echoes')` loads echoes into the quickfix list.

## VS Code extension

The [bluepencil VS Code extension](https://marketplace.visualstudio.com/items?itemName=WritersLogic.bluepencil) includes the Rust analysis engine as WebAssembly. Install it and open a Markdown, Fountain, LaTeX, or plain-text file: observations appear in the Problems panel as you edit, with no separate binary or account. **Check current file** reruns it immediately; **Run report** shows counts and a short review list.

Install from the Marketplace with `code --install-extension WritersLogic.bluepencil`. You can also download the VSIX from the [latest release](https://github.com/writerslogic/bluepencil/releases/latest) and install it with `code --install-extension <file>.vsix`. To build one from source, install Rust, the `wasm32-unknown-unknown` target, wasm-pack, and Node.js, then run `npm ci` and `npx @vscode/vsce package` in `editors/vscode`.

For project configuration and full CLI reports, install `bluepencil` and set `bluepencil.cli.enable` to `true`. To use the external language server, install it with `cargo install bluepencil --no-default-features --features lsp` and set `bluepencil.lsp.enable` to `true`. The server offers quick fixes (**Cmd+.** or **Ctrl+.**) that correct subject–verb agreement or remove a flagged adverb, filler, intensifier, or hedge, tidying the commas, capital, and a/an around it. A fix is offered only where the sentence still stands without the word; the bundled engine shows observations without fixes. See the [extension README](https://github.com/writerslogic/bluepencil/tree/main/editors/vscode#readme) for settings.
