"""Select a repair margin using only the previously inspected W&I A and GUM corpora."""

import argparse
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent / "minimal_repair"), str(HERE.parent)]
from agreement_eval import canonical, subprocess_batch
from evaluate import command, gum, known_harm
from whole_documents import learners


def held_out(document):
    return sha256(f"contextual-repair-development:{document}".encode()).digest()[0] < 96


def evaluate(binary, old, gum_directories, wi_directory, scratch):
    protocol = json.loads((HERE / "protocol.json").read_text())
    margins = protocol["selection"]["margins"]
    drafts, _ = learners(wi_directory, scratch / "wi")
    controls, facts = [], {}
    for i, directory in enumerate(gum_directories):
        documents, syntax, _ = gum(directory, ["academic", "bio", "essay", "fiction", "letter", "news", "voyage", "whow"])
        controls.extend(case for case in documents if i or held_out(case.id))
        facts.update(syntax)
    cases = drafts + controls
    work = scratch / "batch"
    work.mkdir(parents=True, exist_ok=True)
    rows = []
    for mode, margins, executable in [("lattice", (6,), old), ("contextual", margins, binary)]:
        for margin in margins:
            proposed, resources = subprocess_batch(f"{mode}-{margin}", command(executable, mode, margin), cases, work)
            values = Counter()
            for case in cases:
                references = {e.key for e in case.gold}
                found = set()
                for raw in proposed[case.id]:
                    edit = canonical(case.text, raw)
                    if edit is None:
                        raise ValueError("an agreement suggestion was a no-op")
                    values["issued"] += 1
                    if edit.key in references:
                        found.add(edit.span)
                    if reason := known_harm(edit, facts.get(case.id, {})):
                        values["syntax_verified_harm"] += 1
                        values["harm_" + reason] += 1
                    if case.id in facts:
                        values["control_edits"] += 1
                values["exact_repairs"] += len(found)
            rows.append({"strategy": mode, "margin": margin, "model_calls": resources["work"]["agreement_model_calls"],
                         "primary_documents": len(drafts), "control_documents": len(controls), **values})
    baseline, *candidates = rows
    eligible = [row for row in candidates if row["exact_repairs"] >= baseline["exact_repairs"]]
    selected = min(eligible, default=None, key=lambda row: (row.get("syntax_verified_harm", 0),
                   -row["exact_repairs"], row["control_edits"], -row["margin"]))
    return {"rows": rows, "selected": selected}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("old", type=Path)
    parser.add_argument("scratch", type=Path)
    args = parser.parse_args()
    base = HERE.parents[2] / "target/minimal-repair"
    result = evaluate(args.binary.resolve(), args.old.resolve(),
                      [base / folder for folder in ("whole-inputs", "replication-inputs", "inputs")],
                      base / "whole-inputs", args.scratch)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
