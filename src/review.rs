//! Which findings to show a writer. The CLI's `review`, the language server, and the browser and
//! VS Code sessions all list exactly these.

use crate::dismiss::Dismissed;
use crate::engine::FindingRef;
use crate::{AnalysisEngine, Document, Format, Span};
use foldhash::{HashMap, HashMapExt, HashSet, HashSetExt};

/// Visits the findings worth showing that overlap `visible`, or all of them.
pub fn visit<'a>(
    engine: &'a AnalysisEngine,
    dismissed: &Dismissed,
    visible: Option<Span>,
    mut visit: impl FnMut(FindingRef<'a>),
) {
    let doc = engine.document();
    let mut tags = HashSet::new();
    let phrases = undismissed_phrases(engine, dismissed);
    engine.visit_findings(visible, |finding| {
        let shown = worth_showing(doc, &finding)
            && !dismissed.covers(finding.rule, finding.span)
            && (finding.rule != "repeated-phrase"
                || phrases.as_ref().is_none_or(|left| left[finding.message] >= engine.config().repeat_count))
            // One tag can sit between two quotations.
            && (!matches!(finding.rule, "dialogue-tag" | "dialogue-beat" | "adverbial-tag")
                || tags.insert((finding.span, finding.rule)));
        if shown {
            visit(finding);
        }
    });
}

/// The findings [`visit`] reaches, in reading order.
pub fn findings<'a>(engine: &'a AnalysisEngine, dismissed: &Dismissed, visible: Option<Span>) -> Vec<FindingRef<'a>> {
    let mut found = Vec::new();
    visit(engine, dismissed, visible, |finding| found.push(finding));
    found.sort_unstable_by_key(|f| (f.span, f.rule, f.message));
    found
}

/// How often each repeated phrase is left once dismissed passages are set aside.
fn undismissed_phrases<'a>(engine: &'a AnalysisEngine, dismissed: &Dismissed) -> Option<HashMap<&'a str, usize>> {
    if dismissed.is_empty() {
        return None;
    }
    let mut left = HashMap::new();
    engine.visit_findings(None, |finding| {
        if finding.rule == "repeated-phrase" {
            *left.entry(finding.message).or_default() += usize::from(!dismissed.covers(finding.rule, finding.span));
        }
    });
    Some(left)
}

fn worth_showing(doc: &Document, finding: &FindingRef<'_>) -> bool {
    match finding.rule {
        "echo" | "tense-drift" | "pov-drift" => !crosses_heading(doc, finding.span),
        "monotony" | "repeated-starter" => !overlaps_dialogue(doc, finding.span) && !crosses_heading(doc, finding.span),
        "dialogue-tag" | "dialogue-beat" | "adverbial-tag" => doc.format != Format::Fountain,
        _ => true,
    }
}

fn crosses_heading(doc: &Document, span: Span) -> bool {
    let next = doc.headings.partition_point(|heading| heading.span.start <= span.start);
    doc.headings.get(next).is_some_and(|heading| heading.span.start < span.end)
}

fn overlaps_dialogue(doc: &Document, span: Span) -> bool {
    let next = doc.dialogue.partition_point(|dialogue| dialogue.end <= span.start);
    doc.dialogue.get(next).is_some_and(|dialogue| dialogue.start < span.end)
}
