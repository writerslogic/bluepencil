"""Offline agreement evaluation. External systems receive identical detokenized text."""

import argparse
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict, dataclass
from difflib import SequenceMatcher
import hashlib
import html
import json
from pathlib import Path
import random
import re
import subprocess
import sys
import time
import urllib.parse
import urllib.request


HERE = Path(__file__).parent
PROTOCOL = json.loads((HERE / "agreement-protocol.json").read_text())
TOKEN = re.compile(r"\w+(?:[’'ʼ-]\w+)*|[^\s\w]", re.UNICODE)
AUXILIARIES = tuple(map(set, (
    ("am", "is", "are"), ("was", "were"), ("have", "has"), ("do", "does"),
    ("isn't", "aren't"), ("wasn't", "weren't"), ("hasn't", "haven't"), ("doesn't", "don't"),
)))


@dataclass(frozen=True)
class Edit:
    start: int
    end: int
    text: str | None
    kind: str = ""

    @property
    def span(self):
        return self.start, self.end

    @property
    def key(self):
        return self.start, self.end, normal(self.text) if self.text is not None else None


@dataclass
class Case:
    id: str
    group: str
    family: str
    text: str
    gold: list[Edit]
    clean: bool = False
    exact_target: bool = True
    assessed: tuple[int, int] | None = None
    segments: list[tuple[int, int]] | None = None


def normal(text):
    return text.translate(str.maketrans("’‘ʼ“”", "'''\"\""))


def detokenize(tokens):
    out = []
    spans = []
    size = 0
    quote_open = False
    previous = ""
    for token in tokens:
        attach = token in ", . ; : ! ? % ) ] }".split() or token.startswith("'") or token == "n't"
        if token == '"':
            attach = quote_open
            quote_open = not quote_open
        if size and not attach and previous not in ("(", "[", "{") and (previous != '"' or not quote_open):
            out.append(" ")
            size += 1
        out.append(token)
        spans.append((size, size + len(token)))
        size += len(token)
        previous = token
    return "".join(out), spans


def normalized_source(s):
    return "".join(normal(s).split())


class AuthorGroups:
    def __init__(self, path):
        if path.suffix == ".sgml":
            docs = re.findall(r'<DOC nid="([^"]+)">.*?<TEXT>(.*?)</TEXT>', path.read_text(), re.S | re.I)
            self.docs = [{"id": ident, "text": html.unescape(re.sub(r"<[^>]+>", " ", body))} for ident, body in docs]
        else:
            self.docs = [json.loads(line) for line in path.read_text().splitlines()]
        self.texts = [normalized_source(doc["text"]) for doc in self.docs]
        self.document = self.at = self.unmatched = 0

    def assign(self, text, row):
        text = normalized_source(text)
        for i in range(self.document, min(self.document + 4, len(self.docs))):
            start = self.texts[i].find(text, self.at if i == self.document else 0)
            if start < 0:
                continue
            self.document = i
            self.at = start + len(text)
            return str(self.docs[i]["id"])
        self.unmatched += 1
        return f"unaligned-{row}"


def load_m2(path, split, annotator="0"):
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    if split == "test" and digest != PROTOCOL["learner"]["test_m2_sha256"]:
        raise ValueError("unrecognized FCE confirmation file")
    if split == "conll":
        if digest != PROTOCOL["follow_up"]["m2_sha256"]:
            raise ValueError("unrecognized CoNLL-2014 confirmation file")
        origin = path.parent / "official-2014.0.sgml"
    else:
        origin = path.parent.parent / "json" / f"fce.{split}.json"
    groups = AuthorGroups(origin) if origin.exists() else None
    for row, block in enumerate(path.read_text().strip().split("\n\n")):
        first, *annotations = block.splitlines()
        text, offsets = detokenize(first.removeprefix("S ").split())
        group = groups.assign(text, row) if groups else str(row)
        edits = []
        for annotation in annotations:
            span, kind, correction, _, _, reference = annotation.split("|||")
            if reference != annotator or kind in {"noop", "UNK", "Um"}:
                continue
            if kind == "SVA":
                kind = "R:VERB:SVA"
            start, end = map(int, span.removeprefix("A ").split())
            left = offsets[start][0] if start < len(offsets) else len(text)
            right = offsets[end - 1][1] if end > start else left
            replacement, _ = detokenize(correction.split())
            edit = canonical(text, Edit(left, right, replacement, kind))
            if edit:
                edits.append(edit)
        key = "conll14" if split == "conll" else f"fce-{split}"
        yield Case(f"{key}-{row}", group, "learner", text, edits, not edits)
    if groups is not None and groups.unmatched:
        print(f"{groups.unmatched} M2 rows use singleton groups after source alignment", file=sys.stderr)


