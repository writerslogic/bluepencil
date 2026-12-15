"""Measure how often each rule speaks on published novels, and compare with the recorded rates.

Published, edited fiction is close to a clean text for agreement and name continuity, so most
findings from those rules are false alarms. Tense and person findings often mark a real passage in
another tense or voice, such as the essays in Moby-Dick. They should still be few. For the style
rules the rate shows how much a writer has to read through. It says nothing about precision.

    uv run --no-project benchmarks/quality/fiction.py BLUEPENCIL CACHE [--update | --show RULE]

The books are fetched from Project Gutenberg into CACHE and are not redistributed here.
"""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import time
import urllib.request

HERE = Path(__file__).parent
BASELINE = HERE / "fiction-baseline.json"
BOOKS = HERE / "fiction-books.tsv"
STYLE = ("adverbs", "cliches", "echoes", "filter", "hedges", "nominal", "overused", "passive")
CLEAN = ("agreement", "continuity", "pov", "tense")


def body(raw):
    """The book without Project Gutenberg's header and license, which change between downloads."""
    text = raw.decode("utf-8-sig").replace("\r\n", "\n")
    start = re.search(r"^\*\*\* ?START OF .*$", text, re.M)
    end = re.search(r"^\*\*\* ?END OF .*$", text, re.M)
    if not start or not end:
        raise ValueError("no Project Gutenberg markers")
    return text[start.end() : end.start()].strip() + "\n"


def books(cache, pin):
    rows = [line.split("\t") for line in BOOKS.read_text().splitlines() if line and line[0] != "#"]
    pinned = []
    for number, title, split, digest in rows:
        path = cache / f"{number}.txt"
        if not path.exists():
            url = f"https://www.gutenberg.org/cache/epub/{number}/pg{number}.txt"
            with urllib.request.urlopen(url, timeout=60) as source:
                path.write_text(body(source.read()), encoding="utf-8")
            time.sleep(1)
        found = hashlib.sha256(path.read_bytes()).hexdigest()
        if not pin and found != digest:
            raise SystemExit(f"{title} ({number}) is not the pinned text: {found}")
        pinned.append((number, title, split, found))
        yield title, split, path
    if pin:
        header = [line for line in BOOKS.read_text().splitlines() if line.startswith("#")]
        BOOKS.write_text("\n".join(header + ["\t".join(row) for row in pinned]) + "\n")


def run(binary, command, path):
    # Measure the defaults with this binary: no bluepencil.toml, and nothing cached by another build.
    empty = path.parent / "defaults.toml"
    empty.touch()
    options = ["--json", "--config", empty.name] + (["--no-cache"] if command == "report" else [])
    result = subprocess.run(
        [binary, command, path.name, *options], cwd=path.parent, capture_output=True, text=True, check=True
    )
    return json.loads(result.stdout)


def findings(binary, rule, path):
    data = run(binary, rule, path)
    if rule == "continuity":
        return [" / ".join(v["spelling"] for v in cluster["variants"]) for cluster in data["clusters"]]
    found = [finding for file in data for finding in file["findings"]]
    if rule != "agreement":
        return [" ".join(finding["text"].split())[:300] for finding in found]
    text = path.read_bytes()
    lines = []
    for finding in found:
        start, end = (finding["finding"]["span"][key] for key in ("start", "end"))
        before, word, after = (
            text[max(0, a) : b].decode(errors="ignore") for a, b in ((start - 75, start), (start, end), (end, end + 30))
        )
        lines.append(" ".join(f"{before}[{word} -> {finding['replacement']}]{after}".split()))
    return lines


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("bluepencil", type=lambda path: str(Path(path).resolve()))
    parser.add_argument("cache", type=lambda path: Path(path).resolve())
    parser.add_argument("--update", action="store_true", help="record the current rates as the baseline")
    parser.add_argument("--pin", action="store_true", help="record the digests of the cached texts")
    parser.add_argument("--show", choices=CLEAN, help="print one rule's findings instead of measuring")
    parser.add_argument("--split", choices=("development", "confirmation"))
    args = parser.parse_args()
    args.cache.mkdir(parents=True, exist_ok=True)

    rates = {}
    for title, split, path in books(args.cache, args.pin):
        if args.split not in (None, split):
            continue
        if args.show:
            for line in findings(args.bluepencil, args.show, path):
                print(f"{title}\t{line}")
            continue
        total = run(args.bluepencil, "report", path)["total"]
        counts = {rule: len(findings(args.bluepencil, rule, path)) for rule in CLEAN}
        counts |= {rule: total[rule] for rule in STYLE}
        rates[title] = {"split": split, "words": total["counts"]["words"], **counts}
    if args.show:
        return

    baseline = json.loads(BASELINE.read_text()) if BASELINE.exists() else {}
    worse = False
    for split in ("development", "confirmation"):
        names = [title for title in rates if rates[title]["split"] == split]
        if not names:
            continue
        words = sum(rates[title]["words"] for title in names)
        print(f"{split}: {len(names)} novels, {words:,} words")
        for rule in CLEAN + STYLE:
            count = sum(rates[title][rule] for title in names)
            known = all(title in baseline for title in names)
            before = sum(baseline[title][rule] for title in names) if known else None
            # A clean-text rule may not gain a single alarm; a style rule may drift by a twentieth.
            limit = None if before is None else before if rule in CLEAN else before * 1.05
            late = limit is not None and count > limit
            worse |= late
            note = "" if before is None or before == count else f"  was {before}" + ("  WORSE" if late else "")
            print(f"  {rule:<11}{count:>7}{count / words * 1000:>9.3f} per 1,000{note}")
    if args.update:
        BASELINE.write_text(json.dumps(rates, indent=1) + "\n")
    elif worse:
        sys.exit(1)


if __name__ == "__main__":
    main()
