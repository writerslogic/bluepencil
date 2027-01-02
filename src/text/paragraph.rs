use schemars::JsonSchema;
use serde::Serialize;

use super::{sentence, tokenize};
use crate::document::{Document, Format, Paragraph};
use crate::span::Span;

/// Non-overlapping editor blocks. Starts are the bytes immediately after separator newlines.
///
/// # Errors
/// Returns an error for repeated, unordered, out-of-bounds or non-separator offsets.
pub fn editor_blocks(text: &str, starts: &[usize]) -> Result<Vec<Span>, &'static str> {
    validate_editor_starts(text, starts)?;
    Ok(block_spans(text, starts).collect())
}

pub(crate) fn validate_editor_starts(text: &str, starts: &[usize]) -> Result<(), &'static str> {
    let mut previous = 0;
    for &start in starts {
        if start <= previous || text.as_bytes().get(start - 1) != Some(&b'\n') {
            return Err("invalid editor block start");
        }
        previous = start;
    }
    Ok(())
}

fn block_spans<'a>(text: &'a str, starts: &'a [usize]) -> impl Iterator<Item = Span> + 'a {
    let mut from = 0;
    starts.iter().map(|start| start - 1).chain([text.len()]).map(move |end| {
        let span = Span::new(from, end);
        from = end + 1;
        span
    })
}

fn block_content(text: &str, span: Span) -> Span {
    let content = span.slice(text).trim_start();
    let start = span.end - content.len();
    Span::new(start, start + content.trim_end().len())
}

pub(crate) fn split_blocks(text: &str, starts: &[usize]) -> Vec<Paragraph> {
    block_spans(text, starts)
        .map(|span| block_content(text, span))
        .filter(|span| !span.is_empty())
        .map(Paragraph::unsegmented)
        .collect()
}

/// Editor quotation interiors within one block. Open quotations extend to the block's end.
pub fn editor_dialogue_spans(text: &str) -> impl Iterator<Item = Span> + '_ {
    quoted_spans(text, false)
}

/// Lens quotation interiors, including multiline dialogue and paired single quotes.
pub fn lens_dialogue_spans(text: &str) -> impl Iterator<Item = Span> + '_ {
    quoted_spans(text, true)
}

fn quoted_spans(text: &str, lens: bool) -> impl Iterator<Item = Span> + '_ {
    let mut at = 0;
    let mut exhausted = Vec::new();
    std::iter::from_fn(move || {
        while let Some(open) = text[at..].chars().next() {
            at += open.len_utf8();
            let closers = match open {
                '"' => "\"",
                '“' => "”",
                '«' => "»",
                '「' => "」",
                '『' => "』",
                '‘' if lens => "’",
                '„' if lens => "“”",
                '‹' if lens => "›",
                _ => continue,
            };
            if exhausted.contains(&closers) {
                continue;
            }
            let body = &text[at..];
            let close = body.char_indices().find(|&(i, c)| {
                closers.contains(c)
                    && !(c == '’'
                        && body[..i].ends_with(char::is_alphabetic)
                        && body[i + c.len_utf8()..].starts_with(char::is_alphabetic))
            });
            if let Some((len, mark)) = close {
                let span = Span::new(at, at + len);
                at = span.end + mark.len_utf8();
                return Some(span);
            }
            if !lens || open == '“' {
                let span = Span::new(at, text.len());
                at = text.len();
                return Some(span);
            }
            exhausted.push(closers);
        }
        None
    })
}

/// Editor counts use local quote interiors and do not depend on speaker evidence.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct EditorCounts {
    pub words: usize,
    pub sentences: usize,
    pub paragraphs: usize,
    pub dialogue_words: usize,
}

impl EditorCounts {
    /// Measure a single block, preserving hard line breaks within it.
    pub fn of(block: &str) -> Self {
        if block.trim().is_empty() {
            return Self::default();
        }
        Self::with_sentences(block, sentence::editor_spans(block).count())
    }

    fn with_sentences(block: &str, sentences: usize) -> Self {
        let mut counts = Self { paragraphs: 1, sentences, ..Self::default() };
        let mut dialogue = editor_dialogue_spans(block).filter(|span| !span.is_empty()).peekable();
        for word in tokenize::editor_words(block) {
            counts.words += 1;
            while dialogue.next_if(|span| span.end <= word.start).is_some() {}
            counts.dialogue_words += usize::from(dialogue.peek().is_some_and(|span| span.start < word.end));
        }
        counts
    }

