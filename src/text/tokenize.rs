use unicode_segmentation::UnicodeSegmentation;

use super::normalize::fold;
use crate::document::Word;
use crate::span::Span;

const HYPHENS: [&str; 3] = ["-", "\u{2010}", "\u{2011}"];

/// Words within `span`, joining hyphenated compounds the way word processors count them.
pub fn words(text: &str, span: Span) -> Vec<Word> {
    words_cached(text, span, &mut Default::default())
}

pub(crate) fn words_cached<'a>(
    text: &'a str,
    span: Span,
    cache: &mut std::collections::HashMap<&'a str, std::sync::Arc<String>>,
) -> Vec<Word> {
    let slice = span.slice(text);
    let mut spans: Vec<Span> = Vec::new();
    for (i, w) in slice.unicode_word_indices() {
        if !w.chars().any(char::is_alphabetic) {
            continue;
        }
        // Plain-text manuscripts mark italics as _word_.
        let trimmed = w.trim_start_matches('_');
        let start = span.start + i + w.len() - trimmed.len();
        let end = start + trimmed.trim_end_matches('_').len();
        if let Some(last) = spans.last_mut()
            && HYPHENS.contains(&&text[last.end..start])
        {
            last.end = end;
            continue;
        }
        spans.push(Span::new(start, end));
    }
    spans
        .into_iter()
        .map(|s| {
            let lower = cache.entry(s.slice(text)).or_insert_with(|| std::sync::Arc::new(fold(s.slice(text)))).clone();
            Word { span: s, lower }
        })
        .collect()
}
