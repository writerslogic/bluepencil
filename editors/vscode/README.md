# bluepencil for VS Code

A local prose analysis companion for Markdown, Fountain, LaTeX, and plain text. The extension includes the bluepencil Rust analysis engine as WebAssembly, so installing the extension is enough to see observations while you write. Your text stays in the editor.

The bundled engine retains analysis on background workers, prioritizes the visible passage, and sends incremental edits without reparsing the whole document on the extension thread. It progressively shows subject–verb agreement, repeated words, familiar sentence openers, clichés, filter words, hedges, adverbs, passive constructions, sentence rhythm, and long sentences in the Problems panel. Select a diagnostic to jump to the passage. The **Check current file** command starts analysis immediately; **Run report** shows manuscript counts and up to 25 observations in the output panel. Files up to 16 MiB are admitted; retained-memory limits may require a smaller document. At most four bundled document workers remain active.

Optional integrations remain available:

| Setting | Default | Use |
| --- | --- | --- |
| `bluepencil.lsp.enable` | `false` | Run an installed `bluepencil-lsp` instead of bundled diagnostics. |
| `bluepencil.lsp.path` | `bluepencil-lsp` | Path to the external language server. |
| `bluepencil.cli.enable` | `false` | Use an installed CLI for configured checks and full reports. |
| `bluepencil.cli.path` | `bluepencil` | Path to the external CLI. |
| `bluepencil.cli.commands` | adverbs, passive, cliches, filter, hedges, tics | CLI commands used on save. |

The external CLI supports native writing app files and project configuration. The bundled editor engine analyzes the open text and does not require a binary on your `PATH`.

## Install

Install [bluepencil from the VS Code Marketplace](https://marketplace.visualstudio.com/items?itemName=WritersLogic.bluepencil), or run `code --install-extension WritersLogic.bluepencil`. The VSIX from the [latest release](https://github.com/writerslogic/bluepencil/releases/latest) is also available for manual installation.

## Build a VSIX

Install Rust, the `wasm32-unknown-unknown` target, wasm-pack, and Node.js. Then run `npm ci` and `npx @vscode/vsce package` from this directory. The prepublish step builds the WebAssembly engine and compiles the extension. The resulting VSIX includes the engine for macOS, Linux, and Windows.

Licensed under AGPL-3.0-only, or a commercial license from WritersLogic, Inc. ([details](https://github.com/writerslogic/bluepencil/blob/main/COMMERCIAL-LICENSE.md), licensing@writerslogic.com).
