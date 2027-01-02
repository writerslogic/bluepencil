# bluepencil for VS Code

A local prose analysis companion for Markdown, Fountain, LaTeX, and plain text. The extension includes the bluepencil Rust analysis engine as WebAssembly, so installing the extension is enough to see observations while you write. Your text stays in the editor.

The bundled engine analyzes on background workers, starts with the passage on screen, and updates as you type. It finds subject–verb agreement, repeated words and phrases, familiar sentence openers, clichés, filter words, hedges, adverbs, passive constructions, dialogue tags, shifts of tense or person, sentence rhythm, and long sentences, and lists the ones most likely to be worth your time in the Problems panel. To see all of them, put `confidence = 0` under `[review]` in `bluepencil.toml`. A document with more than 1,000 findings lists those near the text on screen. Select a diagnostic to jump to the passage. **Run report** shows manuscript counts and up to 25 observations in the output panel. Files up to 16 MiB are admitted; retained-memory limits may require a smaller document. At most four bundled document workers remain active.

## Project settings

The extension uses the first `bluepencil.toml` in the document's folder or above it, as the CLI and `bluepencil-lsp` do, and reads it again when it or a word list it names changes. See the [configuration guide](https://writerslogic.github.io/bluepencil/configuration.html).

## Quick fixes

Press **Cmd+.** or **Ctrl+.** on a finding to:

- correct subject–verb agreement, or remove a flagged adverb, filler, intensifier, or hedge where the sentence still stands without it;
- dismiss the finding. This adds the sentence to `bluepencil.toml`, so the CLI skips it too. The finding returns if you rewrite the sentence.

If the document or project settings change while the quick-fix menu is open, reopen it at the current finding before dismissing. A coverage warning in the status bar explains when the bundled engine cannot finish dialogue checks.

## Optional integrations

| Setting | Default | Use |
| --- | --- | --- |
| `bluepencil.lsp.enable` | `false` | Run an installed `bluepencil-lsp` instead of bundled diagnostics. |
| `bluepencil.lsp.path` | `bluepencil-lsp` | Path to the external language server. |
| `bluepencil.cli.enable` | `false` | Use an installed CLI for checks on save and full reports. It offers no quick fixes. |
| `bluepencil.cli.path` | `bluepencil` | Path to the external CLI. |
| `bluepencil.cli.commands` | `review` | CLI commands run on save. `review` lists what the bundled engine does. |

## Install

Install [bluepencil from the VS Code Marketplace](https://marketplace.visualstudio.com/items?itemName=WritersLogic.bluepencil), or run `code --install-extension WritersLogic.bluepencil`. The VSIX from the [latest release](https://github.com/writerslogic/bluepencil/releases/latest) is also available for manual installation.

## Build a VSIX

Install Rust, the `wasm32-unknown-unknown` target, wasm-pack, and Node.js. Then run `npm ci` and `npx @vscode/vsce package` from this directory. The prepublish step builds the WebAssembly engine and compiles the extension. The resulting VSIX includes the engine for macOS, Linux, and Windows.

Licensed under AGPL-3.0-only, or a commercial license from WritersLogic, Inc. ([details](https://github.com/writerslogic/bluepencil/blob/main/COMMERCIAL-LICENSE.md), licensing@writerslogic.com). The extension includes the bundled data notices in `engine/THIRD-PARTY.txt`.
