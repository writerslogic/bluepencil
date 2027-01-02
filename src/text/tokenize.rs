use std::sync::Arc;

use unicode_segmentation::UnicodeSegmentation;

use super::normalize::{PADS, fold, is_bidi_control};
use crate::document::Word;
use crate::span::Span;

/// Han characters, kana and iteration marks counted individually by the editor.
pub fn is_cjk_letter(c: char) -> bool {
    matches!(
        c as u32,
        0x3005..=0x3007
            | 0x3040..=0x30FF
            | 0x31F0..=0x31FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0xFF66..=0xFF9F
            | 0x20000..=0x2FA1F
    )
}

fn editor_separator(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c as u32,
            0x3001..=0x3004
                | 0x3008..=0x3020
                | 0x3030
                | 0x303D..=0x303F
                | 0xFF01..=0xFF0F
                | 0xFF1A..=0xFF20
                | 0xFF3B..=0xFF40
                | 0xFF5B..=0xFF65
        )
}

/// Editor statistics count each CJK letter and each remaining whitespace-delimited run.
pub fn editor_words(text: &str) -> impl Iterator<Item = Span> + '_ {
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        let (start, first) = chars.find(|&(_, c)| !editor_separator(c) && !PADS.contains(&c))?;
        if is_cjk_letter(first) {
            return Some(Span::new(start, start + first.len_utf8()));
        }
        while chars.next_if(|&(_, c)| !editor_separator(c) && !is_cjk_letter(c)).is_some() {}
        let end = chars.peek().map_or(text.len(), |&(end, _)| end);
        Some(Span::new(start, start + text[start..end].trim_end_matches(PADS).len()))
    })
}

/// Unicode word boundaries for lexical statistics, including numbers and splitting compounds.
pub fn unicode_words(text: &str) -> impl Iterator<Item = Span> + '_ {
    text.split_word_bound_indices()
        .filter(|(_, word)| word.chars().any(char::is_alphanumeric))
        .map(|(start, word)| Span::new(start, start + word.len()))
}

pub(crate) fn runs(text: &str, inside: impl Fn(char) -> bool) -> impl Iterator<Item = Span> {
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        let (start, first) = chars.find(|&(_, c)| inside(c))?;
        let mut end = start + first.len_utf8();
        while let Some((at, c)) = chars.next_if(|&(_, c)| inside(c) || PADS.contains(&c)) {
            if !PADS.contains(&c) {
                end = at + c.len_utf8();
            }
        }
        Some(Span::new(start, end))
    })
}

/// Alphabetic words used by Lens readability, preserving apostrophes, accents and joiners.
pub fn alphabetic_words(text: &str) -> impl Iterator<Item = Span> + '_ {
    let quotes = ['\'', '‘', '’'];
    runs(text, move |c| {
        c.is_alphabetic()
            || quotes.contains(&c)
            || matches!(c, '\u{0300}'..='\u{036F}' | '\u{093C}' | '\u{094D}' | '\u{200C}' | '\u{200D}')
    })
    .filter_map(move |span| {
        let word = span.slice(text).trim_start_matches(quotes);
        let start = span.end - word.len();
        let word = word.trim_end_matches(quotes);
        word.chars().any(char::is_alphabetic).then(|| Span::new(start, start + word.len()))
    })
}

#[derive(Debug, Clone)]
pub(crate) struct AlphabeticRanges {
    // Each pair stores the byte gap and word length. A zero length consumes the next absolute span.
    packed: Box<[[u8; 2]]>,
    wide: Vec<Span>,
}

impl AlphabeticRanges {
    pub(crate) fn new(text: &str, estimate: usize) -> Self {
        let mut packed = Vec::with_capacity(estimate);
        let mut wide = Vec::new();
        let mut end = 0;
        for span in alphabetic_words(text) {
            let entry = match (u8::try_from(span.start - end), u8::try_from(span.len())) {
                (Ok(gap), Ok(len)) => [gap, len],
                _ => {
                    wide.push(span);
                    [0, 0]
                }
            };
            packed.push(entry);
            end = span.end;
        }
        Self { packed: packed.into_boxed_slice(), wide }
    }

    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = Span> + '_ {
        let mut wide = self.wide.iter();
        let mut end = 0;
        self.packed.iter().map(move |&[gap, len]| {
            let span = if len == 0 {
                *wide.next().expect("missing wide alphabetic span")
            } else {
                let start = end + usize::from(gap);
                Span::new(start, start + usize::from(len))
            };
            end = span.end;
            span
        })
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        size_of_val(&*self.packed) + self.wide.capacity() * size_of::<Span>()
    }
}

