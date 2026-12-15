//! Edits a writer can accept for a finding. Only a change that leaves a whole sentence behind is
//! offered; anything that calls for rewriting has none.
use crate::document::{Sentence, Word};
use crate::engine::FindingRef;
use crate::{Document, Span};

/// Hedges that can be dropped without changing what happened. "Almost" and "allegedly" are not here.
const REMOVABLE_HEDGES: [&str; 36] = [
    "apparently",
    "arguably",
    "comparatively",
    "conceivably",
    "essentially",
    "fairly",
    "for the most part",
    "generally speaking",
    "in a manner of speaking",
    "in a sense",
    "in a way",
    "in general",
    "in my opinion",
    "in my view",
    "kind of",
    "kinda",
    "maybe",
    "mildly",
    "more or less",
    "ostensibly",
    "perhaps",
    "possibly",
    "presumably",
    "pretty much",
    "probably",
    "quite",
    "rather",
    "relatively",
    "slightly",
    "so to speak",
    "somewhat",
    "sort of",
    "sorta",
    "to a certain extent",
    "to an extent",
    "to some extent",
];

/// Adverbs that carry the sense of the sentence: without them it says the opposite, or more.
const ESSENTIAL_ADVERBS: [&str; 10] =
    ["barely", "formerly", "hardly", "merely", "mostly", "nearly", "partially", "partly", "rarely", "scarcely"];

/// Replace `span` with `text` in the revision the finding came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub title: String,
    pub span: Span,
    pub text: String,
    /// Whether this corrects an error, and is not one way among several to tighten the prose.
    pub correction: bool,
}

pub fn fix(doc: &Document, finding: &FindingRef<'_>) -> Option<Fix> {
    if let Some(text) = finding.replacement {
        let title = format!("Change to “{text}”");
        return Some(Fix { title, span: finding.span, text: text.to_owned(), correction: true });
    }
    let found = doc.text(finding.span);
    let word = spaced(&found.to_lowercase());
    let removable = match finding.rule {
        "adverb" => !ESSENTIAL_ADVERBS.contains(&word.as_str()),
        "filler" | "intensifier" | "pacing" => true,
        "hedge" => REMOVABLE_HEDGES.contains(&word.as_str()),
        _ => false,
    };
    let (span, text) = removable.then(|| removal(doc, finding.span)).flatten()?;
    Some(Fix { title: format!("Remove “{}”", spaced(found)), span, text, correction: false })
}

/// The edit that takes `span` out of its sentence along with the space, commas, and capital it
/// leaves behind, or `None` when its neighbors depend on it.
fn removal(doc: &Document, span: Span) -> Option<(Span, String)> {
    let paragraph = doc.paragraphs.get(doc.paragraphs.partition_point(|p| p.span.end <= span.start))?;
    let sentence = paragraph.sentences.iter().find(|s| s.span.start <= span.start && span.end <= s.span.end)?;
    let (before, after) = around(sentence, span)?;
    if before.len() + after.len() < 2 {
        return None;
    }
    let previous = before.last();
    let next = after.first();
    let start = previous.map_or(sentence.span.start, |w| w.span.start);
    let end = next.map_or(sentence.span.end, |w| w.span.end);
    // Markup here would be left unbalanced.
    if doc.source.get(start..end)? != doc.prose.get(start..end)? {
        return None;
    }
    let left = doc.source.get(previous.map_or(sentence.span.start, |w| w.span.end)..span.start)?;
    let right = doc.source.get(span.end..next.map_or(sentence.span.end, |w| w.span.start))?;
    let parted = |gap: &str| !gap.trim().is_empty();
    if depended_on(doc.text(span), previous, next, parted(left), parted(right)) {
        return None;
    }
    let lead = capitalized(doc.text(span));
    let opened = |next: &Word| if lead { capitalize(doc.text(next.span)) } else { doc.text(next.span).to_owned() };

    match (previous, next) {
        // "He knew, of course, that" keeps neither comma.
        (Some(previous), Some(next)) if left.trim() == "," && right.trim() == "," => {
            Some((Span::new(previous.span.end, next.span.start), " ".to_owned()))
        }
        (Some(previous), _) if parted(right) || next.is_none() => {
            matches!(left.trim(), "" | ",").then(|| (Span::new(previous.span.end, span.end), String::new()))
        }
        (Some(article), Some(next)) if !parted(left) && matches!(article.lower.as_str(), "a" | "an") => {
            let fitting = if vowel_sound(&next.lower) { "an" } else { "a" };
            let fitting = if capitalized(doc.text(article.span)) { capitalize(fitting) } else { fitting.to_owned() };
            Some((Span::new(article.span.start, next.span.start), format!("{fitting} ")))
        }
        (_, Some(next)) if matches!(right.trim(), "" | ",") => {
            Some((Span::new(span.start, next.span.end), opened(next)))
        }
        _ => None,
    }
}

