"""Load the pinned, previously unseen natural prose used for confirmation."""

from bisect import bisect_left
from collections import Counter, defaultdict
from difflib import SequenceMatcher
from hashlib import file_digest, sha256
import json
from pathlib import Path
import re
import sys
import tarfile
from xml.etree import ElementTree


HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
sys.path.insert(0, str(HERE.parent / "minimal_repair"))
from agreement_eval import AuthorGroups, Case, Edit, agreement_pair, canonical, detokenize, normalized_source, verb_pairs
from agreement_story import read
from treebank import sentences


SEED = "contextual-repair-20261202"
PARTITIONS = ("train", "dev", "test")
TETRA_SECTIONS = ("title", "abstract", "introduction")
SVA = "R:VERB:SVA"
# The W&I release's json_to_m2.py normalizes these characters before tokenization.
WI_PUNCTUATION = str.maketrans({
    character: normalized for normalized, characters in {
        "'": "’´‘′`", '"': "“”˝¨„『』", "-": "–—―¬", ",": "、，", ":": "：", ";": "；",
        "?": "？", "!": "！", " ": "ِ\u200b",
    }.items() for character in characters
})


def verify(path, expected):
    with path.open("rb") as source:
        actual = file_digest(source, "sha256").hexdigest()
    if actual != expected:
        raise ValueError(f"checksum mismatch for {path.name}: {actual}")


def text_positions(text):
    return [i for i, character in enumerate(text) if not character.isspace()]


def fill_source_gaps(text, aligned, counts):
    complete = []
    left = 0
    uncovered = 0
    for start, end in [*aligned, (len(text), len(text))]:
        if left > start:
            raise ValueError("W&I sentence alignment overlaps")
        gap = sum(not character.isspace() for character in text[left:start])
        if gap:
            complete.append((left, start))
            uncovered += gap
        if start < end:
            complete.append((start, end))
        left = end
    counts["documents_with_source_gaps"] += uncovered > 0
    counts["unassigned_nonspace_characters_selected_works"] += uncovered
    return complete


def learner_annotations(level, selected, scratch):
    groups = AuthorGroups(scratch / f"{level}.train.json")
    groups.texts = [normalized_source(doc["text"].translate(WI_PUNCTUATION)) for doc in groups.docs]
    original = {work: doc["text"] for work, doc in selected.items()}
    positions = {work: text_positions(text.translate(WI_PUNCTUATION)) for work, text in original.items()}
    gold = defaultdict(set)
    segments = defaultdict(list)
    counts = Counter(unassigned_m2_sentences_all_works=0, unassigned_sva_rows_all_works=0)
    blocks = (scratch / f"{level}.train.gold.bea19.m2").read_text(encoding="utf-8").strip().split("\n\n")
    for row, block in enumerate(blocks):
        source, *annotations = block.splitlines()
        sentence, tokens = detokenize(source.removeprefix("S ").split())
        work = groups.assign(sentence, row)
        references = [line.split("|||") for line in annotations]
        references = [(bounds, corrected) for bounds, kind, corrected, _, _, annotator in references
                      if kind == SVA and annotator == "0"]
        if work.startswith("unaligned-"):
            counts["unassigned_m2_sentences_all_works"] += 1
            counts["unassigned_sva_rows_all_works"] += len(references)
        if work not in selected:
            continue
        offset = groups.at - len(normalized_source(sentence))
        chars = positions[work]
        segments[work].append((chars[offset], chars[groups.at - 1] + 1))
        counts["assigned_m2_sentences"] += 1
        counts["assigned_sva_rows"] += len(references)
        for bounds, corrected in references:
            first, through = map(int, bounds.removeprefix("A ").split())
            if not 0 <= first < through <= len(tokens):
                counts["out_of_range_sva_rows"] += 1
                continue
            left = offset + len(normalized_source(sentence[:tokens[first][0]]))
            right = offset + len(normalized_source(sentence[:tokens[through - 1][1]]))
            replacement, _ = detokenize(corrected.split())
            edit = canonical(original[work], Edit(chars[left], chars[right - 1] + 1, replacement, SVA))
            if edit:
                gold[work].add(edit)
            else:
                counts["no_op_sva_rows"] += 1

    cases = []
    for work, doc in selected.items():
        counts["selected_without_assigned_sentences"] += not segments[work]
        edits = sorted(gold[work], key=lambda edit: edit.key)
        counts["exact_reference_edits"] += len(edits)
        counts["exact_reference_sites"] += len({edit.span for edit in edits})
        verified = {edit.key for annotator, edits in doc["edits"] if str(annotator) == "0"
                    for start, end, replacement in edits
                    if (edit := canonical(doc["text"], Edit(start, end, replacement)))}
        counts["typed_edits_without_exact_raw_counterpart"] += sum(edit.key not in verified for edit in edits)
        writer = sha256(str(doc["userid"]).encode()).hexdigest()
        complete = fill_source_gaps(doc["text"], segments[work], counts)
        cases.append(Case(f"wi-{level}-{work}", f"wi-{writer}", f"W&I-{level}", doc["text"], edits,
                          clean=not verified, segments=complete))
    return cases, dict(counts)


