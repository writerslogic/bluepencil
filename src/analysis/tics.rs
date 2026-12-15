use super::Finding;
use crate::document::Document;
use crate::lexicon::Lexicons;

pub fn find(doc: &Document, lex: &Lexicons) -> Vec<Finding> {
    super::style::find(doc, lex, &[crate::Diagnostic::Tics])
}
