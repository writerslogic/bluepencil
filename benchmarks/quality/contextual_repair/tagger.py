# /// script
# requires-python = "==3.12.*"
# dependencies = ["onnxruntime==1.24.4", "tokenizers==0.22.2", "numpy==2.5.5"]
# ///
"""Project first-pass Kotoshu tags onto contiguous spans in the original document."""

import argparse
from dataclasses import asdict
import json
from pathlib import Path
import re
import resource
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from agreement_eval import Edit, TOKEN, agreement_pair, normal, verb_pairs
from agreement_tagger import Decoder


BREAK = re.compile(r"(?<=[.!?])\s+(?=[\w\"“‘])|\n[ \t]*\n")
WINDOW = 96
OVERLAP = 12


def intervals(text):
    start = 0
    for boundary in BREAK.finditer(text):
        yield start, boundary.start()
        start = boundary.end()
    yield start, len(text)


def first_pass(decoder, text, forms):
    for start, end in intervals(text):
        tokens = list(TOKEN.finditer(text, start, end))
        for center in range(0, len(tokens), WINDOW - 2 * OVERLAP):
            lo = max(0, center - OVERLAP)
            stop = min(len(tokens), center + WINDOW - 2 * OVERLAP)
            hi = min(len(tokens), stop + OVERLAP)
            words = [normal(token[0]) for token in tokens[lo:hi]]
            for index, label in decoder.tag(words):
                if not center <= lo + index < stop:
                    continue
                original = tokens[lo + index]
                output = [original[0]]
                if label.startswith(("$TRANSFORM_VERB_", "$TRANSFORM_AGREEMENT_", "$REPLACE_")):
                    decoder.apply(output, 0, label)
                if len(output) == 1 and agreement_pair(original[0], output[0], forms):
                    yield Edit(original.start(), original.end(), output[0], "kotoshu")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("model", type=Path)
    parser.add_argument("cases", type=Path)
    parser.add_argument("verbs", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    forms = verb_pairs(args.verbs)
    start = time.perf_counter()
    decoder = Decoder("kotoshu", args.model, args.verbs, 2)
    initialized = time.perf_counter()
    edits = {}
    with args.cases.open(encoding="utf-8") as stream:
        for line in stream:
            case = json.loads(line)
            edits[case["id"]] = [asdict(edit) for edit in first_pass(decoder, case["text"], forms)]
    usage = resource.getrusage(resource.RUSAGE_SELF)
    args.output.write_text(json.dumps({"edits": edits, "resources": {
        "model_bytes": decoder.model_bytes, "rss_kib": usage.ru_maxrss,
        "initialization_seconds": initialized - start, "inference_seconds": time.perf_counter() - initialized,
        "cpu_seconds": usage.ru_utime + usage.ru_stime, "threads": decoder.threads,
        "truncated_windows": decoder.truncated, "unsupported_tags": decoder.unsupported,
    }}), encoding="utf-8")


if __name__ == "__main__":
    main()