def learners(inputs, scratch, seen_text):
    scratch.mkdir(parents=True, exist_ok=True)
    with tarfile.open(inputs / "wi-locness.tar.gz") as archive:
        names = [f"json/{level}.{split}.json" for level in "ABC" for split in ("train", "dev")]
        names.extend(f"m2/{level}.train.gold.bea19.m2" for level in "BC")
        for name in names:
            member = archive.extractfile(f"wi+locness/{name}")
            (scratch / Path(name).name).write_bytes(member.read())

    previous = read(scratch / "A.train.json")
    previous.extend(doc for level in "ABC" for doc in read(scratch / f"{level}.dev.json"))
    training = {level: read(scratch / f"{level}.train.json") for level in "BC"}
    story = {tuple(line.split("\t")) for line in (HERE / "excluded-story-works.tsv").read_text().splitlines()}
    excluded_story = [doc for level, docs in training.items() for doc in docs if (level, doc["id"]) in story]
    if len(excluded_story) != len(story):
        raise ValueError("historical story works do not map to the pinned W&I release")
    previous.extend(excluded_story)
    used_writers = {doc["userid"] for doc in previous if doc.get("userid")}
    seen_text.update(normalized_source(doc["text"]) for doc in previous)

    cases = []
    details = {"excluded_development_writers": len(used_writers), "excluded_story_works": len(story)}
    for level, docs in training.items():
        def rank(doc):
            return sha256(f"{SEED}:{level}:{doc.get('userid')}:{doc['id']}".encode()).digest()

        eligible = Counter()
        selected = {}
        for doc in sorted(docs, key=rank):
            writer = doc.get("userid")
            if not writer:
                eligible["missing_writer"] += 1
                continue
            if writer in used_writers:
                eligible["excluded_or_previously_selected_writer"] += 1
                continue
            source_key = normalized_source(doc["text"])
            if source_key in seen_text:
                eligible["exact_normalized_duplicate"] += 1
                continue
            selected[doc["id"]] = doc
            used_writers.add(writer)
            seen_text.add(source_key)
            if len(selected) == 160:
                break
        if len(selected) != 160:
            raise ValueError(f"W&I-{level} has only {len(selected)} eligible independent writers")
        samples, alignment = learner_annotations(level, selected, scratch)
        cases.extend(samples)
        details[f"W&I-{level}"] = {"selected": len(selected), **eligible, **alignment}
    return cases, details


def tetra_sections(root):
    sections = {}
    for section in root:
        source = ""
        edits = []
        for node in section:
            original = (node.text or "").replace("\\n", "\n")
            if source and original and not (source[-1].isspace() or original[0].isspace()
                                            or original[0] in ",.;:!?%)]}/" or source[-1] in "([{/"):
                source += " "
            start = len(source)
            source += original
            if node.tag == "edit" and "grammar" in map(str.strip, node.attrib["type"].lower().split(";")):
                edits.append(Edit(start, len(source), node.attrib["crr"].replace("\\n", "\n"), "TETRA:Grammar"))
        sections[section.tag] = source, edits
    return sections


def character_alignment(source, reference):
    left, right = normalized_source(source), normalized_source(reference)
    if left == right:
        return [(0, 0, len(left))]
    return SequenceMatcher(None, left, right, autojunk=False).get_matching_blocks()


def aligned_edit(edit, original_chars, canonical_chars, alignment):
    start = bisect_left(original_chars, edit.start)
    end = bisect_left(original_chars, edit.end)
    for left, right, size in alignment:
        if left <= start < end <= left + size:
            return Edit(canonical_chars[right + start - left], canonical_chars[right + end - left - 1] + 1,
                        edit.text, edit.kind)
    return None


