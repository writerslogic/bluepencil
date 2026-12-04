use std::collections::HashMap;

use schemars::JsonSchema;
use serde::Serialize;

use super::Finding;
use crate::document::Document;
use crate::span::Span;

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Starters {
    pub sentence: Vec<(String, usize)>,
    pub paragraph: Vec<(String, usize)>,
    pub findings: Vec<Finding>,
}

fn ranked(map: HashMap<String, usize>) -> Vec<(String, usize)> {
    let mut v: Vec<_> = map.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

/// Opening words of sentences and paragraphs, plus runs of `run`+ consecutive sentences
/// that open with the same word.
pub fn starters(doc: &Document, run: usize) -> Starters {
    let mut sentence = HashMap::new();
    let mut paragraph = HashMap::new();
    let mut findings = Vec::new();
    let mut stream = StarterStream::new(run);
    for p in &doc.paragraphs {
        if let Some(w) = p.sentences.first().and_then(|s| s.words.first()) {
            *paragraph.entry(w.lower.as_str().to_owned()).or_default() += 1;
        }
        for (index, s) in p.sentences.iter().enumerate() {
            if let Some(w) = s.words.first() {
                *sentence.entry(w.lower.as_str().to_owned()).or_default() += 1;
            }
            stream.observe(p, index, &mut findings);
        }
    }
    stream.finish(&mut findings);

    Starters { sentence: ranked(sentence), paragraph: ranked(paragraph), findings }
}

pub(crate) struct StarterStream {
    min_run: usize,
    active: Option<(std::sync::Arc<String>, Option<usize>, Span, usize)>,
}

impl StarterStream {
    pub(crate) fn new(min_run: usize) -> Self {
        Self { min_run, active: None }
    }

    pub(crate) fn observe(&mut self, p: &crate::Paragraph, index: usize, out: &mut Vec<Finding>) {
        let s = &p.sentences[index];
        let Some(word) = s.words.first() else { return };
        if super::echoes::parallel_opening(p, index) {
            self.finish(out);
        } else if let Some((start, section, span, count)) = &mut self.active
            && *section == p.section
            && std::sync::Arc::ptr_eq(start, &word.lower)
        {
            span.end = s.span.end;
            *count += 1;
        } else {
            self.finish(out);
            self.active = Some((word.lower.clone(), p.section, s.span, 1));
        }
    }

    pub(crate) fn finish(&mut self, out: &mut Vec<Finding>) {
        if let Some((word, _, span, count)) = self.active.take()
            && count >= self.min_run
        {
            out.push(Finding {
                rule: "repeated-starter",
                message: format!("{count} sentences in a row start with \"{word}\""),
                span,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    #[test]
    fn opening_runs_stop_at_headings_without_losing_runs_inside_sections() {
        for count in [2, 3, 4] {
            let passage = "She walked home. ".repeat(count);
            let doc = Document::parse("test.md", format!("# One\n{passage}\n\n# Two\n{passage}"), Format::Markdown);
            let result = starters(&doc, 3);
            assert_eq!(result.findings.len(), if count >= 3 { 2 } else { 0 });
            assert_eq!(result.sentence[0].1, count * 2);
        }
    }
}
