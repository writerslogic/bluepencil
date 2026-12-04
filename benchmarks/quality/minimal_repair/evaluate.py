"""Run actual agreement thresholds on paired development cases or locked natural prose."""

import argparse
from collections import Counter, defaultdict
from dataclasses import asdict
import hashlib
import json
from pathlib import Path
import random
import re
import subprocess
import sys
import tarfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from agreement_eval import Case, Edit, canonical, detokenize, normal, subprocess_batch
from treebank import sentences


def aligned_spans(source, tokens):
    source = normal(source)
    offset = 0
    result = []
    for token in tokens:
        token = normal(token)
        offset += len(source[offset:]) - len(source[offset:].lstrip())
        if not source.startswith(token, offset):
            return None
        result.append((offset, offset + len(token)))
        offset += len(token)
    return result if not source[offset:].strip() else None


def cweb(directory, split):
    cases, statistics = [], Counter()
    with tarfile.open(directory / "cweb.tar.gz") as archive:
        root = archive.getnames()[0].rstrip("/")

        def read(path):
            return archive.extractfile(f"{root}/data/{path}").read().decode("utf-8")

        for domain in ("CWEB-G", "CWEB-S"):
            stem = f"{domain}.{split}"
            source = read(f"raw/{stem}.source").splitlines()
            revisions = [read(f"raw/{stem}.ann{i}").splitlines() for i in (1, 2)]
            references = read(f"m2/{stem}.m2").strip().split("\n\n")
            for row, (text, block, *corrected) in enumerate(zip(source, references, *revisions, strict=True)):
                before, *edits = block.splitlines()
                spans = aligned_spans(text, before[2:].split())
                gold = set()
                for annotation in edits:
                    offsets, kind, replacement, _, _, _ = annotation.split("|||")
                    if kind != "R:VERB:SVA":
                        continue
                    statistics["annotation_rows"] += 1
                    if spans is None:
                        statistics["unaligned_sva_rows"] += 1
                        continue
                    start, end = map(int, offsets[2:].split())
                    left = spans[start][0] if start < len(spans) else len(text)
                    right = spans[end - 1][1] if end > start else left
                    change = canonical(text, Edit(left, right, detokenize(replacement.split())[0], kind))
                    if change:
                        gold.add(change)
                if spans is None:
                    statistics["unaligned_sentences"] += 1
                clean = all(normal(text) == normal(revised) for revised in corrected)
                cases.append(Case(f"{stem}-{row}", f"{domain}-{row // 20}", domain, text,
                                  sorted(gold, key=lambda e: e.key), clean))
    return cases, {}, dict(statistics)


def gum(directory, genres):
    docs = {}
    facts = defaultdict(dict)
    difficult = defaultdict(Counter)
    for s in sentences(directory / "gum-test.conllu"):
        genre = s.document.split("_", 2)[1]
        if genre not in genres:
            continue
        doc = docs.setdefault(s.document, Case(s.document, s.document, f"GUM-{genre}", "", [], True))
        if doc.text:
            doc.text += "\n\n" if s.starts_paragraph else " "
        start = len(doc.text)
        doc.text += s.text
        for token in s.tokens:
            f = token.fields
            facts[doc.id][(start + token.start, start + token.end)] = f, s.rows
            subject = f[7].split(":")[0] == "nsubj"
            if subject and f[6] in s.rows and int(f[6]) < int(f[0]):
                difficult[genre]["postverbal_subjects"] += 1
            if subject and f[6] in s.rows and abs(int(f[6]) - int(f[0])) >= 4:
                difficult[genre]["distant_subjects"] += 1
            if f[7] == "acl:relcl":
                difficult[genre]["relative_clauses"] += 1
            if "Mood=Sub" in f[5] or "Mood=Imp" in f[5]:
                difficult[genre]["explicit_mood_labels"] += 1
    return list(docs.values()), facts, dict(difficult)


