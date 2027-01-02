use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use super::style::WordFacts;
use foldhash::HashMap;
use schemars::JsonSchema;
use serde::Serialize;

use crate::document::Document;
use crate::lexicon::{Lexicons, WordSet};
use crate::span::Span;
use crate::text::tokenize::is_cjk_letter;

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Echo {
    pub word: String,
    pub first: Span,
    pub second: Span,
    pub distance: usize,
}

/// Words inside name mentions that are usually capitalized within a sentence (names, places).
pub fn proper_nouns(doc: &Document) -> HashSet<&str> {
    #[cfg(feature = "graph")]
    {
        doc.names.iter().map(String::as_str).collect()
    }
    #[cfg(not(feature = "graph"))]
    {
        let _ = doc;
        HashSet::new()
    }
}

/// A content word reappearing within `window` words of its previous use, or sooner for a word
/// that is common in English.
pub fn echoes(
    doc: &Document,
    lex: &Lexicons,
    window: usize,
    min_length: usize,
    ignore: &WordSet,
    include_names: bool,
) -> Vec<Echo> {
    collect(doc, lex, ignore, EchoWindow::new(window, min_length, include_names))
}

/// Whether the language uses touching pairs of characters for echoes.
pub fn character_pairs(language: &str) -> bool {
    language.split(['-', '_']).next().is_some_and(|primary| primary.eq_ignore_ascii_case("zh"))
}

/// Whether the current read covers the requested name and speech exclusions.
pub fn ready(doc: &Document, config: &crate::AnalysisConfig) -> bool {
    #[cfg(feature = "graph")]
    if !config.include_names
        && !matches!(doc.evidence_status().names, crate::Coverage::Complete | crate::Coverage::Unsupported)
    {
        return false;
    }
    config.echo_dialogue || doc.complete_speech()
}

/// Echoes using the engine's selection and exclusions, with the project's language-specific lexicons.
pub fn configured(doc: &Document, lex: &Lexicons, config: &crate::AnalysisConfig) -> Vec<Echo> {
    if !config.diagnostics.contains(&crate::Diagnostic::Echoes)
        || !config.supports(crate::Diagnostic::Echoes)
        || !ready(doc, config)
    {
        return Vec::new();
    }
    let ignore = WordSet::from_list(config.echo_ignore.iter().map(String::as_str));
    collect(doc, lex, &ignore, EchoWindow::from_config(config))
}

fn collect(doc: &Document, lex: &Lexicons, ignore: &WordSet, mut state: EchoWindow) -> Vec<Echo> {
    let mut found = Vec::new();
    let mut facts = WordFacts::default();
    let mut remaining = usize::MAX;
    let mut input = Input { doc, lex, ignore, facts: &mut facts };
    for (paragraph, p) in doc.paragraphs.iter().enumerate() {
        for sentence in 0..p.sentence_count() {
            state.observe(&mut input, (paragraph, sentence), &mut 0, &mut remaining, |echo| found.push(echo));
        }
    }
    found
}

/// The share of the window over which readers notice a word return: all of it for distinctive
/// words, less for the commonest ones ("time", "made"), which have to fall close together.
fn salience(lex: &Lexicons, word: &str) -> f64 {
    lex.english_frequency.zipf(word).map_or(1.0, |zipf| ((6.5 - zipf) / 2.0).clamp(0.2, 1.0))
}

#[derive(Default)]
enum Key {
    #[default]
    Unknown,
    Skip,
    Word {
        stem: Arc<str>,
        id: u32,
        weight: Option<f64>,
    },
}

#[derive(Default)]
pub(crate) struct EchoFacts {
    keys: Vec<Key>,
    stems: HashMap<Arc<str>, u32>,
    free: Vec<u32>,
    bytes: usize,
}

impl EchoFacts {
    pub(crate) fn release(&mut self, removed: &[u32]) {
        for &sym in removed {
            if let Some(key) = self.keys.get_mut(sym as usize)
                && let Key::Word { stem, id, .. } = std::mem::take(key)
                && Arc::strong_count(&stem) == 2
            {
                self.stems.remove(stem.as_ref());
                self.bytes -= stem.len() + 2 * size_of::<usize>();
                self.free.push(id);
            }
        }
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.keys.capacity() * size_of::<Key>()
            + self.stems.capacity() * (size_of::<(Arc<str>, u32)>() + 1)
            + self.free.capacity() * size_of::<u32>()
            + self.bytes
    }

