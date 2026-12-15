pub mod embedded;
pub mod frequency;
mod pattern;
pub mod user;

use std::collections::{HashMap, HashSet};

use crate::document::{Document, Sentence};
use crate::span::Span;
use crate::text::normalize::fold;
pub use frequency::EnglishFrequency;
use pattern::Pattern;
pub use pattern::PatternError;

#[derive(Debug, Clone, Default)]
pub struct WordSet(HashSet<String>);

impl WordSet {
    pub fn from_list<'a>(items: impl IntoIterator<Item = &'a str>) -> Self {
        Self(items.into_iter().map(fold).collect())
    }

    pub fn contains(&self, word: &str) -> bool {
        self.0.contains(word)
    }

    pub fn extend<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) {
        self.0.extend(items.into_iter().map(fold));
    }

    pub fn remove_all<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) {
        for i in items {
            self.0.remove(&fold(i));
        }
    }
}

/// Phrase patterns matched against the prose of each sentence. See [`pattern`] for the syntax.
#[derive(Debug, Clone, Default)]
pub struct PhraseSet {
    entries: Vec<Entry>,
    by_first: HashMap<String, Vec<Candidate>>,
    /// Groups that are turned off, one bit each.
    disabled: u8,
    /// Exact wordings the caller has excused from any pattern.
    ignored: HashSet<String>,
}

/// An entry that can start with the indexed word.
#[derive(Debug, Clone)]
struct Candidate {
    entry: u32,
    /// The words that can follow the first, when the pattern fixes them.
    second: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
struct Entry {
    pattern: Pattern,
    /// Which list the entry came from, for sets that combine several.
    group: u8,
}

#[derive(Debug, Clone)]
pub struct PhraseMatch {
    /// The matched words, case-folded.
    pub phrase: String,
    pub span: Span,
}

/// A match inside one sentence.
pub(crate) struct Hit<'a> {
    pub text: String,
    /// The entry as listed, which differs from `text` when it holds slots.
    pub entry: &'a str,
    pub group: u8,
    pub span: Span,
    /// Index of the first word after the match.
    pub next: usize,
}