def known_harm(edit, annotations):
    """Use positive human syntax evidence. Other unmatched edits stay unresolved."""
    row_and_tree = annotations.get(edit.span)
    if row_and_tree is None:
        return None
    row, tree = row_and_tree
    identifier, word, lemma, pos, xpos, features, head, relation, *_ = row
    if "Typo=Yes" in features or "CorrectForm=" in row[9]:
        return None
    if pos in {"NOUN", "PROPN", "ADJ", "ADV", "PRON", "ADP", "DET", "INTJ", "NUM", "CCONJ", "SCONJ"}:
        return "non-verb"
    if "VerbForm=Inf" in features or xpos in {"VBG", "VBN"}:
        return "nonfinite"
    if "Mood=Sub" in features or "Mood=Imp" in features:
        return "marked-mood"
    if pos not in {"VERB", "AUX"}:
        return None
    governor = head if relation in {"aux", "aux:pass", "cop"} else identifier
    subjects = [f for f in tree.values() if f[6] == governor and f[7] in {"nsubj", "nsubj:pass"}]
    if len(subjects) != 1 or subjects[0][1].lower() not in {"i", "he", "she", "it", "we", "you", "they"}:
        return None
    subject = subjects[0]
    if any(f[6] == subject[0] and f[7] == "conj" for f in tree.values()):
        return None
    third = subject[1].lower() in {"he", "she", "it"}
    observed = word.lower()
    replacement = normal(edit.text).lower()
    if xpos in {"VBP", "VBZ"} and (xpos == "VBZ") == third and lemma not in {"be", "do", "have"}:
        expected = (replacement == lemma) if third else (replacement != lemma)
        if expected:
            return "breaks-pronoun-agreement"
    if lemma in {"be", "do", "have"}:
        first = subject[1].lower() == "i"
        forms = (("is" if third else "am" if first else "are"), "has" if third else "have",
                 "does" if third else "do")
        if observed in forms and replacement in {"am", "is", "are", "has", "have", "does", "do"}:
            return "breaks-pronoun-agreement"
    return None


def counts(case, predictions, annotations):
    by_site = defaultdict(set)
    for edit in case.gold:
        by_site[edit.span].add(edit.key)
    exact = set()
    matched_sites = set()
    outcome = Counter(positives=len(by_site), words=len(case.text.split()), clean_cases=case.clean)
    for edit in predictions:
        outcome["issued"] += 1
        if edit.key in by_site.get(edit.span, set()):
            exact.add(edit.span)
            matched_sites.add(edit.span)
        else:
            outcome["reference_mismatches"] += 1
            outcome["on_reference_clean_text"] += case.clean
            if edit.span in by_site:
                matched_sites.add(edit.span)
            if reason := known_harm(edit, annotations):
                outcome["syntax_verified_harm"] += 1
                outcome["harm_" + reason] += 1
            else:
                outcome["unadjudicated_mismatches"] += 1
    outcome["matches"] = len(exact)
    outcome["site_matches"] = len(matched_sites)
    return outcome


def ratio(numerator, denominator):
    return numerator / denominator if denominator else None


def summarize(totals, sites):
    cols = ("words", "clean_cases", "positives", "matches", "site_matches", "issued", "reference_mismatches",
            "syntax_verified_harm", "unadjudicated_mismatches", "on_reference_clean_text")
    return {k: totals[k] for k in cols} | {k: v for k, v in totals.items() if k.startswith("harm_")} | {
        "candidate_sites": sites,
        "exact_precision": ratio(totals["matches"], totals["issued"]),
        "exact_recall": ratio(totals["matches"], totals["positives"]),
        "site_recall": ratio(totals["site_matches"], totals["positives"]),
        "edit_coverage": ratio(totals["issued"], sites),
        "reference_risk": ratio(totals["reference_mismatches"], totals["issued"]),
        "known_harm_risk_lower_bound": ratio(totals["syntax_verified_harm"], totals["issued"]),
        "edits_per_10k_words": ratio(10000 * totals["issued"], totals["words"]),
    }


def command(binary, mode=None, margin=None):
    invocation = [str(binary), "--json", "--as", "plain", "agreement"]
    if mode:
        invocation.extend(["--strategy", mode, "--min-margin", str(margin)])
    return invocation


