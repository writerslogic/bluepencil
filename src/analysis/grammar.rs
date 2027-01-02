//! Conservative manuscript mechanics over projected prose. Findings use half-open UTF-8 byte ranges.

use std::collections::BTreeSet;
use std::sync::Arc;

use foldhash::{HashMap, HashSet};
use serde::{Deserialize, Serialize};

use super::spelling::{MAX_QUERY_CHARS, contains, filtered_spelling_suggestions, zipf_frequency};
use crate::lexicon::bundled;
use crate::{CancellationToken, Document, Format, Lexicons, Span};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    Spelling,
    Repetition,
    Whitespace,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GrammarFinding {
    pub kind: FindingKind,
    pub span: Span,
    pub message: String,
    pub replacements: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Selection {
    pub repetition: bool,
    pub spelling: bool,
    pub common_typos_only: bool,
    pub whitespace: bool,
    /// Lowercase project terms excluded before clipping the result.
    #[serde(deserialize_with = "dictionary")]
    pub dictionary: Arc<BTreeSet<String>>,
}

fn dictionary<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Arc<BTreeSet<String>>, D::Error> {
    struct Dictionary;
    impl<'de> serde::de::Visitor<'de> for Dictionary {
        type Value = Arc<BTreeSet<String>>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("up to 4096 project terms")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut entries: A) -> Result<Self::Value, A::Error> {
            let mut terms = BTreeSet::new();
            let mut count = 0;
            while let Some(term) = entries.next_element::<String>()? {
                if count == 4096 || term.len() > 128 || term.trim().is_empty() || term.contains(['\n', '\r', '\0']) {
                    return Err(serde::de::Error::custom("invalid grammar dictionary"));
                }
                terms.insert(term.to_lowercase());
                count += 1;
            }
            Ok(Arc::new(terms))
        }
    }
    input.deserialize_seq(Dictionary)
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            repetition: true,
            spelling: true,
            common_typos_only: false,
            whitespace: true,
            dictionary: Arc::default(),
        }
    }
}

/// Universal Dependencies evidence for repetition in a supplied parse. Heads are zero-based
/// indices in the complete slice, including punctuation. A sentence root has no head.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParsedToken<T> {
    #[serde(deserialize_with = "crate::engine::deserialize_request")]
    pub span: Span,
    pub upos: T,
    pub head: Option<usize>,
    pub deprel: T,
    pub pron_type: Option<T>,
}

/// A borrowed token for the native grammar checker.
pub type ParsedWord<'a> = ParsedToken<&'a str>;

/// A whole-document check for a retained session. Only the optional parse owns its labels.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrammarRequest {
    pub limit: usize,
    #[serde(default, deserialize_with = "crate::engine::deserialize_request")]
    pub selection: Selection,
    pub parse: Option<Vec<ParsedToken<String>>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SelectedGrammar {
    pub revision: u64,
    pub sequence: u64,
    pub language: String,
    pub findings: Vec<GrammarFinding>,
    pub limited: bool,
}

fn check_cancelled(cancel: &CancellationToken) -> Result<(), &'static str> {
    if cancel.is_cancelled() { Err("grammar check cancelled") } else { Ok(()) }
}

fn validate_parse<T: AsRef<str>>(
    doc: &Document,
    parse: &[ParsedToken<T>],
    cancel: &CancellationToken,
) -> Result<(), &'static str> {
    if parse.len() > doc.prose.len() {
        return Err("too many parsed words");
    }
    let mut previous = Span::new(0, 0);
    for word in parse {
        check_cancelled(cancel)?;
        let span = word.span;
        // Several syntactic words can share one multiword token.
        if span.is_empty()
            || (span != previous && span.start < previous.end)
            || span.get(&doc.prose).is_none()
            || span.get(&doc.source).is_none()
            || word.head.is_some_and(|i| i >= parse.len())
            || word.upos.as_ref().len() > 16
            || word.deprel.as_ref().len() > 32
            || word.pron_type.as_ref().is_some_and(|value| value.as_ref().len() > 256)
        {
            return Err("invalid parsed word");
        }
        previous = span;
    }
    Ok(())
}

const MAX_LOCAL_WORD_LEN: usize = 24;

#[derive(Clone, Copy)]
struct Word<'a> {
    text: &'a str,
    span: Span,
}

/// Return the earliest selected findings and whether another qualifying finding was omitted.
/// Spelling and the unparsed repetition policy are English. For other languages the caller
/// disables spelling and supplies a parse for repetition. Uncovered words then receive no verdict.
///
/// # Errors
/// Returns an error on cancellation or inconsistent parse coordinates, fields or head indices.
pub fn check_selected(
    doc: &Document,
    limit: usize,
    selection: &Selection,
    parse: Option<&[ParsedWord<'_>]>,
    cancel: &CancellationToken,
) -> Result<(Vec<GrammarFinding>, bool), &'static str> {
    check_tokens(doc, limit, selection, parse, cancel)
}

