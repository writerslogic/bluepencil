#![cfg_attr(not(feature = "explain"), allow(dead_code, unused_imports))]
//! `--explain`: an editor's note on each finding, written by a language model.
//!
//! The deterministic analyses stay the source of truth. This module takes their findings,
//! attaches the surrounding sentence as evidence, asks the model for a verdict and a short
//! note per finding, and hands the notes back aligned to the findings it was given. Nothing
//! here changes what is found or how `check` scores it.

use std::collections::BTreeMap;

use anyhow::{Context as _, Result};
use bluepencil::analysis::pov::{self, Pov};
use bluepencil::analysis::tense::{self, Tense};
use bluepencil::{Document, Span};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::context::Context;
#[cfg(feature = "explain")]
use crate::llm;
use crate::output::{excerpt, location};

/// How many characters of the surrounding sentence, and of its paragraph and neighbors, to send
/// with each finding.
const CONTEXT_CHARS: usize = 400;
const PASSAGE_CHARS: usize = 900;
/// Forty short notes fit comfortably; the cap only guards against runaway replies.
const MAX_TOKENS: u32 = 16_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// The finding is a real weakness worth revising.
    Fix,
    /// Defensible either way; the writer should look.
    Consider,
    /// A false positive or a deliberate choice; leave it.
    Keep,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fix => "fix",
            Self::Consider => "consider",
            Self::Keep => "keep",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Note {
    pub verdict: Verdict,
    pub note: String,
}

/// One finding as the model sees it.
#[derive(Serialize)]
struct Item<'a> {
    index: usize,
    file: &'a str,
    location: String,
    rule: &'a str,
    message: &'a str,
    text: String,
    in_dialogue: bool,
    context: String,
    passage: String,
}

#[derive(Deserialize)]
struct Reply {
    notes: Vec<ReplyNote>,
}

#[derive(Deserialize)]
struct ReplyNote {
    index: usize,
    verdict: Verdict,
    note: String,
}

/// A located finding that `--explain` can annotate. Commands adapt their own result types to this.
pub struct Target<'a> {
    pub doc: &'a Document,
    pub span: Span,
    pub rule: &'a str,
    pub message: &'a str,
}

impl<'a> Target<'a> {
    pub fn echo(doc: &'a Document, echo: &bluepencil::analysis::echoes::Echo, message: &'a str) -> Self {
        Self { doc, span: echo.second, rule: "echoes", message }
    }
}

const SYSTEM: &str = "\
You are a line editor annotating the output of a deterministic prose linter for a writer. \
Each finding is a word or phrase the linter flagged, with the rule that matched, the sentence \
around it, the passage that sentence belongs to, and whether it sits inside dialogue. Facts about \
each manuscript come first: its narration and how often each rule fires. For every finding, give \
one verdict and one note.

Verdicts: `fix` when the flagged text weakens the prose and should change; `consider` when a \
careful writer might keep or change it; `keep` when the match is a false positive, idiomatic, \
deliberate for voice, or a line of dialogue that sounds like a person talking.

Notes are one or two plain sentences addressed to the writer. Name the specific problem in this \
sentence, not the rule in general. When the verdict is `fix`, include a concrete rewrite of the \
flagged words in context. Do not praise, hedge, or restate the rule. Judge each finding by its \
sentence and passage, and treat a frequent habit more strictly than a rare one; do not assume the writer's intent beyond what the text shows.

Return a note for every index you were given, in any order, and no others.";

/// Response schema for the structured-output call. Objects carry `additionalProperties: false`
/// because the API requires it; no recursion and no length constraints, which it rejects.
fn reply_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "notes": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "index": {"type": "integer"},
                        "verdict": {"type": "string", "enum": ["fix", "consider", "keep"]},
                        "note": {"type": "string"},
                    },
                    "required": ["index", "verdict", "note"],
                    "additionalProperties": false,
                },
            },
        },
        "required": ["notes"],
        "additionalProperties": false,
    })
}

