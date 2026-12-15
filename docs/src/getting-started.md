# Getting started

## Install

```sh
cargo install bluepencil                                          # CLI
cargo install bluepencil --no-default-features --features lsp    # bluepencil-lsp language server
npm install bluepencil-node                                       # Node, plus a browser build at bluepencil-node/browser
```

From source: `cargo install --path .` in a clone. Shell completions: `bluepencil completions zsh|bash|fish`.

## First run

```sh
cd my-novel
bluepencil init          # writes bluepencil.toml; set project.files to your chapters
bluepencil report
bluepencil echoes
bluepencil starters chapters/07.md
pbpaste | bluepencil rhythm -
```

Try it on the three-chapter [sample novel](https://github.com/writerslogic/bluepencil/tree/main/examples/novel) with `bluepencil report --html report.html` from `examples/novel`.

## From other languages

Run the CLI with `--json`; `bluepencil schema <command>` prints the output's JSON Schema.

```python
import json, subprocess

out = subprocess.run(["bluepencil", "--json", "report", "chapters/01.md"],
                     capture_output=True, text=True, check=True).stdout
print(json.loads(out)["total"])
```

Share what helped or got in the way with the [writer feedback form](https://github.com/writerslogic/bluepencil/issues/new?template=writer_feedback.yml).
