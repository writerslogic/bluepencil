//! Which findings to show a writer, and how sure of each to be. The CLI's `review`, the language
//! server, and the browser and VS Code sessions all list exactly these.

use crate::analysis::habits;
use crate::dismiss::Dismissed;
use crate::engine::FindingRef;
use crate::fixes::{around, denies};
use crate::{AnalysisEngine, Document, Format, Span};
use foldhash::{HashMap, HashMapExt, HashSet, HashSetExt};

/// The least [`confidence`] shown unless a writer asks for more: one finding in five.
pub const CONFIDENCE: u8 = 20;

/// Dismissals of a rule that say nothing yet about the writer, and how many more halve its
/// [`confidence`]. Both were chosen, not measured.
const FIRST_DISMISSALS: usize = 4;
const DISMISSALS: usize = 20;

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
            && (least == 0 || confidence(doc, dismissed, &finding) >= least)
            && !dismissed.covers(finding.rule, finding.span)
            && (finding.rule != habits::RULE || !keeps_habit(doc, dismissed, finding.message))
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
/// Measured on 24 published novels and 429 short amateur stories whose findings were labeled by hand,
/// with five imaginary findings at the overall rate added to each kind so that a few labels cannot
/// decide it. Findings whose offered edit would damage the sentence count against their kind.
/// Published novels have hardly any slips of tense or person left to mark, so there the number is how
/// many more findings were right than wrong, and for agreement it is the same count on learners'
/// writing, which has such slips. `precision.mjs measure development confirmation drafts-development`
/// in `benchmarks/quality/precision` prints the measurements.
///
/// After the first few, every dismissal in the project that names the rule counts as one more finding
/// an editor would not have marked.
pub fn confidence(doc: &Document, dismissed: &Dismissed, finding: &FindingRef<'_>) -> u8 {
    let more = dismissed.times(finding.rule).saturating_sub(FIRST_DISMISSALS);
    (usize::from(measured(doc, finding)) * DISMISSALS / (DISMISSALS + more)) as u8
}

fn measured(doc: &Document, finding: &FindingRef<'_>) -> u8 {
    let text = || doc.text(finding.span);
    let quoted = || doc.overlaps_dialogue(finding.span);
    // Long sentences and runs begin their message with the number of words or sentences.
    let count = || finding.message.split(' ').next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
    let among = |words: &[&str]| {
        let text = text().to_lowercase();
        words.iter().any(|word| text.split_whitespace().eq(word.split(' ')))
    };
    match finding.rule {
        // The writer chose these words.
        "tic" => 100,
        habits::RULE => 49,
        "cliche-fiction" => 64,
        "cliche-idiom" => 53,
        "ai-prose" => 28,
        "cliche" | "cliche-essay" => 20,
        "pacing" => 36,
        "intensifier" if text().eq_ignore_ascii_case("very") && !quoted() && stresses(doc, finding.span) => 46,
        "intensifier" if among(&["absolutely", "completely", "extremely", "literally", "totally", "utterly"]) => 45,
        "intensifier" => 10,
        "adverbial-tag" => 29,
        "dialogue-tag" if text().to_lowercase().starts_with("exclaim") => 60,
        "dialogue-tag" => 15,
        // One can talk through a laugh or a sigh, but not shrug or smile the words.
        "dialogue-beat"
            if ["laugh", "sigh", "chuckl", "giggl", "snicker", "snort", "cough", "yawn"]
                .iter()
                .any(|sound| text().to_lowercase().starts_with(sound)) =>
        {
            5
        }
        "dialogue-beat" => 68,
        "tense-drift" => 69,
        "pov-drift" => 0,
        "subject-verb-agreement" => {
            let subject = finding.related.map(|span| doc.text(span).to_lowercase());
            if matches!(subject.as_deref(), Some("i" | "we" | "you" | "they" | "he" | "she" | "it")) {
                88
            } else if ends_phrase(doc, finding.span) {
                2
            } else {
                46
            }
        }
        "repeated-starter" => {
            let pronoun = ["i", "he", "she", "it", "we", "they", "his", "her", "its", "my", "our", "their"]
                .iter()
                .any(|word| finding.message.strip_suffix('"').is_some_and(|m| m.ends_with(&format!("\"{word}"))));
            if pronoun && count() >= 4 { 49 } else { 2 }
        }
        "monotony" => 5,
        "hedge" => 13,
        "filler" if among(&["actually", "basically", "in fact", "needless to say"]) => 41,
        "filler" => 12,
        // "He saw the door open" stands between the reader and the door. "He knew" and "he felt" often
        // say what nothing else in the sentence does, and "went to see" is an errand.
        "filter" if !quoted() && among(&["saw", "heard", "noticed", "could see", "could hear", "could notice"]) => 46,
        "filter" => 7,
        // What a character says is theirs to say badly.
        "long-sentence" | "nominal" if quoted() => 8,
        "redundancy" | "echo" | "passive" | "repeated-phrase" | "adverb" if quoted() => 2,
        "long-sentence" => match count() {
            56.. => 47,
            46..=55 => 28,
            _ => 12,
        },
        // "Made use of", not "made a strong attempt" or "took a look".
        "nominal" => {
            if text().split_whitespace().count() <= 3 && !text().to_lowercase().contains("look") {
                47
            } else {
                18
            }
        }
        "redundancy" => 40,
        "adverb" => 17,
        "echo" => 12,
        "passive" | "repeated-phrase" => 7,
        _ => 0,
    }
}

