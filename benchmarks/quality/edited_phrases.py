"""How often professional writers changed what `review` marks when they edited a passage.

    uv run --no-project benchmarks/quality/edited_phrases.py BLUEPENCIL CACHE [--before BLUEPENCIL]

The passages are literary paragraphs written by language models and edited by professional writers:
the LAMP corpus of Chakrabarty, Laban, and Wu, "Can AI writing be salvaged?", CHI 2025, which is
BSD-3-Clause and fetched into CACHE. Only its test passages are read, because the phrases at the
end of ai-slop.txt and cliche-fiction.txt were chosen from the others. --before takes an earlier
build and also reports what was added since.

A finding is changed on its own when its words changed and at least half the rest of its sentence
stayed. Chance is how often that happens to spans of the same length elsewhere in the passage.
"""

import argparse
from collections import Counter
from difflib import SequenceMatcher
import hashlib
import json
from pathlib import Path
import random
import re
import subprocess
from tempfile import TemporaryDirectory
import urllib.request

SOURCE = (
    "https://raw.githubusercontent.com/salesforce/creativity_eval/"
    "3d029879df6878f611363db88cc02d465699bc51/Writing_Alignment/LAMP/LAMP-train-val-test.json"
)
DIGEST = "f5faba58621117851749f61d39d1a5c248e980284b4352f4b8c68068ffdb2981"
STOPWORDS = set((Path(__file__).resolve().parents[2] / "data/stopwords.txt").read_text().split())
TOKEN = re.compile(r"[A-Za-z0-9]+(?:['’][A-Za-z]+)*|[^\sA-Za-z0-9]")


def passages(cache):
    path = cache / "LAMP-train-val-test.json"
    if not path.exists():
        cache.mkdir(parents=True, exist_ok=True)
        with urllib.request.urlopen(SOURCE, timeout=120) as source:
            path.write_bytes(source.read())
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != DIGEST:
        raise SystemExit(f"{path} is not the pinned corpus")
    return list({row["preedit"]: row for row in json.loads(data) if row["data-split"] == "test"}.values())


class Passage:
    def __init__(self, before, after):
        self.tokens = [(m.start(), m.end(), m.group().lower().replace("’", "'")) for m in TOKEN.finditer(before)]
        edited = [m.group().lower().replace("’", "'") for m in TOKEN.finditer(after)]
        self.kept = [False] * len(self.tokens)
        matches = SequenceMatcher(None, [token[2] for token in self.tokens], edited, autojunk=False)
        for start, _, size in matches.get_matching_blocks():
            self.kept[start : start + size] = [True] * size
        self.sentence, number = [], 0
        for token in self.tokens:
            self.sentence.append(number)
            number += token[2] in ".!?"

    def words(self, start, end):
        return [i for i, (a, b, text) in enumerate(self.tokens) if a < end and b > start and text[0].isalnum()]

    def content(self, words):
        return [i for i in words if self.tokens[i][2] not in STOPWORDS]

    def outcome(self, words):
        words = self.content(words) or words
        if all(self.kept[i] for i in words):
            return "kept"
        around = {self.sentence[i] for i in words}
        rest = [
            kept
            for i, kept in enumerate(self.kept)
            if self.sentence[i] in around and i not in words and self.tokens[i][2][0].isalnum()
        ]
        return "alone" if rest and sum(rest) * 2 >= len(rest) else "rewritten"

    def chance(self, length, rng):
        found = []
        for _ in range(400):
            start = rng.randrange(len(self.tokens))
            span = [i for i in range(start, min(start + length, len(self.tokens))) if self.tokens[i][2][0].isalnum()]
            if len(span) == length and self.content(span):
                found.append(self.outcome(span) == "alone")
            if len(found) == 20:
                break
        return found


def marked(binary, rows, *options):
    with TemporaryDirectory() as folder:
        folder = Path(folder)
        (folder / "defaults.toml").touch()
        for number, row in enumerate(rows):
            (folder / f"{number}.txt").write_text(row["preedit"], encoding="utf-8")
        files = [f"{number}.txt" for number in range(len(rows))]
        command = [binary.resolve(), "review", *files, "--json", "--config", "defaults.toml", *options]
        result = subprocess.run(command, cwd=folder, capture_output=True, text=True, check=True)
    found = {}
    for finding in json.loads(result.stdout)["findings"]:
        number = int(Path(finding["file"]).stem)
        lines = rows[number]["preedit"].splitlines(keepends=True)
        start = sum(map(len, lines[: finding["line"] - 1])) + finding["column"] - 1
        end = sum(map(len, lines[: finding["end_line"] - 1])) + finding["end_column"] - 1
        found[number, start, end] = finding["rule"]
    return found


def report(name, found, pairs, words):
    rng, outcomes, chance = random.Random(11), Counter(), []
    for number, start, end in found:
        span = pairs[number].words(start, end)
        if span:
            outcomes[pairs[number].outcome(span)] += 1
            chance += pairs[number].chance(len(span), rng)
    total = sum(outcomes.values())
    print(
        f"{name}: {total} ({total / words * 1000:.1f} per 1,000 words), changed on their own "
        f"{outcomes['alone'] / total:.0%}, with their sentence {outcomes['rewritten'] / total:.0%}, "
        f"left alone {outcomes['kept'] / total:.0%}; chance, on their own {sum(chance) / len(chance):.0%}"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("binary", type=Path)
    parser.add_argument("cache", type=Path)
    parser.add_argument("--before", type=Path)
    args = parser.parse_args()
    rows = passages(args.cache)
    pairs = [Passage(row["preedit"], row["postedit"]) for row in rows]
    words = sum(token[2][0].isalnum() for pair in pairs for token in pair.tokens)
    print(f"{len(rows)} passages, {words:,} words")
    now = marked(args.binary, rows)
    if args.before:
        before = marked(args.before, rows)
        report("Shown before", before, pairs, words)
        added = [
            (number, start, end)
            for number, start, end in now
            if not any(n == number and a < end and b > start for n, a, b in before)
        ]
        report("Added", added, pairs, words)
    report("Shown", now, pairs, words)
    everything = marked(args.binary, rows, "--all")
    report("Hidden", [place for place in everything if place not in now], pairs, words)


if __name__ == "__main__":
    main()