/// Limit the input to `excerpt` too, since a single sentence can span a whole manuscript.
fn snippet(doc: &Document, bounds: Span, at: usize, limit: usize) -> String {
    let after = doc.prose[at..bounds.end].chars().take(limit).count();
    let before = (limit / 2).max(limit - after);
    let start = doc.prose[bounds.start..at]
        .char_indices()
        .rev()
        .nth(before)
        .map_or(bounds.start, |(i, c)| bounds.start + i + c.len_utf8());
    let end = doc.prose[start..bounds.end].char_indices().nth(limit).map_or(bounds.end, |(i, _)| start + i);
    excerpt(doc, Span::new(start, end), limit)
}

/// Sentences overlapping `span`, flattened to one line and clipped.
fn surrounding(doc: &Document, span: Span) -> String {
    let mut start = span.start;
    let mut end = span.end;
    let first = doc.paragraphs.partition_point(|p| p.span.end <= span.start);
    for p in doc.paragraphs[first..].iter().take_while(|p| p.span.start < span.end) {
        let from = p.sentence_partition_point(|s| s.end <= span.start);
        let to = p.sentence_partition_point(|s| s.start < span.end);
        if from < to {
            start = start.min(doc.sentence(p, from).span.start);
            end = end.max(doc.sentence(p, to - 1).span.end);
        }
    }
    snippet(doc, Span::new(start, end), span.start, CONTEXT_CHARS)
}

/// The paragraph holding `span` and the ones on either side, clipped around the finding.
fn passage(doc: &Document, span: Span) -> String {
    let at = doc.paragraphs.partition_point(|p| p.span.end <= span.start).min(doc.paragraphs.len().saturating_sub(1));
    let Some(last) = doc.paragraphs.get((at + 1).min(doc.paragraphs.len().saturating_sub(1))) else {
        return surrounding(doc, span);
    };
    let half = PASSAGE_CHARS / 2;
    let mut start = doc.paragraphs[at.saturating_sub(1)].span.start.max(span.start.saturating_sub(half));
    let mut end = last.span.end.min(span.end + half);
    while !doc.prose.is_char_boundary(start) {
        start -= 1;
    }
    while !doc.prose.is_char_boundary(end) {
        end += 1;
    }
    snippet(doc, Span::new(start, end), span.start, PASSAGE_CHARS)
}

/// What the model cannot see from single passages: who narrates, in which tense, and how often
/// each rule fires.
#[derive(Serialize)]
struct Manuscript<'a> {
    file: &'a str,
    words: usize,
    narration_person: Option<Pov>,
    narration_tense: Option<Tense>,
    findings_per_1000_words: BTreeMap<&'a str, f64>,
}

