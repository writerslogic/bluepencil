"""Measure how well `stylometry` finds a chapter by another author, and how often it finds one that is not there.

Each trial is a book of passages from one novel with a passage from a novel by someone else put in
at a random place, and the same book without it. A good comparison ranks the intruder furthest and
marks it as standing out, and marks nothing in the book without it.

    uv run --no-project benchmarks/quality/stylometry.py CACHE BLUEPENCIL [OPTIONS...] [--label NAME]

CACHE holds the texts `fiction.py` fetched. Arguments after the binary go to `stylometry`. Passing
`--old` reads the output of the first version, which had no `comparison` and no `stands_out`.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import random
import re
import statistics
import subprocess
import tempfile

HERE = Path(__file__).parent
AUTHORS = {
    "1342": "Austen", "158": "Austen", "64317": "Fitzgerald", "2814": "Joyce", "1661": "Doyle", "2852": "Doyle",
    "76": "Twain", "1260": "Brontë", "1400": "Dickens", "98": "Dickens", "120": "Stevenson", "43": "Stevenson",
    "2701": "Melville", "145": "Eliot", "113": "Burnett", "110": "Hardy", "345": "Stoker", "84": "Shelley",
    "35": "Wells", "174": "Wilde", "541": "Wharton", "67138": "Hemingway", "69087": "Christie", "71865": "Woolf",
}
STANDS_OUT = 4.0


def splits():
    rows = [line.split("\t") for line in (HERE / "fiction-books.tsv").read_text().splitlines() if line and line[0] != "#"]
    found = {}
    for number, _, split, _ in rows:
        found.setdefault(split, []).append(number)
    return found


def paragraphs(path):
    blocks = (" ".join(block.split()) for block in re.split(r"\n\s*\n", path.read_text(encoding="utf-8")))
    return [block for block in blocks if len(block.split()) >= 8 and not block.startswith("[")]


def passages(paras, size, count, rng):
    """`count` runs of whole paragraphs of at least `size` words, spread through the book."""
    start = len(paras) // 20
    span = (len(paras) - start) // count
    out = []
    for k in range(count):
        i = start + k * span + rng.randrange(max(1, span // 3))
        run, words = [], 0
        while i < len(paras) and words < size:
            run.append(paras[i])
            words += len(paras[i].split())
            i += 1
        out.append(run)
    return out


def book(parts):
    return "".join(f"# Part {i}\n\n" + "\n\n".join(run) + "\n\n" for i, run in enumerate(parts))


def standouts(deltas):
    out = []
    for i, value in enumerate(deltas):
        others = deltas[:i] + deltas[i + 1 :]
        deviation = statistics.stdev(others)
        out.append((value - statistics.mean(others)) / deviation if deviation else 0.0)
    return out


def measure(binary, options, old, text, folder):
    """Each part's delta and whether it stands out, by part number."""
    with tempfile.NamedTemporaryFile("w", suffix=".md", dir=folder, delete=False, encoding="utf-8") as file:
        file.write(text)
    try:
        result = subprocess.run(
            [binary, "--json", "--config", str(Path(folder) / "empty.toml"), "stylometry", *options, file.name],
            capture_output=True, text=True, check=True,
        )
    finally:
        Path(file.name).unlink()
    output = json.loads(result.stdout)
    rows = output["distances"] if old else output["comparison"]["distances"]
    order = [int(row["name"].split()[-1]) for row in rows]
    deltas = [row["delta"] for row in rows]
    marks = [z >= STANDS_OUT for z in standouts(deltas)] if old else [row["stands_out"] for row in rows]
    zs = standouts(deltas)
    return {part: (delta, mark, z) for part, delta, mark, z in zip(order, deltas, marks, zs)}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("cache", type=Path)
    parser.add_argument("binary")
    parser.add_argument("--split", default="development")
    parser.add_argument("--size", type=int, default=2000, help="words per passage")
    parser.add_argument("--parts", type=int, default=12, help="passages per book")
    parser.add_argument("--trials", type=int, default=120)
    parser.add_argument("--old", action="store_true")
    parser.add_argument("--label", default="")
    args, options = parser.parse_known_args()

    rng = random.Random(2026)
    numbers = splits()[args.split]
    texts = {number: paragraphs(args.cache / f"{number}.txt") for number in numbers}
    # A host must hold every passage without overlap.
    long_enough = [n for n in numbers if sum(len(p.split()) for p in texts[n]) * 0.9 > args.size * args.parts]
    pairs = [(h, g) for h in long_enough for g in numbers if AUTHORS[h] != AUTHORS[g]]
    pairs = rng.sample(pairs, min(args.trials, len(pairs)))
    trials = []
    for host, guest in pairs:
        parts = passages(texts[host], args.size, args.parts - 1, rng)
        at = rng.randrange(args.parts)
        parts.insert(at, passages(texts[guest], args.size, 1, rng)[0])
        trials.append((book(parts), at, book(passages(texts[host], args.size, args.parts, rng))))

    with tempfile.TemporaryDirectory() as folder:
        (Path(folder) / "empty.toml").write_text("")

        def one(trial):
            text, at, clean = trial
            mixed = measure(args.binary, options, args.old, text, folder)
            plain = measure(args.binary, options, args.old, clean, folder)
            first = max(mixed, key=lambda part: mixed[part][0])
            return first == at, mixed[at][1], mixed[at][2], any(mark for _, mark, _ in plain.values()), max(
                z for _, _, z in plain.values()
            )

        with ThreadPoolExecutor(8) as pool:
            results = list(pool.map(one, trials))

    n = len(results)
    clean = sorted(r[4] for r in results)
    at5 = clean[int(0.95 * n)]
    high = sum(r[2] >= 4 for r in results) / n, sum(r[4] >= 4 for r in results) / n
    print(
        f"{args.label or ' '.join(options) or 'default':24} {args.split} {args.size}w x{args.parts}  "
        f"first {sum(r[0] for r in results) / n:6.1%}  marked {sum(r[1] for r in results) / n:6.1%}  "
        f"false {sum(r[3] for r in results) / n:6.1%}  at 5% false: {sum(r[2] > at5 for r in results) / n:6.1%} (z>{at5:.2f})  "
        f"z>=4: {high[0]:6.1%} / {high[1]:5.1%}  books {len(long_enough)}"
    )


if __name__ == "__main__":
    main()
