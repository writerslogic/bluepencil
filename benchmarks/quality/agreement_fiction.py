"""Recover independently recorded number corrections from pinned public editions."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict
import hashlib
from html.parser import HTMLParser
import json
from pathlib import Path
import random
import re
import tarfile
import time
import urllib.error
import urllib.request

from agreement_eval import AUXILIARIES, Case, Edit, HERE, PROTOCOL, difference, normal


class ParagraphText(HTMLParser):
    def __init__(self, markup):
        super().__init__(convert_charrefs=True)
        self.parts = []
        self.feed(markup)

    def handle_data(self, data):
        self.parts.append(data)

    def text(self):
        return " ".join("".join(self.parts).split())


def download(url, path):
    if not path.exists():
        for attempt in range(3):
            try:
                with urllib.request.urlopen(url, timeout=30) as source:
                    body = source.read()
                path.write_bytes(body)
                break
            except urllib.error.HTTPError as error:
                if error.code not in (429, 500, 502, 503, 504) or attempt == 2:
                    raise
                time.sleep(2 ** attempt)
            except (TimeoutError, urllib.error.URLError):
                if attempt == 2:
                    raise
                time.sleep(2 ** attempt)


def cached(url, path):
    download(url, path)
    return path.read_text(encoding="utf-8-sig")


def section_changes(patch):
    location = ""
    old, new = [], []

    def paragraphs():
        if location.startswith("src/epub/text/") and not any(
            item in location for item in ("endnote", "end-note", "footnote", "colophon", "imprint", "toc", "copyright")
        ) and len(old) == len(new):
            for before, after in zip(old, new):
                if before.startswith("<p") and before.endswith("</p>") and after.startswith("<p") and after.endswith("</p>"):
                    yield location, ParagraphText(before).text(), ParagraphText(after).text()

    for line in patch.splitlines():
        if line.startswith("+++ b/") or line.startswith("@@") or not line.startswith(("-", "+")):
            yield from paragraphs()
            old.clear()
            new.clear()
            if line.startswith("+++ b/"):
                location = line[6:]
        elif line.startswith("-") and not line.startswith("---"):
            old.append(line[1:].strip())
        elif line.startswith("+"):
            new.append(line[1:].strip())
    yield from paragraphs()


def author_split(author):
    return "dev" if hashlib.sha256(author.encode()).digest()[0] < 64 else "test"


def sample_commits(directory, phase):
    lock = HERE / "agreement-fiction-commits.tsv"
    if hashlib.sha256(lock.read_bytes()).hexdigest() != PROTOCOL["fiction"]["commit_lock_sha256"]:
        raise ValueError("fiction revision manifest differs from the confirmation protocol")
    commits = [tuple(line.split("\t")) for line in lock.read_text().splitlines()]

    def collect(entry):
        repo, revision = entry
        author = repo.split("/", 1)[1].split("_", 1)[0]
        split = author_split(author)
        if split != phase:
            return []
        url = f"https://github.com/{repo}/commit/{revision}"
        patch = cached(url + ".patch", directory / f"{revision}.patch")
        pairs = []
        for row, (location, before, after) in enumerate(section_changes(patch)):
            changes = list(difference(before, after))
            if len(changes) != 1:
                continue
            edit = changes[0]
            pair = {normal(before[edit.start:edit.end]).lower(), normal(edit.text).lower()}
            if len(pair) != 2 or not any(pair <= forms for forms in AUXILIARIES):
                continue
            pairs.append((row, location, before, after, edit))
        if not pairs:
            return []
        metadata = cached(f"https://raw.githubusercontent.com/{repo}/{revision}/src/epub/content.opf",
                          directory / f"{revision}.opf")
        if not re.search(r"<dc:subject\b[^>]*>[^<]*(fiction|short stor(?:y|ies)|novel|romance|plays|drama|tragedies|comedies)",
                         metadata, re.IGNORECASE):
            return []
        out = []
        for row, location, before, after, edit in pairs:
            key = f"{revision[:12]}-{row}"
            provenance = {"source": url, "file": location, "split": split, "work": repo}
            out.append(provenance | {"case": asdict(Case(key + "-before", author, "repair", before,
                       [Edit(edit.start, edit.end, edit.text, "R:VERB:SVA")], assessed=edit.span))})
            out.append(provenance | {"case": asdict(Case(key + "-after", author, "repair", after, [], True,
                       assessed=(edit.start, edit.start + len(edit.text))))})
        return out

    seen = set()
    with ThreadPoolExecutor(max_workers=8) as pool:
        for pairs in pool.map(collect, commits):
            for entry in pairs:
                key = (entry["work"], entry["case"]["text"])
                if key not in seen:
                    yield entry
                    seen.add(key)


def read_book(directory, repo, sha):
    path = directory / f"{repo}-{sha}.tar.gz"
    download(f"https://codeload.github.com/standardebooks/{repo}/tar.gz/{sha}", path)
    chapters = []
    with tarfile.open(path, "r:gz") as archive:
        volume = repo.split("_", 1)[1]
        eligible = [item for item in archive.getmembers() if re.search(
            rf"/src/epub/text/(?:chapter[\d-]*|body|{re.escape(volume)})\.xhtml$", item.name)]
        for item in sorted(eligible, key=lambda item: [int(n) for n in re.findall(r"\d+", item.name.split("/")[-1])]):
            markup = archive.extractfile(item).read().decode()
            paragraphs = [ParagraphText(piece).text() for piece in re.findall(r"<p(?:\s[^>]*)?>.*?</p>", markup, re.S)]
            chapters.extend(p for p in paragraphs if p)
    if not chapters:
        raise ValueError(f"no chapter paragraphs in {repo}")
    return chapters


def sample_books(directory, phase):
    lock = HERE / "agreement-fiction-books.tsv"
    if hashlib.sha256(lock.read_bytes()).hexdigest() != PROTOCOL["fiction"]["book_lock_sha256"]:
        raise ValueError("fiction book manifest differs from the confirmation protocol")
    for line in lock.read_text().splitlines():
        book, sha = line.split("\t")
        author = book.split("_", 1)[0]
        split = author_split(author)
        if split != phase:
            continue
        url = f"https://github.com/standardebooks/{book}/tree/{sha}"
        prose = read_book(directory, book, sha)
        (directory / f"{book}.txt").write_text("\n\n".join(prose))
        windows = [i for i in range(0, len(prose) - 3, 4) if len(" ".join(prose[i:i+4]).split()) >= 100]
        rng = random.Random("20261201-" + book)
        for start in sorted(rng.sample(windows, min(len(windows), 12))):
            text = "\n\n".join(prose[start:start+4])
            case = Case(f"{book}-{start}", author, "published", text, [], False, False)
            yield {"source": url, "file": str(start), "split": split, "work": book, "case": asdict(case)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--phase", choices=("dev", "test"), required=True)
    args = parser.parse_args()
    args.directory.mkdir(parents=True, exist_ok=True)
    entries = list(sample_commits(args.directory, args.phase))
    entries.extend(sample_books(args.directory, args.phase))
    path = args.directory / f"fiction-{args.phase}.jsonl"
    path.write_text("".join(json.dumps(entry, ensure_ascii=False) + "\n" for entry in entries))
    print(f"{len(entries)} passages from {len({e['work'] for e in entries})} works in {path}")


if __name__ == "__main__":
    main()
