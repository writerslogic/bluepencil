# /// script
# requires-python = "==3.12.*"
# dependencies = ["numpy==2.2.6", "scipy==1.15.3", "scikit-learn==1.6.1"]
# ///
"""Fit the packaged repair scorer on human-syntax-aligned English development prose."""

import argparse
from array import array
from collections import Counter
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import sys

import numpy as np
from scipy.sparse import csr_matrix
from sklearn.linear_model import LogisticRegression

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path[:0] = [str(HERE.parent / "minimal_repair"), str(HERE.parent)]
from treebank import sentences
from agreement_eval import agreement_pair, verb_pairs


SIZE = 32768
INPUTS = {
    "ewt-train.conllu": "5f4f424e1cf2424b411737a549972b3625e15f80d110f3c245011bf79b100ace",
    "gum-old-train.conllu": "617aaf9a0e537c481cfc7604103c12d3a6e215f3188e7e2da90257a5449681dd",
    "verb-form-vocab.txt": "5906804ec8a1acd8cbfc2918522bf429ce5edded8bbc46ffc2be861d280d3abf",
}


def held_out(document):
    return sha256(f"contextual-repair-development:{document}".encode()).digest()[0] < 96


def opposite_forms(vocabulary):
    forms = {}
    for line in vocabulary.read_text().splitlines():
        if line.endswith(":VB_VBZ"):
            base, third = line.removesuffix(":VB_VBZ").split("_", 1)
            forms[base, base] = third
            forms[base, third] = base
    for lemma, replacements in {
        "be": {"am": "is", "are": "is", "is": "are", "was": "were", "were": "was"},
        "have": {"have": "has", "has": "have"},
        "do": {"do": "does", "does": "do"},
    }.items():
        forms.update({(lemma, source): replacement for source, replacement in replacements.items()})
    return forms


def case_form(source, replacement):
    if source.isupper() and len(source) > 1:
        return replacement.upper()
    return replacement.capitalize() if source[0].isupper() else replacement


def alignment(sentence, token):
    row = token.fields
    if row[3] not in {"VERB", "AUX"} or "VerbForm=Fin" not in row[5] or "Mood=Ind" not in row[5]:
        return None
    if "Tense=Pres" not in row[5] and row[2] != "be":
        return None
    governor_id = row[6] if row[7] in {"aux", "aux:pass", "cop"} else row[0]
    subjects = [f for f in sentence.rows.values() if f[6] == governor_id and f[7] in {"nsubj", "nsubj:pass"}]
    if len(subjects) != 1 or "Typo=Yes" in subjects[0][5]:
        return None
    subject = subjects[0]
    aligned = {t.fields[0]: t for t in sentence.tokens}
    controllers = [aligned[subject[0]].start] if subject[0] in aligned else []
    governor = sentence.rows[governor_id]
    if governor[7] == "acl:relcl" and subject[1].lower() in {"which", "who", "that"} and governor[6] in aligned:
        controllers.append(aligned[governor[6]].start)
    conjuncts = [f for f in sentence.rows.values() if f[6] == subject[0] and f[7] == "conj"]
    if conjuncts and row[1].lower() not in {"are", "were", "have", "do", row[2]}:
        return None
    return controllers or None


def target(text, start, end, replacement, controllers=()):
    return {"start": len(text[:start].encode()), "end": len(text[:end].encode()), "replacement": replacement,
            "controllers": [len(text[:index].encode()) for index in controllers]}


