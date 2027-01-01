//! Optional English editor marks and dictionary lookups. All ranges are block-relative UTF-8 bytes.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::fmt;

use harper_core::linting::{LintGroup, LintKind};
use harper_core::spell::{Dictionary, FstDictionary, suggest_correct_spelling_str};
use harper_core::{Dialect, Document, TokenKind};
use serde::Serialize;
use unicode_segmentation::UnicodeSegmentation;

use super::{agreement, style};
use crate::text::normalize::fold;
use crate::{CancellationToken, Diagnostic, Span};

pub const MAX_BLOCKS: usize = 200;
pub const MAX_BLOCK_BYTES: usize = 32 * 1024;
pub const MAX_TOTAL_BYTES: usize = 256 * 1024;
pub const MAX_CANDIDATES: usize = 100_000;
pub const HONORIFICS: [&str; 8] = ["Mr", "Mrs", "Ms", "Dr", "St", "Mt", "Messrs", "Prof"];
const MAX_SUGGESTIONS: usize = 3;
const MIN_CHARS: usize = 2;
const MAX_CHARS: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckError {
    UnsupportedLanguage,
    TooLarge,
    InvalidSpan,
    Cancelled,
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsupportedLanguage => "writing marks support English only",
            Self::TooLarge => "too much text in one request",
            Self::InvalidSpan => "invalid writing mark or evidence range",
            Self::Cancelled => "writing check cancelled",
        })
    }
}

impl std::error::Error for CheckError {}

fn check_cancelled(cancel: &CancellationToken) -> Result<(), CheckError> {
    if cancel.is_cancelled() { Err(CheckError::Cancelled) } else { Ok(()) }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PosMark {
    pub span: Span,
    pub kind: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GrammarMark {
    pub span: Span,
    /// Harper's stable lint category key.
    pub rule: String,
    pub message: String,
    pub suggestions: Vec<String>,
}

#[derive(Debug)]
pub struct BlockMarks<'text> {
    pub pos: Vec<PosMark>,
    pub(crate) text: Cow<'text, str>,
    grammar: Vec<(LintKind, GrammarMark)>,
}

impl BlockMarks<'_> {
    /// Detach a bounded block from its source to reuse the marks after a correction.
    pub fn into_owned(self) -> BlockMarks<'static> {
        BlockMarks { text: Cow::Owned(self.text.into_owned()), grammar: self.grammar, pos: self.pos }
    }

    /// Reuse local work as speech evidence arrives or changes. Supply sorted, disjoint speech
    /// pieces only with full coverage of this block. `None` releases typing slips alone.
    /// Pass the core findings' rule names and spans in the same block coordinates.
    pub fn grammar<'a>(
        &self,
        speech: Option<&[Span]>,
        core: impl IntoIterator<Item = (&'a str, Span)>,
    ) -> Result<Vec<&GrammarMark>, CheckError> {
        let invalid = |span: Span| span.is_empty() || span.get(&self.text).is_none();
        if let Some(pieces) = speech {
            let mut end = 0;
            for &span in pieces {
                if span.start < end || invalid(span) {
                    return Err(CheckError::InvalidSpan);
                }
                end = span.end;
            }
        }
        let mut verbs = BTreeSet::new();
        let mut covered = HashSet::new();
        for (rule, span) in core {
            if invalid(span) {
                return Err(CheckError::InvalidSpan);
            }
            let kinds: &[LintKind] = match rule {
                agreement::RULE => {
                    // Harper can include the subject in the range of a verb repair.
                    verbs.insert(span.start);
                    continue;
                }
                "homonym" => &[LintKind::WordChoice, LintKind::Eggcorn, LintKind::Malapropism, LintKind::Usage],
                "long-sentence" | "numeral" => &[LintKind::Readability],
                "repeated-phrase" => &[LintKind::Repetition],
                rule if style::diagnostic(rule).is_some() => {
                    &[LintKind::Style, LintKind::Enhancement, LintKind::Redundancy]
                }
                _ => continue,
            };
            covered.extend(kinds.iter().map(|kind| (*kind, span)));
        }
        let mut visible = Vec::new();
        for (kind, mark) in &self.grammar {
            let span = mark.span;
            if covered.contains(&(*kind, span))
                || (*kind == LintKind::Agreement && verbs.range(span.range()).next().is_some())
            {
                continue;
            }
            let slip = matches!(kind, LintKind::Typo | LintKind::Repetition | LintKind::BoundaryError);
            if slip
                || speech.is_some_and(|pieces| {
                    let i = pieces.partition_point(|piece| piece.end <= span.start);
                    pieces.get(i).is_none_or(|piece| piece.start >= span.end)
                })
            {
                visible.push(mark);
            }
        }
        Ok(visible)
    }
}