def load_blimp(path, dev):
    for family in PROTOCOL["syntax"]["families"]:
        rows = (path / f"{family}.jsonl").read_text().splitlines()
        if len(rows) != 1000:
            raise ValueError(f"BLiMP family {family} should contain 1000 pairs")
        for row in (range(100) if dev else range(100, 1000)):
            item = json.loads(rows[row])
            good, bad = item["sentence_good"], item["sentence_bad"]
            exact = item["one_prefix_method"]
            group = f"{family}-{row}"
            yield Case(group + "-good", group, family, good, [], True, exact)
            if exact:
                start = len(item["one_prefix_prefix"]) + 1
                end = start + len(item["one_prefix_word_bad"])
                gold = Edit(start, end, item["one_prefix_word_good"], "R:VERB:SVA")
                assert bad[start:end] == item["one_prefix_word_bad"], group
            else:
                start = len(item["two_prefix_prefix_bad"]) + 1
                pred = item["two_prefix_word"]
                assert bad[start:start + len(pred)] == pred, group
                gold = Edit(start, start + len(pred), None, "R:VERB:SVA")
            yield Case(group + "-bad", group, family, bad, [gold], False, exact)


def load_fiction(path, dev):
    for line in path.read_text().splitlines():
        item = json.loads(line)
        if item["split"] != ("dev" if dev else "test"):
            continue
        yield Case(**(item["case"] | {"gold": [Edit(**edit) for edit in item["case"]["gold"]]}))


def canonical(source, edit):
    if not 0 <= edit.start <= edit.end <= len(source):
        raise ValueError(f"invalid source edit {edit.start}–{edit.end} for {len(source)} characters")
    if edit.text is None:
        return edit
    left, right = edit.start, edit.end
    while left > 0 and inner_word(source[left - 1]) and left < len(source) and inner_word(source[left]):
        left -= 1
    while right > 0 and right < len(source) and inner_word(source[right - 1]) and inner_word(source[right]):
        right += 1
    after = source[left:edit.start] + edit.text + source[edit.end:right]
    before = source[left:right]
    original = list(TOKEN.finditer(before))
    amended = list(TOKEN.finditer(after))
    if [normal(m[0]) for m in original] == [normal(m[0]) for m in amended]:
        return None
    common = 0
    for a, b in zip(original, amended):
        if normal(a[0]) != normal(b[0]):
            break
        common += 1
    tail = 0
    for a, b in zip(reversed(original[common:]), reversed(amended[common:])):
        if normal(a[0]) != normal(b[0]):
            break
        tail += 1
    changed_source = original[common:len(original) - tail]
    changed_output = amended[common:len(amended) - tail]
    if changed_source:
        start, end = left + changed_source[0].start(), left + changed_source[-1].end()
    else:
        start = end = left + (original[common].start() if common < len(original) else len(before))
    replacement = after[changed_output[0].start():changed_output[-1].end()] if changed_output else ""
    return Edit(start, end, replacement, edit.kind)


def inner_word(char):
    return char.isalnum() or char in "_'’ʼ-"


def difference(source, revised, kind=""):
    original = list(TOKEN.finditer(source))
    amended = list(TOKEN.finditer(revised))
    align = SequenceMatcher(None, [m[0] for m in original], [m[0] for m in amended], autojunk=False)
    for operation, lo, hi, first, last in align.get_opcodes():
        if operation == "equal":
            continue
        start = original[lo].start() if lo < len(original) else len(source)
        end = original[hi - 1].end() if hi > lo else start
        text = revised[amended[first].start():amended[last - 1].end()] if first < last else ""
        yield Edit(start, end, text, kind)


def verb_pairs(path):
    pairs = set()
    for line in path.read_text().splitlines():
        if line.endswith(":VB_VBZ"):
            base, third = line.removesuffix(":VB_VBZ").split("_", 1)
            pairs.add(tuple(sorted((base, third))))
    return pairs


def agreement_pair(before, after, forms):
    before, after = normal(before).lower(), normal(after).lower()
    return before != after and (any({before, after} <= group for group in AUXILIARIES)
                               or tuple(sorted((before, after))) in forms)


def byte_position(text, index):
    return len(text.encode()[:index].decode())


def utf16_positions(text):
    positions = [0]
    for i, char in enumerate(text):
        positions.extend([i + 1] * (1 + (ord(char) > 0xffff)))
    return positions


