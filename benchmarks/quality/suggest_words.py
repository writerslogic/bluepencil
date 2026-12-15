"""Suggest additions to the word lists in data/ from maintained sources. Nothing is edited.

    uv run --no-project benchmarks/quality/suggest_words.py CACHE [--corpus DIR] [--list NAME]

Add what fits to the list by hand, in its own pattern syntax. Put what doesn't fit in
word-suggestions-rejected.tsv so it is not suggested again. To move to a newer edition, change
the address and digest in SOURCES and run the script again.

--corpus takes a folder of .txt files, such as the cache fiction.py fills, and is needed for
nominalizations: WordNet knows that "decision" comes from "decide", but only real prose shows
which of these nouns follow a weak verb.
"""

import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import re
import urllib.request
import zipfile

HERE = Path(__file__).resolve().parent
DATA = HERE.parents[1] / "data"
REJECTED = HERE / "word-suggestions-rejected.tsv"
SLOP = "https://raw.githubusercontent.com/sam-paech/slop-score/289264ab2a0df1358ef81ced3c259610ea709514/data/"
SOURCES = {
    # Open English WordNet, CC BY 4.0, derived from Princeton WordNet.
    "wordnet.zip": (
        "https://github.com/globalwordnet/english-wordnet/releases/download/2026-edition/english-wordnet-2026-json.zip",
        "126d271824ccfb57a991bbdfdf4d73b2662bda54b461a010b1aed83eb2a04597",
    ),
    # slop-score trigrams, MIT, (c) 2025 Sam Paech.
    "slop_trigrams.json": (
        SLOP + "slop_list_trigrams.json",
        "1532f37edddc4b1997ffc714bc9b128e425ca46f04c8b5fe6782a2102ea4d73a",
    ),
}
LIGHT_VERBS = {
    "make": "make makes made making",
    "give": "give gives gave giving",
    "take": "take takes took taking",
    "have": "have has had having",
    "reach": "reach reaches reached reaching",
}
MIN_COUNT = 3


def source(cache, name):
    url, digest = SOURCES[name]
    path = cache / name
    if not path.exists():
        with urllib.request.urlopen(url, timeout=60) as response:
            path.write_bytes(response.read())
    found = hashlib.sha256(path.read_bytes()).hexdigest()
    if found != digest:
        raise SystemExit(f"{path} is not the pinned file: {found}")
    return path


def entries(name):
    lines = (DATA / name).read_text(encoding="utf-8").splitlines()
    return [line.split("\t")[0].strip().lower() for line in lines if line.strip() and not line.startswith("#")]


def wordnet(cache):
    """Parts of speech for each word, and the verbs each noun is derived from."""
    parts, verbs = defaultdict(set), defaultdict(set)
    with zipfile.ZipFile(source(cache, "wordnet.zip")) as archive:
        for member in archive.namelist():
            if not re.search(r"(^|/)entries-[^/]*\.json$", member):
                continue
            for word, uses in json.loads(archive.read(member)).items():
                for part, use in uses.items():
                    parts[word].add("a" if part[0] == "s" else part[0])
                    if part[0] == "n":
                        links = (link for sense in use["sense"] for link in sense.get("derivation", ()))
                        verbs[word].update(link.split("%")[0] for link in links if "%2:" in link)
    return parts, verbs


def not_adverbs(parts, common):
    have = set(entries("not_adverbs.txt"))
    return [w for w in common if w.endswith("ly") and len(w) > 4 and w in parts and "r" not in parts[w] and w not in have]


def adjectival_participles(parts, common):
    """-ed adjectives with no verb behind them ("unfinished"), which cannot be passives."""
    have = set(entries("adjectival-participles.txt"))

    def has_verb(word):
        stem = word[:-2]
        bases = {word[:-1], stem, stem[:-1] + "y" if stem.endswith("i") else stem}
        if len(stem) > 2 and stem[-1] == stem[-2]:
            bases.add(stem[:-1])
        return any("v" in parts.get(base, ()) for base in bases | {word})

    return [w for w in common if w.endswith("ed") and "a" in parts.get(w, ()) and w not in have and not has_verb(w)]


def shared(a, b):
    """How many letters two words begin with in common."""
    return next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))


def nominalizations(verbs, corpus):
    have = set()
    for entry in entries("nominalizations.tsv"):
        if found := re.match(r"\{(\w+)\}.* ([a-z]+)$", entry):
            have.add(found.groups())
    # The noun has to be built on its verb: "tendency" on "tend", but not "a drink" or "woman".
    known = {}
    for noun, sources in verbs.items():
        built = [verb for verb in sources if len(verb) < len(noun) and shared(noun, verb) >= 3]
        if built:
            known[noun] = min(built, key=lambda verb: (-shared(noun, verb), len(verb), verb))
    forms = {form: verb for verb, listed in LIGHT_VERBS.items() for form in listed.split()}
    pattern = re.compile(rf"\b({'|'.join(forms)})\s+an?\s+([a-z]+)\b")
    counts = Counter()
    for path in sorted(corpus.glob("*.txt")):
        for form, noun in pattern.findall(path.read_text(encoding="utf-8").lower()):
            if noun in known and (forms[form], noun) not in have:
                counts[forms[form], noun] += 1

    for (light, noun), count in counts.most_common():
        if count >= MIN_COUNT:
            yield f"{{{light}}} {{a}} {noun}", f"{known[noun]}\t{count} uses"


def ai_slop(cache):
    lists = ("ai-slop.txt", "cliche-fiction.txt", "cliche-idioms.txt", "redundancies.txt")
    have = [{word[:4] for word in re.findall(r"[a-z]+", entry)} for name in lists for entry in entries(name)]
    for (phrase,) in json.loads(source(cache, "slop_trigrams.json").read_text(encoding="utf-8")):
        # The source drops stopwords, so two shared words out of three already make the same phrase.
        words = {word[:4] for word in phrase.split()}
        if not any(len(words & entry) >= 2 for entry in have):
            have.append(words)
            yield phrase


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("cache", type=Path)
    parser.add_argument("--corpus", type=Path)
    parser.add_argument("--list", choices=("not_adverbs", "adjectival-participles", "nominalizations", "ai-slop"))
    args = parser.parse_args()
    args.cache.mkdir(parents=True, exist_ok=True)

    rejected = {tuple(line.split("\t")[:2]) for line in REJECTED.read_text().splitlines() if not line.startswith("#")}
    common = entries("english_frequency.tsv")
    parts, verbs = wordnet(args.cache)
    suggestions = {
        "not_adverbs": not_adverbs(parts, common),
        "adjectival-participles": adjectival_participles(parts, common),
        "nominalizations": nominalizations(verbs, args.corpus) if args.corpus else (),
        "ai-slop": ai_slop(args.cache),
    }
    for name, found in suggestions.items():
        if args.list not in (None, name):
            continue
        for item in found:
            entry, note = item if isinstance(item, tuple) else (item, "")
            if (name, entry) not in rejected:
                print(f"{name}\t{entry}" + (f"\t{note}" if note else ""))


if __name__ == "__main__":
    main()
