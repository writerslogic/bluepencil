//! Findings the writer has read and decided to keep, listed as `[[dismiss]]` in bluepencil.toml.

use std::sync::Arc;

use foldhash::{HashMap, HashMapExt};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::analysis::repetition::Repeat;
use crate::{Document, Finding, Span, rules};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dismissal {
    /// The text as it stands in the manuscript. The findings return when it changes.
    pub passage: String,
    /// Rule names as printed beside each finding. Every rule when empty.
    #[serde(default)]
    pub rules: Vec<String>,
}

/// A finding is dismissed while the quoted passage still reads as it did. Changing the sentence
/// brings the finding back.
#[derive(Debug, Clone, Default)]
pub struct Dismissals {
    entries: Vec<(String, Arc<[String]>)>,
    /// How many entries name each rule.
    named: Arc<HashMap<String, usize>>,
}

/// The dismissed places in one revision of a document.
#[derive(Debug, Clone, Default)]
pub struct Dismissed {
    places: Vec<(Span, Arc<[String]>)>,
    named: Arc<HashMap<String, usize>>,
}

impl Dismissals {
    pub fn new(config: &[Dismissal]) -> Result<Self, String> {
        let mut entries = Vec::with_capacity(config.len());
        let mut named = HashMap::new();
        for Dismissal { passage, rules } in config {
            if let Some(unknown) = rules.iter().find(|rule| rules::describe(rule).is_none()) {
                let known: Vec<_> = rules::RULES.iter().map(|(name, ..)| *name).collect();
                return Err(format!("dismiss.rules: unknown rule `{unknown}` (known rules: {})", known.join(", ")));
            }
            let passage = fold(passage.trim()).0;
            if passage.is_empty() {
                return Err("dismiss.passage is empty".to_owned());
            }
            for rule in rules {
                *named.entry(rule.clone()).or_default() += 1;
            }
            entries.push((passage, rules.as_slice().into()));
        }
        Ok(Self { entries, named: Arc::new(named) })
    }

    pub fn within(&self, doc: &Document) -> Dismissed {
        let mut places = Vec::new();
        if !self.entries.is_empty() {
            let (text, offsets) = fold(doc.readable());
            for (passage, rules) in &self.entries {
                places.extend(text.match_indices(passage.as_str()).map(|(at, _)| {
                    let end = offsets.get(at + passage.len()).copied().unwrap_or(doc.readable().len());
                    (Span::new(offsets[at], end), rules.clone())
                }));
            }
        }
        Dismissed { places, named: self.named.clone() }
    }
}

impl Dismissed {
    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// A finding belongs to the passage it begins in, so quoting the first sentence of a long
    /// run is enough to dismiss the run.
    pub fn covers(&self, rule: &str, span: Span) -> bool {
        self.places.iter().any(|(place, rules)| {
            (place.start..place.end).contains(&span.start) && (rules.is_empty() || rules.iter().any(|r| r == rule))
        })
    }

    /// How many of the project's dismissals name the rule, whether or not their passages are here.
    pub(crate) fn times(&self, rule: &str) -> usize {
        self.named.get(rule).copied().unwrap_or_default()
    }

    /// The dismissed passages whose dismissals name the rule.
    pub(crate) fn naming(&self, rule: &str) -> impl Iterator<Item = Span> {
        self.places.iter().filter(move |(_, rules)| rules.iter().any(|r| r == rule)).map(|(place, _)| *place)
    }

    pub fn strike(&self, findings: &mut Vec<Finding>) {
        if !self.places.is_empty() {
            findings.retain(|finding| !self.covers(finding.rule, finding.span));
        }
    }

    /// Repeated phrases still found `min_count` times outside the dismissed passages.
    pub fn repeats(&self, mut repeats: Vec<Repeat>, min_count: usize) -> Vec<Repeat> {
        if !self.places.is_empty() {
            repeats.retain_mut(|repeat| {
                repeat.spans.retain(|span| !self.covers("repeated-phrase", *span));
                repeat.count = repeat.spans.len();
                repeat.count >= min_count
            });
        }
        repeats
    }

    pub fn kept(&self, mut findings: Vec<Finding>) -> Vec<Finding> {
        self.strike(&mut findings);
        findings
    }
}

/// The sentence a finding begins in, to quote in a [`Dismissal`]. Empty when it begins in none.
pub fn passage(doc: &Document, finding: Span) -> String {
    let sentence = doc
        .paragraphs
        .get(doc.paragraphs.partition_point(|p| p.span.end <= finding.start))
        .and_then(|p| p.sentences.get(p.sentences.partition_point(|s| s.span.end <= finding.start)))
        .filter(|s| s.span.start <= finding.start);
    sentence.map_or_else(String::new, |s| s.span.slice(doc.readable()).split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Text with case, typographic quotes, emphasis marks, and runs of whitespace evened out, and for each of its
/// bytes the offset it came from.
fn fold(text: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(text.len());
    let mut offsets = Vec::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        if c.is_whitespace() {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            match c {
                '*' | '_' | '\u{AD}' | '\u{2060}' => {}
                '“' | '”' => out.push('"'),
                '‘' | '’' => out.push('\''),
                c => out.extend(c.to_lowercase()),
            }
        }
        offsets.resize(out.len(), at);
    }
    (out, offsets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    fn dismissed(passage: &str, rules: &[&str], text: &str, rule: &str, at: &str) -> bool {
        let rules = rules.iter().map(|r| r.to_string()).collect();
        let list = Dismissals::new(&[Dismissal { passage: passage.into(), rules }]).unwrap();
        let doc = Document::parse("t.md".to_owned(), text.to_owned(), Format::Markdown);
        let start = doc.prose.find(at).unwrap();
        list.within(&doc).covers(rule, Span::new(start, start + at.len()))
    }

    #[test]
    fn a_passage_is_dismissed_until_it_changes() {
        let text = "É late. “She’d been\n  taken away,” he said. He was taken home.";
        let passage = "\"She'd been taken away,\"";
        assert!(dismissed(passage, &[], text, "passive", "been"));
        assert!(dismissed(passage, &["passive"], text, "passive", "been"));
        assert!(!dismissed(passage, &["echo"], text, "passive", "been"));
        assert!(!dismissed(passage, &[], text, "passive", "was taken"));
        assert!(!dismissed(passage, &[], &text.replace("away", "off"), "passive", "been"));
    }

    #[test]
    fn emphasis_marks_do_not_matter() {
        let text = "She was *taken*, and _he_ was left.";
        for passage in ["She was *taken*, and _he_ was left.", "she was taken, and he was left."] {
            assert!(dismissed(passage, &[], text, "passive", "was"), "{passage}");
        }
    }

    #[test]
    fn an_unknown_rule_or_empty_passage_is_an_error() {
        let entry = |passage: &str, rule: &str| Dismissal { passage: passage.into(), rules: vec![rule.into()] };
        assert!(Dismissals::new(&[entry("She left.", "pasive")]).is_err());
        assert!(Dismissals::new(&[entry("  ", "passive")]).is_err());
    }
}
