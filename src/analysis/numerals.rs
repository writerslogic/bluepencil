//! Digits that count things in prose that spells such numbers out: "3 ledgers" beside "four lamps".
//!
//! Letters, notices and game records quoted in fiction hold digits on purpose: 15 of these in 170
//! published stories (2 million words) were single digits, against 2 in 340 others. Treat them as
//! observations, not mistakes.

use std::ops::Range;
use std::sync::OnceLock;

use super::Finding;
use crate::span::Span;
use crate::{Document, SentenceRef};

/// What a digit counts when it is a label, a measure or a time rather than a quantity in prose.
const LABELS: &[&str] = &[
    "act",
    "age",
    "aged",
    "apartment",
    "april",
    "article",
    "august",
    "book",
    "building",
    "bus",
    "car",
    "channel",
    "chapter",
    "class",
    "column",
    "december",
    "door",
    "exhibit",
    "february",
    "figure",
    "flight",
    "floor",
    "gate",
    "grade",
    "group",
    "highway",
    "interstate",
    "january",
    "july",
    "june",
    "lane",
    "level",
    "line",
    "lot",
    "mach",
    "march",
    "mark",
    "may",
    "model",
    "no",
    "november",
    "number",
    "october",
    "page",
    "part",
    "pier",
    "platform",
    "point",
    "question",
    "room",
    "route",
    "rule",
    "scene",
    "section",
    "sector",
    "september",
    "session",
    "size",
    "stage",
    "step",
    "suite",
    "table",
    "team",
    "track",
    "type",
    "unit",
    "version",
    "volume",
    "ward",
    "zone",
];
const MEASURES: &[&str] = &[
    "a", "am", "amp", "amps", "and", "by", "cc", "cm", "degrees", "feet", "ft", "g", "ghz", "hp", "in", "kg", "km",
    "km/h", "lb", "lbs", "m", "mg", "miles", "ml", "mm", "mph", "of", "or", "oz", "p", "percent", "pm", "to", "volts",
    "watts", "x",
];
const SCALES: &[&str] = &["hundred", "thousand", "million", "billion", "trillion"];
const SMALL: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: &[&str] = &["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

/// English words for a number from zero to ninety-nine, decimal digits for larger numbers.
pub fn spell(number: usize) -> String {
    match number {
        0..=19 => SMALL[number].to_owned(),
        20..=99 => {
            let tens = TENS[number / 10 - 2];
            match number % 10 {
                0 => tens.to_owned(),
                unit => format!("{tens}-{}", SMALL[unit]),
            }
        }
        _ => number.to_string(),
    }
}

/// The shared message for a candidate in the usage index.
pub(crate) fn spelling(number: usize) -> &'static str {
    static SPELLINGS: [OnceLock<String>; 100] = [const { OnceLock::new() }; 100];
    SPELLINGS[number].get_or_init(|| spell(number))
}

/// Classify the spelling alone. A separate scale word depends on the occurrence.
pub(crate) fn number_class(lower: &str) -> Option<usize> {
    let mut parts = lower.split('-');
    let first = parts.next()?;
    let band = if SMALL[2..10].contains(&first) {
        0
    } else if SMALL[10..].contains(&first) || TENS.contains(&first) {
        1
    } else {
        return None;
    };
    (!parts.any(|part| SCALES.contains(&part))).then_some(band)
}

/// Whether `word`, with any closing punctuation, reads as a plural noun.
fn plural(word: &str) -> bool {
    let word = word.trim_end_matches(|c: char| !c.is_alphabetic());
    matches!(word, "men" | "women" | "children" | "people")
        || (word.len() > 3
            && word.ends_with('s')
            && !word.ends_with("ss")
            && !matches!(word, "this" | "does" | "always" | "perhaps" | "towards"))
}

fn horizontal(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

fn following(text: &str) -> Option<(&str, &str)> {
    let rest = text.trim_start_matches(horizontal);
    if rest.len() == text.len() {
        return None;
    }
    Some(rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len())))
}

