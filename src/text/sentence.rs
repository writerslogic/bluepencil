use std::sync::Arc;

use super::abbreviations::is_abbreviation;
use super::normalize::fold;
use super::tokenize;
use crate::document::Sentence;
use crate::span::Span;

fn is_terminal(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…' | '‽')
}

fn is_closer(c: char) -> bool {
    matches!(c, '"' | '\'' | '”' | '’' | ')' | ']' | '»' | '*' | '_')
}

fn is_opener(c: char) -> bool {
    matches!(c, '"' | '\'' | '“' | '‘' | '(' | '[' | '«' | '¿' | '¡')
}

/// Splits a paragraph into sentences.
///
/// A boundary needs terminal punctuation, optional closing quotes, whitespace, and then a
/// capital, digit, or opening quote. Lowercase continuations (`"Why?" she asked.`) and
/// abbreviations (`Mr.`, `U.S.`, initials) do not end a sentence.
pub fn split(text: &str, para: Span) -> Vec<Sentence> {
    split_with(text, para, |span, _| Arc::new(fold(span.slice(text))))
}

/// `split`, with the folded text of each word from `fold`, as in [`tokenize::words_with`].
pub(crate) fn split_with(text: &str, para: Span, mut fold: impl FnMut(Span, usize) -> Arc<String>) -> Vec<Sentence> {
    let s = para.slice(text);
    let mut sentences = Vec::new();
    let mut spans = Vec::new();
    let mut start = 0;
    let mut push = |a, b| {
        let piece: &str = &s[a..b];
        let lead = piece.len() - piece.trim_start().len();
        let span = Span::new(para.start + a + lead, para.start + a + piece.trim_end().len());
        let words = tokenize::words_with(text, span, &mut spans, &mut fold);
        if !words.is_empty() {
            sentences.push(Sentence { span, words });
        }
    };

    let mut from = 0;
    while let Some((position, c)) = super::find(s, from, |b| matches!(b, b'.' | b'!' | b'?' | 0xE2), is_terminal) {
        let after = position + c.len_utf8();
        let rest = s[after..].trim_start_matches(is_terminal).trim_start_matches(is_closer);
        let end = s.len() - rest.len();
        let following = rest.trim_start();
        let next_start = s.len() - following.len();
        let Some(next) = following.chars().next() else { break };
        from = next_start;
        if next_start == end {
            continue;
        }
        let capital = next.is_uppercase() || next.is_ascii_digit() || is_opener(next);
        let abbreviated = c == '.' && after == end && is_abbreviation(token_before(s, position));
        if capital && !abbreviated {
            push(start, end);
            start = next_start;
        }
    }
    push(start, s.len());
    sentences
}

fn token_before(s: &str, pos: usize) -> &str {
    let head = &s[..pos];
    let from = head.rfind(char::is_whitespace).map_or(0, |i| i + head[i..].chars().next().map_or(1, char::len_utf8));
    &head[from..]
}
