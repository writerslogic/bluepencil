use std::ops::Range;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Half-open byte range `start..end` into a document's source text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub const fn new(start: usize, end: usize) -> Self {
        debug_assert!(start <= end);
        Self { start, end }
    }

    pub const fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    pub const fn is_empty(&self) -> bool {
        self.start >= self.end
    }

    pub const fn contains(&self, other: Span) -> bool {
        self.start <= other.start && other.end <= self.end
    }

    pub const fn range(&self) -> Range<usize> {
        self.start..self.end
    }

    pub(crate) fn shifted(self, delta: isize) -> Self {
        Self::new(self.start.wrapping_add_signed(delta), self.end.wrapping_add_signed(delta))
    }

    /// Returns `None` if the span is out of bounds or splits a UTF-8 character.
    pub fn get<'a>(&self, text: &'a str) -> Option<&'a str> {
        text.get(self.range())
    }

    /// # Panics
    ///
    /// Panics if the span is out of bounds or splits a UTF-8 character.
    pub fn slice<'a>(&self, text: &'a str) -> &'a str {
        &text[self.range()]
    }
}

impl From<Range<usize>> for Span {
    fn from(range: Range<usize>) -> Self {
        Self::new(range.start, range.end)
    }
}

impl From<Span> for Range<usize> {
    fn from(span: Span) -> Self {
        span.range()
    }
}