def subprocess_batch(name, command, cases, directory):
    paths = [directory / f"{index:05}.txt" for index in range(len(cases))]
    for path, case in zip(paths, cases, strict=True):
        path.write_text(case.text)
    lookup = dict(zip((path.name for path in paths), cases, strict=True))
    wall_start = time.perf_counter()
    predictions = {}
    resource = {}
    for start in range(0, len(paths), 1000):
        timing = directory / f"{name}-{start}.time"
        batch = [*command, *map(str, paths[start:start + 1000])]
        if sys.platform == "darwin":
            # BSD time has no format option: "-l" ends its report with the peak RSS in bytes.
            run = subprocess.run(["/usr/bin/time", "-l", "-o", str(timing), *batch], capture_output=True, text=True)
            report_text = timing.read_text()
            seconds = re.search(r"([\d.]+) real\s+([\d.]+) user\s+([\d.]+) sys", report_text)
            peak = re.search(r"(\d+)\s+maximum resident set size", report_text)
            timing.write_text(f"{seconds[1]} {seconds[2]} {seconds[3]} {int(peak[1]) // 1024}")
        else:
            run = subprocess.run(["/usr/bin/time", "-q", "-f", "%e %U %S %M", "-o", str(timing), *batch],
                                 capture_output=True, text=True)
        if run.returncode not in ({0, 1} if name == "harper" else {0}):
            raise RuntimeError(run.stderr[-2000:])
        wall, user, system, rss = map(float, timing.read_text().split())
        resource.setdefault("process_batches", []).append([wall, user, system, rss])
        try:
            payload = run.stdout
            if name == "harper":
                # v3.3.0 writes dictionary debug traces to stdout before the JSON array.
                payload = re.sub(r"(?m)^gerund_form: .*\n", "", payload)
            entries = json.loads(payload)
        except json.JSONDecodeError as error:
            raise RuntimeError(f"{name} returned invalid JSON: {run.stderr[-1000:]}") from error
        for entry in entries:
            case = lookup[Path(entry["file"]).name]
            if "lints" in entry:
                edits = harper_edits(case.text, entry["lints"])
            else:
                edits = [Edit(byte_position(case.text, f["finding"]["span"]["start"]),
                              byte_position(case.text, f["finding"]["span"]["end"]),
                              f.get("replacement"), f["finding"]["rule"]) for f in entry["findings"]]
                aggregate = resource.setdefault("work", Counter())
                aggregate.update(entry["work"])
            predictions[case.id] = edits
    if len(predictions) != len(cases):
        raise RuntimeError(f"{name} returned {len(predictions)} of {len(cases)} cases")
    resource["wall_seconds"] = time.perf_counter() - wall_start
    return predictions, resource


def harper_edits(text, lints):
    result = []
    for lint in lints:
        start, end = lint["span"]["char_start"], lint["span"]["char_end"]
        if text[start:end] != lint["matched_text"]:
            raise ValueError("Harper char offset does not map to the reported text")
        replacement = None
        if lint["suggestions"]:
            value = lint["suggestions"][0]
            if value.startswith("Replace with: “") and value.endswith("”"):
                replacement = value.removeprefix("Replace with: “")[:-1]
            elif value == "Remove":
                replacement = ""
            elif value.startswith("Insert after: “") and value.endswith("”"):
                replacement = text[start:end] + value.removeprefix("Insert after: “")[:-1]
        result.append(Edit(start, end, replacement, lint["rule"]))
    return result


def languagetool(url, cases, workers=4):
    parsed = urllib.parse.urlsplit(url)
    if parsed.scheme != "http" or parsed.hostname not in {"127.0.0.1", "localhost", "::1"}:
        raise ValueError("Use the local standalone LanguageTool server")

    def check(case):
        data = urllib.parse.urlencode({"text": case.text, "language": "en-US"}).encode()
        start = time.perf_counter()
        with urllib.request.urlopen(url, data=data, timeout=60) as response:
            result = json.load(response)
        elapsed = time.perf_counter() - start
        positions = utf16_positions(case.text)
        edits = []
        for m in result["matches"]:
            initial, length = m["offset"], m["length"]
            replacement = m["replacements"][0]["value"] if m["replacements"] else None
            edits.append(Edit(positions[initial], positions[initial + length], replacement, m["rule"]["id"]))
        return case.id, edits, elapsed, result["software"]

    started = time.perf_counter()
    with ThreadPoolExecutor(max_workers=workers) as pool:
        responses = list(pool.map(check, cases))
    latency = sorted(x[2] for x in responses)
    return {key: value for key, value, _, _ in responses}, {
        "wall_seconds": time.perf_counter() - started, "threads": workers,
        "request_p95_ms": 1000 * latency[int(0.95 * len(latency))], "software": responses[0][3],
    }


