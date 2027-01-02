use super::{Document, Paragraph, Span, VocabularyEntry};
use std::ops::{Bound, RangeBounds};

/// The paragraph-relative token representation is identical on native and WebAssembly targets.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Token {
    start: u32,
    pub(crate) sym: u32,
    len: u16,
}

const _: () = assert!(size_of::<Token>() == 12);

impl Token {
    fn relative(self, wide: &[Span]) -> Span {
        if self.len == u16::MAX {
            wide[self.start as usize]
        } else {
            let start = self.start as usize;
            Span::new(start, start + self.len as usize)
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Boundary {
    span: Span,
    pub(crate) first: u32,
    pub(crate) end: u32,
}

#[derive(Debug, Default)]
pub(crate) struct Tokens {
    pub(crate) words: Vec<Token>,
    pub(crate) sentences: Vec<Boundary>,
    // A sentinel length makes start an index here, so long unbroken words stay lossless.
    wide: Vec<Span>,
}

impl Tokens {
    pub(super) fn push(&mut self, span: Span, sym: u32) {
        let token = if span.len() < usize::from(u16::MAX)
            && let Ok(start) = u32::try_from(span.start)
        {
            Token { start, len: span.len() as u16, sym }
        } else {
            let start = u32::try_from(self.wide.len()).expect("too many oversized words");
            self.wide.push(span);
            Token { start, len: u16::MAX, sym }
        };
        self.words.push(token);
    }

    pub(super) fn finish_sentence(&mut self, span: Span) {
        let first = self.sentences.last().map_or(0, |s| s.end);
        let end = u32::try_from(self.words.len()).expect("too many words in paragraph");
        self.sentences.push(Boundary { span, first, end });
    }

    pub(crate) fn span(&self, word: usize) -> Span {
        self.words[word].relative(&self.wide)
    }

    pub(super) fn retained_bytes(&self) -> usize {
        size_of::<Self>()
            + 2 * size_of::<usize>()
            + self.words.capacity() * size_of::<Token>()
            + self.sentences.capacity() * size_of::<Boundary>()
            + self.wide.capacity() * size_of::<Span>()
    }
}

/// A document word with absolute UTF-8 offsets and its interned spelling.
#[derive(Clone, Copy, Debug)]
pub struct WordRef<'a> {
    pub span: Span,
    pub lower: &'a String,
    /// Document-local symbol. It may be reused after the last occurrence is removed.
    pub sym: u32,
}

/// A sentence projected from the paragraph's current offset.
#[derive(Clone, Copy, Debug)]
pub struct SentenceRef<'a> {
    pub span: Span,
    pub words: Words<'a>,
}

/// A borrowed view of a contiguous range of tokens. Slicing and iterating do not allocate.
#[derive(Clone, Copy)]
pub struct Words<'a> {
    tokens: &'a [Token],
    wide: &'a [Span],
    vocabulary: &'a [Option<VocabularyEntry>],
    offset: usize,
}

impl std::fmt::Debug for Words<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(*self).finish()
    }
}

impl<'a> Words<'a> {
    fn project(self, token: Token) -> WordRef<'a> {
        let span = token.relative(self.wide);
        WordRef {
            span: Span::new(self.offset + span.start, self.offset + span.end),
            lower: &self.vocabulary[token.sym as usize].as_ref().expect("active symbol").lower,
            sym: token.sym,
        }
    }

    pub(crate) fn symbols(self) -> impl ExactSizeIterator<Item = u32> + 'a {
        self.tokens.iter().map(|token| token.sym)
    }

    #[cfg(feature = "graph")]
    pub(crate) fn boundaries(self, base: usize) -> impl ExactSizeIterator<Item = [usize; 2]> + 'a {
        self.tokens.iter().map(move |token| {
            let span = token.relative(self.wide);
            [self.offset + span.start - base, self.offset + span.end - base]
        })
    }

    pub(crate) fn phrase_key(self, index: usize) -> &'a str {
        self.vocabulary[self.tokens[index].sym as usize].as_ref().expect("active symbol").phrase_key()
    }

    pub fn is_empty(self) -> bool {
        self.tokens.is_empty()
    }

    pub fn at(self, index: usize) -> WordRef<'a> {
        self.project(self.tokens[index])
    }

    pub fn get(self, index: usize) -> Option<WordRef<'a>> {
        self.tokens.get(index).map(|&t| self.project(t))
    }

    pub fn first(self) -> Option<WordRef<'a>> {
        self.get(0)
    }

    pub(crate) fn split_first(self) -> Option<(WordRef<'a>, Self)> {
        self.first().map(|word| (word, self.slice(1..)))
    }

    pub(crate) fn split_last(self) -> Option<(WordRef<'a>, Self)> {
        self.last().map(|word| (word, self.slice(..self.len() - 1)))
    }

    pub fn slice(self, range: impl RangeBounds<usize>) -> Self {
        let start = match range.start_bound() {
            Bound::Included(&i) => i,
            Bound::Excluded(&i) => i.checked_add(1).expect("word range start overflow"),
            Bound::Unbounded => 0,
        };
        let end = match range.end_bound() {
            Bound::Included(&i) => i.checked_add(1).expect("word range end overflow"),
            Bound::Excluded(&i) => i,
            Bound::Unbounded => self.len(),
        };
        Self { tokens: &self.tokens[start..end], ..self }
    }

    pub(crate) fn windows(self, size: usize) -> impl DoubleEndedIterator<Item = Self> + ExactSizeIterator {
        self.tokens.windows(size).map(move |tokens| Self { tokens, ..self })
    }

    pub(crate) fn partition_point(self, mut pred: impl FnMut(WordRef<'a>) -> bool) -> usize {
        self.tokens.partition_point(|&token| pred(self.project(token)))
    }
}

