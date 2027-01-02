#[cfg(feature = "imports")]
pub mod docx;
mod fountain;
mod frontmatter;
mod html;
mod latex;
mod markdown;
mod plaintext;
mod splice;

use crate::document::{Format, Heading};
use crate::span::Span;

#[derive(Default)]
pub struct Parsed {
    pub prose: String,
    pub headings: Vec<Heading>,
    /// Offsets where a new paragraph must start even without a blank line (list items).
    pub breaks: Vec<usize>,
    /// Formats with explicit dialogue structure report it; otherwise quotes are scanned.
    pub dialogue: Option<Vec<Span>>,
    pub(crate) block_quotes: Vec<Span>,
}

pub fn parse(source: &str, format: Format) -> Parsed {
    match format {
        Format::Plain => plaintext::parse(source),
        Format::Markdown => markdown::parse(source),
        Format::Fountain => fountain::parse(source),
        Format::Html => html::parse(source),
        Format::Latex => latex::parse(source),
    }
}

/// Byte buffer that masks markup while preserving offsets and newlines.
struct Mask(Vec<u8>);

impl Mask {
    fn new(source: &str) -> Self {
        Self(source.as_bytes().to_vec())
    }

    fn blank(&mut self, start: usize, end: usize) {
        for b in &mut self.0[start..end] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    }

    fn finish(self) -> String {
        String::from_utf8(self.0).expect("masking preserves UTF-8")
    }
}

/// Finds the next `pattern` at or after a point that never moves back, so that text full of
/// unclosed markup is scanned once and not once per opening.
struct Ahead<'a> {
    text: &'a str,
    pattern: &'a str,
    /// The last match, or the end of the text when there is none. `None` before the first search.
    next: Option<usize>,
}

impl<'a> Ahead<'a> {
    fn new(text: &'a str, pattern: &'a str) -> Self {
        Self { text, pattern, next: None }
    }

    fn find(&mut self, from: usize) -> Option<usize> {
        let next = match self.next {
            Some(next) if next >= from => next,
            _ => self.text[from..].find(self.pattern).map_or(self.text.len(), |i| from + i),
        };
        self.next = Some(next);
        (next < self.text.len()).then_some(next)
    }
}

/// Iterates lines as (start offset, content without line ending).
fn lines(source: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut offset = 0;
    source.split_inclusive('\n').map(move |line| {
        let start = offset;
        offset += line.len();
        (start, line.trim_end_matches(['\n', '\r']))
    })
}