def normalize_predictions(case, predictions):
    edits = {edit.key: edit for raw in predictions if (edit := canonical(case.text, raw)) is not None}
    return list(edits.values())


def summarize(rows):
    tp, predicted, possible = map(sum, zip(*rows))
    p = tp / predicted if predicted else None
    r = tp / possible if possible else None
    f = 1.25 * p * r / (0.25 * p + r) if p and r else 0
    return {"tp": tp, "predicted": predicted, "gold": possible, "precision": p, "recall": r, "f0.5": f}


def record(case, edits, forms):
    gold = {e.key for e in case.gold if e.text is not None}
    target = [e for e in case.gold if e.kind == "R:VERB:SVA"]
    agreement = [e for e in edits if e.kind == "subject-verb-agreement" or e.text is not None
                 and agreement_pair(case.text[e.start:e.end], e.text, forms)]
    alerts = {e.span for e in agreement}
    unknown = case.family == "published"
    if case.assessed is not None:
        agreement = [edit for edit in agreement if edit.span == tuple(case.assessed)]
    detection = {e.span for e in agreement}
    target_spans = {e.span for e in target}
    corrections = {e.key for e in agreement if e.text is not None}
    exact = {e.key for e in target if e.text is not None}
    correct = {e.key for e in edits if e.text is not None}
    has_rewrite = lambda e: e.text is not None and len(e.text.split()) > len(case.text[e.start:e.end].split()) + 2
    category = defaultdict(list)
    for e in case.gold:
        category[e.kind].append(e.key)
    return {
        "detection": (len(detection & target_spans), len(detection), len(target_spans)) if not unknown else None,
        "repair": (len(corrections & exact), len(corrections), len(exact)) if case.exact_target else None,
        "all_edits": (len(correct & gold), len(correct), len(gold)) if case.family == "learner" else None,
        "agreement_alerts": len(alerts), "all_alerts": len({e.span for e in edits}),
        "unadjudicated_agreement_alerts": len(alerts) if unknown else len(alerts - detection),
        "clean_agreement_alerts": len(detection) if case.clean else 0,
        "agreement_on_clean": int(case.clean and bool(detection)), "all_on_clean": int(case.clean and bool(edits)),
        "clean": int(case.clean), "word_count": len(case.text.split()),
        "multiword_expansion": sum(has_rewrite(e) for e in edits),
        "categories": {kind: [len(set(keys) & correct), len(keys)] for kind, keys in category.items()},
    }


def report(cases, results, forms):
    rows = [record(case, results[case.id], forms) for case in cases]
    summary = {"docs": len(cases), "clean": sum(row["clean"] for row in rows), "groups": len({c.group for c in cases})}
    for key in ("detection", "repair", "all_edits"):
        subset = [row[key] for row in rows if row[key] is not None]
        if subset:
            summary[key] = summarize(subset)
    counts = ("agreement_on_clean", "all_on_clean", "agreement_alerts", "all_alerts", "clean_agreement_alerts",
              "unadjudicated_agreement_alerts", "multiword_expansion", "word_count")
    summary.update({key: sum(row[key] for row in rows) for key in counts})
    by_category = defaultdict(lambda: [0, 0])
    for row in rows:
        for kind, (tp, gold) in row["categories"].items():
            by_category[kind][0] += tp
            by_category[kind][1] += gold
    if all(c.family == "learner" for c in cases):
        summary["exact_by_gold_category"] = dict(by_category)
    return summary, rows


