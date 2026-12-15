"""List the word habits `review` reports in novels its limits were not drawn from, and what the labels say of them.

    uv run --no-project benchmarks/quality/habits.py BLUEPENCIL CACHE [--pin | --show]

`habit-novels.tsv` names the novels, which are fetched from Project Gutenberg into CACHE, and
`habit-labels.tsv` holds a label for each habit: 2 useful, 1 right but not useful, 0 wrong.
"""

import argparse
import hashlib
from pathlib import Path
import re
import time
import urllib.request

from fiction import body, run

HERE = Path(__file__).parent
NOVELS = HERE / "habit-novels.tsv"
LABELS = HERE / "habit-labels.tsv"


def rows(path):
    return [line.split("\t") for line in path.read_text().splitlines() if line and line[0] != "#"]


def novels(cache, pin):
    cache.mkdir(parents=True, exist_ok=True)
    pinned = []
    for number, title, *digest in rows(NOVELS):
        path = cache / f"{number}.txt"
        if not path.exists():
            url = f"https://www.gutenberg.org/cache/epub/{number}/pg{number}.txt"
            with urllib.request.urlopen(url, timeout=60) as source:
                path.write_text(body(source.read()), encoding="utf-8")
            time.sleep(1)
        found = hashlib.sha256(path.read_bytes()).hexdigest()
        if not pin and [found] != digest:
            raise SystemExit(f"{title} ({number}) is not the pinned text: {found}")
        pinned.append((number, title, found))
    if pin:
        header = [line for line in NOVELS.read_text().splitlines() if line.startswith("#")]
        NOVELS.write_text("\n".join(header + ["\t".join(row) for row in pinned]) + "\n")
    return [(number, title, cache / f"{number}.txt") for number, title, _ in pinned]


def uses(text, word, count):
    """A few places the word stands, spread over the book."""
    found = list(re.finditer(rf"(?<!\w){re.escape(word).replace(chr(39), '[’' + chr(39) + ']')}(?!\w)", text, re.I))
    step = max(1, len(found) // count)
    return [" ".join(text[max(0, m.start() - 34) : m.end() + 26].split()) for m in found[::step][:count]]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("binary", type=Path)
    parser.add_argument("cache", type=Path)
    parser.add_argument("--pin", action="store_true", help="record the digests of the texts as fetched")
    parser.add_argument("--show", action="store_true", help="print each habit with some of its uses")
    args = parser.parse_args()
    labels = {(number, word): label for number, word, label in rows(LABELS)} if LABELS.exists() else {}
    counts = {"2": 0, "1": 0, "0": 0, None: 0}
    words = 0
    for number, title, path in novels(args.cache, args.pin):
        data = run(args.binary.resolve(), "review", path)
        words += round(data["total"] / data["per_1k_words"] * 1000)
        text = path.read_text(encoding="utf-8")
        for finding in data["findings"]:
            if finding["rule"] != "habit":
                continue
            word, count = re.match(r'"(.+)" appears (\d+) times', finding["message"]).groups()
            label = labels.get((number, word))
            counts[label] += 1
            if args.show:
                print("\t".join([number, title, f"{word} ×{count}", label or "?", " | ".join(uses(text, word, 4))]))
    total = sum(counts.values())
    print(f"{total} habits in {words} words: {counts['2']} useful, {counts['1']} right but not useful, "
          f"{counts['0']} wrong, {counts[None]} without a label")


if __name__ == "__main__":
    main()
