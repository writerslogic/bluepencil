pub mod embedded;
pub mod frequency;
mod pattern;
mod stopwords;
pub mod user;

use std::sync::OnceLock;

use crate::SentenceRef;
use crate::span::Span;
use crate::text::normalize::fold;
use foldhash::{HashMap, HashMapExt, HashSet, HashSetExt};
pub use frequency::EnglishFrequency;
use pattern::Pattern;
pub use pattern::PatternError;
pub(crate) use pattern::key_range;
pub(crate) use stopwords::{bundled, has_list};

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

/// One-based index into the buckets of a single, unchanged phrase set.
pub(crate) type Bucket = std::num::NonZeroU32;

/// Phrase patterns matched against the prose of each sentence. See [`pattern`] for the syntax.
#[derive(Debug, Clone, Default)]
pub struct PhraseSet {
    entries: Vec<Entry>,
    by_first: HashMap<String, Bucket>,
    buckets: Vec<Candidates>,
    /// Groups that are turned off, one bit each.
    disabled: u8,
    /// Exact wordings the caller has excused from any pattern.
    ignored: HashSet<String>,
}

#[derive(Debug, Clone, Default)]
struct Candidates {
    /// A hyphenated first token can already contain the next word of the pattern.
    all: Vec<usize>,
    by_second: Option<Box<SecondIndex>>,
}

#[derive(Debug, Clone, Default)]
struct SecondIndex {
    exact: HashMap<Box<str>, Vec<usize>>,
    open: Vec<usize>,
}

impl SecondIndex {
    fn add(&mut self, first: &str, at: usize, pattern: &Pattern) {
        let Some(words) = pattern.second_words(first) else {
            self.open.push(at);
            return;
        };
        for word in words {
            if let Some(list) = self.exact.get_mut(word) {
                if list.last() != Some(&at) {
                    list.push(at);
                }
            } else {
                self.exact.insert(word.into(), vec![at]);
            }
        }
    }
}

#[derive(Debug, Clone)]
struct Entry {
    pattern: Pattern,
    /// Which list the entry came from, for sets that combine several.
    group: u8,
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

/// A word of a sentence at which phrases may start, prepared once for every list.
#[derive(Clone, Copy)]
pub(crate) struct Start<'a> {
    prose: &'a str,
    sentence: SentenceRef<'a>,
    word: usize,
    key: &'a str,
    bucket: Option<Bucket>,
}

impl<'a> Start<'a> {
    pub(crate) fn new(prose: &'a str, sentence: SentenceRef<'a>, word: usize) -> Self {
        Self { prose, sentence, word, key: sentence.words.phrase_key(word), bucket: None }
    }

    pub(crate) fn indexed(prose: &'a str, sentence: SentenceRef<'a>, word: usize, bucket: Bucket) -> Self {
        Self { bucket: Some(bucket), ..Self::new(prose, sentence, word) }
    }

    fn following(self, i: usize, from: usize) -> Option<(&'a str, usize)> {
        let words = self.sentence.words;
        let limit = self.sentence.span.end;
        let Some(next) = words.get(i) else {
            return (!self.prose[from..limit].contains(char::is_alphanumeric)).then_some(("", limit));
        };
        let key = words.phrase_key(i);
        let end = pattern::next_word_end(self.prose, from, limit, next.span, key)?;
        Some((key, end))
    }
}

impl PhraseSet {
    pub(crate) fn bucket(&self, key: &str) -> Option<Bucket> {
        self.by_first.get(key).copied()
    }

    fn candidates(&self, bucket: Bucket) -> &Candidates {
        &self.buckets[bucket.get() as usize - 1]
    }

