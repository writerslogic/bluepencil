//! Edits a writer can accept for a finding. Only a change that leaves a whole sentence behind is
//! offered; anything that calls for rewriting has none.
use crate::analysis::agreement::{is_participle, is_quality};
use crate::engine::FindingRef;
use crate::{Document, SentenceRef, Span, WordRef, Words};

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
    let (sentence, before, after) = around(doc, span)?;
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
    let removed = spaced(&doc.text(span).to_lowercase());
    if depended_on(&removed, previous, next, parted(left), parted(right))
        || leaned_on(doc, &removed, before, after, parted(left), parted(right))
    {
        return None;
    }
    let lead = capitalized(doc.text(span));
    let opened =
        |next: WordRef<'_>| if lead { capitalize(doc.text(next.span)) } else { doc.text(next.span).to_owned() };

    match (previous, next) {
        // "He knew, of course, that" keeps neither comma.
        (Some(previous), Some(next)) if left.trim() == "," && right.trim() == "," => {
            Some((Span::new(previous.span.end, next.span.start), " ".to_owned()))
        }
        (Some(previous), _) if parted(right) || next.is_none() => {
            matches!(left.trim(), "" | ",").then(|| (Span::new(previous.span.end, span.end), String::new()))
        }
        (Some(article), Some(next)) if !parted(left) && matches!(article.lower.as_str(), "a" | "an") => {
            let fitting = if vowel_sound(next.lower) { "an" } else { "a" };
            let fitting = if capitalized(doc.text(article.span)) { capitalize(fitting) } else { fitting.to_owned() };
            Some((Span::new(article.span.start, next.span.start), format!("{fitting} ")))
        }
        (_, Some(next)) if matches!(right.trim(), "" | ",") => {
            Some((Span::new(span.start, next.span.end), opened(next)))
        }
        _ => None,
    }
}

/// The sentence holding the words at `span`, and the words on either side of them.
pub(crate) fn around(doc: &Document, span: Span) -> Option<(SentenceRef<'_>, Words<'_>, Words<'_>)> {
    let sentence = doc.sentence_at(span.start).filter(|s| s.span.contains(span))?;
    let words = sentence.words;
    let first = words.partition_point(|w| w.span.start < span.start);
    let last = words.partition_point(|w| w.span.end < span.end);
    if words.get(first)?.span.start != span.start || words.get(last)?.span.end != span.end {
        return None;
    }
    Some((sentence, words.slice(..first), words.slice(last + 1..)))
}

/// Whether a word denies what follows it.
pub(crate) fn denies(word: &str) -> bool {
    word.ends_with("n't")
        || matches!(word, "hardly" | "neither" | "never" | "no" | "none" | "nor" | "not" | "nothing" | "without")
}

/// Whether a neighbor needs the word that would go: "not really", "very slowly", "slowly and
/// quietly", "a kind of bird", "quickly enough".
fn depended_on(
    removed: &str,
    previous: Option<WordRef<'_>>,
    next: Option<WordRef<'_>>,
    parted_left: bool,
    parted_right: bool,
) -> bool {
    let noun = removed.ends_with(" of");
    let ends = next.is_none() || parted_right;
    let before = previous.is_some_and(|w| {
        let word = w.lower.as_str();
        match word {
            "not" | "very" | "so" | "too" | "as" | "how" | "however" | "more" | "most" | "less" | "least" | "quite"
            | "rather" | "pretty" | "some" | "any" | "every" | "what" | "this" | "these" | "those" | "same"
            | "almost" | "bit" | "just" | "little" | "lot" | "only" | "trifle" => true,
            "the" | "a" | "an" | "my" | "your" | "his" | "her" | "its" | "our" | "their" => ends || noun,
            "and" | "or" | "but" | "nor" | "am" | "is" | "are" | "was" | "were" | "be" | "been" | "being" | "do"
            | "does" | "did" => ends,
            _ => word.ends_with("n't") || word.ends_with("ly"),
        }
    });
    let after = next.is_some_and(|w| match w.lower.as_str() {
        "and" | "or" | "but" | "nor" | "enough" | "of" | "than" | "that" | "well" => true,
        "few" | "little" | "many" | "much" => removed == "very",
        "a" | "an" => matches!(removed, "quite" | "rather"),
        _ => false,
    });
    before && !parted_left || after && !parted_right
}

