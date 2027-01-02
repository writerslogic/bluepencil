pub mod chart;
pub mod html;
pub mod human;
pub mod json;
pub mod table;

use std::io::{self, Write};

use anyhow::Context as _;
use bluepencil::text::normalize::visible;
use bluepencil::{Document, Finding, Span};
use schemars::JsonSchema;
use serde::Serialize;

pub fn write_stdout(write: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> anyhow::Result<()> {
    let mut out = io::stdout().lock();
    match write(&mut out).and_then(|()| out.flush()) {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        result => result.context("writing stdout"),
    }
}

#[derive(Serialize, JsonSchema)]
pub struct Located {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub end_line: usize,
    pub end_column: usize,
    pub rule: &'static str,
    pub message: String,
    pub text: String,
    /// How many findings like this one, in a hundred, an editor would mark. Present only in `review`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence: Option<u8>,
    /// Present only with `--explain`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<crate::explain::Note>,
}

pub fn locate(doc: &Document, f: &Finding) -> Located {
    let start = doc.position(f.span.start);
    let end = doc.position(f.span.end);
    Located {
        file: doc.name.clone(),
        line: start.line,
        column: start.column,
        end_line: end.line,
        end_column: end.column,
        rule: f.rule,
        message: f.message.clone(),
        text: doc.text(f.span).to_string(),
        confidence: None,
        note: None,
    }
}

pub fn location(doc: &Document, span: Span) -> String {
    let p = doc.position(span.start);
    format!("{}:{}:{}", doc.name, p.line, p.column)
}

/// Single-line excerpt of `span`, truncated in the middle when long.
pub fn excerpt(doc: &Document, span: Span, max: usize) -> String {
    let flat = visible(span.slice(&doc.prose)).split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    if chars.len() <= max {
        return flat;
    }
    let half = max.saturating_sub(3) / 2;
    let head: String = chars[..half].iter().collect();
    let tail: String = chars[chars.len() - half..].iter().collect();
    // Cut between words, unless a single word fills the half.
    let head = head.rsplit_once(' ').map_or(head.as_str(), |(whole, _)| whole);
    let tail = tail.split_once(' ').map_or(tail.as_str(), |(_, whole)| whole);
    format!("{head} … {tail}")
}

/// The words of `span` around `focus` that fit in about `max` bytes, so a long sentence is
/// shortened without losing what the reader is meant to look at.
pub fn excerpt_around(doc: &Document, span: Span, focus: Span, max: usize) -> String {
    let text = span.slice(&doc.prose);
    let base = text.as_ptr() as usize;
    let words: Vec<(usize, &str)> =
        text.split_whitespace().map(|word| (span.start + word.as_ptr() as usize - base, word)).collect();
    let mut from = words.partition_point(|(at, word)| at + word.len() <= focus.start).min(words.len().max(1) - 1);
    let mut to = from;
    let mut length = 0;
    loop {
        let after = words.get(to).map(|&(at, word)| (word.len() + 1, at < focus.end));
        let before = from.checked_sub(1).map(|at| words[at].1.len() + 1);
        let left = match (before, after) {
            (_, Some((_, true))) | (None, Some(_)) => false,
            (Some(_), None) => true,
            (Some(_), Some(_)) => (to - from) % 2 == 1,
            (None, None) => break,
        };
        let cost = if left { before } else { after.map(|(cost, _)| cost) }.unwrap_or_default();
        if length > 0 && length + cost > max {
            break;
        }
        length += cost;
        if left { from -= 1 } else { to += 1 }
    }
    let shown: Vec<&str> = words[from..to].iter().map(|(_, word)| *word).collect();
    let (open, close) = (if from > 0 { "… " } else { "" }, if to < words.len() { " …" } else { "" });
    format!("{open}{}{close}", visible(&shown.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bluepencil::Format;

    #[test]
    fn a_shortened_sentence_keeps_the_finding_and_whole_words() {
        let text = "One of the candles on the mantel was blown out, and the little machine was seen as a ghost.";
        let doc = Document::parse("t.md".to_owned(), text.to_owned(), Format::Markdown);
        let all = Span::new(0, text.len());
        let at = text.find("was seen").unwrap();
        let focus = Span::new(at, at + 8);
        assert_eq!(excerpt_around(&doc, all, focus, 200), text);
        assert_eq!(excerpt_around(&doc, all, focus, 30), "… little machine was seen as a …");
        assert_eq!(excerpt_around(&doc, all, all, 20), "One of the candles …");
        for max in 0..text.len() {
            let short = excerpt(&doc, all, max.max(20));
            assert!(short.split(" … ").all(|part| format!(" {text} ").contains(&format!(" {part} "))), "{short}");
            assert!(excerpt_around(&doc, all, focus, max).contains("was"));
        }
    }
}