fn manuscripts<'a>(targets: &'a [Target<'a>]) -> Vec<Manuscript<'a>> {
    let mut out: Vec<Manuscript> = Vec::new();
    for target in targets {
        let doc = target.doc;
        if out.iter().any(|known| known.file == doc.name) {
            continue;
        }
        let mut rates = BTreeMap::new();
        for t in targets.iter().filter(|t| t.doc.name == doc.name) {
            *rates.entry(t.rule).or_insert(0.0) += 1.0;
        }
        for rate in rates.values_mut() {
            *rate = (*rate * 10_000.0 / doc.word_count().max(1) as f64).round() / 10.0;
        }
        let pov = pov::pov(doc, usize::MAX);
        let tense = tense::tense(doc, usize::MAX);
        out.push(Manuscript {
            file: &doc.name,
            words: doc.word_count(),
            narration_person: (pov.first_sentences + pov.second_sentences + pov.third_sentences > 0)
                .then_some(pov.dominant),
            narration_tense: (tense.past_sentences + tense.present_sentences > 0).then_some(tense.dominant),
            findings_per_1000_words: rates,
        });
    }
    out
}

/// Indexes of at most `limit` of `count` findings, spread evenly so that a long manuscript is
/// not judged by its opening.
fn sample(count: usize, limit: usize) -> Vec<usize> {
    let taken = count.min(limit);
    (0..taken).map(|i| i * count / taken).collect()
}

fn items<'a>(targets: &'a [Target<'a>], chosen: &[usize]) -> Vec<Item<'a>> {
    chosen
        .iter()
        .map(|&at| &targets[at])
        .enumerate()
        .map(|(index, t)| Item {
            index,
            file: &t.doc.name,
            location: location(t.doc, t.span),
            rule: t.rule,
            message: t.message,
            text: snippet(t.doc, t.span, t.span.start, CONTEXT_CHARS),
            in_dialogue: t.doc.in_dialogue(t.span),
            context: surrounding(t.doc, t.span),
            passage: passage(t.doc, t.span),
        })
        .collect()
}

fn user_message(manuscripts: &[Manuscript<'_>], items: &[Item<'_>]) -> Result<String> {
    let facts = serde_json::to_string_pretty(manuscripts)?;
    let findings = serde_json::to_string_pretty(items)?;
    Ok(format!("Manuscripts:\n\n{facts}\n\nAnnotate these {} findings.\n\n{findings}", items.len()))
}

/// Turns the model's reply into notes aligned with `targets`; a missing or out-of-range index
/// leaves `None` rather than shifting the rest.
fn align(reply: Reply, count: usize) -> Vec<Option<Note>> {
    let mut notes = vec![None; count];
    for n in reply.notes {
        if let Some(slot) = notes.get_mut(n.index) {
            *slot = Some(Note { verdict: n.verdict, note: n.note });
        }
    }
    notes
}

/// Asks the model for a note on each target. At most `model.max_findings` targets, spread over
/// the whole input, are sent; the rest come back as `None`, and a line on stderr says so.
#[cfg(feature = "explain")]
pub fn annotate(ctx: &Context, targets: &[Target<'_>]) -> Result<Vec<Option<Note>>> {
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    let cfg = &ctx.config.model;
    let client = llm::client(ctx)?;
    let chosen = sample(targets.len(), cfg.max_findings);
    let sent = chosen.len();
    if sent == 0 {
        return Ok(vec![None; targets.len()]);
    }
    if sent < targets.len() {
        eprintln!(
            "bluepencil: explaining {sent} of {} findings, spread across the text (raise model.max_findings to send more)",
            targets.len()
        );
    } else {
        eprintln!("bluepencil: explaining {sent} findings with {}…", client.model());
    }
    let items = items(targets, &chosen);
    let value =
        client.complete_json(SYSTEM, &user_message(&manuscripts(targets), &items)?, &reply_schema(), MAX_TOKENS)?;
    let reply: Reply = serde_json::from_value(value).context("the model's reply did not match the expected shape")?;
    let mut notes = vec![None; targets.len()];
    for (at, note) in chosen.into_iter().zip(align(reply, sent)) {
        notes[at] = note;
    }
    Ok(notes)
}

#[cfg(not(feature = "explain"))]
pub fn annotate(_: &Context, _: &[Target<'_>]) -> Result<Vec<Option<Note>>> {
    anyhow::bail!("rebuild with the explain feature")
}

/// Human-readable rendering of one note, indented under its finding.
pub fn print_note(note: &Note) {
    println!("    → {}: {}", note.verdict.label(), note.note);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bluepencil::Format;

    fn doc() -> Document {
        Document::parse("ch.md", "He was very tired. \"I just think so,\" she said. The end.", Format::Markdown)
    }

    fn find(doc: &Document, needle: &str) -> Span {
        let start = doc.source.find(needle).unwrap();
        Span::new(start, start + needle.len())
    }

    #[test]
    fn context_is_the_enclosing_sentence_and_dialogue_is_marked() {
        let doc = doc();
        let very = find(&doc, "very");
        let just = find(&doc, "just");
        let targets = [
            Target { doc: &doc, span: very, rule: "hedges", message: "very" },
            Target { doc: &doc, span: just, rule: "hedges", message: "just" },
        ];
        let items = items(&targets, &sample(targets.len(), 40));
        assert_eq!(items[0].context, "He was very tired.");
        assert!(!items[0].in_dialogue);
        assert_eq!(items[1].index, 1);
        assert!(items[1].in_dialogue, "`just` sits inside quoted speech");
        assert!(items[1].context.contains("I just think so"));
    }

    #[test]
    fn echo_prompt_uses_the_spoken_repeat_and_omits_masked_markup() {
        let source = format!(
            "The quartzite glowed. \"I found rock<!--{}-->salt and quar<!--MASKED-->tzite,\" she said.",
            "HIDDEN".repeat(1024)
        );
        let mut doc = Document::mechanical("ch.html", source, Format::Html);
        doc.dialogue = vec![Span::new(doc.source.find('"').unwrap(), doc.source.rfind('"').unwrap() + 1)];
        let echoes = bluepencil::analysis::echoes::echoes(
            &doc,
            &bluepencil::Lexicons::shared(),
            50,
            4,
            &Default::default(),
            true,
        );
        let echo = echoes.iter().find(|e| e.first == find(&doc, "quartzite")).unwrap();
        let targets = [Target::echo(&doc, echo, "Repeated later")];
        let findings = items(&targets, &[0]);
        let item = &findings[0];
        assert_eq!(item.location, location(&doc, echo.second));
        assert!(item.in_dialogue);
        assert_eq!(item.text, "quartzite");
        assert!(item.context.contains("quartzite") && item.context.chars().count() <= CONTEXT_CHARS);
        assert!(item.passage.contains("quartzite") && item.passage.chars().count() <= PASSAGE_CHARS);
        let input = user_message(&manuscripts(&targets), &findings).unwrap();
        assert!(!input.contains("HIDDEN") && !input.contains("MASKED"));
    }

    #[test]
    fn notes_align_by_index_and_tolerate_gaps_and_junk() {
        let reply = Reply {
            notes: vec![
                ReplyNote { index: 2, verdict: Verdict::Keep, note: "c".into() },
                ReplyNote { index: 0, verdict: Verdict::Fix, note: "a".into() },
                ReplyNote { index: 9, verdict: Verdict::Fix, note: "out of range".into() },
            ],
        };
        let notes = align(reply, 3);
        assert_eq!(notes[0].as_ref().unwrap().verdict, Verdict::Fix);
        assert!(notes[1].is_none());
        assert_eq!(notes[2].as_ref().unwrap().note, "c");
    }

    #[cfg(feature = "explain")]
    #[test]
    fn reply_schema_satisfies_structured_output_rules() {
        llm::assert_schema_is_strict(&reply_schema());
    }

    #[test]
    fn a_limited_sample_covers_the_whole_text() {
        assert_eq!(sample(10, 5), [0, 2, 4, 6, 8]);
        assert_eq!(sample(3, 40), [0, 1, 2]);
        assert!(sample(0, 5).is_empty() && sample(5, 0).is_empty());
    }

    #[test]
    fn findings_come_with_their_passage_and_the_narration() {
        let text = "I waited — é.\n\nI was very tired. I had walked all day.\n\nThe door opened.\n\nFar away.";
        let doc = Document::parse("ch.md", text, Format::Markdown);
        let targets = [Target { doc: &doc, span: find(&doc, "very"), rule: "intensifier", message: "very" }];
        let item = &items(&targets, &[0])[0];
        assert_eq!(item.context, "I was very tired.");
        assert!(item.passage.starts_with("I waited") && item.passage.ends_with("The door opened."), "{}", item.passage);
        let facts = &manuscripts(&targets)[0];
        assert_eq!((facts.narration_person, facts.narration_tense), (Some(Pov::First), Some(Tense::Past)));
        assert!(facts.findings_per_1000_words["intensifier"] > 0.0);
    }
}