fn around(sentence: &Sentence, span: Span) -> Option<(&[Word], &[Word])> {
    let first = sentence.words.iter().position(|w| w.span.start == span.start)?;
    let last = sentence.words.iter().rposition(|w| w.span.end == span.end)?;
    Some((&sentence.words[..first], &sentence.words[last + 1..]))
}

/// Whether a neighbor needs the word that would go: "not really", "very slowly", "slowly and
/// quietly", "a kind of bird", "quickly enough".
fn depended_on(
    removed: &str,
    previous: Option<&Word>,
    next: Option<&Word>,
    parted_left: bool,
    parted_right: bool,
) -> bool {
    let noun = removed.ends_with(" of");
    let ends = next.is_none() || parted_right;
    let before = previous.is_some_and(|w| {
        let word = w.lower.as_str();
        match word {
            "not" | "very" | "so" | "too" | "as" | "how" | "however" | "more" | "most" | "less" | "least" | "quite"
            | "rather" | "pretty" | "some" | "any" | "every" | "what" | "this" | "these" | "those" | "same" => true,
            "the" | "a" | "an" | "my" | "your" | "his" | "her" | "its" | "our" | "their" => ends || noun,
            "and" | "or" | "but" | "nor" | "am" | "is" | "are" | "was" | "were" | "be" | "been" | "being" | "do"
            | "does" | "did" => ends,
            _ => word.ends_with("n't") || word.ends_with("ly"),
        }
    });
    let after = next.is_some_and(|w| match w.lower.as_str() {
        "and" | "or" | "but" | "nor" | "enough" | "of" | "than" | "that" => true,
        "a" | "an" => matches!(removed, "quite" | "rather"),
        _ => false,
    });
    before && !parted_left || after && !parted_right
}

/// Whether "an" goes before the word. English spelling decides it apart from a few words.
fn vowel_sound(word: &str) -> bool {
    const SILENT_H: [&str; 4] = ["heir", "honest", "honor", "hour"];
    const CONSONANT: [&str; 9] = ["eu", "ewe", "once", "one", "ubiqu", "uni", "use", "usu", "uto"];
    if SILENT_H.iter().any(|start| word.starts_with(start)) || word.starts_with("honour") {
        return true;
    }
    word.starts_with(['a', 'e', 'i', 'o', 'u', 'é'])
        && (!CONSONANT.iter().any(|start| word.starts_with(start))
            || word.starts_with("unin")
            || word.starts_with("unim"))
}

fn capitalized(text: &str) -> bool {
    text.starts_with(char::is_uppercase)
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

fn spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AnalysisConfig, AnalysisEngine, CancellationToken, Format, Lexicons};

    /// The text after applying the fix for the finding that contains `flagged`.
    fn fixed(source: &str, flagged: &str) -> Option<String> {
        let mut engine =
            AnalysisEngine::new("t", source, Format::Markdown, AnalysisConfig::default(), Lexicons::shared()).unwrap();
        engine.advance(usize::MAX, &CancellationToken::default());
        let doc = engine.document();
        let mut found = Vec::new();
        engine.visit_findings(None, |finding| {
            if spaced(doc.text(finding.span)) == flagged {
                found.push(finding);
            }
        });
        assert!(!found.is_empty(), "nothing flagged in {source:?}");
        let fix = found.iter().find_map(|finding| fix(doc, finding))?;
        let mut text = source.to_owned();
        text.replace_range(fix.span.start..fix.span.end, &fix.text);
        Some(text)
    }

    #[test]
    fn removal_leaves_a_whole_sentence() {
        for (source, flagged, expected) in [
            ("The door was really heavy.", "really", "The door was heavy."),
            ("Suddenly, the door opened.", "Suddenly", "The door opened."),
            ("Just before noon it rained.", "Just", "Before noon it rained."),
            ("He knew, of course, that it rained.", "of course", "He knew that it rained."),
            ("It was a very old house.", "very", "It was an old house."),
            ("It was an extremely heavy door.", "extremely", "It was a heavy door."),
            ("She closed the door quietly.", "quietly", "She closed the door."),
            ("She closed the door quietly; it rained.", "quietly", "She closed the door; it rained."),
            ("The men was late.", "was", "The men were late."),
            ("Rain fell.\n\n😀 The door was really\nheavy.", "really", "Rain fell.\n\n😀 The door was heavy."),
        ] {
            assert_eq!(fixed(source, flagged).as_deref(), Some(expected), "{source}");
        }
    }

    #[test]
    fn a_word_the_sentence_needs_is_kept() {
        for (source, flagged) in [
            ("She did not really want it.", "really"),
            ("She walked slowly and quietly home.", "slowly"),
            ("She walked home slowly and quietly.", "quietly"),
            ("She walked very slowly.", "slowly"),
            ("He could hardly breathe there.", "hardly"),
            ("It was *really* heavy.", "really"),
            ("Really?", "Really"),
        ] {
            assert_eq!(fixed(source, flagged), None, "{source}");
        }
    }
}