    /// The longest phrase that starts there; earlier groups win ties.
    pub(crate) fn match_at(&self, start: Start<'_>) -> Option<Hit<'_>> {
        self.match_group(start, |_| true)
    }

    pub(crate) fn match_group(&self, start: Start<'_>, accept: impl Fn(u8) -> bool) -> Option<Hit<'_>> {
        let Start { prose, sentence, word: i, key: first, bucket } = start;
        let candidates = self.candidates(bucket.or_else(|| self.bucket(first))?);
        let words = sentence.words;
        let word = words.at(i);
        let lower = word.lower.as_str();
        // "cutting-edge" is one word here and two in a pattern.
        let whole = lower.trim_matches('_').len() == first.len();
        let following = if whole { start.following(i + 1, word.span.end) } else { None };
        let (exact, open, check_second) = match (&candidates.by_second, following.map(|(key, _)| key)) {
            (Some(index), Some(following)) => {
                (index.exact.get(following).map_or(&[][..], Vec::as_slice), index.open.as_slice(), None)
            }
            (_, key) => (candidates.all.as_slice(), &[][..], key),
        };
        let third = std::cell::LazyCell::new(|| start.following(i + 2, following?.1).map(|(key, _)| key));
        // Emphasis markers can belong to the word token ("_cold_").
        let start = word.span.start + (lower.len() - lower.trim_start_matches('_').len());
        let mut best: Option<(usize, usize)> = None;
        for &at in exact.iter().chain(open) {
            let entry = &self.entries[at];
            if self.disabled & (1 << entry.group) != 0
                || !accept(entry.group)
                || check_second.is_some_and(|next| !entry.pattern.continues(first, next))
            {
                continue;
            }
            if let Some((second, _)) = following
                && let Some(expected) = entry.pattern.required_third(second)
                && third.is_some_and(|key| key != expected)
            {
                continue;
            }
            if let Some(end) = entry.pattern.match_end(prose, start, sentence.span.end)
                && best.is_none_or(|(earlier, longest)| end > longest || end == longest && at < earlier)
            {
                best = Some((at, end));
            }
        }
        let (at, end) = best?;
        let entry = &self.entries[at];
        let span = Span::new(start, end);
        let text = pattern::matched_text(prose, span);
        if self.ignored.contains(&text) {
            return None;
        }
        let next = i + words.slice(i..).partition_point(|w| w.span.start < end);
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

    /// Phrases to match as written, for text that did not come from someone who knows the pattern
    /// syntax. `really?` matches "Really?" and `well...` matches "well…", and neither matches without
    /// its punctuation.
    ///
    /// # Errors
    /// Returns the first entry without a letter or digit.
    pub fn from_literal<'a>(items: impl IntoIterator<Item = &'a str>) -> Result<Self, PatternError> {
        let mut set = Self::default();
        set.extend_literal(items)?;
        Ok(set)
    }

    /// Adds phrases as [`PhraseSet::from_literal`] reads them.
    ///
    /// # Errors
    /// Returns the first entry without a letter or digit; earlier entries have been added.
    pub fn extend_literal<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) -> Result<(), PatternError> {
        self.extend_literal_group(items, 0)
    }

    fn extend_group<'a>(&mut self, items: impl IntoIterator<Item = &'a str>, group: u8) -> Result<(), PatternError> {
        for item in items {
            self.add(Pattern::parse(item)?, group);
        }
        Ok(())
    }