/// Whether "very" at `span` props up a word that a stronger one could replace: "very tired", not
/// "not very tired" or "very little".
fn stresses(doc: &Document, span: Span) -> bool {
    let Some((_, before, after)) = around(doc, span) else { return false };
    let denied = before.iter().rev().take(3).any(|word| denies(&word.lower));
    let measured = after.first().is_none_or(|word| {
        matches!(
            word.lower.as_str(),
            "close"
                | "different"
                | "early"
                | "far"
                | "few"
                | "first"
                | "good"
                | "last"
                | "late"
                | "likely"
                | "little"
                | "long"
                | "many"
                | "much"
                | "near"
                | "next"
                | "old"
                | "same"
                | "small"
                | "soon"
                | "well"
                | "young"
        )
    });
    !denied && !measured
}

/// Whether the verb at `span` is followed as a noun would be, with nothing of its own: "a hand on the
/// door handle.", "an impress of reserve", not "another faction believe it".
fn ends_phrase(doc: &Document, span: Span) -> bool {
    let Some((_, _, after)) = around(doc, span) else { return false };
    !crate::analysis::agreement::auxiliary(&doc.text(span).to_lowercase())
        && after.first().is_none_or(|next| {
            !doc.text(Span::new(span.end, next.span.start)).trim().is_empty()
                || matches!(next.lower.as_str(), "and" | "of" | "or" | "that" | "which" | "who")
        })
}

/// Whether a habit was dismissed where the word stands in any of the dismissed passages, since the
/// habit itself moves when its first use does.
fn keeps_habit(doc: &Document, dismissed: &Dismissed, message: &str) -> bool {
    let Some(word) = habits::word(message) else { return false };
    let word = format!(" {word} ");
    dismissed.naming(habits::RULE).any(|place| {
        let passage = place.slice(doc.readable()).to_lowercase().replace('’', "'");
        let words: Vec<_> =
            passage.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|word| !word.is_empty()).collect();
        format!(" {} ", words.join(" ")).contains(&word)
    })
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
        "monotony" | "repeated-starter" => !doc.overlaps_dialogue(finding.span) && !crosses_heading(doc, finding.span),
        "dialogue-tag" | "dialogue-beat" | "adverbial-tag" => doc.format != Format::Fountain,
        _ => true,
    }
}

