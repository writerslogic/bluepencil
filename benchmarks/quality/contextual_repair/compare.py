"""Run the frozen natural-prose comparison and score blinded repair judgments."""

import argparse
from collections import Counter, defaultdict
import csv
from dataclasses import asdict
from hashlib import sha256
import json
from pathlib import Path
import random
import subprocess
import sys
import urllib.request

from corpus import load

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from agreement_eval import Edit, agreement_pair, canonical, languagetool, subprocess_batch, verb_pairs


ABSTAIN = "?"
PRIMARY = ("W&I-B", "W&I-C", "TETRA", "GUM-written")
RULE = "subject-verb-agreement"


def write_json(path, payload):
    path.write_text(json.dumps(payload, ensure_ascii=False, sort_keys=True, indent=2) + "\n", encoding="utf-8")


def digest(path):
    with path.open("rb") as stream:
        import hashlib
        return hashlib.file_digest(stream, "sha256").hexdigest()


def fetch(inputs, protocol):
    inputs.mkdir(parents=True, exist_ok=True)
    for name, (url, expected) in protocol["confirmation"]["sources"].items():
        path = inputs / name
        if not path.exists():
            partial = path.with_suffix(path.suffix + ".part")
            with urllib.request.urlopen(url, timeout=120) as response, partial.open("wb") as out:
                while chunk := response.read(1 << 20):
                    out.write(chunk)
            if digest(partial) != expected:
                raise ValueError(f"Unexpected digest for {name}")
            partial.replace(path)
        if digest(path) != expected:
            raise ValueError(f"Unexpected digest for {name}")


def scoped(case, edits, forms):
    result = {}
    for raw in edits:
        edit = canonical(case.text, raw)
        if edit and edit.text and (edit.kind == RULE or agreement_pair(case.text[edit.start:edit.end], edit.text, forms)):
            if any(c.isspace() for c in edit.text) or any(c.isspace() for c in case.text[edit.start:edit.end]):
                if edit.kind == RULE:
                    raise ValueError(f"Engine proposed a multi-token repair in {case.id}")
                continue
            result.setdefault(edit.span, edit)
    return list(result.values())


def command(binary, strategy=None, margin=None):
    cmd = [str(binary), "--json", "--as", "plain", "agreement"]
    return cmd + (["--strategy", strategy, "--min-margin", str(margin)] if strategy else [])


def union_id(doc, key):
    return sha256(json.dumps([doc, *key], ensure_ascii=False).encode()).hexdigest()[:16]


def blind(cases, proposals, output):
    records = {}
    for case in cases:
        union = {e.key: e for e in case.gold}
        for edits in proposals.values():
            union.update({e.key: e for e in edits[case.id]})
        for key, edit in union.items():
            identity = union_id(case.id, key)
            if identity in records:
                raise ValueError(f"Duplicate judgment ID {identity}")
            begin, end = max(0, edit.start - 240), min(len(case.text), edit.end + 240)
            records[identity] = {"id": identity, "left": case.text[begin:edit.start],
                                 "source": case.text[edit.start:edit.end], "replacement": edit.text,
                                 "right": case.text[edit.end:end]}
    with output.open("w", encoding="utf-8") as stream:
        for key in sorted(records):
            stream.write(json.dumps(records[key], ensure_ascii=False) + "\n")
    return len(records)