def tetra(inputs, forms):
    documents = defaultdict(dict)
    counts = Counter(unaligned_in_scope_annotation_rows=0)
    with tarfile.open(inputs / "tetra.tar.gz") as archive:
        for member in archive:
            if not member.isfile() or not member.name.endswith(".xml"):
                continue
            paper, editor = Path(member.name).stem.rsplit("-", 1)
            raw = archive.extractfile(member).read().decode("utf-8")
            # One release file has a missing value for the edit type attribute.
            raw, repairs = re.subn(r'(<edit\s+type=)\s+(?=crr=)', r'\1"" ', raw)
            counts["repaired_xml_attributes"] += repairs
            root = ElementTree.fromstring(raw)
            counts["filename_metadata_disagreements"] += (paper, editor) != (root.get("id"), root.get("editor"))
            documents[paper][editor] = tetra_sections(root)

    cases = []
    editor_references = {}
    for paper, editors in sorted(documents.items()):
        case_id = f"tetra-{paper}"
        per_editor = {editor: set() for editor in editors}
        text = ""
        segments = []
        for section in TETRA_SECTIONS:
            sources = {editor: values[section] for editor, values in sorted(editors.items()) if section in values}
            primary = next(iter(sources.values()))[0]
            if text:
                text += "\n\n"
            offset = len(text)
            text += primary
            start = 0
            for boundary in re.finditer(r"(?<=[.!?])\s+|\n\s*\n", primary):
                segments.append((offset + start, offset + boundary.start()))
                start = boundary.end()
            if start < len(primary):
                segments.append((offset + start, len(text)))

            primary_chars = text_positions(primary)
            for editor, (source, references) in sources.items():
                counts["grammar_annotations"] += len(references)
                source_chars = text_positions(source)
                alignment = character_alignment(source, primary)
                for reference in references:
                    edit = canonical(source, reference)
                    if not edit or not agreement_pair(source[edit.start:edit.end], edit.text, forms):
                        continue
                    counts["in_scope_annotation_rows"] += 1
                    aligned = aligned_edit(edit, source_chars, primary_chars, alignment)
                    if (aligned is None or canonical(primary, aligned) != aligned
                            or not agreement_pair(primary[aligned.start:aligned.end], aligned.text, forms)):
                        counts["unaligned_in_scope_annotation_rows"] += 1
                        continue
                    per_editor[editor].add(Edit(offset + aligned.start, offset + aligned.end, aligned.text, edit.kind))

        gold = sorted(set().union(*per_editor.values()), key=lambda edit: edit.key)
        counts["exact_reference_edits"] += len(gold)
        counts["exact_reference_sites"] += len({edit.span for edit in gold})
        editor_references[case_id] = {editor: sorted(edit.key for edit in edits) for editor, edits in per_editor.items()}
        cases.append(Case(case_id, case_id, "TETRA", text, gold, segments=segments))
    return cases, dict(counts), editor_references


def gum(inputs):
    old = set()
    for split in PARTITIONS:
        with (inputs / f"gum-old-{split}.conllu").open(encoding="utf-8") as source:
            old.update(line.removeprefix("# newdoc id = ").strip() for line in source if line.startswith("# newdoc id = "))

    documents = {}
    types = Counter()
    for split in PARTITIONS:
        for sentence in sentences(inputs / f"gum-{split}.conllu"):
            if sentence.document in old:
                continue
            if sentence.document not in documents:
                genre = sentence.document.split("_", 2)[1]
                family = "GUM-written" if genre in {"letter", "essay"} else "GUM-transcript"
                types[genre] += 1
                documents[sentence.document] = Case(sentence.document, sentence.document, family, "", [],
                                                    exact_target=False, segments=[])
            case = documents[sentence.document]
            if case.text:
                case.text += "\n\n" if sentence.starts_paragraph else " "
            start = len(case.text)
            case.text += sentence.text
            case.segments.append((start, len(case.text)))
    return list(documents.values()), {"old_document_ids": len(old), "new_document_genres": dict(types)}


def load(inputs: Path, scratch: Path) -> tuple[list[Case], dict]:
    """Verify complete inputs, reconstruct document text, and project reference edits."""
    settings = json.loads((HERE / "protocol.json").read_text())["confirmation"]
    for filename, (_, digest) in settings["sources"].items():
        verify(inputs / filename, digest)
    verify(HERE / "excluded-story-works.tsv", settings["story_exclusions_sha256"])

    seen_text = set()
    cases, wi_counts = learners(inputs, scratch / "wi", seen_text)
    papers, tetra_counts, tetra_references = tetra(inputs, verb_pairs(inputs / "verb-form-vocab.txt"))
    controls, gum_counts = gum(inputs)
    for case in [*papers, *controls]:
        normalized = normalized_source(case.text)
        if normalized in seen_text:
            raise ValueError(f"duplicate normalized confirmation document: {case.id}")
        seen_text.add(normalized)
        cases.append(case)
    signature = sha256()
    for case in cases:
        signature.update(f"{case.id}\t{case.group}\t".encode())
        signature.update(sha256(case.text.encode()).digest())
    return cases, {"learners": wi_counts, "tetra": tetra_counts, "gum": gum_counts,
                   "source_set_sha256": signature.hexdigest(), "tetra_editor_references": tetra_references}