fn crosses_heading(doc: &Document, span: Span) -> bool {
    let next = doc.headings.partition_point(|heading| heading.span.start <= span.start);
    doc.headings.get(next).is_some_and(|heading| heading.span.start < span.end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dismiss::{Dismissal, Dismissals};
    use crate::{AnalysisConfig, CancellationToken, Lexicons};

    fn shown(text: &str, least: u8) -> Vec<(&'static str, String)> {
        shown_after(text, least, &[])
    }

    /// What is shown once each passage is dismissed for a rule.
    fn shown_after(text: &str, least: u8, dismissals: &[(&str, &str)]) -> Vec<(&'static str, String)> {
        let mut engine =
            AnalysisEngine::new("test", text, Format::Plain, AnalysisConfig::default(), Lexicons::default()).unwrap();
        while engine.pending() > 0 {
            engine.advance(usize::MAX, &CancellationToken::default());
        }
        let entry = |&(passage, rule): &(&str, &str)| Dismissal { passage: passage.into(), rules: vec![rule.into()] };
        let dismissals = Dismissals::new(&dismissals.iter().map(entry).collect::<Vec<_>>()).unwrap();
        let found = findings(&engine, &dismissals.within(engine.document()), least, None);
        found.iter().map(|f| (f.rule, engine.document().text(f.span).to_owned())).collect()
    }

    #[test]
    fn the_strongest_findings_are_shown_and_the_weakest_are_not() {
        let text = "The box of nails were heavy. It sent shivers down her spine. She was very tired. \
                    She perhaps felt the nails by the door quietly.";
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
    fn the_strong_uses_of_a_word_are_shown_and_the_weak_are_not() {
        for (text, rule, strong) in [
            ("She was very tired.", "intensifier", true),
            ("She was utterly lost.", "intensifier", true),
            ("She was not very tired.", "intensifier", false),
            ("There was very little left.", "intensifier", false),
            ("She really wanted it.", "intensifier", false),
            ("“Fine,” she shrugged.", "dialogue-beat", true),
            ("“Fine,” she laughed.", "dialogue-beat", false),
            ("In fact the door was open.", "filler", true),
            ("It was just a door.", "filler", false),
            ("She saw the door open.", "filter", true),
            ("She could hear the door open.", "filter", true),
            ("She went to see the door.", "filter", false),
            ("She felt the door open.", "filter", false),
        ] {
            let has = |least| shown(text, least).iter().any(|(found, _)| *found == rule);
            let assessed = rule != "dialogue-beat" || cfg!(feature = "graph");
            assert_eq!(has(0), assessed, "{text}");
            assert_eq!(has(CONFIDENCE), assessed && strong, "{text}");
        }
    }

    #[test]
    fn a_verb_that_may_be_a_noun_is_shown_only_with_something_after_it() {
        for (text, strong) in [
            ("The boy flirt.", false),
            ("The boy flirt with her.", true),
            ("The boys was.", true),
            ("Another faction believe it.", true),
        ] {
            let has = |least| shown(text, least).iter().any(|(found, _)| *found == "subject-verb-agreement");
            assert!(has(0), "{text}");
            assert_eq!(has(CONFIDENCE), strong, "{text}");
        }
    }

    #[test]
    fn a_kind_the_writer_keeps_dismissing_is_shown_no_more() {
        let text = "“Fine,” she shrugged. It sent shivers down her spine.";
        let rules = |rule, times| {
            let dismissals = vec![("A sentence from another chapter.", rule); times];
            shown_after(text, CONFIDENCE, &dismissals).into_iter().map(|(rule, _)| rule).collect::<Vec<_>>()
        };
        if cfg!(feature = "graph") {
            assert_eq!(rules("dialogue-beat", 0), ["dialogue-beat", "cliche-fiction"]);
            assert_eq!(rules("dialogue-beat", 52), ["dialogue-beat", "cliche-fiction"]);
            assert_eq!(rules("dialogue-beat", 53), ["cliche-fiction"]);
        } else {
            assert_eq!(rules("cliche-fiction", 0), ["cliche-fiction"]);
            assert_eq!(rules("cliche-fiction", 48), ["cliche-fiction"]);
            assert!(rules("cliche-fiction", 49).is_empty());
        }
    }

    #[test]
    fn a_habit_stays_dismissed_wherever_its_word_was() {
        let filler = "The man walked to the door and opened it and sat by the road. ".repeat(80);
        let text = format!(
            "She spoke dryly to him. He answered dryly. They all laughed dryly. {filler}They sat dryly by. He left dryly."
        );
        let habits = |dismissals: &[(&str, &str)]| {
            shown_after(&text, CONFIDENCE, dismissals).iter().filter(|(rule, _)| *rule == "habit").count()
        };
        assert_eq!(habits(&[]), 1);
        assert_eq!(habits(&[("They sat dryly by.", "habit")]), 0);
        assert_eq!(habits(&[("They sat dryly by.", "adverb")]), 1);
        assert_eq!(habits(&[("The man walked to the door and opened it and sat by the road.", "habit")]), 1);
    }

    #[test]
    fn length_and_speech_change_the_confidence() {
        let long = |words: usize| format!("{}end.", "one ".repeat(words - 1));
        let sentence = |text: &str| shown(text, CONFIDENCE).iter().any(|(rule, _)| *rule == "long-sentence");
        assert!(!sentence(&long(45)) && sentence(&long(46)));
        assert_eq!(sentence(&format!("“{}”", long(56))), !cfg!(feature = "graph"));
    }
}