    fn extend_literal_group<'a>(
        &mut self,
        items: impl IntoIterator<Item = &'a str>,
        group: u8,
    ) -> Result<(), PatternError> {
        for item in items {
            self.add(Pattern::literal(item)?, group);
        }
        Ok(())
    }

    fn add(&mut self, pattern: Pattern, group: u8) {
        self.ignored.remove(&pattern.source);
        if let Some(bucket) = self.bucket(pattern.first())
            && self.candidates(bucket).all.iter().any(|&at| {
                let entry = &self.entries[at];
                entry.group == group && entry.pattern == pattern
            })
        {
            return;
        }
        self.entries.push(Entry { pattern, group });
        self.index(self.entries.len() - 1);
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

    fn index(&mut self, at: usize) {
        let entries = &self.entries;
        entries[at].pattern.openings(|first| {
            let bucket = self.by_first.get(first).copied().unwrap_or_else(|| {
                self.buckets.push(Candidates::default());
                let id = u32::try_from(self.buckets.len()).expect("too many phrase openings");
                let bucket = Bucket::new(id).expect("just pushed");
                self.by_first.insert(first.to_owned(), bucket);
                bucket
            });
            let list = &mut self.buckets[bucket.get() as usize - 1];
            if list.all.last() == Some(&at) {
                return;
            }
            list.all.push(at);
            if let Some(index) = &mut list.by_second {
                index.add(first, at, &entries[at].pattern);
            } else if list.all.len() > 4 {
                // Short lists compare the compiled words directly, without a second table or copied keys.
                let mut index = Box::<SecondIndex>::default();
                for &id in &list.all {
                    index.add(first, id, &entries[id].pattern);
                }
                list.by_second = Some(index);
            }
        });
    }

    fn enable_group(&mut self, group: u8, enabled: bool) {
        let bit = 1 << group;
        self.disabled = if enabled { self.disabled & !bit } else { self.disabled | bit };
    }

    /// Drops matching entries, and excuses these exact wordings from entries with slots.
    pub fn remove_all<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) {
        let before = self.ignored.len();
        self.ignored.extend(items.into_iter().map(pattern::normalize));
        if self.ignored.len() == before {
            return;
        }
        let ignored = &self.ignored;
        self.entries.retain(|entry| !ignored.contains(&entry.pattern.source));
        self.by_first.clear();
        self.buckets.clear();
        for at in 0..self.entries.len() {
            self.index(at);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn lists(&self, phrase: &str) -> bool {
        self.entries.iter().any(|entry| entry.pattern.source == phrase)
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

    pub const fn rule(self) -> &'static str {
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
    pub(crate) fn bucket(&self, key: &str) -> Option<Bucket> {
        self.set.bucket(key)
    }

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

    /// Adds phrases as [`PhraseSet::from_literal`] reads them.
    ///
    /// # Errors
    /// Returns the first entry without a letter or digit.
    pub fn extend_literal<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) -> Result<(), PatternError> {
        self.set.extend_literal_group(items, ClicheList::Custom as u8)
    }

    pub fn remove_all<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) {
        self.set.remove_all(items);
    }

    pub(crate) fn match_at(&self, start: Start<'_>, quoted: bool) -> Option<Hit<'_>> {
        let idioms = !quoted || self.idioms_in_quotes;
        self.set.match_group(start, |group| idioms || group != ClicheList::Idioms as u8)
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
    pub(crate) fn bucket(&self, key: &str) -> Option<Bucket> {
        self.set.bucket(key)
    }

    /// Outside the built-in groups, so no toggle hides a word the author asked for.
    const CUSTOM: u8 = FilterKind::Distancing as u8 + 1;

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
        self.set.extend_group(items, Self::CUSTOM)
    }

    /// Adds phrases as [`PhraseSet::from_literal`] reads them.
    ///
    /// # Errors
    /// Returns the first entry without a letter or digit.
    pub fn extend_literal<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) -> Result<(), PatternError> {
        self.set.extend_literal_group(items, Self::CUSTOM)
    }

    pub fn remove_all<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) {
        self.set.remove_all(items);
    }

    pub(crate) fn reads(&self, quoted: bool) -> bool {
        self.in_quotes || !quoted
    }

    pub(crate) fn match_at(&self, start: Start<'_>) -> Option<Hit<'_>> {
        self.set.match_at(start)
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
    pub(crate) fn bucket(&self, key: &str) -> Option<Bucket> {
        self.set.bucket(key)
    }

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

    /// Adds phrases as [`PhraseSet::from_literal`] reads them.
    ///
    /// # Errors
    /// Returns the first entry without a letter or digit.
    pub fn extend_literal<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) -> Result<(), PatternError> {
        self.set.extend_literal(items)
    }

    pub fn remove_all<'a>(&mut self, items: impl IntoIterator<Item = &'a str>) {
        self.set.remove_all(items);
    }

    pub(crate) fn reads(&self, quoted: bool) -> bool {
        self.in_quotes || !quoted
    }

    pub(crate) fn match_at(&self, start: Start<'_>) -> Option<(Hit<'_>, HedgeKind)> {
        let hit = self.set.match_at(start)?;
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
    /// Every form of every speech verb and phrase, for `speech_register`.
    registers: OnceLock<HashMap<String, TagRegister>>,
}