def matched_recall(cases, first, second, iterations=1200):
    groups = defaultdict(lambda: [0] * 6)
    for case, a, b in zip(cases, first, second, strict=True):
        if a["detection"] is None:
            continue
        values = (a["detection"][0], b["detection"][0], a["detection"][2], a["clean_agreement_alerts"],
                  b["clean_agreement_alerts"], a["clean"])
        group = groups[case.group]
        for i, value in enumerate(values):
            group[i] += value

    def statistic(bag):
        if not bag:
            return None
        t1, t2, total, f1, f2, clean = map(sum, zip(*bag))
        if clean == 0 or min(t1, t2) == 0:
            return None
        joint = min(t1, t2)
        r1, r2 = f1 * joint / t1 / clean, f2 * joint / t2 / clean
        return joint / total, r1, r2, r1 - r2

    population = list(groups.values())
    observed = statistic(population)
    if observed is None:
        return None
    rng = random.Random(20261201)
    sampled = [value[-1] for _ in range(iterations)
               if (value := statistic(rng.choices(population, k=len(population)))) is not None]
    sampled.sort()
    interval = [sampled[int((len(sampled) - 1) * q)] for q in (0.025, 0.975)] if sampled else None
    return dict(zip(("recall", "first_alerts_per_clean_case", "second_alerts_per_clean_case", "difference"), observed)) | {
        "difference_ci95": interval, "valid_bootstrap_trials": len(sampled), "clusters": len(population),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--m2", type=Path)
    source.add_argument("--blimp", type=Path)
    source.add_argument("--fiction", type=Path)
    source.add_argument("--conll", type=Path)
    parser.add_argument("--dev", action="store_true")
    parser.add_argument("--annotator", choices=("0", "1"), default="0")
    parser.add_argument("--verbs", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--bluepencil", type=Path)
    parser.add_argument("--bluepencil-quotes", action="store_true")
    parser.add_argument("--harper", type=Path)
    parser.add_argument("--languagetool")
    parser.add_argument("--predictions", action="append", default=[], metavar="NAME=JSON")
    parser.add_argument("--gate", metavar="SYMBOLIC_JSON:TAGGER_JSON", help="run an exact-agreement ensemble separately")
    args = parser.parse_args()
    if args.m2:
        cases = list(load_m2(args.m2, "dev" if args.dev else "test"))
    elif args.conll:
        cases = list(load_m2(args.conll, "conll", args.annotator))
    elif args.blimp:
        cases = list(load_blimp(args.blimp, args.dev))
    else:
        cases = list(load_fiction(args.fiction, args.dev))
    args.out.mkdir(parents=True, exist_ok=True)
    data = args.out / "input"
    data.mkdir(exist_ok=True)
    raw_cases = (asdict(case) for case in cases)
    (args.out / "cases.jsonl").write_text("".join(json.dumps(case, ensure_ascii=False) + "\n" for case in raw_cases))
    systems = {}
    if args.bluepencil:
        options = ["--include-quotes"] if args.bluepencil_quotes else []
        systems["bluepencil"] = subprocess_batch("bluepencil", [str(args.bluepencil), "agreement", "--json", "--as", "plain", *options], cases, data)
    if args.harper:
        systems["harper"] = subprocess_batch("harper", [str(args.harper), "lint", "--user-dict-path", "/dev/null", "--no-parallel", "--format", "json", "--quiet"], cases, data)
    if args.languagetool:
        systems["languagetool"] = languagetool(args.languagetool, cases)
    for specification in args.predictions:
        name, path = specification.split("=", 1)
        prediction = json.loads(Path(path).read_text())
        systems[name] = ({case: [Edit(**e) for e in edits] for case, edits in prediction["edits"].items()}, prediction["resources"])
    if args.gate:
        rule_file, model_file = map(Path, args.gate.split(":", 1))
        symbolic, tagger = [json.loads(path.read_text()) for path in (rule_file, model_file)]
        combined = {}
        for case in cases:
            rule_edits = normalize_predictions(case, [Edit(**edit) for edit in symbolic["edits"][case.id]])
            model_edits = normalize_predictions(case, [Edit(**edit) for edit in tagger["edits"][case.id]])
            supported = {edit.key for edit in model_edits}
            combined[case.id] = [edit for edit in rule_edits if edit.key in supported]
        systems["exact-support-ensemble"] = (combined, {"serial_model_resources": tagger["resources"]})

    forms = verb_pairs(args.verbs)
    output = {"systems": {}, "matched_recall": {}}
    by_system = {}
    for name, (raw, resources) in systems.items():
        if set(raw) != {case.id for case in cases}:
            raise ValueError(f"{name} predictions do not match case IDs")
        (args.out / f"{name}.json").write_text(json.dumps({"edits": {k: [asdict(e) for e in v] for k, v in raw.items()}, "resources": resources}))
        result = {case.id: normalize_predictions(case, raw[case.id]) for case in cases}
        overall, rows = report(cases, result, forms)
        by_system[name] = rows
        families = sorted({case.family for case in cases})
        output["systems"][name] = {"overall": overall, "resources": resources}
        if len(families) > 1:
            output["systems"][name]["families"] = {key: report([c for c in cases if c.family == key], result, forms)[0] for key in families}
    if "bluepencil" in by_system:
        for name, rows in by_system.items():
            if name != "bluepencil":
                output["matched_recall"][name] = matched_recall(cases, by_system["bluepencil"], rows)
    (args.out / "report.json").write_text(json.dumps(output, indent=2) + "\n")


if __name__ == "__main__":
    main()
