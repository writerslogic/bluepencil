"""Align CoNLL-U surface tokens to their original UTF-8 text."""

from dataclasses import dataclass


@dataclass(frozen=True)
class Token:
    start: int
    end: int
    fields: list[str]


@dataclass(frozen=True)
class Sentence:
    document: str
    identifier: str
    starts_paragraph: bool
    text: str
    tokens: list[Token]
    rows: dict[str, list[str]]


def sentences(path):
    document = None
    for block in path.read_text(encoding="utf-8").strip().split("\n\n"):
        headers = {}
        rows = []
        for line in block.splitlines():
            if line.startswith("# "):
                key, _, value = line[2:].partition(" = ")
                headers[key] = value
            elif line:
                rows.append(line.split("\t"))
        document = headers.get("newdoc id", document)
        text = headers.get("text")
        if text is None:
            continue
        position, through = 0, 0
        tokens = []
        for row in rows:
            index, surface = row[:2]
            if "-" in index:
                through = int(index.split("-")[1])
            elif not index.isdecimal() or int(index) <= through:
                continue
            position += len(text[position:]) - len(text[position:].lstrip())
            if not text.startswith(surface, position):
                tokens = []
                break
            end = position + len(surface)
            if index.isdecimal():
                tokens.append(Token(position, end, row))
            position = end
        identifier = headers.get("sent_id", "")
        yield Sentence(document or identifier, identifier, any(h.startswith("newpar") for h in headers),
                       text, tokens, {row[0]: row for row in rows if row[0].isdecimal()})