    fn intern(&mut self, key: &str) -> Key {
        let (stem, id) = if let Some((stem, &id)) = self.stems.get_key_value(key) {
            (stem.clone(), id)
        } else {
            let id = self.free.pop().unwrap_or_else(|| u32::try_from(self.stems.len()).expect("too many stems"));
            let stem: Arc<str> = Arc::from(key);
            self.bytes += stem.len() + 2 * size_of::<usize>();
            self.stems.insert(stem.clone(), id);
            (stem, id)
        };
        Key::Word { stem, id, weight: None }
    }
}

#[derive(Clone, Copy)]
struct Occurrence {
    position: std::num::NonZeroUsize,
    paragraph: usize,
    sentence: usize,
    index: usize,
}

#[derive(Default)]
struct Titles {
    start: Option<usize>,
    paragraphs: Vec<Option<Box<[Span]>>>,
    bytes: usize,
}

impl Titles {
    fn title(&mut self, doc: &Document, paragraph: usize, word: Span) -> Option<Span> {
        let index = paragraph - *self.start.get_or_insert(paragraph);
        if index >= self.paragraphs.len() {
            self.paragraphs.resize_with(index + 1, || None);
        }
        let lines = self.paragraphs[index].get_or_insert_with(|| {
            let p = doc.paragraphs[paragraph].span;
            let mut start = p.start;
            let mut titles = Vec::new();
            for line in p.slice(&doc.prose).split_inclusive('\n') {
                let end = start + line.len();
                if title_line(line) {
                    titles.push(Span::new(start, end));
                }
                start = end;
            }
            self.bytes += titles.len() * size_of::<Span>();
            titles.into_boxed_slice()
        });
        let line = lines.get(lines.partition_point(|line| line.end <= word.start))?;
        (line.start <= word.start).then_some(*line)
    }

    fn separate(&mut self, doc: &Document, first: (usize, Span), second: (usize, Span)) -> bool {
        let gap = &doc.prose.as_bytes()[first.1.end..second.1.start];
        if gap.len() <= 512 && !gap.contains(&b'\n') {
            return false;
        }
        let Some(a) = self.title(doc, first.0, first.1) else { return false };
        let Some(b) = self.title(doc, second.0, second.1) else { return false };
        a != b && (first.0 == second.0 || doc.prose.as_bytes()[a.end - 1..b.start].contains(&b'\n'))
    }
}

#[derive(Clone, Copy)]
struct Pair {
    position: usize,
    span: Span,
    section: Option<usize>,
}

#[derive(Default)]
struct CharacterPairs {
    last: HashMap<[char; 2], Pair>,
    recent: VecDeque<(usize, [char; 2])>,
    earlier: Option<Pair>,
}

impl CharacterPairs {
    fn expire(&mut self, position: usize, window: usize) {
        if let Some(&(at, key)) = self.recent.front()
            && position - at > window
        {
            if self.last.get(&key).is_some_and(|latest| latest.position == at) {
                self.last.remove(&key);
            }
            self.recent.pop_front();
        }
    }