pub(crate) fn check_tokens<T: AsRef<str>>(
    doc: &Document,
    limit: usize,
    selection: &Selection,
    parse: Option<&[ParsedToken<T>]>,
    cancel: &CancellationToken,
) -> Result<(Vec<GrammarFinding>, bool), &'static str> {
    check_cancelled(cancel)?;
    if let Some(parse) = parse {
        validate_parse(doc, parse, cancel)?;
    }
    let text = &doc.prose;
    let mut spaces =
        if selection.whitespace { extra_spaces(doc, limit, cancel)? } else { Vec::new() }.into_iter().peekable();
    // Spelling needs document-wide vocabulary and dialect context. Repetition only needs
    // the pair and its immediate neighbours, so it can stop as soon as the limit clips.
    let mut tokens = (selection.repetition || selection.spelling)
        .then(|| doc.stream_alphabetic_words())
        .into_iter()
        .flatten()
        .map(|span| Word { text: span.slice(text), span });
    let mut words = Vec::new();
    let mut unknown = Vec::new();
    if selection.spelling {
        words.reserve_exact(doc.word_count());
        for word in tokens.by_ref() {
            check_cancelled(cancel)?;
            if is_unknown(text, &word) {
                unknown.push(words.len());
            }
            words.push(word);
        }
    }
    let mut local = HashSet::default();
    let mut dialect = Dialect::default();
    if !unknown.is_empty() {
        for (at, word) in words.iter().enumerate() {
            check_cancelled(cancel)?;
            if selection.common_typos_only && (3..=MAX_LOCAL_WORD_LEN).contains(&word.text.len()) {
                local.insert(word.text);
            }
            if is_dialect_mark(text, word) {
                dialect.marks.push(at);
            }
        }
        if !dialect.marks.is_empty() {
            dialect.paragraphs = paragraph_starts(doc, cancel)?;
        }
    } else if !selection.repetition {
        words.clear();
    }

    let mut findings = Vec::new();
    let mut emit = |kind, span, message, replacements| {
        if findings.len() == limit {
            return false;
        }
        findings.push(GrammarFinding { kind, span, message, replacements });
        true
    };
    let mut corrections = HashMap::<(&str, bool), Vec<String>>::default();
    let mut nth = 0;
    let mut input = words.iter().copied().chain(tokens).enumerate().peekable();
    let (mut previous, mut first) = (None, None);
    while let Some((at, word)) = input.next() {
        check_cancelled(cancel)?;
        while let Some(gap) = spaces.next_if(|gap| gap.start < word.span.start) {
            if !emit(FindingKind::Whitespace, gap, "Multiple spaces.".into(), vec![String::new()]) {
                return Ok((findings, true));
            }
        }
        if selection.repetition
            && let Some(first) = first.as_ref()
            && repeated_pair(text, first, &word)
            && is_doubling_slip(doc, previous.as_ref(), first, &word, input.peek().map(|(_, next)| next), parse)
            && !emit(FindingKind::Repetition, word.span, format!("Repeated word ‘{}’.", word.text), Vec::new())
        {
            return Ok((findings, true));
        }
        previous = first.replace(word);
        if unknown.get(nth) != Some(&at) {
            continue;
        }
        let crowded = in_unknown_passage(&words, &unknown, nth);
        nth += 1;
        let value = word.text;
        // Only lowercase ASCII can be corrected. A longer form cannot reach either
        // a trie terminal within two edits or a local swap, doubled key or word split.
        if !(3..=MAX_QUERY_CHARS.max(MAX_LOCAL_WORD_LEN)).contains(&value.len())
            || !value.bytes().all(|b| b.is_ascii_lowercase())
            || selection.dictionary.contains(value)
            || dialect.covers(&words, at)
            || if selection.common_typos_only {
                in_other_language(&words, at) || has_stem(value, "est", 2) || has_stem(value, "eth", 2)
            } else {
                is_formed_regularly(value)
            }
        {
            continue;
        }
        let suggestions = corrections
            .entry((value, crowded))
            .or_insert_with(|| likely_corrections(value, crowded, selection.common_typos_only.then_some(&local)));
        check_cancelled(cancel)?;
        if !suggestions.is_empty()
            && !emit(
                FindingKind::Spelling,
                word.span,
                format!("‘{value}’ is not in the local dictionary."),
                suggestions.clone(),
            )
        {
            return Ok((findings, true));
        }
    }
    for gap in spaces {
        check_cancelled(cancel)?;
        if !emit(FindingKind::Whitespace, gap, "Multiple spaces.".into(), vec![String::new()]) {
            return Ok((findings, true));
        }
    }
    check_cancelled(cancel)?;
    Ok((findings, false))
}

const DOUBLED_ON_PURPOSE: &[&str] = &[
    "about",
    "again",
    "ah",
    "always",
    "big",
    "blah",
    "bye",
    "dear",
    "down",
    "etc",
    "far",
    "go",
    "good",
    "goody",
    "ha",
    "had",
    "hey",
    "ho",
    "in",
    "knock",
    "little",
    "long",
    "many",
    "more",
    "much",
    "never",
    "no",
    "now",
    "oh",
    "old",
    "please",
    "really",
    "so",
    "something",
    "that",
    "thousand",
    "too",
    "very",
    "wait",
    "way",
    "well",
    "why",
    "yeah",
    "yes",
];

fn hyphen(c: Option<char>) -> bool {
    matches!(c, Some('-' | '‐' | '‑'))
}

