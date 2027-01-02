use schemars::JsonSchema;
use serde::Serialize;

use super::Finding;
use crate::document::Document;
use crate::span::Span;
use crate::stats::Summary;

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Rhythm {
    pub lengths: Vec<usize>,
    pub summary: Summary,
    /// Stdev over mean; low values read as monotonous.
    pub variation: f64,
    pub findings: Vec<Finding>,
}

/// Flags runs of `min_run`+ consecutive sentences whose lengths stay within `tolerance` words,
/// and sentences longer than `long`.
pub fn rhythm(doc: &Document, min_run: usize, tolerance: usize, long: usize) -> Rhythm {
    let mut lengths = Vec::new();
    let mut findings = scan(doc, RhythmStream::new(min_run, tolerance, long), |words| lengths.push(words));
    findings.sort_by_key(|f| f.span);

    let summary = Summary::of(&lengths);
    let variation = if summary.mean > 0.0 { summary.stdev / summary.mean } else { 0.0 };
    Rhythm { lengths, summary, variation, findings }
}

/// Runs of at least `min_run` similarly sized sentences, in document order.
pub fn monotonous_runs(doc: &Document, min_run: usize, tolerance: usize) -> Vec<Finding> {
    scan(doc, RhythmStream::new(min_run, tolerance, usize::MAX), |_| {})
}

fn scan(doc: &Document, mut stream: RhythmStream, mut length: impl FnMut(usize)) -> Vec<Finding> {
    let mut findings = Vec::new();
    for paragraph in &doc.paragraphs {
        for (index, sentence) in doc.sentences_in(paragraph).enumerate() {
            length(sentence.words.len());
            while !stream.observe(doc, paragraph, index, &mut findings) {}
        }
    }
    stream.finish(&mut findings);
    findings
}

use std::collections::{BTreeMap, VecDeque};

pub(crate) struct RhythmStream {
    shortest_run: usize,
    tolerance: usize,
    long: usize,
    section: Option<usize>,
    short: VecDeque<(Span, usize)>,
    lengths: BTreeMap<usize, usize>,
    run: Option<Run>,
}

struct Run {
    span: Span,
    count: usize,
    lo: usize,
    hi: usize,
}

impl RhythmStream {
    pub(crate) fn new(min_run: usize, tolerance: usize, long: usize) -> Self {
        Self {
            shortest_run: min_run.max(1),
            tolerance,
            long,
            section: None,
            short: VecDeque::new(),
            lengths: BTreeMap::new(),
            run: None,
        }
    }

    pub(crate) fn observe(
        &mut self,
        doc: &Document,
        p: &crate::Paragraph,
        index: usize,
        out: &mut Vec<Finding>,
    ) -> bool {
        let sentence = doc.sentence(p, index);
        let words = sentence.words.len();
        let apart = super::echoes::breaks_run(doc, p, index);
        if p.section != self.section || apart {
            self.finish(out);
            self.section = p.section;
        }
        if !apart {
            if let Some(run) = &mut self.run {
                let lo = run.lo.min(words);
                let hi = run.hi.max(words);
                if hi - lo <= self.tolerance.min((hi / 4).max(1)) {
                    run.lo = lo;
                    run.hi = hi;
                    run.count += 1;
                    run.span.end = sentence.span.end;
                } else {
                    self.finish(out);
                    return false;
                }
            } else {
                let lo = self.lengths.first_key_value().map_or(words, |(&n, _)| n.min(words));
                let hi = self.lengths.last_key_value().map_or(words, |(&n, _)| n.max(words));
                if hi - lo > self.tolerance.min((hi / 4).max(1)) {
                    let (_, removed) = self.short.pop_front().expect("incompatible rhythm window is nonempty");
                    let count = self.lengths.get_mut(&removed).expect("rhythm window tracks its lengths");
                    *count -= 1;
                    if *count == 0 {
                        self.lengths.remove(&removed);
                    }
                    return false;
                }
                self.short.push_back((sentence.span, words));
                *self.lengths.entry(words).or_default() += 1;
                if self.short.len() == self.shortest_run {
                    self.run = Some(Run {
                        span: Span::new(self.short[0].0.start, sentence.span.end),
                        count: self.shortest_run,
                        lo,
                        hi,
                    });
                    self.short.clear();
                    self.lengths.clear();
                }
            }
        }
        if words > self.long {
            out.push(Finding { rule: "long-sentence", message: format!("{words} words"), span: sentence.span });
        }
        true
    }

    pub(crate) fn finish(&mut self, out: &mut Vec<Finding>) {
        if let Some(run) = self.run.take() {
            out.push(Finding {
                rule: "monotony",
                message: format!("{} sentences in a row between {} and {} words", run.count, run.lo, run.hi),
                span: run.span,
            });
        }
        self.short.clear();
        self.lengths.clear();
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.short.capacity() * size_of::<(Span, usize)>() + self.lengths.len() * 32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    #[test]
    fn a_length_change_that_restarts_a_run_counts_the_sentence_once() {
        let text = "Birds fly. Cats run. Tiny black birds fly over the barn. Snow falls. Bees hum.";
        let doc = Document::mechanical("test", text, Format::Plain);
        let result = rhythm(&doc, 2, 0, 6);
        assert_eq!(result.lengths, [2, 2, 7, 2, 2]);
        assert_eq!(result.summary.count, 5);
        assert_eq!(result.findings.iter().filter(|f| f.rule == "long-sentence").count(), 1);
        let runs = monotonous_runs(&doc, 2, 0);
        assert_eq!(
            runs.iter().map(|f| f.span.slice(text)).collect::<Vec<_>>(),
            ["Birds fly. Cats run.", "Snow falls. Bees hum."]
        );
        let details = |f: Finding| (f.rule, f.span, f.message);
        let reported = result.findings.into_iter().filter(|f| f.rule == "monotony").map(details);
        assert!(runs.into_iter().map(details).eq(reported));
    }

    #[test]
    fn rhythm_runs_stop_at_headings_without_losing_runs_inside_sections() {
        for count in [3, 4, 5] {
            let passage = "The rain fell. ".repeat(count);
            let doc = Document::parse("test.md", format!("# One\n{passage}\n\n# Two\n{passage}"), Format::Markdown);
            let result = rhythm(&doc, 4, 3, 40);
            assert_eq!(result.findings.len(), if count >= 4 { 2 } else { 0 });
        }
    }
}