impl PhraseSet {
    /// The longest phrase starting at word `i`; earlier groups win ties.
    pub(crate) fn match_at(&self, prose: &str, sentence: &Sentence, i: usize) -> Option<Hit<'_>> {
        self.match_group(prose, sentence, i, |_| true)
    }

    pub(crate) fn match_group(
        &self,
        prose: &str,
        sentence: &Sentence,
        i: usize,
        accept: impl Fn(u8) -> bool,
    ) -> Option<Hit<'_>> {
        let words = &sentence.words;
        let lower = words[i].lower.as_str();
        let first = pattern::key(lower);
        let candidates = self.by_first.get(first)?;
        // "cutting-edge" is one word here and two in a pattern.
        let whole = lower.trim_matches('_').len() == first.len();
        let following = words.get(i + 1).map_or("", |word| pattern::key(&word.lower));
        // Emphasis markers can belong to the word token ("_cold_").
        let start = words[i].span.start + (lower.len() - lower.trim_start_matches('_').len());
        let mut best: Option<(&Entry, usize)> = None;
        for candidate in candidates {
            if whole && candidate.second.as_ref().is_some_and(|second| !second.iter().any(|word| word == following)) {
                continue;
            }
            let entry = &self.entries[candidate.entry as usize];
            if self.disabled & (1 << entry.group) == 0
                && accept(entry.group)
                && let Some(end) = entry.pattern.match_end(prose, start, sentence.span.end)
                && best.is_none_or(|(_, longest)| end > longest)
            {
                best = Some((entry, end));
            }
        }
        let (entry, end) = best?;
        let span = Span::new(start, end);
        let text = pattern::matched_text(prose, span);
        if self.ignored.contains(&text) {
            return None;
        }
        let next = i + words[i..].partition_point(|w| w.span.start < end);
        Some(Hit { text, entry: &entry.pattern.source, group: entry.group, span, next })
    }

    /// # Errors
    /// Returns the first entry that is not a valid phrase.
    pub fn from_list<'a>(items: impl IntoIterator<Item = &'a str>) -> Result<Self, PatternError> {
        let mut set = Self::default();
        set.extend(items)?;
        Ok(set)
    }

    /// # Errors
    /// Returns the first entry that is not a valid phrase; earlier entries have been added.
    pub fn extend<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) -> Result<(), PatternError> {
        self.extend_group(items, 0)
    }

    fn extend_group<'a>(&mut self, items: impl IntoIterator<Item = &'a str>, group: u8) -> Result<(), PatternError> {
        for item in items {
            let pattern = Pattern::parse(item)?;
            self.ignored.remove(&pattern.source);
            if self.entries.iter().any(|e| e.group == group && e.pattern.source == pattern.source) {
                continue;
            }
            self.index(self.entries.len(), &pattern);
            self.entries.push(Entry { pattern, group });
        }
        Ok(())
    }

    /// Entries grouped by the first word of the `# --- Heading ---` above them.
    fn from_sections(source: &str, group: impl Fn(&str) -> u8) -> Result<Self, PatternError> {
        let mut set = Self::default();
        let mut current = 0;
        for line in source.lines().map(str::trim) {
            if let Some(heading) = line.strip_prefix("# --- ") {
                current = group(heading.split([' ', ':', '/']).next().unwrap_or_default());
            } else if !line.is_empty() && !line.starts_with('#') {
                set.extend_group([line], current)?;
            }
        }
        Ok(set)
    }

    fn index(&mut self, at: usize, pattern: &Pattern) {
        for (first, second) in pattern.openings() {
            let list = self.by_first.entry(first.to_owned()).or_default();
            match list.last_mut().filter(|last| last.entry == at as u32) {
                Some(last) => match (&mut last.second, second) {
                    (Some(known), Some(more)) => known.extend(more),
                    (known, _) => *known = None,
                },
                None => list.push(Candidate { entry: at as u32, second }),
            }
        }
    }

    fn enable_group(&mut self, group: u8, enabled: bool) {
        let bit = 1 << group;
        self.disabled = if enabled { self.disabled & !bit } else { self.disabled | bit };
    }

    /// Drops matching entries, and excuses these exact wordings from entries with slots.
    pub fn remove_all<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) {
        self.ignored.extend(items.into_iter().map(pattern::normalize));
        let ignored = &self.ignored;
        self.entries.retain(|entry| !ignored.contains(&entry.pattern.source));
        self.by_first.clear();
        let entries = std::mem::take(&mut self.entries);
        for (at, entry) in entries.iter().enumerate() {
            self.index(at, &entry.pattern);
        }
        self.entries = entries;
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn find(&self, doc: &Document) -> Vec<PhraseMatch> {
        let mut out = Vec::new();
        for sentence in doc.sentences() {
            let mut i = 0;
            while i < sentence.words.len() {
                i = match self.match_at(&doc.prose, sentence, i) {
                    Some(hit) => {
                        out.push(PhraseMatch { phrase: hit.text, span: hit.span });
                        hit.next
                    }
                    None => i + 1,
                };
            }
        }
        out
    }
}

/// The lists behind the cliche rules. Each can be switched off on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClicheList {
    /// Entries the caller added.
    Custom,
    Idioms,
    Fiction,
    EssayCorporate,
    Redundancies,
    AiSlop,
}

impl ClicheList {
    const ALL: [Self; 6] =
        [Self::Custom, Self::Idioms, Self::Fiction, Self::EssayCorporate, Self::Redundancies, Self::AiSlop];

    pub fn rule(self) -> &'static str {
        match self {
            Self::Custom => "cliche",
            Self::Idioms => "cliche-idiom",
            Self::Fiction => "cliche-fiction",
            Self::EssayCorporate => "cliche-essay",
            Self::Redundancies => "redundancy",
            Self::AiSlop => "ai-prose",
        }
    }
}