fn repeated_pair(text: &str, a: &Word<'_>, b: &Word<'_>) -> bool {
    let between = &text[a.span.end..b.span.start];
    a.text.eq_ignore_ascii_case(b.text)
        && !between.is_empty()
        && between.chars().all(char::is_whitespace)
        && between.matches('\n').count() < 2
}

fn is_doubling_slip<T: AsRef<str>>(
    doc: &Document,
    previous: Option<&Word<'_>>,
    first: &Word<'_>,
    second: &Word<'_>,
    next: Option<&Word<'_>>,
    parse: Option<&[ParsedToken<T>]>,
) -> bool {
    let text = &doc.prose;
    if second.text != "I" && second.text.starts_with(char::is_uppercase) {
        return false;
    }
    let breaks = doc.editor_breaks().unwrap_or_default();
    let (earlier, later) = breaks.split_at(breaks.partition_point(|&start| start <= first.span.start));
    let start = earlier.last().copied().unwrap_or(0);
    let end = later.first().copied().unwrap_or(text.len());
    if second.span.start >= end {
        return false;
    }
    let previous = previous.filter(|p| p.span.start >= start);
    if previous.is_some_and(|p| repeated_pair(text, p, first))
        || next.is_some_and(|next| next.span.start < end && repeated_pair(text, second, next))
    {
        return false;
    }
    let before = text[start..first.span.start].trim_end().chars().next_back();
    let after = text[second.span.end..end].trim_start().chars().next();
    let starts_clause = !before.is_some_and(char::is_alphanumeric);
    if starts_clause && !after.is_some_and(char::is_alphanumeric) || hyphen(before) || hyphen(after) {
        return false;
    }
    if let Some(parse) = parse {
        return same_role(parse, first.span, second.span);
    }
    let word = second.text.to_lowercase();
    let word = word.as_str();
    if DOUBLED_ON_PURPOSE.contains(&word)
        || word.len() >= 3 && word.bytes().all(|b| b.is_ascii_alphabetic()) && !contains(word)
    {
        return false;
    }
    let previous = previous.filter(|_| !starts_clause).map(|p| p.text.to_lowercase()).unwrap_or_default();
    let previous = previous.as_str();
    match word {
        "her" => matches!(previous, "in" | "on" | "at" | "with" | "from" | "to" | "of" | "for" | "by" | "and" | "into"),
        "it" | "you" | "what" => {
            starts_clause || matches!(previous, "and" | "but" | "or" | "if" | "that" | "when" | "because" | "as" | "so")
        }
        "is" | "are" | "was" | "were" => {
            !matches!(previous, "it" | "there" | "this" | "that" | "they" | "all") && !previous.ends_with("ever")
        }
        _ => true,
    }
}

fn same_role<T: AsRef<str>>(parse: &[ParsedToken<T>], first: Span, second: Span) -> bool {
    let at = |span: Span| {
        let i = parse.partition_point(|w| w.span.end <= span.start);
        parse.get(i).filter(|w| w.span.start < span.end).map(|w| (i, w))
    };
    let (Some((ia, a)), Some((ib, b))) = (at(first), at(second)) else { return false };
    let function = match b.upos.as_ref() {
        "DET" | "ADP" | "CCONJ" | "SCONJ" | "AUX" | "PART" => true,
        "PRON" => b.pron_type.as_ref().map(AsRef::as_ref) != Some("Prs"),
        _ => false,
    };
    let relation = b.deprel.as_ref().split(':').next().unwrap_or_default();
    function
        && ia != ib
        && (a.head == b.head || a.head == Some(ib) || b.head == Some(ia))
        && a.upos.as_ref() == b.upos.as_ref()
        && a.deprel.as_ref().split(':').next() == Some(relation)
        && !matches!(relation, "fixed" | "flat" | "compound")
}

fn is_unknown(text: &str, word: &Word<'_>) -> bool {
    let folded;
    let lower = if word.text.as_bytes().iter().all(u8::is_ascii_lowercase) {
        word.text
    } else {
        if !word.text.starts_with(char::is_lowercase) || word.text.contains(['\'', '’']) {
            return false;
        }
        if !word.text.is_ascii() {
            return true;
        }
        folded = word.text.to_ascii_lowercase();
        folded.as_str()
    };
    if lower.len() < 3 || contains(lower) {
        return false;
    }
    let mut before = text[..word.span.start].chars().rev();
    let mut after = text[word.span.end..].chars();
    let (previous, next) = (before.next(), after.next());
    let fragment = hyphen(previous) && before.next().is_some_and(char::is_alphabetic)
        || hyphen(next) && after.next().is_some_and(char::is_alphabetic)
        || previous == Some('’')
        || matches!(next, Some('\'' | '’')) && lower.ends_with("in") && contains(&format!("{lower}g"));
    !fragment
}

