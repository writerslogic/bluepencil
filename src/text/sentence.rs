use super::abbreviations::is_abbreviation;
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
    split_cached(text, para, &mut Default::default())
}

pub(crate) fn split_cached<'a>(
    text: &'a str,
    para: Span,
    cache: &mut std::collections::HashMap<&'a str, std::sync::Arc<String>>,
) -> Vec<Sentence> {
    let s = para.slice(text);
    let mut chars = s.char_indices().peekable();
    let mut sentences = Vec::new();
    let mut start = 0;
    let mut push = |a, b| {
        let piece: &str = &s[a..b];
        let lead = piece.len() - piece.trim_start().len();
        let span = Span::new(para.start + a + lead, para.start + a + piece.trim_end().len());
        let words = tokenize::words_cached(text, span, cache);
        if !words.is_empty() {
            sentences.push(Sentence { span, words });
        }
    };

    while let Some((position, c)) = chars.next() {
        if !is_terminal(c) {
            continue;
        }
        let after_terminal = chars.peek().copied();
        while chars.next_if(|&(_, next)| is_terminal(next)).is_some() {}
        while chars.next_if(|&(_, next)| is_closer(next)).is_some() {}
        let Some(&(end, next)) = chars.peek() else { break };
        if !next.is_whitespace() {
            continue;
        }
        while chars.next_if(|&(_, next)| next.is_whitespace()).is_some() {}
        let Some(&(next_start, next)) = chars.peek() else { break };
        let capital = next.is_uppercase() || next.is_ascii_digit() || is_opener(next);
        let abbreviated = c == '.'
            && after_terminal.is_some_and(|(after, _)| after == end)
            && is_abbreviation(token_before(s, position));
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