def training_documents(inputs):
    vocab = inputs / "verb-form-vocab.txt"
    forms = opposite_forms(vocab)
    pairs = verb_pairs(vocab)
    for filename in ("ewt-train.conllu", "gum-old-train.conllu"):
        for sentence in sentences(inputs / filename):
            if filename.startswith("gum-") and held_out(sentence.document):
                continue
            if not sentence.tokens:
                continue
            text = sentence.text
            identity = f"{filename}:{sentence.identifier}"
            corrections = []
            contrasts = []
            attachments = []
            for token in sentence.tokens:
                row = token.fields
                controllers = alignment(sentence, token)
                if controllers or "VerbForm=Fin" not in row[5] or row[3] not in {"VERB", "AUX"}:
                    attachments.append(target(text, token.start, token.end, "", controllers or ()))
                if not controllers:
                    continue
                word = row[1]
                correct = next((annotation[12:] for annotation in row[9].split("|")
                                if annotation.startswith("CorrectForm=")), None)
                if correct and agreement_pair(word, correct, pairs):
                    corrections.append(target(text, token.start, token.end, correct, controllers))
                if correct or "Typo=Yes" in row[5]:
                    continue
                opposite = forms.get((row[2], word.lower()))
                if opposite is None:
                    continue
                opposite = case_form(word, opposite)
                length = len(opposite) - len(word)
                draft = text[:token.start] + opposite + text[token.end:]
                original = target(draft, token.start, token.start + len(opposite), word,
                                  [i if i < token.start else i + length for i in controllers])
                contrasts.append({"id": f"{identity}:{token.start}", "text": draft,
                                  "source": "contrast", "edits": [original], "attachments": [original]})
            yield {"id": identity, "text": text, "source": "human" if corrections else "tree",
                   "edits": corrections, "attachments": attachments}
            yield from contrasts


def prepare(inputs, work):
    for name, digest in INPUTS.items():
        if sha256((inputs / name).read_bytes()).hexdigest() != digest:
            raise ValueError(f"unexpected training input {name}")
    work.mkdir(parents=True, exist_ok=True)
    counts = Counter()
    with (work / "training.jsonl").open("w", encoding="utf-8") as stream:
        for document in training_documents(inputs):
            stream.write(json.dumps(document, ensure_ascii=False) + "\n")
            counts[document["source"]] += 1
    env = os.environ | {"BLUEPENCIL_REPAIR_TRAINING": str(work.resolve())}
    with (work / "export.log").open("w", encoding="utf-8") as log:
        subprocess.run(["cargo", "test", "--locked", "--release", "-p", "bluepencil", "--no-default-features",
                        "--lib", "export_repair_features", "--", "--ignored"], cwd=ROOT, env=env,
                       stdout=log, stderr=subprocess.STDOUT, check=True)
    return counts


def fit(path, output, contrast_weight, regularization):
    columns, ends = array("i"), array("i", [0])
    labels, weights = [], []
    rows = Counter()
    with path.open(encoding="utf-8") as stream:
        for line in stream:
            _, source, _, _, label, features = line.rstrip().split("\t", 5)
            label = int(label)
            columns.extend(map(int, features.split("\t")))
            ends.append(len(columns))
            labels.append(label)
            weights.append({"human": 8.0 if label else 1.0, "contrast": contrast_weight, "tree": 1.0}[source])
            rows[source, label] += 1
    matrix = csr_matrix((np.ones(len(columns)), columns, ends), shape=(len(labels), SIZE))
    matrix.sum_duplicates()
    model = LogisticRegression(solver="liblinear", C=regularization, fit_intercept=False, random_state=17, max_iter=400)
    model.fit(matrix, labels, sample_weight=weights)
    if model.n_iter_[0] >= model.max_iter:
        raise ValueError("the repair fit did not converge")
    optimized = np.rint(model.coef_[0] * 16).clip(-127, 127).astype(np.int8).tobytes()
    output.write_bytes(optimized)
    return {"iterations": int(model.n_iter_[0]), "weights_sha256": sha256(optimized).hexdigest(),
            "training_rows": {f"{source}:{label}": n for (source, label), n in sorted(rows.items())}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inputs", type=Path)
    parser.add_argument("work", type=Path)
    parser.add_argument("--output", type=Path, default=ROOT / "data/agreement_repair_weights.bin")
    parser.add_argument("--attachment-output", type=Path, default=ROOT / "data/agreement_attachment_weights.bin")
    parser.add_argument("--contrast-weight", type=float, default=1.7)
    parser.add_argument("--regularization", type=float, default=0.7)
    parser.add_argument("--reuse-features", action="store_true")
    args = parser.parse_args()
    counts = None if args.reuse_features else prepare(args.inputs, args.work)
    repair = fit(args.work / "features.tsv", args.output, args.contrast_weight, args.regularization)
    attachment = fit(args.work / "attachments.tsv", args.attachment_output, 0.65, args.regularization)
    print(json.dumps({"training_documents": counts, "contrast_weight": args.contrast_weight,
                      "regularization": args.regularization, "repair": repair, "attachment": attachment}, sort_keys=True))


if __name__ == "__main__":
    main()