def predict(args, cases, forms, protocol, freeze):
    scratch = args.output / "batch"
    scratch.mkdir(parents=True, exist_ok=True)
    binary = args.binary.resolve()
    margin = freeze["margin"]
    strategy = freeze["strategy"]
    points = {"lattice": ("lattice", 6), "structure": ("contextual-structure", margin),
              "deployed": (None, None)}
    for m in protocol["selection"]["margins"]:
        points[f"contextual-{m}"] = (strategy, m)
        points[f"always-{m}"] = ("contextual-always", m)
    output, cost = {}, {}
    for name, (mode, cut) in points.items():
        predictions, cost[name] = subprocess_batch(name, command(binary, mode, cut), cases, scratch)
        output[name] = {c.id: scoped(c, predictions[c.id], forms) for c in cases}
    if args.incumbent:
        old = args.incumbent.resolve()
        if digest(old) != protocol["incumbent"]["binary_sha256"]:
            raise ValueError("The frozen incumbent executable differs")
        expected, _ = subprocess_batch("frozen-lattice", command(old, "lattice", 6), cases, scratch)
        if any(expected[case.id] != output["lattice"][case.id] for case in cases):
            raise ValueError("The retained lattice differs from the frozen incumbent")
    for m in protocol["selection"]["margins"]:
        if output[f"contextual-{m}"] != output[f"always-{m}"]:
            raise ValueError(f"Selective and always-contextual actions differ at margin {m}")
    if args.harper:
        harper = args.harper.resolve()
        if digest(harper) != protocol["external"]["harper"][1]:
            raise ValueError("Unexpected Harper binary")
        predicted, cost["harper"] = subprocess_batch(
            "harper", [str(harper), "lint", "--user-dict-path", "/dev/null", "--no-parallel", "--format", "json", "--quiet"],
            cases, scratch,
        )
        output["harper"] = {c.id: scoped(c, predicted[c.id], forms) for c in cases}
    if args.languagetool:
        predicted, cost["languagetool"] = languagetool(args.languagetool, cases)
        output["languagetool"] = {c.id: scoped(c, predicted[c.id], forms) for c in cases}
    if args.kotoshu:
        if digest(args.kotoshu / "gec-tagger.int8.onnx") != protocol["external"]["kotoshu"][1]:
            raise ValueError("Unexpected Kotoshu model")
        cases_path = args.output / "tagger-inputs.jsonl"
        with cases_path.open("w", encoding="utf-8") as stream:
            for case in cases:
                stream.write(json.dumps({"id": case.id, "text": case.text}, ensure_ascii=False) + "\n")
        path = args.output / "tagger-output.json"
        subprocess.run(["uv", "run", "--no-project", "--python", "3.12", str(HERE / "tagger.py"), str(args.kotoshu),
                        str(cases_path), str(args.inputs / "verb-form-vocab.txt"), str(path)], check=True)
        tagged = json.loads(path.read_text(encoding="utf-8"))
        cost["kotoshu"] = tagged["resources"]
        output["kotoshu"] = {c.id: scoped(c, [Edit(**e) for e in tagged["edits"][c.id]], forms) for c in cases}
    return output, cost


def read_labels(path):
    labels = {}
    if path is None:
        return labels
    with path.open(encoding="utf-8") as stream:
        for line in stream:
            if line.startswith("#") or not line.strip():
                continue
            identity, label, _ = line.rstrip("\n").split("\t", 2)
            if identity in labels or label not in {"H", "U", "N", ABSTAIN}:
                raise ValueError(f"Invalid or repeated judgment {identity}")
            labels[identity] = label
    return labels


def ratio(num, den):
    return num / den if den else None


def point(totals):
    return dict(totals) | {
        "useful_precision": ratio(totals["useful"], totals["issued"]),
        "useful_recall": ratio(totals["useful"], totals["useful_sites"]),
        "harm_risk": ratio(totals["harmful"], totals["issued"]),
        "harm_risk_if_uncertain": ratio(totals["harmful"] + totals["uncertain"] + totals["unjudged"], totals["issued"]),
        "coverage_per_10k_words": ratio(totals["issued"] * 10_000, totals["words"]),
        "exact_precision": ratio(totals["exact"], totals["issued"]),
        "exact_recall": ratio(totals["exact"], totals["ref_sites"]),
        "reference_mismatch_risk": ratio(totals["issued"] - totals["exact"], totals["issued"]),
    }


def interval(documents, cfg):
    strata = defaultdict(Counter)
    for family, group, delta in documents:
        strata[family][group] += delta
    rng = random.Random(cfg["seed"])
    values = [list(strata[family].values()) for family in cfg["strata"]]
    samples = sorted(sum(sum(rng.choices(stratum, k=len(stratum))) for stratum in values)
                     for _ in range(cfg["replicates"]))
    n = len(samples) - 1
    return [samples[int(n * 0.025)], samples[int(n * 0.975)]]