/// Whether the sentence needs the word that would go for a reason its neighbors do not show.
fn leaned_on(
    doc: &Document,
    removed: &str,
    before: Words<'_>,
    after: Words<'_>,
    parted_left: bool,
    parted_right: bool,
) -> bool {
    const WANTS_MANNER: [&str; 24] = [
        "act",
        "acted",
        "acting",
        "acts",
        "behave",
        "behaved",
        "behaves",
        "behaving",
        "dress",
        "dressed",
        "fared",
        "feel",
        "feeling",
        "feels",
        "felt",
        "judge",
        "judged",
        "pronounced",
        "seated",
        "situated",
        "treat",
        "treated",
        "treating",
        "treats",
    ];
    let adverb = removed.ends_with("ly");
    let next = after.first().map_or("", |word| word.lower.as_str());
    // The three words before, up to a comma or other mark.
    let close = before.slice(before.len().saturating_sub(3)..);
    let start = close
        .windows(2)
        .rposition(|pair| !doc.prose[pair.at(0).span.end..pair.at(1).span.start].trim().is_empty())
        .map_or(0, |at| at + 1);
    let nearby = || close.slice(start..).rev().map(|word| word.lower.as_str());
    // "Really, really angry"; "suddenly rose, and as suddenly fell".
    if before.chain(after).any(|word| word.lower.as_str() == removed) {
        return true;
    }
    // "Nothing quite made sense", "she hadn't dressed warmly": what is denied is the word itself.
    if nearby().any(denies) {
        return true;
    }
    if adverb && nearby().any(|word| WANTS_MANNER.contains(&word)) {
        return true;
    }
    // "Slightly better" is not "better", nor is "technologically superior" "superior".
    if !parted_right && (removed == "slightly" || removed.ends_with("ically") && is_quality(next)) {
        return true;
    }
    // "The dimly lit room", "her finely touched spirit".
    let article = before.last().is_some_and(|word| {
        matches!(word.lower.as_str(), "a" | "an" | "the" | "my" | "your" | "his" | "her" | "its" | "our" | "their")
    });
    if adverb && article && !parted_right && is_participle(next) {
        return true;
    }
    // "No joy, just a shallow story", "old, perhaps ancient".
    if parted_left && !parted_right && !before.is_empty() {
        return matches!(removed, "just" | "maybe" | "perhaps" | "possibly" | "probably");
    }
    // "Directly, sir" answers; it does not describe.
    adverb
        && before.is_empty()
        && parted_right
        && after.first().is_some_and(|word| {
            capitalized(doc.text(word.span)) && next != "i" || matches!(next, "madam" | "ma'am" | "miss" | "my" | "sir")
        })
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
    fn around_requires_complete_words_in_one_sentence() {
        let doc =
            Document::mechanical("t", "It rained. She knew, of course, that it stopped. He waited.", Format::Plain);
        let start = doc.source.find("of course").unwrap();
        let end = start + "of course".len();
        let (_, before, after) = around(&doc, Span::new(start, end)).unwrap();
        assert_eq!(before.last().unwrap().lower, "knew");
        assert_eq!(after.first().unwrap().lower, "that");
        assert!(around(&doc, Span::new(start + 1, end)).is_none());
        assert!(around(&doc, Span::new(start, end - 1)).is_none());
        assert!(around(&doc, Span::new(start, doc.source.len() - 1)).is_none());
    }

    #[test]
    fn removal_leaves_a_whole_sentence() {
        for (source, flagged, expected) in [
            ("The door was really heavy.", "really", "The door was heavy."),
            ("Suddenly, the door opened.", "Suddenly", "The door opened."),
            ("Just a moment, it rained.", "Just", "A moment, it rained."),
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
            ("She was really, really tired.", "really"),
            ("There was very little of it left.", "very"),
            ("I know the house fairly well.", "fairly"),
            ("The girl hadn't dressed warmly.", "warmly"),
            ("He nodded at me almost imperceptibly.", "imperceptibly"),
            ("He entered the dimly lit room.", "dimly"),
            ("It made their lives slightly better.", "slightly"),
            ("It brought no joy, just a shallow story.", "just"),
            ("“Directly, sir.”", "Directly"),
            ("He suddenly redoubled his efforts, and then as suddenly stopped.", "suddenly"),
        ] {
            assert_eq!(fixed(source, flagged), None, "{source}");
        }
    }
}
