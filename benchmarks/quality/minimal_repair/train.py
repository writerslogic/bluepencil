"""Fit the quantized finite-role scorer using only pinned English EWT training annotations."""

import argparse
import hashlib
import json
from math import exp, log, log1p
import os
from pathlib import Path
import random
import subprocess

from treebank import sentences


ROOT = Path(__file__).resolve().parents[3]
EWT_SHA256 = "5f4f424e1cf2424b411737a549972b3625e15f80d110f3c245011bf79b100ace"
FEATURES = 4096


def labels(path, output):
    assert hashlib.sha256(path.read_bytes()).hexdigest() == EWT_SHA256, "unexpected EWT revision"
    for sentence in sentences(path):
        rows = []
        for token in sentence.tokens:
            _, surface, _, category, xpos, morphology, *_ = token.fields
            active = category in {"VERB", "AUX"} and "Mood=Sub" not in morphology and (
                xpos in {"VBP", "VBZ"} or xpos == "VBD" and surface.lower() in {"was", "were"}
            )
            if any(char.isalpha() for char in surface):
                rows.append((len(sentence.text[:token.start].encode()), active))
        if rows:
            print(json.dumps([sentence.text, rows], ensure_ascii=False), file=output)


def log_loss(samples, weights):
    loss = 0.0
    correct = 0
    for gold, *features in samples:
        score = sum(weights[k] for k in features)
        signed = score if gold else -score
        loss += log1p(exp(-signed))
        correct += signed > 0
    return {"n": len(samples), "accuracy": correct / len(samples), "log_loss": loss / len(samples)}


def fit(rows):
    # The split is an optimization check within EWT train, not confirmation.
    rng = random.Random(20261201)
    rng.shuffle(rows)
    train, check = rows[::], rows[::10]
    del train[::10]
    weights = [0.0] * FEATURES
    for epoch in range(20):
        rng.shuffle(train)
        rate = 0.055 / (1 + epoch / 5)
        for label, *features in train:
            score = max(-25, min(25, sum(weights[k] for k in features)))
            error = label - 1 / (1 + exp(-score))
            for k in features:
                weights[k] += rate * (error - 0.003 * weights[k])
    # A bounded integer score is shared by native and WASM. Its units are ranking points.
    quantized = [min(127, max(-128, round(w * 32))) for w in weights]
    finite = sum(row[0] for row in train)
    diagnostics = {
        "training_instances": len(train),
        "training_finite": finite,
        "check_prior": log_loss(check, [log(finite / (len(train) - finite))] + [0.0] * (FEATURES - 1)),
        "check_model": log_loss(check, [w / 32 for w in quantized]),
    }
    return bytes(w % 256 for w in quantized), diagnostics


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ewt", type=Path)
    parser.add_argument("scratch", type=Path)
    parser.add_argument("--output", type=Path, default=ROOT / "data/agreement_role_weights.bin")
    args = parser.parse_args()
    folder = args.scratch.resolve()
    folder.mkdir(parents=True, exist_ok=True)
    with (folder / "role-labels.jsonl").open("w", encoding="utf-8") as output:
        labels(args.ewt, output)
    with (folder / "role-features.log").open("w") as log:
        subprocess.run(["cargo", "test", "--locked", "-p", "bluepencil", "--no-default-features", "--lib",
                        "export_role_features", "--", "--ignored"], cwd=ROOT,
                       env=dict(os.environ, BLUEPENCIL_ROLE_TRAINING=str(folder)), stdout=log, stderr=subprocess.STDOUT,
                       check=True)
    rows = [tuple(map(int, line.split())) for line in (folder / "role-features.tsv").read_text().splitlines()]
    model, diagnostics = fit(rows)
    args.output.write_bytes(model)
    print(json.dumps(diagnostics | {"sha256": hashlib.sha256(model).hexdigest()}, sort_keys=True))


if __name__ == "__main__":
    main()