/// Stock phrases from every list. A passage yields one finding even when lists overlap.
#[derive(Debug, Clone, Default)]
pub struct Cliches {
    set: PhraseSet,
    /// Characters speak in idioms, so quoted ones are left alone unless this is set.
    pub idioms_in_quotes: bool,
}

impl Cliches {
    fn builtin() -> Result<Self, PatternError> {
        use embedded::*;
        let mut set = PhraseSet::default();
        for (list, source) in [
            (ClicheList::Idioms, CLICHE_IDIOMS),
            (ClicheList::Fiction, CLICHE_FICTION),
            (ClicheList::EssayCorporate, CLICHE_ESSAY_CORPORATE),
            (ClicheList::Redundancies, REDUNDANCIES),
            (ClicheList::AiSlop, AI_SLOP),
        ] {
            set.extend_group(lines(source), list as u8)?;
        }
        Ok(Self { set, ..Default::default() })
    }

    pub fn enable(&mut self, list: ClicheList, enabled: bool) {
        self.set.enable_group(list as u8, enabled);
    }

    /// # Errors
    /// Returns the first entry that is not a valid phrase.
    pub fn extend<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) -> Result<(), PatternError> {
        self.set.extend_group(items, ClicheList::Custom as u8)
    }

    pub fn remove_all<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) {
        self.set.remove_all(items);
    }

    pub(crate) fn match_at(&self, prose: &str, sentence: &Sentence, i: usize, quoted: bool) -> Option<Hit<'_>> {
        let idioms = !quoted || self.idioms_in_quotes;
        self.set.match_group(prose, sentence, i, |group| idioms || group != ClicheList::Idioms as u8)
    }
}

/// How a filter word puts distance between the reader and the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterKind {
    /// "saw", "heard".
    Sensory,
    /// "thought", "realized".
    Cognitive,
    /// "could see", "began to".
    Distancing,
}

#[derive(Debug, Clone, Default)]
pub struct Filters {
    set: PhraseSet,
    /// Filter words are natural in speech, so quoted ones are left alone unless this is set.
    pub in_quotes: bool,
}

impl Filters {
    fn builtin() -> Result<Self, PatternError> {
        let set = PhraseSet::from_sections(embedded::FILTER_WORDS, |heading| match heading {
            "Cognitive" => FilterKind::Cognitive as u8,
            "Distancing" => FilterKind::Distancing as u8,
            _ => FilterKind::Sensory as u8,
        })?;
        Ok(Self { set, in_quotes: false })
    }

    pub fn enable(&mut self, kind: FilterKind, enabled: bool) {
        self.set.enable_group(kind as u8, enabled);
    }

    /// # Errors
    /// Returns the first entry that is not a valid phrase.
    pub fn extend<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) -> Result<(), PatternError> {
        // Outside the built-in groups, so no toggle hides a word the author asked for.
        self.set.extend_group(items, FilterKind::Distancing as u8 + 1)
    }

    pub fn remove_all<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) {
        self.set.remove_all(items);
    }

    pub(crate) fn match_at(&self, prose: &str, sentence: &Sentence, i: usize, quoted: bool) -> Option<Hit<'_>> {
        (self.in_quotes || !quoted).then(|| self.set.match_at(prose, sentence, i)).flatten()
    }
}

/// What a word or phrase from the hedge list does to its sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HedgeKind {
    /// Uncertainty and approximation: "perhaps", "sort of".
    Hedge,
    /// Throat-clearing: "of course", "to be honest".
    Filler,
    /// Boosters: "very", "utterly".
    Intensifier,
    /// "suddenly", "all of a sudden".
    Pacing,
}

impl HedgeKind {
    pub const ALL: [Self; 4] = [Self::Hedge, Self::Filler, Self::Intensifier, Self::Pacing];