fn in_unknown_passage(words: &[Word<'_>], unknown: &[usize], nth: usize) -> bool {
    let at = unknown[nth];
    let mut others = unknown[nth.saturating_sub(4)..(nth + 5).min(unknown.len())]
        .iter()
        .copied()
        .filter(|&other| other.abs_diff(at) <= 8 && words[other].text != words[at].text)
        .map(|other| words[other].text);
    others.next().is_some_and(|first| others.any(|other| other != first))
}

fn in_other_language(words: &[Word<'_>], at: usize) -> bool {
    const RADIUS: usize = 4;
    let nearby = &words[at.saturating_sub(RADIUS)..(at + RADIUS + 1).min(words.len())];
    let english = Lexicons::shared();
    let mut terms = [""; 2 * RADIUS + 1];
    let mut count = 0;
    for word in nearby {
        if !terms[..count].contains(&word.text) && !english.stopwords.contains(word.text) {
            terms[count] = word.text;
            count += 1;
        }
    }
    count >= 2
        && ["fr", "de", "it", "pt", "es"].into_iter().any(|language| {
            let list = bundled(language).expect("bundled stop words");
            terms[..count].iter().filter(|term| list.contains(term)).nth(1).is_some()
        })
}

#[derive(Default)]
struct Dialect {
    marks: Vec<usize>,
    paragraphs: Vec<usize>,
}

impl Dialect {
    fn covers(&self, words: &[Word<'_>], at: usize) -> bool {
        const NEXT: usize = 8;
        const REACH: usize = 25;
        let from = self.marks.partition_point(|&mark| mark + REACH < at);
        let to = self.marks.partition_point(|&mark| mark <= at + REACH);
        if from == to {
            return false;
        }
        let i = self.paragraphs.partition_point(|&start| start <= words[at].span.start);
        let start = i.checked_sub(1).map_or(0, |j| self.paragraphs[j]);
        let end = self.paragraphs.get(i).copied().unwrap_or(usize::MAX);
        let mut near =
            self.marks[from..to].iter().copied().filter(|&mark| (start..end).contains(&words[mark].span.start));
        let mut first = None;
        near.any(|mark| mark.abs_diff(at) <= NEXT || *first.get_or_insert(words[mark].text) != words[mark].text)
    }
}

fn paragraph_starts(doc: &Document, cancel: &CancellationToken) -> Result<Vec<usize>, &'static str> {
    let document_starts = || doc.paragraphs.iter().map(|p| p.span.start).collect();
    if doc.editor_breaks().is_some() || doc.format != Format::Plain {
        return Ok(document_starts());
    }
    // In hard-wrapped plain text only blank lines separate voices. Else a line ending at
    // punctuation also starts a fresh paragraph for dialect suppression.
    let mid_sentence = |line: &str| line.trim_end().ends_with(|c: char| c.is_alphanumeric() || c == ',');
    let (mut blank, mut breaks, mut wrapped) = (false, 0usize, 0usize);
    let mut lines = doc.prose.split('\n').peekable();
    while let Some(line) = lines.next() {
        check_cancelled(cancel)?;
        let Some(next) = lines.peek() else { break };
        if line.trim().is_empty() || next.trim().is_empty() {
            blank = true;
        } else {
            breaks += 1;
            wrapped += usize::from(mid_sentence(line));
        }
    }
    if blank && wrapped * 3 >= breaks {
        return Ok(document_starts());
    }
    let mut starts = Vec::new();
    let mut from = 0;
    for (at, _) in doc.prose.match_indices('\n') {
        check_cancelled(cancel)?;
        if !mid_sentence(&doc.prose[from..at]) {
            starts.push(at + 1);
        }
        from = at + 1;
    }
    Ok(starts)
}

fn is_dialect_mark(text: &str, word: &Word<'_>) -> bool {
    const CLIPPED: &[&str] = &["a", "an", "fo", "ha", "i", "mo", "mus", "o", "ol", "t", "th", "wi", "wid"];
    const BEHEADED: &[&str] =
        &["ad", "ave", "ead", "er", "ere", "im", "ome", "ope", "orse", "ouse", "ow", "ud", "un", "uns"];
    const DIALECT: &[&str] = &["ain't", "ain’t", "aye", "dat", "dey", "nay", "naw", "nowt", "owt", "wuz", "ye", "yer"];
    let value = word.text;
    let listed = |list: &[&str]| list.iter().any(|w| w.eq_ignore_ascii_case(value));
    if value.len() <= "ain’t".len() && listed(DIALECT) {
        return true;
    }
    if let Some((start, rest)) = value.split_once(['\'', '’']) {
        return matches!(start, "o" | "t" | "th" | "d" | "y" | "wi" | "i") && !matches!(rest, "clock" | "you" | "know");
    }
    if text[word.span.end..].starts_with(['\'', '’'])
        && (listed(CLIPPED)
            || value.len() > 3 && value.ends_with("in") && contains(&format!("{}g", value.to_lowercase())))
    {
        return true;
    }
    text[..word.span.start].ends_with(['\'', '’']) && listed(BEHEADED)
}

fn has_stem(word: &str, suffix: &str, shortest: usize) -> bool {
    let Some(stem) = word.strip_suffix(suffix) else { return false };
    let known = |stem: &str| stem.len() >= shortest && contains(stem);
    let bytes = stem.as_bytes();
    known(stem)
        || stem.strip_suffix('i').is_some_and(|s| known(&format!("{s}y")))
        || suffix.starts_with(['a', 'e', 'i', 'y'])
            && (known(&format!("{stem}e"))
                || bytes.len() > 3
                    && bytes[bytes.len() - 1] == bytes[bytes.len() - 2]
                    && known(&stem[..stem.len() - 1]))
}

fn is_formed_regularly(word: &str) -> bool {
    const ARCHAIC: &[&str] = &[
        "begat", "canst", "didst", "dost", "doth", "dreampt", "durst", "hadst", "hast", "hath", "mayst", "mightst",
        "shalt", "wouldst",
    ];
    const PREFIXES: &[&str] =
        &["un", "re", "non", "over", "super", "sub", "mis", "mid", "down", "out", "under", "counter", "semi"];
    const SUFFIXES: &[&str] = &["less", "ness", "nesses", "like", "ish", "ship", "wise", "ism", "eth", "ward", "wards"];
    let known = |stem: &str| stem.len() >= 5 && contains(stem);
    matches!(word.as_bytes(), [.., a, b, c] if a == b && b == c)
        || ARCHAIC.contains(&word)
        || PREFIXES.iter().any(|prefix| word.strip_prefix(prefix).is_some_and(known))
        || SUFFIXES.iter().any(|suffix| has_stem(word, suffix, 4))
        || ["ly", "s"].iter().any(|suffix| word.strip_suffix(suffix).is_some_and(known))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Edit {
    Transposition,
    RepeatedLetter,
    Single,
    Multiple,
}

fn edit(a: &str, b: &str) -> Edit {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let start = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let (left, right) = (&a[start..], &b[start..]);
    let end = left.iter().rev().zip(right.iter().rev()).take_while(|(a, b)| a == b).count();
    match (&left[..left.len() - end], &right[..right.len() - end]) {
        ([a, b], [c, d]) if a == d && b == c => Edit::Transposition,
        ([c], []) | ([], [c]) if start > 0 && a[start - 1] == *c => Edit::RepeatedLetter,
        (a, b) if a.len() <= 1 && b.len() <= 1 => Edit::Single,
        _ => Edit::Multiple,
    }
}

/// A unique swap or doubled key can identify rare scene vocabulary absent from the frequency trie.
fn distinctive_slip(word: &str, used: &HashSet<&str>) -> Option<String> {
    let mut letters = word.as_bytes().to_vec();
    let mut best = None;
    for at in 1..word.len() {
        let c = letters[at - 1];
        let doubled = c == letters[at];
        if doubled {
            if at > 1 && letters[at - 2] == c {
                continue;
            }
            letters.remove(at);
        } else {
            letters.swap(at - 1, at);
        }
        let candidate = std::str::from_utf8(&letters).expect("lowercase ASCII word");
        if (used.contains(candidate) || word.len() >= 7 && at > 1 && at + 1 < word.len()) && contains(candidate) {
            if best.is_some() {
                return None;
            }
            best = Some(candidate.to_owned());
        }
        if doubled {
            letters.insert(at, c);
        } else {
            letters.swap(at - 1, at);
        }
    }
    best
}

fn likely_corrections(word: &str, crowded: bool, local: Option<&HashSet<&str>>) -> Vec<String> {
    const SUFFIXES: &[&str] =
        &["ing", "ings", "er", "ers", "ed", "es", "est", "able", "ment", "ments", "ful", "fuls", "y"];
    let common = |part: &str, minimum| contains(part) && zipf_frequency(part) >= minimum;
    let inflected = local.is_some() && ["s", "ed", "ing", "y"].iter().any(|ending| has_stem(word, ending, 4));
    if let Some(used) = local
        && (4..=MAX_LOCAL_WORD_LEN).contains(&word.len())
        && !crowded
        && !inflected
        && let Some(repair) = distinctive_slip(word, used)
    {
        return vec![repair];
    }
    if local.is_some() && is_formed_regularly(word) || crowded && word.len() <= 5 {
        return Vec::new();
    }
    let observed = local.map_or(0.0, |_| zipf_frequency(word));
    if !crowded && word.len() <= 12 && observed >= 3.5 {
        for at in 1..word.len() {
            let (first, last) = word.split_at(at);
            if (first == "a" || common(first, 5.0)) && common(last, 5.0) {
                return vec![format!("{first} {last}")];
            }
        }
    }
    let mut corrections = filtered_spelling_suggestions(word, 3, |candidate, frequency| {
        let Some(used) = local else { return true };
        if word.ends_with("in") && candidate.strip_suffix('g') == Some(word) {
            return false;
        }
        let change = edit(word, candidate);
        if inflected && !matches!(change, Edit::Transposition | Edit::RepeatedLetter) {
            return false;
        }
        let attested = used.contains(candidate);
        let minimum = match change {
            Edit::Transposition | Edit::RepeatedLetter if word.len() >= 5 => 3.0,
            Edit::Single if crowded => 5.0,
            Edit::Single if attested => 3.0,
            Edit::Single if word.len() <= 4 && candidate.len() <= word.len() => return false,
            Edit::Single if candidate.starts_with(word) || word.starts_with(candidate) => 5.0,
            Edit::Multiple
                if word.len() < 8
                    || !candidate.starts_with(&word[..2])
                    || (!attested && word.as_bytes().last() != candidate.as_bytes().last()) =>
            {
                return false;
            }
            _ => 4.0,
        };
        let gap = match change {
            Edit::Transposition | Edit::RepeatedLetter => 1.0,
            _ => 2.0,
        };
        frequency >= minimum && frequency >= observed + gap
    });
    // The suggestion trie searches only the branch for the first letter.
    if local.is_some() && word.len() <= MAX_LOCAL_WORD_LEN && word.as_bytes()[0] != word.as_bytes()[1] {
        let mut flipped = word.as_bytes().to_vec();
        flipped.swap(0, 1);
        let flipped = String::from_utf8(flipped).expect("lowercase ASCII word");
        if common(&flipped, 4.0_f32.max(observed + 1.0)) {
            corrections.insert(0, flipped);
            corrections.truncate(3);
        }
    }
    if corrections.is_empty() {
        return corrections;
    }
    if let Some(used) = local {
        corrections.sort_by_key(|w| !used.contains(w.as_str()));
    } else {
        // Levenshtein counts a swapped pair as two changes, behind unrelated substitutions.
        corrections.sort_by_key(|w| edit(word, w) != Edit::Transposition || zipf_frequency(w) < 4.0);
    }
    if corrections.iter().all(|c| edit(word, c) == Edit::Multiple)
        && (crowded
            || word.len() <= 5
            || SUFFIXES.iter().any(|suffix| has_stem(word, suffix, 4))
            || (4..word.len().saturating_sub(3)).any(|at| common(&word[..at], 3.0) && common(&word[at..], 3.0)))
    {
        return Vec::new();
    }
    corrections
}

fn ends_sentence(before: &str) -> bool {
    before.trim_end_matches(['"', '\'', '”', '’', ')', ']', '*', '_', '»']).ends_with(['.', '!', '?', ':', '…'])
}

fn uses_wide_sentence_gaps(text: &str, cancel: &CancellationToken) -> Result<bool, &'static str> {
    const ABBREVIATIONS: &[&str] = &[
        "mr.", "mrs.", "ms.", "dr.", "st.", "prof.", "sr.", "jr.", "capt.", "col.", "gen.", "lt.", "sgt.", "mt.",
        "vs.", "etc.",
    ];
    let (mut wide, mut single) = (0usize, 0usize);
    for (at, _) in text.match_indices(' ') {
        check_cancelled(cancel)?;
        let before = &text[..at];
        if !before.ends_with(' ') && ends_sentence(before) {
            let rest = &text[at + 1..];
            if rest.starts_with(' ') {
                wide += usize::from(!rest.trim_start_matches(' ').starts_with(['\n', '\r']));
            } else {
                let token = before.rsplit(char::is_whitespace).next().unwrap_or_default();
                let stem = token.trim_start_matches(|c: char| !c.is_alphanumeric());
                single += usize::from(!ABBREVIATIONS.iter().any(|item| item.eq_ignore_ascii_case(stem)));
            }
        }
    }
    Ok(wide > single)
}

fn extra_spaces(doc: &Document, limit: usize, cancel: &CancellationToken) -> Result<Vec<Span>, &'static str> {
    let text = &doc.prose;
    let mut gaps = Vec::new();
    if !text.contains("  ") {
        return Ok(gaps);
    }
    let wide = uses_wide_sentence_gaps(text, cancel)?;
    let bytes = text.as_bytes();
    let (mut line_end, mut prose_line) = (0, false);
    let mut end = 0;
    for (at, _) in text.match_indices("  ") {
        check_cancelled(cancel)?;
        if at < end {
            continue;
        }
        end = text.len() - text[at..].trim_start_matches(' ').len();
        if at == 0
            || matches!(bytes[at - 1], b'\n' | b'\r' | b'\t')
            || matches!(bytes.get(end), None | Some(b'\n' | b'\r'))
            || wide && ends_sentence(&text[..at])
            || doc.source.get(at..end) != Some(&text[at..end])
        {
            continue;
        }
        if at >= line_end {
            line_end = text[at..].find('\n').map_or(text.len(), |i| at + i);
            let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
            let line = &text[start..line_end];
            prose_line = line.contains(char::is_alphabetic) && !line.trim().contains("    ");
        }
        if prose_line {
            gaps.push(Span::new(at + 1, end));
            if gaps.len() > limit {
                break;
            }
        }
    }
    Ok(gaps)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review(text: &str, limit: usize, selection: &Selection) -> (Vec<GrammarFinding>, bool) {
        let doc = Document::mechanical("scene", text, Format::Plain);
        check_selected(&doc, limit, selection, None, &CancellationToken::default()).unwrap()
    }

    fn spelling(text: &str, common_typos_only: bool) -> Vec<&str> {
        let selection = Selection { common_typos_only, repetition: false, whitespace: false, ..Selection::default() };
        review(text, usize::MAX, &selection).0.into_iter().map(|f| f.span.slice(text)).collect()
    }

    #[test]
    fn clipping_keeps_the_earliest_actionable_byte_ranges_after_exclusions() {
        let text = "😀 Zoë saw saw a  griffyn and a qwick bird.";
        let selection = Selection { dictionary: Arc::new(BTreeSet::from(["griffyn".into()])), ..Selection::default() };
        let (all, limited) = review(text, usize::MAX, &selection);
        assert!(!limited);
        assert_eq!(
            all.iter().map(|f| (f.kind, f.span.slice(text))).collect::<Vec<_>>(),
            [(FindingKind::Repetition, "saw"), (FindingKind::Whitespace, " "), (FindingKind::Spelling, "qwick")]
        );
        assert_eq!(all[0].span.start, text.rfind("saw").unwrap());
        assert_eq!(all[1].replacements, [""]);
        assert!(all[2].replacements.iter().any(|s| s == "quick"));
        for limit in [0, 1, 2, 3, 4] {
            let (actual, limited) = review(text, limit, &selection);
            assert_eq!(actual, all[..limit.min(all.len())]);
            assert_eq!(limited, limit < all.len());
        }
    }

    #[test]
    fn emphasis_names_and_distinct_grammatical_roles_survive() {
        let selection = Selection { spelling: false, whitespace: false, ..Selection::default() };
        for (text, expected) in [
            ("She had had enough and said that that was all.", 0),
            ("“No no no,” she said. Run run run!", 0),
            ("It was a very very long way. Well well, Karen Karen.", 0),
            ("The men came in in the evening.", 0),
            ("She gave her her coat. When she read it it seemed short. I told you you would.", 0),
            ("What light there was was gone. Whoever it is is early.", 0),
            ("He went to the\n\nthe gate.", 0),
            ("He went to the\nthe gate.", 1),
            ("She left with her her coat. And it it was gone.", 2),
            ("She saw the the gate and and went to to it.", 3),
            ("Then I I went. ‘Go to to it’ she said.", 2),
        ] {
            assert_eq!(review(text, 10, &selection).0.len(), expected, "{text}");
        }
    }

    #[test]
    fn streaming_repetition_matches_full_review_at_clipping_boundaries() {
        let streaming = Selection { spelling: false, ..Selection::default() };
        for (text, count) in [
            ("", 0),
            ("The", 0),
            ("the the", 0),
            ("the the gate", 1),
            ("She had had enough.", 0),
            ("She saw the the the gate.", 0),
            ("She saw the  the gate and and left.", 3),
            ("She  saw the the", 2),
        ] {
            for limit in [0, 1, 2, 3] {
                let result = review(text, limit, &streaming);
                assert_eq!(result, review(text, limit, &Selection::default()), "{text}");
                assert_eq!(result.0.len(), count.min(limit), "{text}");
                assert_eq!(result.1, count > limit, "{text}");
            }
        }
    }

    #[test]
    fn explicit_editor_separators_isolate_repetitions_and_their_context() {
        let selection = Selection { spelling: false, whitespace: false, ..Selection::default() };
        for (text, wrapped, split) in [
            ("Zoë saw the\nthe gate.", 1, 0),
            ("Zoë saw the\n  the the gate.", 0, 1),
            ("Zoë saw the the\nthe gate.", 0, 1),
        ] {
            let start = text.find('\n').unwrap() + 1;
            for (starts, expected) in [(vec![], wrapped), (vec![start], split)] {
                let doc = Document::with_blocks("scene", text.into(), starts).unwrap();
                for spelling in [false, true] {
                    let mode = Selection { spelling, ..selection.clone() };
                    let (found, clipped) = check_selected(&doc, 1, &mode, None, &CancellationToken::default()).unwrap();
                    assert_eq!(found.len(), expected, "{text}");
                    assert!(!clipped);
                }
            }
        }
    }

    #[test]
    fn parsed_repetitions_require_covered_function_words_in_the_same_role() {
        let doc = Document::mechanical("scene", "Vio el el perro.", Format::Plain);
        let selection = Selection { spelling: false, whitespace: false, ..Selection::default() };
        let count = |parse: &[ParsedWord<'_>]| {
            check_selected(&doc, 10, &selection, Some(parse), &CancellationToken::default()).unwrap().0.len()
        };
        let article = ParsedWord { span: Span::new(4, 6), upos: "DET", head: Some(3), deprel: "det", pron_type: None };
        let mut parse = [
            ParsedWord { span: Span::new(0, 3), upos: "VERB", head: None, deprel: "root", pron_type: None },
            article,
            ParsedWord { span: Span::new(7, 9), deprel: "det:art", ..article },
            ParsedWord { span: Span::new(10, 15), upos: "NOUN", head: Some(0), deprel: "obj", pron_type: None },
        ];
        assert_eq!(count(&parse), 1);
        assert_eq!(count(&parse[..1]), 0);
        parse[2].head = Some(0);
        assert_eq!(count(&parse), 0);
        parse[2].head = Some(1);
        assert_eq!(count(&parse), 1);
        for (tag, pron_type, relation) in
            [("ADV", None, "advmod"), ("PRON", Some("Prs"), "nsubj"), ("DET", None, "fixed")]
        {
            for word in &mut parse[1..=2] {
                word.upos = tag;
                word.pron_type = pron_type;
                word.deprel = relation;
            }
            assert_eq!(count(&parse), 0);
        }
    }

    #[test]
    fn parse_validation_and_cancellation_never_return_partial_findings() {
        let doc = Document::mechanical("scene", "😀 el el perro.", Format::Plain);
        let selection = Selection::default();
        let cancel = CancellationToken::default();
        let valid = ParsedWord { span: Span::new(5, 7), upos: "DET", head: None, deprel: "det", pron_type: None };
        for invalid in [
            ParsedWord { span: Span::new(1, 4), ..valid },
            ParsedWord { span: Span::new(0, 2), ..valid },
            ParsedWord { span: Span::new(5, 5), ..valid },
            ParsedWord { span: Span { start: 7, end: 5 }, ..valid },
            ParsedWord { span: Span::new(0, usize::MAX), ..valid },
            ParsedWord { head: Some(1), ..valid },
        ] {
            assert!(check_selected(&doc, 1, &selection, Some(&[invalid]), &cancel).is_err());
        }
        let later = ParsedWord { span: Span::new(8, 10), ..valid };
        assert!(check_selected(&doc, 1, &selection, Some(&[later, valid]), &cancel).is_err());
        cancel.cancel();
        assert!(check_selected(&doc, 1, &selection, None, &cancel).is_err());
        let streaming = Selection { spelling: false, ..selection };
        assert!(check_selected(&doc, 1, &streaming, None, &cancel).is_err());
    }

    #[test]
    fn overlong_words_still_provide_context_for_nearby_typos() {
        let stem = "ab".repeat(MAX_QUERY_CHARS.max(MAX_LOCAL_WORD_LEN));
        for common_only in [false, true] {
            assert_eq!(spelling(&format!("{stem}ing qwick"), common_only), ["qwick"]);
            assert!(spelling(&format!("{stem}ing {stem}est qwick"), common_only).is_empty());
        }
    }

    #[test]
    fn dialect_fragments_and_coined_forms_do_not_hide_the_next_paragraph() {
        for text in [
            "‘I were nobbut lookin’ for th’ maister,’ he said.",
            "“Ain’t you heerd, gal? Dat man done growed old,” she said.",
            "He called ’ere and o’er the watter, and nobody came.",
            "A high-ceilinged, avant-garde walkie-talkie. He was goin’ up ’ere, talkin' low.",
            "He unsnuffed the candle with a wolflike, moonlessness grin. She drew the chloroformed rag palely.",
            "She sang: des yeux qui font baiser les miens, un rire qui se perd.",
            "这是一个很长的中文句子。 Привет мир друзья. Das ist schön.",
        ] {
            assert!(spelling(text, false).is_empty(), "{text}");
        }
        assert_eq!(spelling("‘Let him in’ she said to the freind at the door.", false), ["freind"]);
        assert_eq!(spelling("At six o’clock the freind came.", false), ["freind"]);
        assert_eq!(spelling("“I ain’t goin’ up th’ hill,” he said.\n\nThe freind left.", false), ["freind"]);
        assert_eq!(spelling("He stopped--wnat now? ‘qwick’ he said", false), ["wnat", "qwick"]);
        for distance in [7, 8, 9] {
            let text = format!("Aye, {}freind.", "the ".repeat(distance - 1));
            assert_eq!(spelling(&text, false).is_empty(), distance <= 8);
        }
    }

    #[test]
    fn common_typo_review_uses_language_cues_and_scene_vocabulary() {
        for text in [
            "The griffyn slept.",
            "They were lookin for him.",
            "Thou makest a fine speech.",
            "She wrote le qwick de Paris.",
            "The light shone. A lanterp stood nearby.",
        ] {
            assert!(spelling(text, true).is_empty(), "{text}");
        }
        assert_eq!(spelling("The griffyn slept.", false), ["griffyn"]);
        assert_eq!(spelling("She wrote le qwick le Paris.", true), ["qwick"]);
        let selection = Selection { common_typos_only: true, ..Selection::default() };
        for (text, typo, repair) in [
            ("They recieved it.", "recieved", "received"),
            ("She wrote the qwick reply.", "qwick", "quick"),
            ("They opened hte door.", "hte", "the"),
            ("They talked alot.", "alot", "a lot"),
            ("The lantern shone. A lanterp stood nearby.", "lanterp", "lantern"),
            ("The whetstone fell. The whetsotne broke.", "whetsotne", "whetstone"),
        ] {
            let (findings, limited) = review(text, 1, &selection);
            assert!(!limited, "{text}");
            assert_eq!(findings[0].span.slice(text), typo);
            assert_eq!(findings[0].replacements[0], repair);
        }
        let typos = "He definately recieved the lettter at the untill of his everbody freind.";
        assert_eq!(spelling(typos, false), ["definately", "recieved", "lettter", "untill", "everbody", "freind"]);
    }

    #[test]
    fn whitespace_respects_layout_conventions_and_projected_markup() {
        let selection = Selection { spelling: false, repetition: false, ..Selection::default() };
        for (text, count) in [
            ("She left.  He stayed.  “Why?”  Nobody knew.", 0),
            ("She left.  He  stayed.  Nobody knew.", 1),
            ("She left.  He stayed. Nobody knew. It rained.", 1),
            ("Mr. Voss and Mrs. Voss left.  He stayed.", 0),
            ("*  *  *\nChapter One     iv", 0),
            ("    Indented.  \n      Again, and  here.\r\n\t  Tabbed.   ", 1),
        ] {
            assert_eq!(review(text, 10, &selection).0.len(), count, "{text}");
        }
        let doc = Document::mechanical("scene", "He *sat* down.", Format::Markdown);
        let (found, limited) = check_selected(&doc, 0, &selection, None, &CancellationToken::default()).unwrap();
        assert!(found.is_empty() && !limited);
    }
}
