# Installation

## Cargo

```sh
cargo install bluepencil
```

## Language server

```sh
cargo install bluepencil --no-default-features --features lsp
```

This installs `bluepencil-lsp`. The old `bluepencil-core` and `bluepencil-lsp` crates are superseded by `bluepencil`.

## JavaScript

```sh
npm install bluepencil-node
```

One package covers macOS, Linux, and Windows on x64 and arm64, plus a browser build at `bluepencil-node/browser`.

## From source

```sh
git clone https://github.com/writerslogic/bluepencil
cd bluepencil
cargo install --path .
```

## Shell completions

```sh
bluepencil completions zsh > "${fpath[1]}/_bluepencil"
bluepencil completions bash > ~/.local/share/bash-completion/completions/bluepencil
bluepencil completions fish > ~/.config/fish/completions/bluepencil.fish
```