impl<'a> Iterator for Words<'a> {
    type Item = WordRef<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        let (&token, rest) = self.tokens.split_first()?;
        self.tokens = rest;
        Some(self.project(token))
    }

    fn last(self) -> Option<Self::Item> {
        self.tokens.last().map(|&t| self.project(t))
    }

    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.tokens = self.tokens.get(n..).unwrap_or_default();
        self.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.tokens.len(), Some(self.tokens.len()))
    }
}

impl DoubleEndedIterator for Words<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        let (&token, rest) = self.tokens.split_last()?;
        self.tokens = rest;
        Some(self.project(token))
    }
}

impl ExactSizeIterator for Words<'_> {}

impl<'a> IntoIterator for &Words<'a> {
    type Item = WordRef<'a>;
    type IntoIter = Words<'a>;
    fn into_iter(self) -> Self::IntoIter {
        *self
    }
}

impl Paragraph {
    pub fn word_count(&self) -> usize {
        self.tokens.words.len()
    }

    pub fn sentence_count(&self) -> usize {
        self.tokens.sentences.len()
    }

    pub fn sentence_partition_point(&self, mut test: impl FnMut(Span) -> bool) -> usize {
        self.tokens.sentences.partition_point(|s| test(s.span.shifted(self.span.start as isize)))
    }

    pub(crate) fn word_span(&self, index: usize) -> Span {
        self.tokens.span(index).shifted(self.span.start as isize)
    }
}

impl Document {
    pub fn words_in<'a>(&'a self, p: &'a Paragraph) -> Words<'a> {
        Words { tokens: &p.tokens.words, wide: &p.tokens.wide, offset: p.span.start, vocabulary: &self.entries }
    }

    pub fn sentence<'a>(&'a self, p: &'a Paragraph, index: usize) -> SentenceRef<'a> {
        let boundary = p.tokens.sentences[index];
        SentenceRef {
            span: boundary.span.shifted(p.span.start as isize),
            words: self.words_in(p).slice(boundary.first as usize..boundary.end as usize),
        }
    }

    pub fn sentences_in<'a>(
        &'a self,
        p: &'a Paragraph,
    ) -> impl DoubleEndedIterator<Item = SentenceRef<'a>> + ExactSizeIterator + Clone {
        (0..p.sentence_count()).map(move |i| self.sentence(p, i))
    }

    /// The sentence containing a byte of the source. Gaps between sentences return None.
    pub fn sentence_at(&self, byte: usize) -> Option<SentenceRef<'_>> {
        self.locate_sentence(byte).map(|(_, sentence)| sentence)
    }

    pub(crate) fn locate_sentence(&self, byte: usize) -> Option<(&Paragraph, SentenceRef<'_>)> {
        let p = self.paragraphs.get(self.paragraphs.partition_point(|p| p.span.end <= byte))?;
        let index = p.sentence_partition_point(|span| span.end <= byte);
        (index < p.sentence_count()).then(|| (p, self.sentence(p, index))).filter(|(_, s)| byte >= s.span.start)
    }

    pub fn sentences(&self) -> impl DoubleEndedIterator<Item = SentenceRef<'_>> + Clone {
        self.paragraphs.iter().flat_map(|p| self.sentences_in(p))
    }

    pub fn words(&self) -> impl DoubleEndedIterator<Item = WordRef<'_>> + Clone {
        self.paragraphs.iter().flat_map(|p| self.words_in(p))
    }
}