    pub const fn rule(self) -> &'static str {
        match self {
            Self::Hedge => "hedge",
            Self::Filler => "filler",
            Self::Intensifier => "intensifier",
            Self::Pacing => "pacing",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Hedges {
    set: PhraseSet,
    /// Speech is full of hedges, so quoted ones are left alone unless this is set.
    pub in_quotes: bool,
}

impl Hedges {
    fn builtin() -> Result<Self, PatternError> {
        let set = PhraseSet::from_sections(embedded::HEDGES, |heading| match heading {
            "Filler" => HedgeKind::Filler as u8,
            "Intensifiers" => HedgeKind::Intensifier as u8,
            "Pacing" => HedgeKind::Pacing as u8,
            _ => HedgeKind::Hedge as u8,
        })?;
        Ok(Self { set, in_quotes: false })
    }

    pub fn enable(&mut self, kind: HedgeKind, enabled: bool) {
        self.set.enable_group(kind as u8, enabled);
    }

    /// # Errors
    /// Returns the first entry that is not a valid phrase.
    pub fn extend<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) -> Result<(), PatternError> {
        self.set.extend(items)
    }

    pub fn remove_all<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) {
        self.set.remove_all(items);
    }

    pub(crate) fn match_at(
        &self,
        prose: &str,
        sentence: &Sentence,
        i: usize,
        quoted: bool,
    ) -> Option<(Hit<'_>, HedgeKind)> {
        if quoted && !self.in_quotes {
            return None;
        }
        let hit = self.set.match_at(prose, sentence, i)?;
        let kind = HedgeKind::ALL[hit.group as usize];
        Some((hit, kind))
    }
}

pub(crate) fn cliche_rule(group: u8) -> &'static str {
    ClicheList::ALL[group as usize].rule()
}

/// How marked a speech verb is, following the tiers of `data/dialogue-tags.txt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TagRegister {
    /// `said`, `asked`, and other tags readers pass over.
    Core,
    /// Discourse verbs such as `added` and `insisted`.
    Neutral,
    /// Volume and cadence, such as `whispered`.
    Delivery,
    /// Tone and emotion, such as `pleaded`.
    Emotion,
    /// Multi-word tags such as `chimed in`.
    Phrasal,
}

impl TagRegister {
    pub const ALL: [Self; 5] = [Self::Core, Self::Neutral, Self::Delivery, Self::Emotion, Self::Phrasal];
}

/// Verbs that attribute speech or thought, and the actions often mispunctuated as if they did.
#[derive(Debug, Clone, Default)]
pub struct TagLexicon {
    speech: PhraseSet,
    bookisms: PhraseSet,
    /// Also report the mild tier of said-bookisms ("announced", "pleaded").
    pub mild_bookisms: bool,
    pub thought: PhraseSet,
    pub beats: PhraseSet,
    flagged: u8,
}

impl TagLexicon {
    fn builtin() -> Result<Self, PatternError> {
        use embedded::*;
        let mut speech = PhraseSet::default();
        let mut tier = 0;
        for line in DIALOGUE_TAGS.lines().map(str::trim) {
            if line.starts_with("# --- TIER") {
                tier += 1;
            } else if !line.is_empty() && !line.starts_with('#') {
                // A verb also listed in a later tier keeps its first, plainer register.
                if !speech.entries.iter().any(|e| e.pattern.source == line) {
                    speech.extend_group([line], TagRegister::ALL[tier - 1] as u8)?;
                }
            }
        }
        let mut bookisms = PhraseSet::default();
        let mut mild = 0;
        for line in SAID_BOOKISMS.lines().map(str::trim) {
            if line.starts_with("# --- Mild") {
                mild = 1;
            } else if !line.is_empty() && !line.starts_with('#') {
                bookisms.extend_group([line], mild)?;
            }
        }
        Ok(Self {
            speech,
            bookisms,
            mild_bookisms: true,
            thought: PhraseSet::from_list(lines(THOUGHT_TAGS))?,
            beats: PhraseSet::from_list(lines(DIALOGUE_TAGS_INVALID_BEATS))?,
            flagged: 0,
        })
    }

    /// Reports every tag in these registers as showy, beyond the said-bookisms.
    pub fn flag(&mut self, registers: &[TagRegister]) {
        self.flagged = registers.iter().fold(0, |mask, &register| mask | 1 << register as u8);
    }

