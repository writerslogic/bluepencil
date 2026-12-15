//! Which findings to show a writer, and how sure of each to be. The CLI's `review`, the language
//! server, and the browser and VS Code sessions all list exactly these.

use crate::dismiss::Dismissed;
use crate::engine::FindingRef;
use crate::{AnalysisEngine, Document, Format, Span};
use foldhash::{HashMap, HashMapExt, HashSet, HashSetExt};

/// The least [`confidence`] shown unless a writer asks for more: one finding in five.
pub const CONFIDENCE: u8 = 20;

/// Visits the findings worth showing that overlap `visible`, or all of them, when [`confidence`]
/// in them is at least `least`.
pub fn visit<'a>(
    engine: &'a AnalysisEngine,
    dismissed: &Dismissed,
    least: u8,
    visible: Option<Span>,
    mut visit: impl FnMut(FindingRef<'a>),
) {
    let doc = engine.document();
    let mut tags = HashSet::new();
    let phrases = undismissed_phrases(engine, dismissed);
    engine.visit_findings(visible, |finding| {
        let shown = worth_showing(doc, &finding)
            && (least == 0 || confidence(doc, &finding) >= least)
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
pub fn findings<'a>(
    engine: &'a AnalysisEngine,
    dismissed: &Dismissed,
    least: u8,
    visible: Option<Span>,
) -> Vec<FindingRef<'a>> {
    let mut found = Vec::new();
    visit(engine, dismissed, least, visible, |finding| found.push(finding));
    found.sort_unstable_by_key(|f| (f.span, f.rule, f.message));
    found
}

/// How many findings of this kind, in a hundred, an editor would be likely to mark.
///
/// Measured on 16 published novels whose findings were labeled by hand, with five imaginary findings
/// at the overall rate added to each kind so that a few labels cannot decide it. Findings whose
/// offered edit would damage the sentence count against their kind. Published novels have hardly any
/// slips of tense or person left to mark, so there the number is how many more findings were right
/// than wrong, and for agreement it is the same count on learners' writing, which has such slips.
/// `precision.mjs measure development` in `benchmarks/quality/precision` prints the measurements.
pub fn confidence(doc: &Document, finding: &FindingRef<'_>) -> u8 {
    let text = || doc.text(finding.span);
    let quoted = || overlaps_dialogue(doc, finding.span);
    // Long sentences and runs begin their message with the number of words or sentences.
    let count = || finding.message.split(' ').next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
    match finding.rule {
        // The writer chose these words.
        "tic" => 100,
        "cliche-fiction" => 55,
        "cliche-idiom" => 46,
        "ai-prose" => 24,
        "cliche" | "cliche-essay" => 20,
        "pacing" => 37,
        "intensifier" => 23,
        "adverbial-tag" => 25,
        "dialogue-tag" if text().to_lowercase().starts_with("exclaim") => 58,
        "dialogue-tag" => 15,
        "dialogue-beat" => 17,
        "tense-drift" => 51,
        "pov-drift" => 0,
        "subject-verb-agreement" => {
            let subject = finding.related.map(|span| doc.text(span).to_lowercase());
            if matches!(subject.as_deref(), Some("i" | "we" | "you" | "they" | "he" | "she" | "it")) { 88 } else { 46 }
        }
        "repeated-starter" => {
            let pronoun = ["i", "he", "she", "it", "we", "they", "his", "her", "its", "my", "our", "their"]
                .iter()
                .any(|word| finding.message.strip_suffix('"').is_some_and(|m| m.ends_with(&format!("\"{word}"))));
            if pronoun && count() >= 4 { 38 } else { 2 }
        }
        "monotony" => 7,
        "hedge" => 10,
        "filler" => 9,
        "filter" => 12,
        // What a character says is theirs to say badly.
        "long-sentence" | "nominal" | "redundancy" | "echo" | "passive" | "repeated-phrase" | "adverb" if quoted() => 2,
        "long-sentence" => {
            if count() >= 56 {
                52
            } else {
                1
            }
        }
        // "Made use of", not "made a strong attempt" or "took a look".
        "nominal" => {
            if text().split_whitespace().count() <= 3 && !text().to_lowercase().contains("look") {
                53
            } else {
                12
            }
        }
        "redundancy" => 30,
        "adverb" => 10,
        "echo" => 11,
        "passive" | "repeated-phrase" => 7,
        _ => 0,
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AnalysisConfig, CancellationToken, Lexicons};

    fn shown(text: &str, least: u8) -> Vec<(&'static str, String)> {
        let mut engine =
            AnalysisEngine::new("test", text, Format::Plain, AnalysisConfig::default(), Lexicons::default()).unwrap();
        while engine.pending() > 0 {
            engine.advance(usize::MAX, &CancellationToken::default());
        }
        let found = findings(&engine, &Dismissed::default(), least, None);
        found.iter().map(|f| (f.rule, engine.document().text(f.span).to_owned())).collect()
    }

    #[test]
    fn the_strongest_findings_are_shown_and_the_weakest_are_not() {
        let text = "The box of nails were heavy. It sent shivers down her spine. She was very tired. \
                    She perhaps saw the nails by the door quietly.";
        let strong = shown(text, CONFIDENCE);
        let rules: Vec<_> = strong.iter().map(|(rule, _)| *rule).collect();
        assert_eq!(rules, ["subject-verb-agreement", "cliche-fiction", "intensifier"]);
        let all = shown(text, 0);
        assert!(strong.iter().all(|finding| all.contains(finding)));
        for rule in ["hedge", "filter", "adverb", "echo"] {
            assert!(all.iter().any(|(found, _)| *found == rule), "{rule}: {all:?}");
        }
    }

    #[test]
    fn length_and_speech_change_the_confidence() {
        let long = |words: usize| format!("{}end.", "one ".repeat(words - 1));
        let sentence = |text: &str| shown(text, CONFIDENCE).iter().any(|(rule, _)| *rule == "long-sentence");
        assert!(!sentence(&long(55)) && sentence(&long(56)));
        assert!(!sentence(&format!("“{}”", long(56))));
    }
}