/// The word a number of one or two digits stands for when it counts things: `digits` is its range.
fn counted(text: &str, digits: Range<usize>) -> Option<usize> {
    let number = text[digits.clone()].parse().ok()?;
    if number < 2 || text[digits.clone()].starts_with('0') {
        return None;
    }
    let (before, after) = (&text[..digits.start], &text[digits.end..]);
    if before.chars().next_back().is_some_and(|c| !c.is_whitespace() && !matches!(c, '"' | '\u{201c}' | '(')) {
        return None;
    }
    let (next, rest) = following(after)?;
    // "3 ledgers" and "3 iron ledgers" count; "came to 6 as he slept" does not.
    if next.starts_with("o'")
        || next.starts_with("o\u{2019}")
        || !next.starts_with(char::is_lowercase)
        || !(plural(next) || following(rest).is_some_and(|(second, _)| plural(second)))
    {
        return None;
    }
    let next = next.trim_end_matches(|c: char| !c.is_alphabetic());
    // "No. 7", "Chapter 3" and "9 to 5" label or measure; "3 ledgers" counts.
    let before = before.trim_end_matches(horizontal);
    let left = before.trim_end_matches(|c: char| !c.is_whitespace());
    let previous = &before[left.len()..];
    if matches!(previous, "to" | "or" | "by" | "x" | "-" | "–" | "—")
        && left.trim_end_matches(horizontal).ends_with(|c: char| c.is_ascii_digit())
    {
        return None;
    }
    let label = before.rsplit(|c: char| !c.is_alphabetic()).find(|word| !word.is_empty()).unwrap_or_default();
    (!MEASURES.contains(&next)
        && !SCALES.contains(&next)
        && !LABELS.iter().any(|word| word.eq_ignore_ascii_case(label)))
    .then_some(number)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Counts {
    spelled: [usize; 2],
    digits: [usize; 2],
}

impl std::ops::AddAssign for Counts {
    fn add_assign(&mut self, other: Self) {
        for i in 0..2 {
            self.spelled[i] += other.spelled[i];
            self.digits[i] += other.digits[i];
        }
    }
}

impl std::ops::SubAssign for Counts {
    fn sub_assign(&mut self, other: Self) {
        for i in 0..2 {
            self.spelled[i] -= other.spelled[i];
            self.digits[i] -= other.digits[i];
        }
    }
}

impl Counts {
    pub(crate) fn observe_with(&mut self, doc: &Document, sentence: SentenceRef<'_>, emit: impl FnMut(Span, usize)) {
        self.observe_words(doc, sentence, 0..sentence.words.len(), emit);
    }

    pub(crate) fn observe_words(
        &mut self,
        doc: &Document,
        sentence: SentenceRef<'_>,
        words: Range<usize>,
        mut emit: impl FnMut(Span, usize),
    ) {
        for (local, sym) in sentence.words.slice(words.clone()).symbols().enumerate() {
            let Some(band) = doc.number_class(sym) else { continue };
            let i = words.start + local;
            let word = sentence.words.at(i);
            if sentence.words.get(i + 1).is_some_and(|next| {
                SCALES.contains(&next.lower.as_str())
                    && doc.prose[word.span.end..next.span.start].chars().all(horizontal)
            }) {
                continue;
            }
            self.spelled[band] += 1;
        }
        for (span, number) in candidates(doc, sentence, words) {
            self.digits[span.len() - 1] += 1;
            emit(span, number);
        }
    }

    /// Whether digits occur but are outnumbered by words, separately for 2–9 and 10–99.
    pub(crate) fn outliers(&self) -> [bool; 2] {
        std::array::from_fn(|i| self.digits[i] > 0 && self.spelled[i] > self.digits[i])
    }
}

fn candidates<'a>(
    doc: &'a Document,
    sentence: SentenceRef<'a>,
    words: Range<usize>,
) -> impl Iterator<Item = (Span, usize)> + 'a {
    let text = sentence.span.slice(&doc.prose);
    // Standalone digits have no word token. Give each gap to the word that follows it.
    let boundary = |i| match i {
        0 => 0,
        i if i == sentence.words.len() => text.len(),
        i => sentence.words.at(i - 1).span.end - sentence.span.start,
    };
    let mut at = boundary(words.start);
    let end = boundary(words.end);
    std::iter::from_fn(move || {
        while let Some(start) = text[at..end].find(|c: char| c.is_ascii_digit()).map(|n| at + n) {
            at = text[start..end].find(|c: char| !c.is_ascii_digit()).map_or(end, |n| start + n);
            if at - start <= 2
                && let Some(number) = counted(text, start..at)
            {
                return Some((Span::new(sentence.span.start + start, sentence.span.start + at), number));
            }
        }
        None
    })
}

