use schemars::JsonSchema;
use serde::Serialize;

use super::{Finding, ranked};
use crate::document::Document;
use crate::span::Span;

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Starters {
    pub sentence: Vec<(String, usize)>,
    pub paragraph: Vec<(String, usize)>,
    pub findings: Vec<Finding>,
}

fn opening(sentence: crate::SentenceRef<'_>) -> Option<(&str, usize)> {
    sentence.words.first().map(|word| (word.lower.as_str(), 1))
}

/// Opening words of sentences and paragraphs, plus runs of `run`+ consecutive sentences
/// that open with the same word.
pub fn starters(doc: &Document, run: usize) -> Starters {
    Starters {
        sentence: ranked(doc.sentences().filter_map(opening)),
        paragraph: ranked(doc.paragraphs.iter().filter_map(|p| doc.sentences_in(p).next()).filter_map(opening)),
        findings: repeated_openers(doc, run),
    }
}

/// Runs of at least `run` consecutive sentences opening with the same word, in document order.
pub fn repeated_openers(doc: &Document, run: usize) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut stream = StarterStream::new(run);
    for p in &doc.paragraphs {
        for index in 0..p.sentence_count() {
            stream.observe(doc, p, index, &mut findings);
        }
    }
    stream.finish(doc, &mut findings);
    findings
}

pub(crate) struct StarterStream {
    min_run: usize,
    active: Option<(u32, Option<usize>, Span, usize)>,
}

impl StarterStream {
    pub(crate) fn new(min_run: usize) -> Self {
        Self { min_run, active: None }
    }

    pub(crate) fn observe(&mut self, doc: &Document, p: &crate::Paragraph, index: usize, out: &mut Vec<Finding>) {
        let s = doc.sentence(p, index);
        let Some(word) = s.words.first() else { return };
        if super::echoes::breaks_run(doc, p, index) {
            self.finish(doc, out);
        } else if let Some((start, section, span, count)) = &mut self.active
            && *section == p.section
            && *start == word.sym
        {
            span.end = s.span.end;
            *count += 1;
        } else {
            self.finish(doc, out);
            self.active = Some((word.sym, p.section, s.span, 1));
        }
    }

    pub(crate) fn finish(&mut self, doc: &Document, out: &mut Vec<Finding>) {
        if let Some((sym, _, span, count)) = self.active.take()
            && count >= self.min_run
        {
            let word = doc.lower(sym);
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

    #[test]
    fn contents_lists_are_not_runs() {
        let list = "CHAPTER I.\n\nCHAPTER II.\n\nCHAPTER III.\n\nCHAPTER IV.\n\nThe Rats of the Wall.\n\nThe Red Room.\n\nThe Door.";
        let doc = Document::parse("test.txt", list, Format::Plain);
        assert!(starters(&doc, 3).findings.is_empty());
        assert!(super::super::rhythm::rhythm(&doc, 4, 3, 40).findings.is_empty());
    }

    #[test]
    fn a_word_repeats_across_prose_but_not_across_contents_lines() {
        let lex = crate::Lexicons::default();
        let echoed = |text: &str| {
            let doc = Document::parse("test.txt", text, Format::Plain);
            super::super::echoes::echoes(&doc, &lex, 40, 4, &Default::default(), true).len()
        };
        assert_eq!(echoed("CHAPTER I.\nCHAPTER II.\nThe Rats of the Wall . . . 12\n\nCHAPTER III. Sand"), 0);
        assert_eq!(echoed("She closed the chapter there.\nThe chapter had ended badly."), 1);
        assert_eq!(echoed("CHAPTER I.\nThe chapter opened with a storm."), 1);
        assert_eq!(echoed("The Silver Lamp and the Silver Bell."), 1);
        assert_eq!(echoed("“The Prisoners!” he cried.\n“The Prisoners!”"), 1);
        assert_eq!(echoed("“Of the Prisoners!”\n\n“The Prisoners!”"), 1);
    }
}
