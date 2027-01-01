//! Digits that count things in prose that spells such numbers out: "3 ledgers" beside "four lamps".
//!
//! Letters, notices and game records quoted in fiction hold digits on purpose: 15 of these in 170
//! published stories (2 million words) were single digits, against 2 in 340 others. Treat them as
//! observations, not mistakes.

use super::Finding;
use crate::document::{Document, Sentence};
use crate::span::Span;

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
    "a", "am", "amp", "and", "billion", "by", "cc", "cm", "degrees", "feet", "ft", "g", "ghz", "hp", "in", "kg", "km",
    "lbs", "m", "mg", "miles", "million", "ml", "mm", "mph", "of", "or", "p", "percent", "pm", "thousand", "to",
    "trillion", "volts", "watts", "x",
];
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

/// Whether `word`, with any closing punctuation, reads as a plural noun.
fn plural(word: &str) -> bool {
    let word = word.trim_end_matches(|c: char| !c.is_alphabetic());
    matches!(word, "men" | "women" | "children" | "people")
        || (word.len() > 3
            && word.ends_with('s')
            && !word.ends_with("ss")
            && !matches!(word, "this" | "does" | "always" | "perhaps" | "towards"))
}

/// The word a number of one or two digits stands for when it counts things: `digits` is its range.
fn counted(text: &str, digits: std::ops::Range<usize>) -> Option<usize> {
    let number = text[digits.clone()].parse().ok()?;
    if number < 2 || text[digits.clone()].starts_with('0') {
        return None;
    }
    let (before, after) = (&text[..digits.start], &text[digits.end..]);
    let opens = before.chars().next_back().is_none_or(|c| c.is_whitespace() || matches!(c, '"' | '\u{201c}' | '('));
    let mut following = after.strip_prefix(' ')?.split(' ');
    let next = following.next()?;
    // "3 ledgers" and "3 iron ledgers" count; "came to 6 as he slept" does not.
    if next.starts_with("o'")
        || next.starts_with("o\u{2019}")
        || !next.starts_with(char::is_lowercase)
        || !(plural(next) || following.next().is_some_and(plural))
    {
        return None;
    }
    let next = next.trim_end_matches(|c: char| !c.is_alphabetic());
    let previous = before
        .trim_end()
        .rsplit(|c: char| !c.is_alphabetic())
        .find(|word| !word.is_empty())
        .unwrap_or_default()
        .to_lowercase();
    // "No. 7", "Chapter 3" and "9 to 5" label or measure; "3 ledgers" counts.
    (opens && !LABELS.contains(&previous.as_str()) && !MEASURES.contains(&next)).then_some(number)
}

#[derive(Default)]
pub(crate) struct Counts {
    spelled: [usize; 2],
    digits: [usize; 2],
}

impl Counts {
    pub(crate) fn observe(&mut self, doc: &Document, sentence: &Sentence) {
        for word in &sentence.words {
            let first = word.lower.split('-').next().unwrap_or_default();
            if SMALL[2..10].contains(&first) {
                self.spelled[0] += 1;
            } else if SMALL[10..].contains(&first) || TENS.contains(&first) {
                self.spelled[1] += 1;
            }
        }
        for (span, _) in candidates(doc, sentence) {
            self.digits[span.len() - 1] += 1;
        }
    }

    pub(crate) fn has_outliers(&self) -> bool {
        (0..2).any(|i| self.digits[i] > 0 && self.spelled[i] > self.digits[i])
    }

    pub(crate) fn emit(&self, doc: &Document, sentence: &Sentence, out: &mut Vec<Finding>) {
        for (span, number) in candidates(doc, sentence) {
            let i = span.len() - 1;
            if self.spelled[i] > self.digits[i] {
                let message = spell(number);
                out.push(Finding { rule: "numeral", message, span });
            }
        }
    }
}

fn candidates<'a>(doc: &'a Document, sentence: &'a Sentence) -> impl Iterator<Item = (Span, usize)> + 'a {
    let text = doc.text(sentence.span);
    let mut at = 0;
    std::iter::from_fn(move || {
        while let Some(start) = text[at..].find(|c: char| c.is_ascii_digit()).map(|n| at + n) {
            at = text[start..].find(|c: char| !c.is_ascii_digit()).map_or(text.len(), |n| start + n);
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
    for sentence in document.sentences() {
        counts.observe(document, sentence);
    }
    let mut findings = Vec::new();
    if counts.has_outliers() {
        for sentence in document.sentences() {
            counts.emit(document, sentence, &mut findings);
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::find;
    use crate::{Document, Format};

    fn found(text: &str) -> Vec<String> {
        let doc = Document::parse("t".to_string(), text.to_string(), Format::Markdown);
        find(&doc).into_iter().map(|f| doc.text(f.span).to_string()).collect()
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
        }
        assert!(found("One door, zero keys and 3 lanterns.").is_empty());
    }
}
