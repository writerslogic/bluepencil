"""Select authored learner narratives and project independent W&I labels onto complete stories."""

import argparse
from collections import defaultdict
from dataclasses import asdict
import hashlib
import json
from pathlib import Path
import re

from agreement_eval import AuthorGroups, Case, Edit, HERE, PROTOCOL, canonical, detokenize, normalized_source


OPENING = re.compile(r"\b(?:once upon a time|one day|it all started|it was (?:a|the) (?:dark|cold|sunny|rainy|stormy|warm)|that morning|i woke up|on a (?:cold|dark|sunny) (?:night|morning|day))\b", re.I)
CHARACTER = re.compile(r"\b[A-Z][a-z]{2,} (?:knew|looked at|woke up|opened|stood|heard|shouted|found|was about to|couldn't believe)\b")


def read(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def shortlist(root):
    development = {str(doc.get("userid")) for level in "ABC" for doc in read(root / "json" / f"{level}.dev.json")}
    chosen = []
    for level in "BC":
        for doc in read(root / "json" / f"{level}.train.json"):
            if not doc.get("userid"):
                continue
            author = str(doc["userid"])
            text = doc["text"]
            if author in development or not 75 <= len(text.split()) <= 650:
                continue
            if not (OPENING.search(text[:300]) or CHARACTER.search(text[:240])):
                continue
            if re.match(r"\s*(dear|hi [,\w]|hello|to:|from:)", text, re.I):
                continue
            rank = hashlib.sha256(f"20261201:{author}:{doc['id']}".encode()).hexdigest()
            chosen.append((rank, level, doc["id"], author, " ".join(text.split())[:360]))
    authors = set()
    for _, level, work, author, opening in sorted(chosen):
        if author in authors:
            continue
        authors.add(author)
        yield level, work, opening


def typed_labels(root, level, selected):
    groups = AuthorGroups(root / "json" / f"{level}.train.json")
    raw = {doc["id"]: doc for doc in groups.docs if doc["id"] in selected}
    offsets = {work: [i for i, char in enumerate(doc["text"]) if not char.isspace()] for work, doc in raw.items()}
    annotations = defaultdict(list)
    segments = defaultdict(list)
    m2 = (root / "m2" / f"{level}.train.gold.bea19.m2").read_text().strip()
    for row, block in enumerate(m2.split("\n\n")):
        source, *edits = block.splitlines()
        text, words = detokenize(source.removeprefix("S ").split())
        work = groups.assign(text, row)
        if work not in selected:
            continue
        norm_end = groups.at
        norm_start = norm_end - len(normalized_source(text))
        positions = offsets[work]
        original = raw[work]["text"]
        segments[work].append((positions[norm_start], positions[norm_end - 1] + 1))
        for edit in edits:
            span, kind, replacement, _, _, annotator = edit.split("|||")
            if annotator != "0" or kind != "R:VERB:SVA":
                continue
            lo, hi = map(int, span.removeprefix("A ").split())
            start = norm_start + len(normalized_source(text[:words[lo][0]]))
            end = norm_start + len(normalized_source(text[:words[hi - 1][1]]))
            corrected, _ = detokenize(replacement.split())
            target = canonical(original, Edit(positions[start], positions[end - 1] + 1, corrected, kind))
            if target:
                annotations[work].append(target)
    for work, doc in raw.items():
        text = doc["text"]
        gold = {edit.span: edit for edit in annotations[work]}
        for annotator, edits in doc["edits"]:
            if str(annotator) != "0":
                continue
            for start, end, replacement in edits:
                item = canonical(text, Edit(start, end, replacement, "W&I:other"))
                if item and item.span not in gold:
                    gold[item.span] = item
        yield {"split": "test", "work": work,
               "case": asdict(Case(f"wi-story-{level}-{work}", str(doc["userid"]), "learner", text,
                                  list(gold.values()), not gold, segments=segments[work]))}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path, help="extracted wi+locness v2.1 directory")
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    if not args.out:
        for level, work, opening in shortlist(args.archive):
            print(f"{level}\t{work}\t{opening}")
        return
    manifest = HERE / "agreement-story-lock.tsv"
    if hashlib.sha256(manifest.read_bytes()).hexdigest() != PROTOCOL["learner_stories"]["manifest_sha256"]:
        raise ValueError("the story manifest differs from the fixed relevance screen")
    records = [tuple(line.split("\t")) for line in manifest.read_text().splitlines()]
    cases = [story for level in "BC" for story in typed_labels(args.archive, level, {work for label, work in records if label == level})]
    assert len(cases) == len(records) == len({item["case"]["group"] for item in cases})
    args.out.write_text("".join(json.dumps(story, ensure_ascii=False) + "\n" for story in cases))


if __name__ == "__main__":
    main()
