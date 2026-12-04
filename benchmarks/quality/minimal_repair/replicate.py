"""Test the revised grammar on independently annotated prose held out from both development rounds."""

import argparse
from collections import Counter
import json
from pathlib import Path
import tarfile

from evaluate import HERE, gum, run_points, verify_inputs
from agreement_eval import Case, agreement_pair, canonical, difference, normal, verb_pairs


def revisions(path, file, references, domain, forms, minimum):
    cases = []
    metadata = Counter()
    with tarfile.open(path) as archive:
        root = archive.getnames()[0].rstrip("/")

        def lines(member):
            return archive.extractfile(f"{root}/{member}").read().decode("utf-8").splitlines()

        for i, (source, *targets) in enumerate(zip(lines(file), *(lines(r) for r in references), strict=True)):
            votes = Counter()
            for revised in targets:
                edits = set()
                for edit in difference(source, revised):
                    matched = canonical(source, edit)
                    if not matched or not agreement_pair(source[matched.start:matched.end], matched.text, forms):
                        continue
                    edits.add(matched)
                votes.update(edits)
            gold = sorted((edit for edit, votes in votes.items() if votes >= minimum), key=lambda e: e.key)
            metadata["single_reference_forms"] += sum(v == 1 for v in votes.values())
            metadata["consensus_forms"] += len(gold)
            cases.append(Case(f"{domain}-{i}", f"{domain}-{i // 20}", domain, source, gold,
                              all(normal(source) == normal(r) for r in targets)))
    return cases, dict(metadata)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("incumbent", type=Path)
    parser.add_argument("inputs", type=Path)
    parser.add_argument("scratch", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    settings = json.loads((HERE / "replication-protocol.json").read_text())
    verify_inputs(args.inputs, settings)
    forms = verb_pairs(args.inputs / "verb-form-vocab.txt")
    gold, metadata = [], {}
    for domain, data in settings["parallel"].items():
        cases, metadata[domain] = revisions(args.inputs / data["archive"], data["source"], data["references"],
                                          domain, forms, settings["minimum_votes"])
        metadata[domain]["cases"] = len(cases)
        gold.extend(cases)
    # The shared control reader expects this local filename. Its contents are verified as GUM dev.
    controls, facts, complexity = gum(args.inputs, settings["gum_genres"])
    gold.extend(controls)
    metadata["GUM-dev"] = {"cases": len(controls), "difficult_constructions": complexity}
    curves, intervals = run_points(args.binary.resolve(), args.incumbent.resolve(), gold, facts, args.scratch,
                                   settings["margins"], settings["operating_margin"], settings["bootstrap_replicates"])
    args.output.write_text(json.dumps({
        "split": "replication", "cases": len(gold), "input_summary": metadata,
        "curves": curves, "operating_point_delta_95pct": intervals,
    }, indent=2, sort_keys=True) + "\n")


if __name__ == "__main__":
    main()