impl TagLexicon {
    fn builtin() -> Result<Self, PatternError> {
        use embedded::*;
        let mut speech = PhraseSet::default();
        let mut listed = HashSet::new();
        let mut tier = 0;
        for line in DIALOGUE_TAGS.lines().map(str::trim) {
            if line.starts_with("# --- TIER") {
                tier += 1;
            } else if !line.is_empty() && !line.starts_with('#') {
                // A verb also listed in a later tier keeps its first, plainer register.
                if listed.insert(line) {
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
            registers: OnceLock::new(),
        })
    }

    /// How marked a speech verb is, or `None` for a word that is not one. Any form will do
    /// ("whisper", "whispering"), as will a listed phrase ("chimed in"). A said-bookism that no
    /// tier lists, such as `opined`, counts as [`TagRegister::Emotion`].
    pub fn speech_register(&self, verb: &str) -> Option<TagRegister> {
        let registers = self.registers.get_or_init(|| {
            let speech = self
                .speech
                .entries
                .iter()
                .map(|entry| (entry.pattern.source.as_str(), TagRegister::ALL[entry.group as usize]));
            let bookisms =
                self.bookisms.entries.iter().map(|entry| (entry.pattern.source.as_str(), TagRegister::Emotion));
            let listed = speech.chain(bookisms);
            let mut registers = HashMap::new();
            for (verb, register) in listed.clone() {
                registers.entry(verb.to_owned()).or_insert(register);
            }
            for (entry, register) in listed {
                let (verb, rest) = entry.split_at(entry.find(' ').unwrap_or(entry.len()));
                let forms: Vec<_> =
                    pattern::inflections(verb).into_iter().skip(1).map(|form| format!("{form}{rest}")).collect();
                // The list holds inflected verbs too, and those have no forms of their own.
                if forms.iter().any(|form| self.speech.lists(form) || self.bookisms.lists(form)) {
                    for form in forms {
                        registers.entry(form).or_insert(register);
                    }
                }
            }
            registers
        });
        registers.get(&pattern::normalize(verb)).copied()
    }

    /// Reports every tag in these registers as showy, beyond the said-bookisms.
    pub fn flag(&mut self, registers: &[TagRegister]) {
        self.flagged = registers.iter().fold(0, |mask, &register| mask | 1 << register as u8);
    }

    pub(crate) fn is_flagged(&self, register: TagRegister) -> bool {
        self.flagged & (1 << register as u8) != 0
    }

    pub(crate) fn bookism_at(&self, start: Start<'_>) -> Option<Hit<'_>> {
        self.bookisms.match_group(start, |mild| mild == 0 || self.mild_bookisms)
    }

    pub(crate) fn speech_at(&self, start: Start<'_>) -> Option<(Hit<'_>, TagRegister)> {
        let hit = self.speech.match_at(start)?;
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
    pub(crate) fn bucket(&self, key: &str) -> Option<Bucket> {
        self.phrases.bucket(key)
    }

    pub(crate) fn match_at(&self, start: Start<'_>) -> Option<Hit<'_>> {
        self.phrases.match_at(start)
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
    /// A word's opening stop word elided before an apostrophe is not part of it, as in French
    /// `l'homme` and Italian `dell'anno`. Only a bundled language list sets this: in English `I'd` is
    /// one word.
    pub elided_stopwords: bool,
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
            elided_stopwords: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Format};

    fn first_word(doc: &Document) -> Start<'_> {
        Start::new(&doc.prose, doc.sentences().next().unwrap(), 0)
    }

    #[test]
    fn dispatch_agrees_with_trying_every_entry_in_order() {
        let cases = [
            "Cold 22.",
            "Cold 22 days.",
            "Cold‑22.",
            "Cold 冬天。",
            "Cold a'2.",
            "Cold day’s.",
            "Cold Élodie.",
            "Cold `hidden` day.",
            "Cold day\u{ad}s.",
            "Cold **day**.",
            "Cold-day.",
            "Cold day-trip.",
            "Cold day.",
            "Cold very day.",
            "Cold as ice.",
            "Cold ice.",
            "Cold Mara’s heart.",
            "Cold wet weather.",
            "Cold — light.",
            "Cold: day.",
            "Cold!",
            "Cold",
            "Cold as 22.",
            "Cold winter 冬天。",
            "Cold as-ice.",
            "Cold reminder of it.",
            "Cold reminder reminder of it.",
            "Cold stark reminder of it.",
            "Cold stark-reminder of it.",
            "Cold stark warning of it.",
            "Cold stark 22 reminder of it.",
        ]
        .map(|text| Document::mechanical("t", text, Format::Markdown));
        let compare = |set: &PhraseSet| {
            for doc in &cases {
                let start = first_word(doc);
                assert_eq!(start.key, "cold");
                let from = start.sentence.words.at(0).span.start;
                let expected = set
                    .entries
                    .iter()
                    .rev()
                    .filter(|entry| set.disabled & (1 << entry.group) == 0)
                    .filter_map(|entry| {
                        let end = entry.pattern.match_end(&doc.prose, from, start.sentence.span.end)?;
                        Some((entry.pattern.source.as_str(), entry.group, Span::new(from, end)))
                    })
                    .max_by_key(|(_, _, span)| span.end)
                    .filter(|(_, _, span)| !set.ignored.contains(&pattern::matched_text(&doc.prose, *span)));
                let indexed = Start::indexed(&doc.prose, start.sentence, 0, set.bucket(start.key).unwrap());
                for prepared in [start, indexed] {
                    let actual = set.match_at(prepared).map(|hit| (hit.entry, hit.group, hit.span));
                    assert_eq!(actual, expected, "{}", doc.source);
                }
            }
        };
        let mut set = PhraseSet::from_list(["warm", "cold", "cold 22", "cold 冬天", "cold day"]).unwrap();
        compare(&set);
        let extra = [
            "cold {very|} day",
            "{cold|cold as} ice",
            "cold {whose} heart",
            "cold ...2 weather",
            "cold, light",
            "cold a'2",
            "cold day's",
            "cold Élodie",
            "cold as ice",
            "cold as 22",
            "cold winter 冬天",
            "cold ...1 reminder {of|that}",
        ];
        set.extend_group(extra, 1).unwrap();
        set.extend_literal_group(["cold!", "cold: day"], 2).unwrap();
        compare(&set);
        set.enable_group(1, false);
        compare(&set);
        set.enable_group(1, true);
        set.remove_all(["warm", "cold!", "cold: day", "cold very day"]);
        compare(&set);
        set.remove_all(extra);
        compare(&set);
    }

    #[test]
    fn tokenized_openings_keep_alternatives_compounds_and_open_slots() {
        let mut set = PhraseSet::from_list([
            "{cold as|cold like|cool as} ice",
            "cold {black|grey} stone",
            "cold ...2 day",
            "cold, light",
            "cold shoulder",
            "cold",
        ])
        .unwrap();
        set.extend_literal(["cold!"]).unwrap();
        for (text, entry, next) in [
            ("Cold like ice.", "{cold as|cold like|cool as} ice", 3),
            ("Cool as ice.", "{cold as|cold like|cool as} ice", 3),
            ("_Cold_ *grey* stone.", "cold {black|grey} stone", 3),
            ("Cold winter day.", "cold ...2 day", 3),
            ("Cold — light.", "cold, light", 2),
            ("Cold‑shoulder.", "cold shoulder", 1),
            ("Cold!", "cold!", 1),
            ("Cold.", "cold", 1),
        ] {
            let doc = Document::mechanical("t", text, Format::Plain);
            let hit = set.match_at(first_word(&doc)).unwrap();
            assert_eq!((hit.entry, hit.next), (entry, next), "{text}");
            assert_eq!(hit.span.slice(text), text.trim_start_matches('_').trim_end_matches('.'));
        }
    }

    #[test]
    fn earlier_entries_win_ties_across_groups_before_and_after_indexing() {
        let mut lists = Cliches::default();
        let idioms = ClicheList::Idioms as u8;
        let custom = ClicheList::Custom as u8;
        lists.set.extend_group(["cold {very|} night"], idioms).unwrap();
        lists.extend(["cold night"]).unwrap();
        let doc = Document::mechanical("t", "Cold night.", Format::Plain);
        let start = first_word(&doc);
        assert_eq!(lists.match_at(start, false).unwrap().group, idioms);
        lists.extend(["cold air", "cold feet", "cold rain", "cold night air"]).unwrap();
        assert_eq!(lists.match_at(start, false).unwrap().group, idioms);
        assert_eq!(lists.match_at(start, true).unwrap().group, custom);
        lists.enable(ClicheList::Idioms, false);
        assert_eq!(lists.match_at(start, false).unwrap().group, custom);
        lists.enable(ClicheList::Idioms, true);
        lists.remove_all(["cold night"]);
        assert!(lists.match_at(start, false).is_none());
        lists.extend_literal(["Cold NIGHT"]).unwrap();
        assert_eq!(lists.match_at(start, false).unwrap().group, idioms);
        let longer = Document::mechanical("t", "Cold night air.", Format::Plain);
        assert_eq!(lists.match_at(first_word(&longer), false).unwrap().entry, "cold night air");
    }

    #[test]
    fn speech_verbs_are_known_in_every_form() {
        let tags = &Lexicons::default().tags;
        let register = |verb| tags.speech_register(verb);
        assert_eq!(register("Said"), Some(TagRegister::Core));
        assert_eq!(register("speaking"), Some(TagRegister::Core));
        for form in ["whisper", "whispers", "whispered", "whispering"] {
            assert_eq!(register(form), Some(TagRegister::Delivery), "{form}");
        }
        assert_eq!(register("chiming in"), Some(TagRegister::Phrasal));
        assert_eq!(register("opining"), Some(TagRegister::Emotion));
        for other in ["door", "spokes", "singed", "spitted", "told her", ""] {
            assert_eq!(register(other), None, "{other}");
        }
    }
}