/// Digits used for counts where words predominate, comparing 2–9 and 10–99 separately.
pub fn find(document: &Document) -> Vec<Finding> {
    let mut counts = Counts::default();
    let mut digits = Vec::new();
    for sentence in document.sentences() {
        counts.observe_with(document, sentence, |span, number| digits.push((span, number)));
    }
    let outliers = counts.outliers();
    digits
        .into_iter()
        .filter(|(span, _)| outliers[span.len() - 1])
        .map(|(span, number)| Finding { rule: "numeral", message: spell(number), span })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::find;
    use crate::{Document, Format};

    fn found(text: &str) -> Vec<String> {
        let doc = Document::mechanical("t", text, Format::Markdown);
        find(&doc).into_iter().map(|f| doc.text(f.span).to_string()).collect()
    }

    #[test]
    fn reads_prose_counts_across_horizontal_space_only() {
        let text = "Two, three, four, five. I saw `x 3 dogs`, 4  ledgers, 5\tiron\u{202f}keys and 6\u{a0}cats.";
        assert_eq!(found(text), ["4", "5", "6"]);
        assert!(found("Two, three, four, five. I saw 3\ndogs, 4 iron\r\nkeys and 5\u{2028}cats.").is_empty());
    }

    #[test]
    fn ignores_numeric_ranges_units_and_large_spelled_numbers() {
        let text = "Two, three, four, five. The 9 to 5 shifts brought 3 lb bags, 4 km/h winds and 6 iron keys.";
        assert_eq!(found(text), ["6"]);
        assert!(found("Two million. Three men. 4 dogs. Eleven hundred. Twenty-one cats. 52 keys.").is_empty());
        assert!(found("Two men. Two million. Two-hundred dogs. 4 keys.").is_empty());
        assert_eq!(found("Two million. Two men. Two dogs. 4 keys."), ["4"]);
    }

    #[test]
    fn word_chunks_keep_digit_gaps_and_context_on_both_sides() {
        let text = "Élodie paused. 3 dogs, 4 red cats and 21 iron keys filled room 5 upstairs with two hundred chairs.";
        let doc = Document::mechanical("t", text, Format::Plain);
        let sentence = doc.sentences().next_back().unwrap();
        let mut counts = super::Counts::default();
        let mut digits = Vec::new();
        for i in 0..sentence.words.len() {
            counts.observe_words(&doc, sentence, i..i + 1, |span, n| digits.push((doc.text(span), n)));
        }
        assert_eq!(digits, [("3", 3), ("4", 4), ("21", 21)]);
        assert_eq!(counts.spelled, [0, 0]);
        assert_eq!(counts.digits, [2, 1]);
    }

    #[test]
    fn marks_a_count_and_leaves_a_label_or_a_measure() {
        let counts = "Two men and three dogs came with six lamps and four boats. They had 3 ledgers and 2 iron keys.";
        assert_eq!(found(counts), ["3", "2"]);
        let labels = "Two men took one lamp to room 4 on level 3 at 5 am, in Chapter 7, with $5 bills and 9 percent \
                      proof. Three went on with four more.";
        assert!(found(labels).is_empty());
    }

    #[test]
    fn a_text_that_counts_in_digits_is_left_alone() {
        assert!(found("He had 3 dogs, 2 cats and 4 birds.").is_empty());
        assert!(found("Two men and three dogs waited for 52 years with four cats.").is_empty());
    }

    #[test]
    fn paragraph_totals_cross_ties_independently_without_rescanning_digits() {
        let text =
            "Élodie saw 3 dogs and 21 iron keys.\n\nTwo men brought eleven bags.\n\nFour women came.\n\nSixteen left.";
        let doc = Document::mechanical("t", text, Format::Plain);
        let mut digits = Vec::new();
        let counts: Vec<_> = doc
            .paragraphs
            .iter()
            .map(|paragraph| {
                let mut counts = super::Counts::default();
                for sentence in doc.sentences_in(paragraph) {
                    counts.observe_with(&doc, sentence, |span, number| digits.push((doc.text(span), number)));
                }
                counts
            })
            .collect();
        assert_eq!(digits, [("3", 3), ("21", 21)]);
        let mut total = counts[0];
        assert_eq!(total.outliers(), [false, false]);
        total += counts[1];
        assert_eq!(total.outliers(), [false, false]);
        total += counts[2];
        assert_eq!(total.outliers(), [true, false]);
        total += counts[3];
        assert_eq!(total.outliers(), [true, true]);
        let matches: Vec<_> = find(&doc).into_iter().map(|f| (doc.text(f.span), f.message)).collect();
        assert_eq!(matches, [("3", "three".to_owned()), ("21", "twenty-one".to_owned())]);
        total -= counts[2];
        assert_eq!(total.outliers(), [false, true]);
        total -= counts[0];
        assert_eq!(total.outliers(), [false, false]);
    }

    #[test]
    fn two_digits_are_compared_with_larger_numbers_in_words() {
        assert_eq!(found("She was eighty-one, and had filled it for 52 years. Thirty were good."), ["52"]);
    }

    #[test]
    fn spells_small_numbers_without_counting_zero_or_one_as_a_preference() {
        for (number, wording) in [
            (0, "zero"),
            (1, "one"),
            (2, "two"),
            (19, "nineteen"),
            (20, "twenty"),
            (21, "twenty-one"),
            (99, "ninety-nine"),
            (100, "100"),
            (101, "101"),
        ] {
            assert_eq!(super::spell(number), wording);
            if (2..=99).contains(&number) {
                assert_eq!(super::spelling(number), wording);
            }
        }
        assert!(found("One door, zero keys and 3 lanterns.").is_empty());
    }
}
