use std::collections::{HashMap, HashSet};

use schemars::JsonSchema;
use serde::Serialize;

use crate::document::Document;
use crate::lexicon::{Lexicons, WordSet};
use crate::span::Span;
use crate::text::lemma::stem;

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Echo {
    pub word: String,
    pub first: Span,
    pub second: Span,
    pub distance: usize,
}

/// Words that are always capitalized except at the start of a sentence (names, places).
pub fn proper_nouns(doc: &Document) -> HashSet<&str> {
    #[cfg(feature = "graph")]
    {
        doc.names.iter().map(String::as_str).collect()
    }
    #[cfg(not(feature = "graph"))]
    {
        let _ = doc;
        HashSet::new()
    }
}

/// A content word reappearing within `window` words of its previous use.
pub fn echoes(
    doc: &Document,
    lex: &Lexicons,
    window: usize,
    min_length: usize,
    ignore: &WordSet,
    include_names: bool,
) -> Vec<Echo> {
    let names = if include_names { HashSet::new() } else { proper_nouns(doc) };
    let mut last: HashMap<String, (usize, Span)> = HashMap::new();
    let mut out = Vec::new();
    for (i, w) in doc.words().enumerate() {
        if w.lower.chars().count() < min_length
            || lex.stopwords.contains(&w.lower)
            || ignore.contains(&w.lower)
            || names.contains(w.lower.as_str())
        {
            continue;
        }
        let key = stem(&w.lower);
        if let Some(&(j, span)) = last.get(&key)
            && i - j <= window
        {
            out.push(Echo { word: key.clone(), first: span, second: w.span, distance: i - j });
        }
        last.insert(key, (i, w.span));
    }
    out
}
