# Quick start

```sh
cd my-novel
bluepencil init
```

Edit `project.files` in the new `bluepencil.toml` to match your chapter files, then:

```sh
bluepencil report
bluepencil echoes
bluepencil starters chapters/07.md
```

You can always pass files directly, or pipe text in with `-`:

```sh
pbpaste | bluepencil rhythm -
```

## From Python

Run the CLI with `--json` and parse its output. `bluepencil schema <command>` prints the JSON Schema for each command.

```python
import json, subprocess

result = subprocess.run(
    ["bluepencil", "--json", "report", "chapters/01.md"],
    capture_output=True, text=True, check=True,
)
report = json.loads(result.stdout)
print(report["total"])
```
