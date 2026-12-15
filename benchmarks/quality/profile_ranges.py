"""Ranges of `bluepencil profile` values in the published novels, behind `ProfileValues::normalized`.

Prints the 5th and 95th percentiles of each value over sentences of five or more words and
paragraphs of twenty or more, across the novels `fiction.py` fetched.

    uv run --no-project python -I benchmarks/quality/profile_ranges.py target/release/bluepencil target/fiction
"""

import argparse
import json
import subprocess
from pathlib import Path

HERE = Path(__file__).parent
KEYS = ["lexical_diversity", "sentence_length", "reading_ease", "grade", "modifiers", "adjectives", "adverbs", "pauses", "valence"]
MINIMUM = {"sentence": 5, "paragraph": 20}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("novels", type=Path)
    args = parser.parse_args()
    books = [line.split("\t")[0] for line in (HERE / "fiction-books.tsv").read_text().splitlines()
             if line and line[0] != "#"]
    for grain, minimum in MINIMUM.items():
        values = {key: [] for key in KEYS}
        for number in books:
            result = subprocess.run([args.binary, "--json", "profile", "--by", grain, str(args.novels / f"{number}.txt")],
                                    capture_output=True, text=True, check=True)
            for point in json.loads(result.stdout)[0]["points"]:
                if point["totals"]["words"] >= minimum:
                    for key in KEYS:
                        if point["values"][key] is not None:
                            values[key].append(point["values"][key])
        print(f"{grain}: {len(values['sentence_length'])} units")
        for key in KEYS:
            ordered = sorted(values[key])
            low, high = (ordered[int(q * (len(ordered) - 1))] for q in (0.05, 0.95))
            print(f"  {key:18} {low:.3f} {high:.3f}")


if __name__ == "__main__":
    main()