    fn insert(&mut self, key: [char; 2], pair: Pair, window: usize) -> Option<Echo> {
        self.recent.push_back((pair.position, key));
        let previous = self.last.insert(key, pair);
        // Only the immediately preceding pair can overlap. Its predecessor is the next nearest match.
        let earlier = std::mem::replace(&mut self.earlier, previous);
        let mut previous = previous?;
        if previous.span.end > pair.span.start {
            previous = earlier?;
        }
        let distance = pair.position - previous.position;
        (distance <= window && previous.section == pair.section).then(|| Echo {
            word: key.into_iter().collect(),
            first: previous.span,
            second: pair.span,
            distance,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Opening {
    Ordinary,
    Quoted,
    Parallel,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Comparison {
    Stem,
    Whole,
    Characters,
}

pub(crate) struct Input<'a> {
    pub(crate) doc: &'a Document,
    pub(crate) lex: &'a Lexicons,
    pub(crate) ignore: &'a WordSet,
    pub(crate) facts: &'a mut WordFacts,
}

/// Exact recent occurrences, shared by the streaming and stateless entry points.
pub(crate) struct EchoWindow {
    last: Vec<Option<Occurrence>>,
    titles: Titles,
    pairs: CharacterPairs,
    position: usize,
    window: usize,
    min_length: usize,
    include_names: bool,
    include_dialogue: bool,
    comparison: Comparison,
}

impl EchoWindow {
    pub(crate) fn from_config(config: &crate::AnalysisConfig) -> Self {
        Self::configured(
            config.echo_window,
            config.echo_min_length,
            config.include_names,
            config.echo_dialogue,
            &config.language,
        )
    }

    pub(crate) fn new(window: usize, min_length: usize, include_names: bool) -> Self {
        Self::configured(window, min_length, include_names, true, "en")
    }

    fn configured(
        window: usize,
        min_length: usize,
        include_names: bool,
        include_dialogue: bool,
        language: &str,
    ) -> Self {
        let primary = language.split(['-', '_']).next().unwrap_or(language);
        let comparison = if character_pairs(language) {
            Comparison::Characters
        } else if primary.eq_ignore_ascii_case("en") || primary.eq_ignore_ascii_case("und") {
            Comparison::Stem
        } else {
            Comparison::Whole
        };
        Self {
            last: Vec::new(),
            titles: Titles::default(),
            pairs: CharacterPairs::default(),
            position: 0,
            window,
            min_length,
            include_names,
            include_dialogue,
            comparison,
        }
    }

    pub(crate) fn unit(&self) -> &'static str {
        if self.comparison == Comparison::Characters { "characters" } else { "words" }
    }

    /// The cursor is a word index or, for character pairs, a byte offset within the sentence.
    pub(crate) fn observe(
        &mut self,
        input: &mut Input<'_>,
        at: (usize, usize),
        index: &mut usize,
        remaining: &mut usize,
        mut emit: impl FnMut(Echo),
    ) -> bool {
        let paragraph = &input.doc.paragraphs[at.0];
        let s = input.doc.sentence(paragraph, at.1);
        if self.comparison == Comparison::Characters {
            while *remaining != 0 && *index < s.span.len() {
                if let Some(hit) =
                    self.observe_pair(input.doc, input.lex, input.ignore, paragraph.section, s.span, index)
                {
                    emit(hit);
                }
                *remaining -= 1;
            }
            return *index >= s.span.len();
        }
        self.titles.start.get_or_insert(at.0);
        let end = index.saturating_add(*remaining).min(s.words.len());
        for (i, sym) in s.words.slice(*index..end).symbols().enumerate() {
            let i = i + *index;
            self.position += 1;
            let symbol = sym as usize;
            if symbol >= input.facts.echoes.keys.len() {
                input.facts.echoes.keys.resize_with(symbol + 1, Key::default);
            }
            if matches!(input.facts.echoes.keys[symbol], Key::Unknown) {
                input.facts.echoes.keys[symbol] =
                    self.classify(input.doc, input.lex, input.ignore, input.facts, s.words.at(i));
            }
            let Key::Word { stem, id, weight } = &mut input.facts.echoes.keys[symbol] else { continue };
            if !self.include_dialogue && input.doc.overlaps_dialogue(s.words.at(i).span) {
                continue;
            }
            let id = *id as usize;
            if id >= self.last.len() {
                self.last.resize(id + 1, None);
            }
            let current = Occurrence {
                position: std::num::NonZeroUsize::new(self.position).expect("positions start at one"),
                paragraph: at.0,
                sentence: at.1,
                index: i,
            };
            let Some(previous) = self.last[id].replace(current) else { continue };
            let distance = self.position - previous.position.get();
            if distance > self.window {
                continue;
            }
            let word = s.words.at(i);
            if distance > self.window / 5 {
                let weight = weight.get_or_insert_with(|| salience(input.lex, content_word(input.lex, word.lower)));
                if distance as f64 > self.window as f64 * *weight {
                    continue;
                }
            }
            if let Some(first) = matched(input.doc, current, previous, word, distance, &mut self.titles) {
                emit(Echo { word: stem.to_string(), first, second: word.span, distance });
            }
        }
        *remaining -= end - *index;
        *index = end;
        end == s.words.len()
    }

    fn excluded(&self, doc: &Document, ignore: &WordSet, lower: &str) -> bool {
        if ignore.contains(lower) {
            return true;
        }
        #[cfg(feature = "graph")]
        if !self.include_names && [lower, super::cast::base(lower)].iter().any(|name| doc.names.contains(*name)) {
            return true;
        }
        #[cfg(not(feature = "graph"))]
        let _ = (doc, self.include_names);
        false
    }

    fn observe_pair(
        &mut self,
        doc: &Document,
        lex: &Lexicons,
        ignore: &WordSet,
        section: Option<usize>,
        sentence: Span,
        index: &mut usize,
    ) -> Option<Echo> {
        let start = sentence.start + *index;
        let mut chars = doc.prose[start..sentence.end].chars();
        let first = chars.next()?;
        *index += first.len_utf8();
        if !first.is_alphabetic() {
            return None;
        }
        let position = self.position;
        self.position += 1;
        self.pairs.expire(position, self.window);
        let second = chars.next()?;
        if !is_cjk_letter(first) || !second.is_alphabetic() || !is_cjk_letter(second) {
            return None;
        }
        let middle = start + first.len_utf8();
        let span = Span::new(start, middle + second.len_utf8());
        let pair = span.slice(&doc.prose);
        if lex.stopwords.contains(&doc.prose[start..middle])
            || lex.stopwords.contains(&doc.prose[middle..span.end])
            || lex.stopwords.contains(pair)
            || self.excluded(doc, ignore, pair)
            || !self.include_dialogue && doc.overlaps_dialogue(span)
        {
            return None;
        }
        self.pairs.insert([first, second], Pair { position, span, section }, self.window)
    }

    fn classify(
        &self,
        doc: &Document,
        lex: &Lexicons,
        ignore: &WordSet,
        facts: &mut WordFacts,
        word: crate::WordRef<'_>,
    ) -> Key {
        let lower = content_word(lex, word.lower);
        if lower.len() < self.min_length
            || !lower.is_ascii() && lower.chars().take(self.min_length).count() < self.min_length
            || if lower.len() == word.lower.len() { facts.stopword(word, lex) } else { lex.stopwords.contains(lower) }
            || self.excluded(doc, ignore, lower)
        {
            return Key::Skip;
        }
        let key = if self.comparison == Comparison::Stem {
            crate::text::lemma::stem_borrowed(lower)
        } else {
            std::borrow::Cow::Borrowed(lower)
        };
        facts.echoes.intern(&key)
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.last.capacity() * size_of::<Option<Occurrence>>()
            + self.titles.paragraphs.capacity() * size_of::<Option<Box<[Span]>>>()
            + self.titles.bytes
            + self.pairs.last.capacity() * (size_of::<([char; 2], Pair)>() + 1)
            + self.pairs.recent.capacity() * size_of::<(usize, [char; 2])>()
    }
}

fn content_word<'a>(lex: &Lexicons, word: &'a str) -> &'a str {
    if lex.elided_stopwords
        && let Some((prefix, rest)) = word.split_once('\'')
        && lex.stopwords.contains(prefix)
    {
        return rest;
    }
    word
}

fn matched(
    doc: &Document,
    current: Occurrence,
    previous: Occurrence,
    word: crate::WordRef<'_>,
    distance: usize,
    titles: &mut Titles,
) -> Option<Span> {
    let paragraph = &doc.paragraphs[current.paragraph];
    let before = &doc.paragraphs[previous.paragraph];
    if before.section != paragraph.section {
        return None;
    }
    let first = doc.sentence(before, previous.sentence).words.at(previous.index).span;
    let opening = |at: Occurrence| opening(doc, &doc.paragraphs[at.paragraph], at.sentence, at.index);
    let deliberate = match opening(current) {
        Opening::Parallel => opening(previous) == Opening::Parallel,
        Opening::Quoted => distance <= 8 && opening(previous) == Opening::Quoted,
        Opening::Ordinary => false,
    };
    if deliberate
        || distance == 1 && intentional_pause(doc, first, word)
        || titles.separate(doc, (previous.paragraph, first), (current.paragraph, word.span))
    {
        return None;
    }
    Some(first)
}

fn opening(doc: &Document, paragraph: &crate::Paragraph, sentence: usize, index: usize) -> Opening {
    if index >= 2 {
        return Opening::Ordinary;
    }
    let s = doc.sentence(paragraph, sentence);
    if index == 0 && s.words.at(0).span.start - s.span.start <= 64 {
        let prefix = &doc.prose[s.span.start..s.words.at(0).span.start];
        if prefix.trim_end().ends_with(['"', '“', '«', '‘']) {
            return Opening::Quoted;
        }
    }
    if parallel_opening(doc, paragraph, sentence) {
        return Opening::Parallel;
    }
    Opening::Ordinary
}

fn parallel_opening(doc: &Document, paragraph: &crate::Paragraph, sentence: usize) -> bool {
    let words = doc.sentence(paragraph, sentence).words;
    if words.len() < 3 {
        return false;
    }
    let parallel = |candidate: usize| {
        let other = doc.sentence(paragraph, candidate).words;
        other.len() >= 3
            && other.at(0).sym == words.at(0).sym
            && other.at(1).sym == words.at(1).sym
            && other.at(2).sym != words.at(2).sym
    };
    let start = sentence.saturating_sub(2);
    let end = (sentence + 3).min(paragraph.sentence_count());
    (start..end).filter(|&i| i != sentence && parallel(i)).take(2).count() == 2
}

/// Whether a sentence cannot belong to a run of similar ones: it opens a parallel, or it is a title.
pub(crate) fn breaks_run(doc: &Document, paragraph: &crate::Paragraph, sentence: usize) -> bool {
    parallel_opening(doc, paragraph, sentence) || is_title(&doc.prose, doc.sentence(paragraph, sentence))
}

/// A line of a contents list, a caption, or a heading: every word that matters starts with a capital.
fn is_title(prose: &str, sentence: crate::SentenceRef<'_>) -> bool {
    titled(sentence.words.map(|word| &prose[word.span.start..word.span.end])).is_some_and(|capitals| capitals > 0)
}

/// Whether the line around a word is a title of two words or more, such as "CHAPTER IV.". A single
/// capitalized word may as well be the end of a wrapped sentence, and a quoted line is speech. Only
/// the word's own paragraph is read, so that an edit elsewhere cannot change the answer.
fn title_line(line: &str) -> bool {
    if line.trim_start().starts_with(['"', '“', '«', '‘']) {
        return false;
    }
    let words = line.split(|c: char| !c.is_alphanumeric() && !matches!(c, '\'' | '’'));
    titled(words.filter(|word| word.contains(char::is_alphanumeric))).is_some_and(|capitals| capitals > 1)
}

/// How many words start with a capital or a digit, or `None` if any word that matters does not.
fn titled<'a>(words: impl Iterator<Item = &'a str>) -> Option<usize> {
    const MINOR: [&str; 13] = ["a", "an", "and", "at", "by", "for", "in", "of", "on", "or", "the", "to", "with"];
    let mut capitals = 0;
    for word in words {
        if word.starts_with(|c: char| c.is_uppercase() || c.is_numeric()) {
            capitals += 1;
        } else if !MINOR.contains(&word) {
            return None;
        }
    }
    Some(capitals)
}

