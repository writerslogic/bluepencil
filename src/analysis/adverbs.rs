use super::Finding;
use crate::document::Document;
use crate::lexicon::Lexicons;

/// `-ly` adverbs, skipping common adjectives and nouns that share the ending.
pub fn find(doc: &Document, lex: &Lexicons) -> Vec<Finding> {
    super::style::find(doc, lex, &[crate::Diagnostic::Adverbs])
}
