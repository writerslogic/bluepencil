use super::Parsed;
use crate::document::Heading;
use crate::span::Span;
use crate::text::normalize::PADS;

/// Builds prose of exactly the source's length from text that is kept and markup that is dropped,
/// so every offset in the prose is the offset in the source.
#[derive(Default)]
pub(super) struct Splice {
    out: String,
    gap: usize,
    spaced: bool,
    starts_paragraph: bool,
    pub headings: Vec<Heading>,
    pub block_quotes: Vec<Span>,
    breaks: Vec<usize>,
}

impl Splice {
    /// The source offset reached so far.
    pub fn at(&self) -> usize {
        self.out.len() + self.gap
    }

    /// Drops `bytes` of markup that may sit inside a word.
    pub fn drop(&mut self, bytes: usize) {
        self.gap += bytes;
    }

    /// Drops `bytes` of markup that separates words.
    pub fn space(&mut self, bytes: usize) {
        self.gap += bytes;
        self.spaced = true;
    }

    /// Drops `bytes` of markup that ends a paragraph.
    pub fn block(&mut self, bytes: usize) {
        self.space(bytes);
        self.starts_paragraph = true;
    }

    pub fn text(&mut self, text: &str) {
        let Some(next) = text.chars().next() else { return };
        self.fill(Some(next));
        if self.starts_paragraph
            && let Some(at) = text.find(|c: char| !c.is_whitespace())
        {
            self.breaks.push(self.out.len() + at);
            self.starts_paragraph = false;
        }
        self.out.push_str(text);
    }

    /// Writes `text` for `bytes` of source, which must be at least as long.
    pub fn replace(&mut self, bytes: usize, text: &str) {
        self.text(text);
        self.drop(bytes - text.len());
    }

    /// Spaces would split a word or part a quotation mark from it, so a gap with text on both sides
    /// is filled with invisible characters instead. One byte is too short for any of them.
    fn fill(&mut self, next: Option<char>) {
        let gap = std::mem::take(&mut self.gap);
        let spaced = std::mem::take(&mut self.spaced);
        let outside = |c: Option<char>| c.is_none_or(char::is_whitespace);
        if spaced || gap < 2 || outside(self.out.chars().next_back()) || outside(next) {
            self.out.extend(std::iter::repeat_n(' ', gap));
            return;
        }
        let [two, three] = PADS;
        if gap % 2 == 1 {
            self.out.push(three);
        }
        self.out.extend(std::iter::repeat_n(two, (gap - gap % 2 * three.len_utf8()) / two.len_utf8()));
    }

    pub fn finish(mut self) -> Parsed {
        self.fill(None);
        Parsed {
            prose: self.out,
            headings: self.headings,
            breaks: self.breaks,
            dialogue: None,
            block_quotes: self.block_quotes,
        }
    }
}

/// Text with its whitespace collapsed and its padding removed.
pub(super) fn title(prose: &str) -> String {
    prose.replace(PADS, "").split_whitespace().collect::<Vec<_>>().join(" ")
}