    pub(crate) fn is_flagged(&self, register: TagRegister) -> bool {
        self.flagged & (1 << register as u8) != 0
    }

    pub(crate) fn bookism_at(&self, prose: &str, sentence: &Sentence, i: usize) -> Option<Hit<'_>> {
        self.bookisms.match_group(prose, sentence, i, |mild| mild == 0 || self.mild_bookisms)
    }

    pub(crate) fn speech_at(&self, prose: &str, sentence: &Sentence, i: usize) -> Option<(Hit<'_>, TagRegister)> {
        let hit = self.speech.match_at(prose, sentence, i)?;
        let register = TagRegister::ALL[hit.group as usize];
        Some((hit, register))
    }
}

/// A `weak verb + noun` phrase and the stronger verb it could be replaced with
/// ("make a decision" -> "decide"), matched the same way as [`PhraseSet`].
#[derive(Debug, Clone, Default)]
pub struct NominalizationSet {
    phrases: PhraseSet,
    suggestions: HashMap<String, String>,
}

impl NominalizationSet {
    pub(crate) fn match_at(&self, prose: &str, sentence: &Sentence, i: usize) -> Option<Hit<'_>> {
        self.phrases.match_at(prose, sentence, i)
    }
    /// Parses `phrase\tsuggested verb` rows, one per line.
    ///
    /// # Errors
    /// Returns the first phrase that is not a valid pattern.
    pub fn from_tsv(src: &str) -> Result<Self, PatternError> {
        let mut set = Self::default();
        for line in src.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let Some((phrase, verb)) = line.split_once('\t') else { continue };
            set.phrases.extend([phrase])?;
            set.suggestions.insert(pattern::normalize(phrase), verb.trim().to_string());
        }
        Ok(set)
    }

    pub fn find(&self, doc: &Document) -> Vec<PhraseMatch> {
        self.phrases.find(doc)
    }

    /// The suggested verb for a listed phrase (already folded).
    pub fn suggestion(&self, phrase: &str) -> Option<&str> {
        self.suggestions.get(phrase).map(String::as_str)
    }
}

/// Built-in word lists merged with the user's additions and removals.
#[derive(Debug, Clone)]
pub struct Lexicons {
    pub stopwords: WordSet,
    pub not_adverbs: WordSet,
    pub filter: Filters,
    pub hedges: Hedges,
    pub cliches: Cliches,
    pub tics: PhraseSet,
    pub irregular_participles: WordSet,
    /// Participles that describe a state unless `by` follows.
    pub adjectival_participles: WordSet,
    pub tags: TagLexicon,
    pub nominalizations: NominalizationSet,
    pub english_frequency: EnglishFrequency,
}

impl Lexicons {
    /// Built-in tables shared across documents; custom lexicons remain caller-owned.
    pub fn shared() -> std::sync::Arc<Self> {
        static BUILTIN: std::sync::OnceLock<std::sync::Arc<Lexicons>> = std::sync::OnceLock::new();
        BUILTIN.get_or_init(|| std::sync::Arc::new(Self::default())).clone()
    }
}

impl Default for Lexicons {
    fn default() -> Self {
        Self::builtin().expect("bundled word lists hold valid phrases")
    }
}

impl Lexicons {
    fn builtin() -> Result<Self, PatternError> {
        use embedded::*;
        Ok(Self {
            stopwords: WordSet::from_list(lines(STOPWORDS)),
            not_adverbs: WordSet::from_list(lines(NOT_ADVERBS)),
            filter: Filters::builtin()?,
            hedges: Hedges::builtin()?,
            cliches: Cliches::builtin()?,
            tics: PhraseSet::default(),
            irregular_participles: WordSet::from_list(lines(IRREGULAR_PARTICIPLES)),
            adjectival_participles: WordSet::from_list(lines(ADJECTIVAL_PARTICIPLES)),
            tags: TagLexicon::builtin()?,
            nominalizations: NominalizationSet::from_tsv(NOMINALIZATIONS)?,
            english_frequency: EnglishFrequency::default(),
        })
    }
}
