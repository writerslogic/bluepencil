use super::Finding;
use crate::document::{Document, Word};
use crate::engine::Diagnostic;
use crate::lexicon::Lexicons;

pub fn find(doc: &Document, lex: &Lexicons) -> Vec<Finding> {
    super::style::find(doc, lex, &[Diagnostic::Cliches])
}

pub(crate) fn literal_food_phrase(words: &[Word], at: usize, phrase: &[String]) -> bool {
    if phrase != ["a", "piece", "of", "cake"] && phrase != ["piece", "of", "cake"] {
        return false;
    }
    let before = &words[..at];
    let before =
        if before.last().is_some_and(|word| word.lower.as_str() == "a") { &before[..before.len() - 1] } else { before };
    let Some(previous) = before.last() else { return false };
    matches!(previous.lower.as_str(), "ate" | "baked" | "chewed" | "cut" | "devoured" | "offered" | "served" | "sliced")
}

#[cfg(test)]
mod tests {
    use super::find;
    use crate::{Document, Format, Lexicons};

    #[test]
    fn flags_the_british_spelling_the_same_as_the_american_one() {
        let lex = Lexicons::default();
        let doc = Document::parse(
            "test.md".to_string(),
            "Every fiber of her being screamed. Every fibre of his being ached.".to_string(),
            Format::Markdown,
        );
        let findings = find(&doc, &lex);
        assert!(findings.iter().any(|f| f.message == "every fiber of her being"));
        assert!(findings.iter().any(|f| f.message == "every fibre of his being"));
    }
}