def compare(cases, proposals, labels, protocol, freeze):
    labels_by_value = {"U": "useful", "H": "harmful", "N": "neutral", "?": "uncertain", None: "unjudged"}
    paired = defaultdict(dict)
    rows = []
    reference_outcomes = Counter()
    coverage = Counter()
    for case in cases:
        coverage[case.family] += 1
        targets = {e.key for e in case.gold}
        universe = targets.union(*(set(e.key for e in edits[case.id]) for edits in proposals.values()))
        judged = {key: labels.get(union_id(case.id, key)) for key in universe}
        useful_sites = {key[:2] for key, result in judged.items() if result == "U"}
        if case.family in PRIMARY:
            reference_outcomes.update(labels_by_value[judged[key]] for key in targets)
        for system, results in proposals.items():
            emitted = results[case.id]
            counts = Counter({k: 0 for k in labels_by_value.values()})
            counts.update(labels_by_value[judged[e.key]] for e in emitted)
            counts.update(words=len(case.text.split()), documents=1, issued=len(emitted),
                          exact=sum(e.key in targets for e in emitted), ref_sites=len({k[:2] for k in targets}),
                          useful_sites=len(useful_sites))
            paired[system][case.id] = counts
    for system, counts in paired.items():
        by_family = defaultdict(Counter)
        for case in cases:
            by_family[case.family].update(counts[case.id])
        total = Counter()
        for family in PRIMARY:
            total.update(by_family[family])
        rows.append({"system": system, **point(total), "domains": {k: point(v) for k, v in by_family.items()}})
    margin = freeze["margin"]
    base, candidate = paired["lattice"], paired[f"contextual-{margin}"]
    by_name = {row["system"]: row for row in rows}
    before, after = by_name["lattice"], by_name[f"contextual-{margin}"]
    improvement = before["harmful"] - after["harmful"]
    gain = after["useful"] - before["useful"]
    written = [case for case in cases if case.family in PRIMARY]
    bounds = interval([(c.family, c.group, base[c.id]["harmful"] - candidate[c.id]["harmful"]) for c in written],
                      protocol["selection"]["bootstrap"]) if labels else [None, None]
    budget = protocol["selection"]["harm_budget"]
    at_budget = {}
    for name in ("lattice", "contextual", "structure", "harper", "languagetool", "kotoshu"):
        eligible = [row for row in rows if (row["system"] == name or row["system"].startswith(name + "-"))
                    and row["harmful"] <= budget and row["unjudged"] == 0]
        at_budget[name] = max(eligible, default=None, key=lambda r: (r["useful"], -r["harmful"]))
    adjudicated = labels and all(row["unjudged"] == 0 for row in (before, after)) and not reference_outcomes["unjudged"]
    passes = bool(adjudicated and before["harmful"] > 0 and improvement * 2 >= before["harmful"] and gain >= 0
                  and bounds[0] > 0)
    return {"documents_by_domain": dict(coverage), "points": rows, "candidate_margin": margin,
            "reference_judgments": dict(reference_outcomes), "harm_reduction": ratio(improvement, before["harmful"]),
            "paired_avoided_harms_95pct": bounds, "paired_avoided_harms": improvement,
            "useful_repairs_difference": gain, "accuracy_gate": passes,
            "harm_budget": budget, "at_budget": {name: None if row is None else
                                                   {k: row[k] for k in ("system", "useful", "exact", "harmful", "uncertain")}
                                                   for name, row in at_budget.items()}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/bluepencil")
    parser.add_argument("--incumbent", type=Path)
    parser.add_argument("--inputs", type=Path, default=ROOT / "target/contextual-repair/confirmation-inputs")
    parser.add_argument("--output", type=Path, default=ROOT / "target/contextual-repair/comparison")
    parser.add_argument("--freeze", type=Path, default=HERE / "selection.json")
    parser.add_argument("--labels", type=Path)
    parser.add_argument("--harper", type=Path)
    parser.add_argument("--kotoshu", type=Path)
    parser.add_argument("--languagetool")
    parser.add_argument("--reuse-predictions", action="store_true")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    protocol_path = HERE / "protocol.json"
    protocol = json.loads(protocol_path.read_text())
    freeze = json.loads(args.freeze.read_text())
    if digest(protocol_path) != freeze["protocol_sha256"]:
        raise ValueError("The prespecified comparison protocol changed")
    fetch(args.inputs, protocol)
    cases, metadata = load(args.inputs, args.output / "corpus")
    expected = freeze.get("confirm_source_set_sha256")
    if expected and metadata["source_set_sha256"] != expected:
        raise ValueError("The confirmation prose differs from the frozen selection")
    path = args.output / "predictions.json"
    if args.reuse_predictions:
        snapshot = json.loads(path.read_text(encoding="utf-8"))
        if snapshot["source_set_sha256"] != metadata["source_set_sha256"] or snapshot["selection"] != freeze:
            raise ValueError("Saved predictions belong to a different confirmation run")
        proposals = {system: {doc: [Edit(**item) for item in edits] for doc, edits in predicted.items()}
                     for system, predicted in snapshot["predictions"].items()}
        cost = snapshot["cost"]
    else:
        proposals, cost = predict(args, cases, verb_pairs(args.inputs / "verb-form-vocab.txt"), protocol, freeze)
        write_json(path, {"selection": freeze, "source_set_sha256": metadata["source_set_sha256"], "cost": cost,
                          "predictions": {system: {doc: [asdict(e) for e in edits] for doc, edits in predicted.items()}
                                          for system, predicted in proposals.items()}})
    size = blind(cases, proposals, args.output / "blind.jsonl")
    labels = read_labels(args.labels)
    result = compare(cases, proposals, labels, protocol, freeze)
    write_json(args.output / "results.json", {"judgments": len(labels), "judgment_queue": size, "corpus": metadata,
                                            "cost": cost, **result})
    with (args.output / "curves.csv").open("w", encoding="utf-8", newline="") as stream:
        columns = sorted({field for row in result["points"] for field in row if field != "domains"})
        writer = csv.DictWriter(stream, fieldnames=columns, extrasaction="ignore")
        writer.writeheader()
        writer.writerows(result["points"])
    print(json.dumps({key: value for key, value in result.items() if key != "points"}, sort_keys=True))


if __name__ == "__main__":
    main()