/// Words within `span`, joining hyphenated compounds the way word processors count them.
pub fn words(text: &str, span: Span) -> Vec<Word> {
    let mut spans = Vec::new();
    word_spans(text, span, &mut spans);
    spans.into_iter().map(|span| Word { span, lower: Arc::new(fold(span.slice(text))) }).collect()
}

pub(crate) fn word_spans(text: &str, span: Span, spans: &mut Vec<Span>) {
    spans.clear();
    let slice = span.slice(text);
    let add = |spans: &mut Vec<Span>, start: usize, end: usize| {
        // Plain-text manuscripts mark italics as _word_.
        let word = &slice[start..end];
        // Bidi controls are Format characters, which UAX 29 attaches to the word before them.
        let edge = |c: char| c == '_' || is_bidi_control(c);
        let trimmed = word.trim_start_matches(edge);
        let start = span.start + end - trimmed.len();
        let end = start + trimmed.trim_end_matches(edge).len();
        if let Some(last) = spans.last_mut()
            && matches!(&text[last.end..start], "-" | "\u{2010}" | "\u{2011}" | "\u{5BE}")
        {
            last.end = end;
        } else {
            spans.push(Span::new(start, end));
        }
    };
    if common_words(slice, |start, end| add(spans, start, end)).is_none() {
        spans.clear();
        for (at, word) in slice.unicode_word_indices().filter(|(_, word)| word.chars().any(char::is_alphabetic)) {
            add(spans, at, at + word.len());
        }
    }
}

/// What a character does in the word rules of Unicode Standard Annex 29.
#[derive(Clone, Copy, PartialEq)]
enum Class {
    Letter,
    Digit,
    Underscore,
    JoinsLetters,
    JoinsDigits,
    JoinsEither,
    Other,
}

impl Class {
    const ASCII: [Self; 128] = {
        let mut classes = [Self::Other; 128];
        let mut c = 0;
        while c < 128 {
            classes[c] = match c as u8 {
                b'a'..=b'z' | b'A'..=b'Z' => Self::Letter,
                b'0'..=b'9' => Self::Digit,
                b'_' => Self::Underscore,
                b':' => Self::JoinsLetters,
                b',' | b';' => Self::JoinsDigits,
                b'.' | b'\'' => Self::JoinsEither,
                _ => Self::Other,
            };
            c += 1;
        }
        classes
    };

    /// The class and length of the character at `at`, or `None` for one that prose rarely holds.
    #[inline]
    fn at(text: &str, at: usize) -> Option<(Self, usize)> {
        let byte = text.as_bytes()[at];
        if byte.is_ascii() { Some((Self::ASCII[byte as usize], 1)) } else { Self::beyond_ascii(text, at) }
    }

    fn beyond_ascii(text: &str, at: usize) -> Option<(Self, usize)> {
        let c = text[at..].chars().next()?;
        let class = match c {
            '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{17F}' => Self::Letter,
            '\u{2018}' | '\u{2019}' => Self::JoinsEither,
            '\u{2010}'..='\u{2015}' | '\u{201C}' | '\u{201D}' | '…' | '\u{A0}' => Self::Other,
            _ => return None,
        };
        Some((class, c.len_utf8()))
    }
}

