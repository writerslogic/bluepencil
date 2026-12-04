# /// script
# requires-python = ">=3.12,<3.15"
# dependencies = ["onnxruntime==1.24.4", "tokenizers==0.22.2", "numpy==2.5.5"]
# ///
"""Run a pinned single-model English GEC tagger locally on evaluation cases."""

import argparse
from dataclasses import asdict
import json
from pathlib import Path
import resource
import time

import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer, models

from agreement_eval import TOKEN, difference, normal


class Decoder:
    def __init__(self, kind, directory, vocab, threads):
        self.kind = kind
        self.threads = threads
        self.label_file = json.loads((directory / "labels.json").read_text())
        self.max_length = 512
        if kind == "deepquill":
            self.labels = self.label_file["labels"]
            self.max_length = self.label_file["max_length"]
            self.tokenizer = Tokenizer.from_file(str(directory / "tokenizer.json"))
            model = directory / "model.onnx"
        else:
            self.labels = [self.label_file[str(i)] for i in range(len(self.label_file))]
            self.tokenizer = Tokenizer(models.BPE.from_file(str(directory / "vocab.json"), str(directory / "merges.txt")))
            model = directory / "gec-tagger.int8.onnx"
        self.forms = {}
        self.reverse = {}
        for line in vocab.read_text().splitlines():
            words, tags = line.split(":", 1)
            before, after = words.split("_", 1)
            self.forms.setdefault((before, tags), after)
            if tags == "VB_VBZ":
                self.reverse.setdefault(after, before)
        settings = ort.SessionOptions()
        settings.intra_op_num_threads = threads
        settings.inter_op_num_threads = 1
        settings.log_severity_level = 3
        self.session = ort.InferenceSession(str(model), sess_options=settings, providers=["CPUExecutionProvider"])
        self.model_bytes = model.stat().st_size
        self.unsupported = 0
        self.truncated = 0

    def encode(self, words):
        if self.kind == "deepquill":
            encoded = self.tokenizer.encode(["$START", *words], is_pretokenized=True)
            return encoded.ids, [None if i is None else i - 1 for i in encoded.word_ids]
        pieces = self.tokenizer.encode_batch(words, add_special_tokens=False)
        ids = [0]
        indices = [None]
        for i, piece in enumerate(pieces):
            ids.extend(piece.ids)
            indices.extend([i] * len(piece.ids))
        return ids + [2], indices + [None]

    def tag(self, words):
        ids, indices = self.encode(words)
        self.truncated += int(len(ids) > self.max_length)
        unknown = np.array([ids[:self.max_length]], dtype=np.int64)
        output = self.session.run(None, {"input_ids": unknown, "attention_mask": np.ones_like(unknown)})
        rows = output[0][0]
        choices = np.argmax(rows, axis=1)
        values = np.take_along_axis(rows, choices[:, None], axis=1)[:, 0]
        if self.kind == "kotoshu":
            scores = 1.0 / np.exp(rows - values[:, None]).sum(axis=1)
            errors = np.ones_like(scores)
            floor = 0.5
        else:
            scores = values
            errors = output[1].reshape(-1)
            floor = 0.6
        previous = None
        for pos, index in enumerate(indices[:len(rows)]):
            if index is None or index == previous:
                continue
            previous = index
            label = self.labels[choices[pos]]
            if label.startswith("$") and label != "$KEEP" and scores[pos] >= floor and errors[pos] >= floor:
                yield index, label

    def apply(self, words, index, label):
        if index < 0:
            if label.startswith("$APPEND_"):
                words[:0] = [label.removeprefix("$APPEND_")]
            return
        word = words[index]
        lower = word.lower()
        if label.startswith("$REPLACE_"):
            words[index] = label.removeprefix("$REPLACE_")
        elif label.startswith("$APPEND_"):
            words[index + 1:index + 1] = label.removeprefix("$APPEND_").split()
        elif label == "$DELETE":
            words.pop(index)
        elif label in {"$TRANSFORM_CASE_CAPITAL", "$TRANSFORM_CASE_CAPITALIZE"}:
            words[index] = word[0].upper() + word[1:]
        elif label == "$TRANSFORM_CASE_LOWER":
            words[index] = lower
        elif label == "$TRANSFORM_CASE_UPPER":
            words[index] = word.upper()
        elif label == "$TRANSFORM_SPLIT_HYPHEN":
            words[index:index + 1] = word.split("-")
        elif label in {"$MERGE_SPACE", "$MERGE_HYPHEN"} and index + 1 < len(words):
            words[index:index + 2] = [("-" if label.endswith("HYPHEN") else "").join(words[index:index+2])]
        elif label.startswith("$MERGE_") and self.kind == "kotoshu" and index + 1 < len(words):
            words[index:index+2] = [label.removeprefix("$MERGE_")]
        elif label.startswith("$TRANSFORM_VERB_") or label.startswith("$TRANSFORM_AGREEMENT_"):
            transform = label.removeprefix("$TRANSFORM_VERB_")
            form = self.forms.get((lower, transform))
            if form is None and transform == "BASE":
                form = self.reverse.get(lower)
            if form is None and transform in {"S", "ED", "ING"}:
                form = self.forms.get((lower, {"S": "VB_VBZ", "ED": "VB_VBD", "ING": "VB_VBG"}[transform]))
            if form is None and label == "$TRANSFORM_AGREEMENT_PLURAL":
                form = lower + "s"
            if form is None and label == "$TRANSFORM_AGREEMENT_SINGULAR" and lower.endswith("s"):
                form = lower[:-1]
            if form:
                words[index] = form.capitalize() if word[0].isupper() else form
            else:
                self.unsupported += 1
        else:
            self.unsupported += 1

    def predict(self, text):
        words = [normal(token[0]) for token in TOKEN.finditer(text)]
        corrected = words.copy()
        for _ in range(4 if self.kind == "kotoshu" else 1):
            proposals = list(self.tag(corrected))
            if not proposals:
                break
            before = corrected.copy()
            for i, label in reversed(proposals):
                self.apply(corrected, i, label)
            if before == corrected:
                break
        return list(difference(normal(text), " ".join(corrected), self.kind)) if corrected != words else []


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kind", choices=("deepquill", "kotoshu"))
    parser.add_argument("model", type=Path)
    parser.add_argument("cases", type=Path)
    parser.add_argument("verbs", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--threads", type=int, default=2)
    args = parser.parse_args()
    cases = [json.loads(line) for line in args.cases.read_text().splitlines()]
    begin = time.perf_counter()
    decoder = Decoder(args.kind, args.model, args.verbs, args.threads)
    initialized = time.perf_counter()
    predictions = {}
    durations = []
    for case in cases:
        start = time.perf_counter()
        text = case["text"]
        edits = []
        for lo, hi in case.get("segments") or [(0, len(text))]:
            for edit in decoder.predict(text[lo:hi]):
                edits.append(asdict(edit) | {"start": edit.start + lo, "end": edit.end + lo})
        predictions[case["id"]] = edits
        durations.append(time.perf_counter() - start)
    durations.sort()
    usage = resource.getrusage(resource.RUSAGE_SELF)
    args.output.write_text(json.dumps({"edits": predictions, "resources": {
        "model_bytes": decoder.model_bytes,
        "rss_kib": usage.ru_maxrss, "user_seconds": usage.ru_utime, "system_seconds": usage.ru_stime,
        "initialization_seconds": initialized - begin, "inference_seconds": time.perf_counter() - initialized,
        "request_p95_ms": 1000 * durations[int(0.95 * len(durations))], "threads": args.threads,
        "truncated_passes": decoder.truncated, "unsupported_tags": decoder.unsupported,
    }}))


if __name__ == "__main__":
    main()