fn part_of_speech(tag: &str) -> Option<&'static str> {
    match tag {
        "NOUN" | "PROPN" => Some("noun"),
        "VERB" | "AUX" => Some("verb"),
        "ADJ" => Some("adjective"),
        "ADV" => Some("adverb"),
        "PRON" => Some("pronoun"),
        _ => None,
    }
}

/// Retain one checker per worker. Harper shares the immutable curated dictionary across workers.
#[derive(Default)]
pub struct EnglishChecker {
    rules: Option<LintGroup>,
}

impl EnglishChecker {
    pub fn check_blocks<'text>(
        &mut self,
        blocks: &'text [String],
        language: &str,
        pos: bool,
        grammar: bool,
        cancel: &CancellationToken,
    ) -> Result<Vec<BlockMarks<'text>>, CheckError> {
        if !Diagnostic::Agreement.supports(language) {
            return Err(CheckError::UnsupportedLanguage);
        }
        if blocks.len() > MAX_BLOCKS
            || blocks.iter().any(|block| block.len() > MAX_BLOCK_BYTES)
            || blocks.iter().map(String::len).sum::<usize>() > MAX_TOTAL_BYTES
        {
            return Err(CheckError::TooLarge);
        }
        check_cancelled(cancel)?;
        blocks.iter().map(|text| self.analyze(text, pos, grammar, cancel)).collect()
    }

    pub fn check<'text>(
        &mut self,
        text: &'text str,
        language: &str,
        pos: bool,
        grammar: bool,
        cancel: &CancellationToken,
    ) -> Result<BlockMarks<'text>, CheckError> {
        if !Diagnostic::Agreement.supports(language) {
            return Err(CheckError::UnsupportedLanguage);
        }
        if text.len() > MAX_BLOCK_BYTES {
            return Err(CheckError::TooLarge);
        }
        self.analyze(text, pos, grammar, cancel)
    }

    fn analyze<'text>(
        &mut self,
        text: &'text str,
        pos: bool,
        grammar: bool,
        cancel: &CancellationToken,
    ) -> Result<BlockMarks<'text>, CheckError> {
        check_cancelled(cancel)?;
        let mut result = BlockMarks { text: Cow::Borrowed(text), pos: Vec::new(), grammar: Vec::new() };
        if text.is_empty() || !(pos || grammar) {
            return Ok(result);
        }
        let document = Document::new_plain_english_curated(text);
        check_cancelled(cancel)?;
        let offsets: Vec<_> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
        let bytes = |span: harper_core::Span<char>| {
            if span.start >= span.end || span.end >= offsets.len() {
                return Err(CheckError::InvalidSpan);
            }
            Ok(Span::new(offsets[span.start], offsets[span.end]))
        };
        if pos {
            for token in document.get_tokens() {
                if let TokenKind::Word(Some(word)) = &token.kind
                    && let Some(tag) = &word.pos_tag
                    && let Some(kind) = part_of_speech(tag.as_ref())
                {
                    result.pos.push(PosMark { span: bytes(token.span)?, kind });
                }
            }
        }
        if grammar {
            check_cancelled(cancel)?;
            let rules = self.rules.get_or_insert_with(|| {
                let mut rules = LintGroup::new_curated(FstDictionary::curated(), Dialect::American);
                rules.config.set_rule_enabled("SpellCheck", false);
                rules
            });
            check_cancelled(cancel)?;
            let mut seen = HashSet::new();
            for (name, lints) in rules.organized_lints(&document) {
                check_cancelled(cancel)?;
                for lint in lints {
                    if lint.lint_kind == LintKind::Spelling {
                        continue;
                    }
                    let span = bytes(lint.span)?;
                    if !seen.insert((lint.lint_kind, span)) {
                        continue;
                    }
                    let mark = GrammarMark {
                        span,
                        rule: lint.lint_kind.to_string_key(),
                        message: lint.message,
                        suggestions: lint.suggestions.iter().take(MAX_SUGGESTIONS).map(ToString::to_string).collect(),
                    };
                    // These two style checks share Harper's miscellaneous key with article corrections.
                    let kind = match name.as_str() {
                        "FillerWords" | "Hedging" => LintKind::Style,
                        _ => lint.lint_kind,
                    };
                    result.grammar.push((kind, mark));
                }
            }
        }
        check_cancelled(cancel)?;
        Ok(result)
    }

    /// Check every candidate against the English dictionary, including single occurrences.
    pub fn unknown(&self, words: &[String], cancel: &CancellationToken) -> Result<HashSet<String>, CheckError> {
        if words.len() > MAX_CANDIDATES {
            return Err(CheckError::TooLarge);
        }
        check_cancelled(cancel)?;
        let mut unknown = HashSet::new();
        if words.is_empty() {
            return Ok(unknown);
        }
        let dictionary = FstDictionary::curated();
        for word in words {
            check_cancelled(cancel)?;
            if word.chars().nth(MAX_CHARS).is_some() {
                return Err(CheckError::TooLarge);
            }
            if !dictionary.contains_word_str(word) {
                unknown.insert(word.clone());
            }
        }
        Ok(unknown)
    }

    /// First result in Harper's ranking within two edits, excluding no-op replacements.
    pub fn suggest(&self, word: &str) -> Option<String> {
        if !(MIN_CHARS..=MAX_CHARS).contains(&word.chars().take(MAX_CHARS + 1).count()) {
            return None;
        }
        suggest_correct_spelling_str(word, 200, 2, &FstDictionary::curated())
            .into_iter()
            .next()
            .filter(|suggestion| suggestion != word)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellingCandidate {
    pub word: String,
    pub span: Span,
}

/// Stream checkable English words in source order. The exclusion predicate receives lowercase
/// forms for checking project terms, names, aliases and author ignores before aggregation.
pub fn candidates(text: &str, mut excluded: impl FnMut(&str) -> bool) -> impl Iterator<Item = SpellingCandidate> {
    let mut start = 0;
    let mut sentence_start = true;
    let mut honorific = false;
    let apostrophe = ['\'', '’', '‘', 'ʼ'];
    text.grapheme_indices(true).chain([(text.len(), "")]).filter_map(move |(end, grapheme)| {
        let ch = grapheme.chars().next().unwrap_or_default();
        if ch.is_alphanumeric() || apostrophe.contains(&ch) {
            return None;
        }
        let raw = &text[start..end];
        start = end + grapheme.len();
        let opening = sentence_start;
        if !raw.is_empty() {
            honorific = HONORIFICS.contains(&raw);
            sentence_start = false;
        }
        if matches!(ch, '!' | '?' | '\n' | '“' | '"' | ':') || grapheme == "\r\n" || (ch == '.' && !honorific) {
            sentence_start = true;
        }
        if !ch.is_whitespace() {
            honorific = false;
        }
        let trimmed = raw.trim_start_matches(apostrophe);
        let from = end - trimmed.len();
        let word = trimmed.trim_end_matches(apostrophe);
        let word = word.strip_suffix('s').and_then(|w| w.strip_suffix(apostrophe)).unwrap_or(word);
        if word.len() < MIN_CHARS || word.len() > MAX_CHARS * 4 || word.contains(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let mut chars = word.chars();
        let capitalized = chars.next().is_some_and(char::is_uppercase);
        if (capitalized && !opening) || chars.any(char::is_uppercase) {
            return None;
        }
        let lower = fold(word);
        if !(MIN_CHARS..=MAX_CHARS).contains(&lower.chars().count()) || excluded(&lower) {
            return None;
        }
        Some(SpellingCandidate { span: Span::new(from, from + word.len()), word: lower })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_of_speech_uses_original_byte_ranges() {
        let text = "Café cafe\u{301} 😀 漢字. The quick dog barked.";
        let mut checker = EnglishChecker::default();
        let marks = checker.check(text, "en-US", true, false, &CancellationToken::default()).unwrap();
        let dog = marks.pos.iter().find(|m| m.span.slice(text) == "dog").unwrap();
        assert_eq!(dog.kind, "noun");
        assert_eq!(dog.span.start, text.find("dog").unwrap());
        assert!(marks.grammar(Some(&[]), []).unwrap().is_empty());
    }

    #[test]
    fn local_grammar_reuses_evidence_and_respects_core_findings() {
        let texts = [
            "😀 This is an test.",
            "We was late for the funeral.",
            "“We was late for the funeral,” she said.",
            "\"We was late for the funeral,\" she said.",
            "“We was late. And then we was later still.",
            "“I saw the the light in the hallway,” she said.",
            "We could of gone to the ATM machine.",
        ]
        .map(str::to_owned);
        let mut checker = EnglishChecker::default();
        let blocks = checker.check_blocks(&texts, "EN", false, true, &CancellationToken::default()).unwrap();
        for block in &blocks {
            assert!(block.pos.is_empty());
            let mut seen = HashSet::new();
            for mark in block.grammar(Some(&[]), []).unwrap() {
                assert!(seen.insert((&mark.rule, mark.span)));
                assert_ne!(mark.rule, "Spelling");
                assert!(mark.suggestions.len() <= MAX_SUGGESTIONS);
            }
        }
        let article =
            blocks[0].grammar(Some(&[]), []).unwrap().into_iter().find(|m| m.span.slice(&texts[0]) == "an").unwrap();
        assert_eq!(article.rule, "Miscellaneous");
        assert_eq!(article.suggestions, ["Replace with: “a”"]);
        let visible = |i: usize, speech: Option<&[Span]>, rule: &str| {
            blocks[i].grammar(speech, []).unwrap().iter().any(|m| m.rule == rule)
        };
        for (i, text) in texts.iter().enumerate().skip(1).take(4) {
            assert!(!visible(i, None, "Agreement"));
            assert!(visible(i, Some(&[]), "Agreement"));
            assert!(!visible(i, Some(&[Span::new(0, text.len())]), "Agreement"));
        }
        let core = [(agreement::RULE, Span::new(3, 6))];
        assert!(!blocks[1].grammar(Some(&[]), core).unwrap().iter().any(|m| m.rule == "Agreement"));
        assert!(visible(5, None, "Repetition"));
        assert!(visible(5, Some(&[Span::new(0, texts[5].len())]), "Repetition"));
        let modal = Span::new(3, 11);
        let atm = texts[6].find("ATM").unwrap();
        let redundancy = Span::new(atm, atm + "ATM machine".len());
        assert!(visible(6, Some(&[]), "WordChoice"));
        assert!(visible(6, Some(&[]), "Redundancy"));
        assert!(!visible(6, Some(&[Span::new(9, 11)]), "WordChoice"));
        let core = [("homonym", modal), ("redundancy", redundancy)];
        assert!(blocks[6].grammar(Some(&[]), core).unwrap().iter().all(|m| m.span != modal && m.span != redundancy));
    }

    #[test]
    fn malformed_or_unordered_speech_cannot_classify_narration() {
        let mut checker = EnglishChecker::default();
        let marks = checker.check("😀 abc", "en", false, false, &CancellationToken::default()).unwrap();
        for span in [Span::new(1, 4), Span::new(0, 3), Span::new(0, 9), Span::new(4, 4), Span { start: 6, end: 4 }] {
            assert_eq!(marks.grammar(Some(&[span]), []), Err(CheckError::InvalidSpan));
            assert_eq!(marks.grammar(None, [(agreement::RULE, span)]), Err(CheckError::InvalidSpan));
        }
        for spans in [[Span::new(4, 6), Span::new(5, 8)], [Span::new(6, 8), Span::new(0, 4)]] {
            assert_eq!(marks.grammar(Some(&spans), []), Err(CheckError::InvalidSpan));
        }
    }

    #[test]
    fn request_limits_language_and_cancellation_apply_before_reporting() {
        let mut checker = EnglishChecker::default();
        let cancel = CancellationToken::default();
        assert_eq!(checker.check_blocks(&[], "es", true, true, &cancel).unwrap_err(), CheckError::UnsupportedLanguage);
        for n in [MAX_BLOCKS - 1, MAX_BLOCKS, MAX_BLOCKS + 1] {
            let blocks = vec![String::new(); n];
            assert_eq!(checker.check_blocks(&blocks, "en", false, false, &cancel).is_ok(), n <= MAX_BLOCKS);
        }
        for n in [MAX_BLOCK_BYTES - 1, MAX_BLOCK_BYTES, MAX_BLOCK_BYTES + 1] {
            assert_eq!(checker.check(&"a".repeat(n), "en", false, false, &cancel).is_ok(), n <= MAX_BLOCK_BYTES);
        }
        for n in [MAX_TOTAL_BYTES - 1, MAX_TOTAL_BYTES, MAX_TOTAL_BYTES + 1] {
            let mut blocks = vec!["a".repeat(MAX_BLOCK_BYTES); n / MAX_BLOCK_BYTES];
            blocks.push("a".repeat(n % MAX_BLOCK_BYTES));
            assert_eq!(checker.check_blocks(&blocks, "en", false, false, &cancel).is_ok(), n <= MAX_TOTAL_BYTES);
        }
        cancel.cancel();
        assert_eq!(checker.check("We was late.", "en", true, true, &cancel).unwrap_err(), CheckError::Cancelled);
        assert_eq!(checker.unknown(&["recieve".into()], &cancel), Err(CheckError::Cancelled));
    }

    #[test]
    fn candidates_respect_sentence_starts_titles_possessives_and_author_terms() {
        let text = "Teh cat saw Mara. NASA said wrnog. Mrs. Bennet sighed. Dr. Watson smiled. Done. Teh end. \
                    “Don’t 'quoted' x cafe\u{301} beta2 book’s.” Mara waited. Glimmerkin stayed.";
        let got: Vec<_> = candidates(text, |word| matches!(word, "mara" | "glimmerkin"))
            .map(|c| {
                let source = c.span.slice(text);
                assert_eq!(c.word, fold(source));
                source
            })
            .collect();
        assert_eq!(
            got,
            [
                "Teh",
                "cat",
                "saw",
                "said",
                "wrnog",
                "Mrs",
                "sighed",
                "Dr",
                "smiled",
                "Done",
                "Teh",
                "end",
                "Don’t",
                "quoted",
                "cafe\u{301}",
                "book",
                "waited",
                "stayed"
            ]
        );
        for n in [MIN_CHARS - 1, MIN_CHARS, MIN_CHARS + 1, MAX_CHARS - 1, MAX_CHARS, MAX_CHARS + 1] {
            let word = "é".repeat(n);
            assert_eq!(candidates(&word, |_| false).next().is_some(), (MIN_CHARS..=MAX_CHARS).contains(&n));
        }
    }

    #[test]
    fn crlf_and_lf_both_reset_capitalized_spelling_candidates() {
        for text in ["Café closed\nTeh Dr. Watson", "Café closed\r\nTeh Dr. Watson"] {
            let found: Vec<_> = candidates(text, |_| false).map(|c| c.span.slice(text)).collect();
            assert_eq!(found, ["Café", "closed", "Teh"]);
        }
    }

    #[test]
    fn rare_typo_reaches_the_dictionary_and_suggestions_keep_harper_ranking() {
        let mut text = String::new();
        for n in 0..6_000 {
            let word: String =
                [n / 676, n / 26 % 26, n % 26, 7].map(|i| char::from(b'a' + i as u8)).into_iter().collect();
            text.push_str(&word);
            text.push(' ');
            text.push_str(&word);
            text.push(' ');
        }
        text.push_str("recieve");
        let words: HashSet<_> = candidates(&text, |_| false).map(|c| c.word).collect();
        assert_eq!(words.len(), 6_001);
        let checker = EnglishChecker::default();
        let unknown = checker.unknown(&words.into_iter().collect::<Vec<_>>(), &CancellationToken::default()).unwrap();
        assert!(unknown.contains("recieve"));
        assert_eq!(checker.suggest("teh").as_deref(), Some("the"));
    }
}