/// Passes each word that holds a letter to `add`, as `unicode_word_indices` would find them, or
/// gives up with `None` at a character outside [`Class`].
fn common_words(text: &str, mut add: impl FnMut(usize, usize)) -> Option<()> {
    let mut at = 0;
    while at < text.len() {
        let start = at;
        let (mut last, length) = Class::at(text, at)?;
        at += length;
        if !matches!(last, Class::Letter | Class::Digit | Class::Underscore) {
            continue;
        }
        let mut letters = last == Class::Letter;
        while at < text.len() {
            if last == Class::Letter && text.as_bytes()[at].is_ascii_alphabetic() {
                at += 1;
                continue;
            }
            let (class, length) = Class::at(text, at)?;
            match class {
                Class::Letter | Class::Digit | Class::Underscore => {
                    letters |= class == Class::Letter;
                    last = class;
                }
                Class::JoinsLetters | Class::JoinsEither if last == Class::Letter => {}
                Class::JoinsDigits | Class::JoinsEither if last == Class::Digit => {}
                _ => break,
            }
            if class != last {
                // Such a mark joins only two letters, or two digits.
                if at + length == text.len() {
                    break;
                }
                let (next, more) = Class::at(text, at + length)?;
                if next != last {
                    break;
                }
                at += more;
            }
            at += length;
        }
        if letters {
            add(start, at);
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_lexical_and_readability_boundaries_are_distinct() {
        let text = "Don’t re-read 3.14猫かな，𠀀！";
        let surface = |span: Span| span.slice(text);
        assert_eq!(
            editor_words(text).map(surface).collect::<Vec<_>>(),
            ["Don’t", "re-read", "3.14", "猫", "か", "な", "𠀀"]
        );
        assert_eq!(
            unicode_words(text).map(surface).collect::<Vec<_>>(),
            ["Don’t", "re", "read", "3.14", "猫", "か", "な", "𠀀"]
        );
        assert_eq!(alphabetic_words(text).map(surface).collect::<Vec<_>>(), ["Don’t", "re", "read", "猫かな", "𠀀"]);
        let marked = "‘cafe\u{301}’ प्रस्तावना می\u{200C}روم";
        assert_eq!(alphabetic_words(marked).count(), 3);

        let mut boundaries = String::new();
        for bytes in 254..=256 {
            boundaries.push_str(&" ".repeat(bytes));
            boundaries.push_str("猫 ");
            boundaries.push_str(&"a".repeat(bytes));
        }
        boundaries.push_str(" fin");
        for (input, wide) in [("", 0), (text, 0), (marked, 0), (boundaries.as_str(), 2)] {
            let ranges = AlphabeticRanges::new(input, 0);
            assert_eq!(ranges.wide.len(), wide);
            assert_eq!(ranges.iter().collect::<Vec<_>>(), alphabetic_words(input).collect::<Vec<_>>());
        }
    }

    #[test]
    fn common_words_agree_with_the_unicode_rules() {
        let check = |text: &str| {
            let words = text.unicode_word_indices().filter(|(_, word)| word.chars().any(char::is_alphabetic));
            let expected: Vec<_> = words.map(|(at, word)| (at, at + word.len())).collect();
            let mut found = Vec::new();
            assert_eq!(common_words(text, |start, end| found.push((start, end))), Some(()), "{text:?}");
            assert_eq!(found, expected, "{text:?}");
        };
        let classed = |c: &char| Class::at(&c.to_string(), 0).is_some();
        for c in ('\0'..='\u{2100}').filter(classed) {
            check(&format!("a{c}b 1{c}2 _{c}a {c}{c} a'{c}"));
        }
        let characters: Vec<char> = "aZ9_:,;.'’‘-‐—“”… \n\u{A0}éŁ!(/".chars().collect();
        let mut seed = 7u64;
        for _ in 0..100_000 {
            let next = |_| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                characters[(seed >> 33) as usize % characters.len()]
            };
            check(&(0..8).map(next).collect::<String>());
        }
        assert_eq!(common_words("naïve 中", |_, _| {}), None);
    }

    #[test]
    fn bidi_controls_stay_out_of_words_and_joiners_stay_in() {
        let text = "\u{200F}hello\u{200E} \u{2067}שלום\u{2069} می\u{200C}روم";
        let all = words(text, Span::new(0, text.len()));
        let found: Vec<_> = all.iter().map(|w| w.span.slice(text)).collect();
        assert_eq!(found, ["hello", "שלום", "می\u{200C}روم"]);
    }

    #[test]
    fn maqaf_joins_a_hebrew_compound() {
        let text = "בית\u{5BE}ספר גדול";
        let found: Vec<_> = words(text, Span::new(0, text.len())).iter().map(|w| w.span.slice(text)).collect();
        assert_eq!(found, ["בית\u{5BE}ספר", "גדול"]);
    }
}
