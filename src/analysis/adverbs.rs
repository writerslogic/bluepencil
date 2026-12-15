use super::Finding;
use crate::document::Document;
use crate::lexicon::Lexicons;

/// `-ly` adverbs of manner and degree, skipping common adjectives and nouns that share the ending.
pub fn find(doc: &Document, lex: &Lexicons) -> Vec<Finding> {
    super::style::find(doc, lex, &[crate::Diagnostic::Adverbs])
}

/// Adverbs that say when, how often, or how sure, or that join two sentences. Cutting one changes
/// what the sentence claims, and the verb cannot carry it instead.
pub(crate) fn places_the_claim(word: &str) -> bool {
    matches!(
        word,
        // When
        "currently" | "eventually" | "finally" | "formerly" | "initially" | "lately" | "originally" | "presently"
            | "previously" | "recently" | "shortly" | "subsequently" | "ultimately"
            // How often
            | "annually" | "continually" | "frequently" | "generally" | "invariably" | "normally" | "occasionally"
            | "rarely" | "repeatedly" | "usually"
            // How sure, or how the writer takes it
            | "admittedly" | "allegedly" | "apparently" | "certainly" | "evidently" | "fortunately" | "luckily"
            | "naturally" | "obviously" | "possibly" | "presumably" | "probably" | "supposedly" | "surely"
            | "undoubtedly" | "unfortunately"
            // Joining
            | "accordingly" | "consequently" | "firstly" | "lastly" | "namely" | "respectively" | "secondly"
            | "similarly" | "thirdly"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_adverbs_of_manner_and_degree_are_reported() {
        let text = "Presently he left. He certainly ran quickly, and usually he was utterly lost. He met Ernest Lilly.";
        let doc = Document::parse("t", text, crate::Format::Plain);
        let found: Vec<_> = find(&doc, &Lexicons::default()).into_iter().map(|finding| finding.message).collect();
        assert_eq!(found, ["quickly", "utterly"]);
    }
}