def run_points(binary, incumbent, cases, facts, directory, points, operating, bootstrap_replicates):
    directory.mkdir(parents=True, exist_ok=True)
    keys = [("incumbent", operating), *((mode, m) for mode in ("lattice", "selective", "learned") for m in points)]
    # Shared coverage denominator. The score cut does not affect admission to the lattice.
    fixed_sites = None
    predictions = {}
    comparisons = {}
    rows = []
    for mode, margin in reversed(keys):
        executable = incumbent if mode == "incumbent" else binary
        invocation = command(executable) if mode == "incumbent" else command(executable, mode, margin)
        label = f"{mode}-{margin}"
        proposed, run = subprocess_batch(label, invocation, cases, directory)
        proposed = {case.id: [canonical(case.text, edit) for edit in proposed[case.id]] for case in cases}
        if any(None in edits for edits in proposed.values()):
            raise ValueError(f"{label} emitted a no-op")
        predictions[label] = proposed
        if mode != "incumbent":
            sites = run["work"]["agreement_candidates"]
            if fixed_sites is not None and fixed_sites != sites:
                raise ValueError("candidate universe changed across score cuts")
            fixed_sites = sites
        if mode == "selective" and proposed != predictions[f"learned-{margin}"]:
            raise ValueError(f"selective and always-scored actions differ at {margin}")
        totals = Counter()
        by_family = defaultdict(Counter)
        cluster = defaultdict(Counter)
        for case in cases:
            c = counts(case, proposed[case.id], facts.get(case.id, {}))
            totals.update(c)
            by_family[case.family].update(c)
            cluster[case.group].update(c)
        if margin == operating:
            comparisons[mode] = cluster
        rows.append({
            "strategy": mode, "minimum_margin": None if mode == "incumbent" else margin,
            "operating_point": margin == operating,
            "model_calls": run["work"].get("agreement_model_calls", 0),
            "work": dict(run["work"]),
            "cpu_seconds": sum(t[1] + t[2] for t in run["process_batches"]),
            "cli_seconds": run["wall_seconds"],
            **summarize(totals, fixed_sites),
            "domains": {family: summarize(c, None) for family, c in by_family.items()},
        })
    (directory / "predictions.json").write_text(json.dumps({
        label: {key: [asdict(e) | {"kind": ""} for e in values] for key, values in by_document.items() if values}
        for label, by_document in predictions.items()
    }, indent=2) + "\n")
    intervals = {mode: paired_intervals(comparisons["incumbent"], report, bootstrap_replicates)
                 for mode, report in comparisons.items() if mode != "incumbent"}
    return list(reversed(rows)), intervals


def paired_intervals(baseline, other, trials):
    rng = random.Random(20261201)
    groups = sorted(baseline)
    left = [baseline[g] for g in groups]
    right = [other[g] for g in groups]
    deltas = {k: [] for k in ("matches", "reference_mismatches", "syntax_verified_harm", "issued")}
    for _ in range(trials):
        indexes = rng.choices(range(len(groups)), k=len(groups))
        for k, values in deltas.items():
            values.append(sum(right[i][k] - left[i][k] for i in indexes))
    return {k: [sorted(v)[int((trials - 1) * q)] for q in (0.025, 0.975)] for k, v in deltas.items()}


def run_pairs(binary, incumbent):
    reports = []
    for group in json.loads((HERE / "pairs.json").read_text()):
        for case in group["cases"]:
            text, word = case["text"], case["word"]
            index = re.search(rf"\b{re.escape(word)}\b", text).start()
            start = len(text[:index].encode())
            end = start + len(word.encode())
            result = {}
            for mode in ("incumbent", "lattice", "selective", "learned"):
                args = command(incumbent) if mode == "incumbent" else command(binary, mode, 6)
                if mode != "incumbent":
                    args.extend(["--explain-byte", str(start)])
                if case.get("include_quotes"):
                    args.append("--include-quotes")
                entry, = json.loads(subprocess.check_output([*args, "-"], input=text, text=True))
                found = [f for f in entry["findings"] if f["finding"]["span"] == {"start": start, "end": end}]
                replacements = [f["replacement"] for f in found]
                expected = [case["replacement"]] if case["replacement"] is not None else []
                result[mode] = {"passed": replacements == expected, "replacements": replacements,
                                "explanation": entry.get("explanation")}
            reports.append({"case": case["id"], "family": group["family"], "expected": case["replacement"],
                            "results": result})
    return reports


def verify_inputs(directory, protocol):
    for file, digest in protocol["inputs"].items():
        path = directory / file
        actual = hashlib.sha256(path.read_bytes()).hexdigest()
        if actual != digest:
            raise ValueError(f"unexpected data digest for {file}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("incumbent", type=Path)
    parser.add_argument("inputs", type=Path)
    parser.add_argument("scratch", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--split", choices=("pairs", "dev", "test"), required=True)
    args = parser.parse_args()
    binary, incumbent = args.binary.resolve(), args.incumbent.resolve()
    if args.split == "pairs":
        payload = {"pairs": run_pairs(binary, incumbent)}
    else:
        protocol = json.loads((HERE / "protocol.json").read_text())
        verify_inputs(args.inputs, protocol)
        cases, facts, metadata = cweb(args.inputs, args.split)
        if args.split == "test":
            controls, syntax, complexity = gum(args.inputs, protocol["gum_genres"])
            cases += controls
            facts.update(syntax)
            metadata["gum_difficult_constructions"] = complexity
        rows, intervals = run_points(binary, incumbent, cases, facts, args.scratch.resolve(), protocol["margins"],
                                     protocol["operating_margin"], protocol["bootstrap_replicates"])
        payload = {"split": args.split, "input_summary": metadata, "cases": len(cases),
                   "operating_point_delta_95pct": intervals, "curves": rows}
    args.output.write_text(json.dumps(payload, indent=2, sort_keys=True) + "\n")


if __name__ == "__main__":
    main()