    /// Combine counts from independent blocks.
    pub fn merge(self, other: Self) -> Self {
        Self {
            words: self.words + other.words,
            sentences: self.sentences + other.sentences,
            paragraphs: self.paragraphs + other.paragraphs,
            dialogue_words: self.dialogue_words + other.dialogue_words,
        }
    }
}

/// Editor statistics on projected prose, including blocks without lexical words.
pub fn editor_counts(doc: &Document) -> EditorCounts {
    *doc.editor_counts.get_or_init(|| count_editor_blocks(doc))
}

fn count_editor_blocks(doc: &Document) -> EditorCounts {
    if let Some(starts) = doc.editor_breaks() {
        let mut paragraphs = doc.paragraphs.iter().peekable();
        let blocks = block_spans(&doc.prose, starts).map(|span| {
            let block = span.slice(&doc.prose);
            let content = block_content(&doc.prose, span);
            while paragraphs.next_if(|p| p.span.end <= content.start).is_some() {}
            if let Some(p) = paragraphs.next_if(|p| p.span == content) {
                *p.editor.get_or_init(|| EditorCounts::with_sentences(block, p.editor_sentences))
            } else {
                EditorCounts::of(block)
            }
        });
        return blocks.fold(EditorCounts::default(), EditorCounts::merge);
    }
    let count = |text: &str| {
        if doc.format == Format::Plain {
            text.split('\n').map(EditorCounts::of).fold(EditorCounts::default(), EditorCounts::merge)
        } else {
            EditorCounts::of(text)
        }
    };
    let mut total = EditorCounts::default();
    let mut from = 0;
    for p in &doc.paragraphs {
        total = total.merge(count(&doc.prose[from..p.span.start]));
        total = total.merge(*p.editor.get_or_init(|| count(p.span.slice(&doc.prose))));
        from = p.span.end;
    }
    total.merge(count(&doc.prose[from..]))
}

/// Splits on blank lines and on forced `breaks` (such as list items).
pub fn split(text: &str, breaks: &[usize]) -> Vec<Paragraph> {
    let mut out = Vec::new();
    let mut current: Option<Span> = None;
    let mut offset = 0;
    let flush = |cur: &mut Option<Span>, out: &mut Vec<Paragraph>| {
        if let Some(s) = cur.take() {
            out.push(Paragraph::unsegmented(s));
        }
    };

    for line in text.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        if line.trim().is_empty() {
            flush(&mut current, &mut out);
            continue;
        }
        let within = &breaks[breaks.partition_point(|&b| b < start)..breaks.partition_point(|&b| b < offset)];
        for (i, piece) in std::iter::once(start).chain(within.iter().copied()).enumerate() {
            if i > 0 {
                flush(&mut current, &mut out);
            }
            let text = &text[piece..within.get(i).copied().unwrap_or(offset)];
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lead = piece + (text.len() - text.trim_start().len());
            let tail = lead + trimmed.len();
            match current.as_mut() {
                Some(s) => s.end = tail,
                None => current = Some(Span::new(lead, tail)),
            }
        }
    }
    flush(&mut current, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_blocks_reject_invalid_boundaries_and_preserve_hard_breaks() {
        let text = "é\n\nx";
        assert_eq!(editor_blocks(text, &[3, 4]).unwrap(), [Span::new(0, 2), Span::new(3, 3), Span::new(4, 5)]);
        for bad in [[0, 3], [1, 3], [2, 3], [3, 3], [4, 3], [3, 5], [3, usize::MAX]] {
            assert!(editor_blocks(text, &bad).is_err());
        }
        let text = "Wait\nwhat\nNow go.";
        let counts = editor_blocks(text, &[10])
            .unwrap()
            .into_iter()
            .map(|span| EditorCounts::of(span.slice(text)))
            .fold(EditorCounts::default(), EditorCounts::merge);
        assert_eq!(counts, EditorCounts { words: 4, sentences: 2, paragraphs: 2, dialogue_words: 0 });
    }

    #[test]
    fn editor_counts_include_nonlexical_blocks_and_local_quotes() {
        let doc = Document::mechanical("test", "123\n\n他说「走吧。」然后走了！\n\n😀", Format::Plain);
        assert_eq!(editor_counts(&doc), EditorCounts { words: 10, sentences: 3, paragraphs: 3, dialogue_words: 2 });
        let text = "‘Don’t,’ she said. „Yes“ “Still here";
        let quotes: Vec<_> = lens_dialogue_spans(text).map(|s| s.slice(text)).collect();
        assert_eq!(quotes, ["Don’t,", "Yes", "Still here"]);
    }
}
