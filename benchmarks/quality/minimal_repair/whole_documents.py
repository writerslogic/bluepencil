"""Evaluate finite agreement on raw, author-grouped W&I documents and new GUM controls."""

import argparse
from collections import Counter, defaultdict
from hashlib import sha256
import json
from pathlib import Path
import tarfile

from evaluate import HERE, gum, run_points, verify_inputs
from agreement_eval import Case, Edit
from agreement_story import read, typed_labels


def learners(directory, scratch):
    with tarfile.open(directory / "wi-locness.tar.gz") as archive:
        root = "wi+locness"
        for file in ("json/A.train.json", "json/A.dev.json", "json/B.dev.json", "json/C.dev.json",
                     "json/B.train.json", "json/C.train.json", "m2/A.train.gold.bea19.m2"):
            origin = archive.extractfile(f"{root}/{file}")
            dest = scratch / file
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(origin.read())
    excluded = {str(doc.get("userid")) for level in "ABC" for doc in read(scratch / "json" / f"{level}.dev.json")}
    stories = defaultdict(set)
    for line in (HERE.parent / "agreement-story-lock.tsv").read_text().splitlines():
        level, work = line.split("\t")
        stories[level].add(work)
    for level, inspected in stories.items():
        excluded.update(str(doc.get("userid")) for doc in read(scratch / "json" / f"{level}.train.json")
                        if str(doc["id"]) in inspected)
    train = read(scratch / "json/A.train.json")
    selected = {}
    for doc in sorted(train, key=lambda item: sha256(f"20261201:{item['id']}".encode()).digest()):
        writer = str(doc.get("userid"))
        if not doc.get("userid") or writer in excluded:
            continue
        selected.setdefault(writer, doc["id"])
    work = set(selected.values())
    cases = []
    metadata = Counter(included=len(work), available=len(train), excluded_authors=len(excluded))
    metadata["official_target_annotations"] = (scratch / "m2/A.train.gold.bea19.m2").read_text().count("|||R:VERB:SVA|||")
    for record in typed_labels(scratch, "A", work):
        values = record["case"]
        edits = [Edit(**e) for e in values.pop("gold")]
        values["family"] = "W&I-A"
        gold = [e for e in edits if e.kind == "R:VERB:SVA"]
        metadata["selected_target_annotations"] += len(gold)
        metadata["selected_non_target_annotations"] += len(edits) - len(gold)
        metadata["annotated_sentences"] += len(values["segments"])
        cases.append(Case(**values, gold=gold))
    if len(cases) != len(work):
        raise ValueError("selected works missing from the raw source")
    return cases, dict(metadata)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("incumbent", type=Path)
    parser.add_argument("inputs", type=Path)
    parser.add_argument("scratch", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    protocol = json.loads((HERE / "whole-protocol.json").read_text())
    verify_inputs(args.inputs, protocol)
    cases, metadata = learners(args.inputs, args.scratch / "wi")
    controls, annotations, _ = gum(args.inputs, protocol["gum_genres"])
    grouped = defaultdict(list)
    for case in controls:
        grouped[case.family].append(case)
    limit = protocol["gum_documents_per_genre"]
    controls = [case for documents in grouped.values()
                for case in sorted(documents, key=lambda case: sha256(f"20261201:{case.id}".encode()).digest())[:limit]]
    cases.extend(controls)
    metadata["GUM_controls"] = len(controls)
    rows, intervals = run_points(args.binary.resolve(), args.incumbent.resolve(), cases, annotations, args.scratch / "batch",
                                 protocol["margins"], protocol["operating_margin"], protocol["bootstrap_replicates"])
    args.output.write_text(json.dumps({
        "split": "whole documents", "cases": len(cases), "input_summary": metadata,
        "operating_point_delta_95pct": intervals, "curves": rows,
    }, indent=2, sort_keys=True) + "\n")


if __name__ == "__main__":
    main()