fn intentional_pause(doc: &Document, first: Span, second: crate::WordRef<'_>) -> bool {
    let gap = &doc.prose[first.end..second.span.start];
    gap.len() <= 12
        && matches!(gap.trim(), "," | "—" | "–" | "..." | "…")
        && crate::text::normalize::fold(first.slice(&doc.prose)) == *second.lower
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    #[test]
    fn chinese_echoes_need_touching_nonoverlapping_content_pairs() {
        let lex = Lexicons::shared().for_language("zh").unwrap();
        let ignore = WordSet::default();
        let text = "风吹过山谷，雪落在山谷。";
        let mut doc = Document::mechanical("t", text, Format::Plain);
        let scan = |doc: &Document, window, ignore: &WordSet| {
            collect(doc, &lex, ignore, EchoWindow::configured(window, 4, true, false, "zh-Hant"))
        };
        for window in [4, 5, 6] {
            let echoes = scan(&doc, window, &ignore);
            assert_eq!(echoes.len(), usize::from(window >= 5));
            if let Some(found) = echoes.first() {
                assert_eq!(found.distance, 5);
                assert_eq!(found.first.start, text.find("山谷").unwrap());
                assert_eq!(found.second.start, text.rfind("山谷").unwrap());
                assert_eq!(doc.text(found.second), "山谷");
            }
        }
        assert!(scan(&doc, 5, &WordSet::from_list(["山谷"])).is_empty());
        let end = text.rfind('谷').unwrap();
        doc.dialogue = vec![Span::new(end, end + '谷'.len_utf8())];
        assert!(scan(&doc, 5, &ignore).is_empty());
        for text in ["山山山", "山谷 山 谷", "山谷 山a谷", "山。山。", "山的 山的", "已经 已经"]
        {
            let doc = Document::mechanical("t", text, Format::Plain);
            assert!(scan(&doc, 6, &ignore).is_empty(), "{text}");
        }
    }

    #[test]
    fn consecutive_identical_pairs_use_the_nearest_non_overlapping_match() {
        let lex = Lexicons::shared();
        let ignore = WordSet::default();
        let unit = '山'.len_utf8();
        for text in ["山山山山", "山山山山山"] {
            let doc = Document::mechanical("t", text, Format::Plain);
            let scan = |window| collect(&doc, &lex, &ignore, EchoWindow::configured(window, 4, true, true, "zh"));
            assert!(scan(1).is_empty());
            let found = scan(2);
            assert_eq!(found.len(), text.chars().count() - 3);
            for (i, echo) in found.iter().enumerate() {
                assert_eq!(echo.distance, 2);
                assert_eq!(echo.first, Span::new(i * unit, (i + 2) * unit));
                assert_eq!(echo.second, Span::new(echo.first.end, (i + 4) * unit));
            }
        }
    }

    #[test]
    fn a_character_seed_can_start_inside_a_word_at_the_inclusive_boundary() {
        let doc = Document::mechanical("t", "アカカカカ", Format::Plain);
        let lex = Lexicons::shared();
        let ignore = WordSet::default();
        let mut state = EchoWindow::configured(2, 4, true, true, "zh");
        let mut facts = WordFacts::default();
        let mut at = "ア".len();
        for (i, c) in "カカカカ".chars().enumerate() {
            let start = at;
            let mut echo = None;
            let mut input = Input { doc: &doc, lex: &lex, ignore: &ignore, facts: &mut facts };
            let done = state.observe(&mut input, (0, 0), &mut at, &mut 1, |hit| echo = Some(hit));
            assert_eq!(at, start + c.len_utf8());
            assert_eq!(done, i == 3);
            assert_eq!(echo.is_some(), i == 2);
            if let Some(echo) = echo {
                assert_eq!((echo.first.start, echo.second.start, echo.distance), ("ア".len(), start, 2));
            }
        }
    }

    #[test]
    fn character_pairs_follow_scalars_inside_words_and_count_latin_letters() {
        let lex = Lexicons::shared();
        for (text, pair, distance) in
            [("カタカナ・カタコト", "カタ", 4), ("山谷 ABC，山谷", "山谷", 5), ("𠀀谷。𠀀谷", "𠀀谷", 2)]
        {
            let doc = Document::mechanical("t", text, Format::Plain);
            let scan = |echo_window| {
                let config = crate::AnalysisConfig {
                    language: "zh-Hant".into(),
                    character_echoes: true,
                    include_names: true,
                    echo_window,
                    ..Default::default()
                };
                configured(&doc, &lex, &config)
            };
            assert!(scan(distance - 1).is_empty(), "{text}");
            let found = scan(distance);
            assert_eq!(found.len(), 1, "{text}");
            assert_eq!((found[0].word.as_str(), found[0].distance), (pair, distance));
            assert_eq!(doc.text(found[0].first), pair);
            assert_eq!(doc.text(found[0].second), pair);
        }
    }

    #[test]
    fn pauses_compare_folded_spellings_and_titles_require_separate_lines() {
        let lex = Lexicons::shared();
        for (text, count) in [
            ("Éclair, éclair.", 0),
            ("Éclair et éclair.", 1),
            ("Quartz0a Quartz1a\nQuartz0a Quartz1a", 0),
            ("Quartz0a Quartz1a Quartz0a Quartz1a", 2),
            ("Quartz0a Quartz1a\n“Quartz0a Quartz1a”", 2),
            ("Quartz0a Quartz1a\nQuartz0a Quartz1a ends.", 2),
        ] {
            let doc = Document::mechanical("t", text, Format::Plain);
            assert_eq!(echoes(&doc, &lex, 50, 4, &WordSet::default(), true).len(), count, "{text}");
        }
    }

    #[test]
    fn skipped_dialogue_still_counts_toward_distance() {
        let mut doc = Document::mechanical("t", "quartzite quartzite quartzite", Format::Plain);
        let middle = doc.words().nth(1).unwrap().span;
        doc.dialogue = vec![middle];
        let lex = Lexicons::shared();
        let scan = |window, dialogue| {
            collect(&doc, &lex, &WordSet::default(), EchoWindow::configured(window, 4, true, dialogue, "en"))
        };
        assert!(scan(1, false).is_empty());
        let echoes = scan(2, false);
        assert_eq!(echoes.len(), 1);
        assert_eq!(echoes[0].distance, 2);
        assert_eq!(scan(2, true).len(), 2);
    }

    #[test]
    fn non_english_words_do_not_lose_plural_endings() {
        let doc = Document::mechanical("t", "lanterne lanternes lanterne", Format::Plain);
        let lex = Lexicons::shared().for_language("fr").unwrap();
        let found = collect(&doc, &lex, &WordSet::default(), EchoWindow::configured(2, 4, true, true, "fr"));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].distance, 2);
    }
}
