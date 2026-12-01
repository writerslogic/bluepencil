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
    let sentences: Vec<_> = doc.sentences().collect();
    let lengths: Vec<usize> = sentences.iter().map(|s| s.words.len()).collect();
    let summary = Summary::of(&lengths);
    let mut findings = Vec::new();

    let mut lows = std::collections::VecDeque::<usize>::new();
    let mut highs = std::collections::VecDeque::<usize>::new();
    let (mut i, mut j) = (0, 0);
    while i < lengths.len() {
        let next_heading = doc.headings.partition_point(|heading| heading.span.start <= sentences[i].span.start);
        let section_end = doc.headings.get(next_heading).map_or(doc.source.len(), |heading| heading.span.start);
        while j < lengths.len() && sentences[j].span.start < section_end {
            let lo = lows.front().map_or(lengths[j], |&k| lengths[k].min(lengths[j]));
            let hi = highs.front().map_or(lengths[j], |&k| lengths[k].max(lengths[j]));
            if hi - lo > tolerance {
                break;
            }
            while lows.back().is_some_and(|&k| lengths[k] >= lengths[j]) {
                lows.pop_back();
            }
            while highs.back().is_some_and(|&k| lengths[k] <= lengths[j]) {
                highs.pop_back();
            }
            lows.push_back(j);
            highs.push_back(j);
            j += 1;
        }
        if j - i >= min_run.max(1) {
            let (lo, hi) = (lengths[*lows.front().unwrap()], lengths[*highs.front().unwrap()]);
            findings.push(Finding {
                rule: "monotony",
                message: format!("{} sentences in a row between {lo} and {hi} words", j - i),
                span: Span::new(sentences[i].span.start, sentences[j - 1].span.end),
            });
            i = j;
            lows.clear();
            highs.clear();
        } else {
            if lows.front() == Some(&i) {
                lows.pop_front();
            }
            if highs.front() == Some(&i) {
                highs.pop_front();
            }
            i += 1;
        }
    }

    for s in &sentences {
        if s.words.len() > long {
            findings.push(Finding { rule: "long-sentence", message: format!("{} words", s.words.len()), span: s.span });
        }
    }
    findings.sort_by_key(|f| f.span);

    let variation = if summary.mean > 0.0 { summary.stdev / summary.mean } else { 0.0 };
    Rhythm { lengths, summary, variation, findings }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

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
