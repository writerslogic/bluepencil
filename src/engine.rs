//! Retained, revisioned analysis. Work is resumed by the caller between editing events.
mod local;
mod measurements;
mod usage;
use crate::analysis::{self, agreement, dialogue_tags, drift, echoes, habits, repetition, rhythm, starters};
pub use crate::document::{Relocation, SuffixShift};
#[cfg(feature = "graph")]
use crate::evidence::Progress;
use crate::{Document, Finding, Format, Lexicons, Span};
pub use agreement::{
    AgreementController, AgreementExplanation, AgreementNumber, AgreementOutcome, AgreementPerson, AgreementReading,
    AgreementRelation, AgreementRole, AgreementStrategy,
};
use analysis::style::WordFacts;
use foldhash::{HashMap, HashMapExt};
use local::{LocalCache, Messages, RelativeFinding};
pub use measurements::{MeasurementRequest, SelectedMeasurements};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Preserve unknown fields and reject positional arrays in serialized session requests.
///
/// # Errors
/// Returns a deserialization error for an invalid object or request.
pub fn deserialize_request<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(input: D) -> Result<T, D::Error> {
    use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
    use std::marker::PhantomData;
    // serde-wasm-bindgen probes only known struct fields. Preserve all keys for deny_unknown_fields.
    struct Object<T>(PhantomData<T>);
    impl<'de, T: serde::Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a request object")
        }

        fn visit_map<A: MapAccess<'de>>(self, fields: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(fields))
        }
    }
    input.deserialize_any(Object::<T>(PhantomData))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Diagnostic {
    Adverbs,
    Filter,
    Hedges,
    Cliches,
    Tics,
    Passive,
    Nominalizations,
    Rhythm,
    Starters,
    Echoes,
    Repetition,
    Tense,
    Pov,
    DialogueTags,
    /// Finite English subject–verb agreement with a single-span replacement.
    Agreement,
    Usage,
    Transitions,
    PronounOpenings,
    Alliteration,
    VagueWords,
    StickySentences,
    UnclearSpeaker,
}
impl Diagnostic {
    pub const ALL: [Self; 22] = [
        Self::Adverbs,
        Self::Filter,
        Self::Hedges,
        Self::Cliches,
        Self::Tics,
        Self::Passive,
        Self::Nominalizations,
        Self::Rhythm,
        Self::Starters,
        Self::Echoes,
        Self::Repetition,
        Self::Tense,
        Self::Pov,
        Self::DialogueTags,
        Self::Agreement,
        Self::Usage,
        Self::Transitions,
        Self::PronounOpenings,
        Self::Alliteration,
        Self::VagueWords,
        Self::StickySentences,
        Self::UnclearSpeaker,
    ];
    /// The rule names its findings can carry.
    pub const fn rules(self) -> &'static [&'static str] {
        use crate::lexicon::{ClicheList, HedgeKind};
        match self {
            Self::Adverbs => &["adverb"],
            Self::Filter => &["filter"],
            Self::Hedges => {
                const {
                    &[
                        HedgeKind::Hedge.rule(),
                        HedgeKind::Filler.rule(),
                        HedgeKind::Intensifier.rule(),
                        HedgeKind::Pacing.rule(),
                    ]
                }
            }
            Self::Cliches => {
                const {
                    &[
                        ClicheList::Custom.rule(),
                        ClicheList::Idioms.rule(),
                        ClicheList::Fiction.rule(),
                        ClicheList::EssayCorporate.rule(),
                        ClicheList::Redundancies.rule(),
                        ClicheList::AiSlop.rule(),
                    ]
                }
            }
            Self::Tics => &["tic", habits::RULE],
            Self::Passive => &["passive"],
            Self::Nominalizations => &["nominal"],
            Self::Rhythm => &["monotony", "long-sentence"],
            Self::Starters => &["repeated-starter"],
            Self::Echoes => &["echo"],
            Self::Repetition => &["repeated-phrase"],
            Self::Tense => &["tense-drift"],
            Self::Pov => &["pov-drift"],
            Self::DialogueTags => &["dialogue-tag", "dialogue-beat", "adverbial-tag"],
            Self::Usage => &["homonym", "numeral"],
            Self::Transitions => &["transition"],
            Self::PronounOpenings => &["pronoun-opening"],
            Self::Alliteration => &["alliteration"],
            Self::VagueWords => &["vague"],
            Self::StickySentences => &["sticky-sentence"],
            Self::UnclearSpeaker => &["unclear-speaker"],
            Self::Agreement => &[agreement::RULE],
        }
    }
    fn bit(self) -> u32 {
        1 << self as u8
    }
    fn local(self) -> bool {
        self.bit() & LOCAL_MASK != 0
    }
    fn depth(self) -> Depth {
        if self.local() {
            Depth::Local
        } else if matches!(self, Self::Usage | Self::Repetition | Self::Tense | Self::Pov) {
            Depth::Global
        } else {
            Depth::Contextual
        }
    }
    /// Whether the diagnostic can assess prose in `language`, a BCP 47 tag. English word lists, morphology and
    /// evidence serve only English. Rhythm and starters count words, which says nothing in a script written
    /// without spaces between them. Echoes and repetition also run in a language with a bundled stop word
    /// list (Spanish, French, German, Portuguese, Italian, Dutch, Swedish, Russian and Indonesian), which
    /// keeps function words from counting as repeats.
    pub fn supports(self, language: &str) -> bool {
        let primary = language.split(['-', '_']).next().unwrap_or(language);
        let is = |code: &str| primary.eq_ignore_ascii_case(code);
        if is("en") {
            true
        } else if ["zh", "ja", "th", "lo", "km", "my"].into_iter().any(is) {
            false
        } else {
            matches!(self, Self::Rhythm | Self::Starters)
                || matches!(self, Self::Echoes | Self::Repetition) && crate::lexicon::has_list(primary)
        }
    }
    fn needs_evidence(self, config: &AnalysisConfig) -> bool {
        matches!(
            self,
            Self::Tense
                | Self::Pov
                | Self::DialogueTags
                | Self::UnclearSpeaker
                | Self::Transitions
                | Self::PronounOpenings
                | Self::VagueWords
        ) || self == Self::Echoes && (!config.include_names || !config.echo_dialogue)
    }
}

const STYLE_MASK: u32 = (1 << Diagnostic::Rhythm as u8) - 1;
const AGREEMENT_MASK: u32 = 1 << Diagnostic::Agreement as u8;
const LOCAL_MASK: u32 = STYLE_MASK | AGREEMENT_MASK;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Depth {
    Immediate,
    Local,
    Contextual,
    #[default]
    Global,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnalysisConfig {
    pub diagnostics: Vec<Diagnostic>,
    pub depth: Depth,
    /// Prioritize this byte range. It follows edits until the caller supplies a new viewport.
    pub visible: Option<Span>,
    pub echo_window: usize,
    pub echo_min_length: usize,
    pub include_names: bool,
    /// Include spoken occurrences when looking for echoes.
    pub echo_dialogue: bool,
    /// Select adjacent character pairs for Chinese prose.
    pub character_echoes: bool,
    /// Words never reported as echoes.
    pub echo_ignore: Vec<String>,
    pub repeat_min: usize,
    pub repeat_max: usize,
    pub repeat_count: usize,
    pub long_sentence: usize,
    pub rhythm_run: usize,
    pub rhythm_tolerance: usize,
    pub starter_run: usize,
    pub drift_run: usize,
    pub min_drift_sentences: usize,
    pub min_dominance_percent: usize,
    /// Assess agreement inside dialogue and quotations when the author requests it.
    pub agreement_in_quotes: bool,
    /// Chooses how agreement readings and possible repairs are scored.
    pub agreement_strategy: AgreementStrategy,
    /// Minimum score advantage required to propose an agreement repair.
    pub agreement_min_margin: u8,
    /// Invoke Narrative Graph only in a deferred work unit when evidence is needed.
    pub extract_evidence: bool,
    /// The characters the author named, for the names and dialogue read when evidence is extracted.
    pub cast: crate::Cast,
    /// Admission limit for source bytes, independent of the retained-state budget.
    pub max_source_bytes: usize,
    /// Stops scheduling additional work when estimated retained buffers exceed this limit.
    pub memory_budget_bytes: usize,
    /// The prose's language as a BCP 47 tag, such as `en`, `pt-BR` or `zh-Hant`. Diagnostics the language
    /// lacks support for stay unassessed; see [`Diagnostic::supports`].
    pub language: String,
}
impl Default for AnalysisConfig {
    fn default() -> Self {
        Self {
            diagnostics: Diagnostic::ALL[..Diagnostic::Transitions as usize].to_vec(),
            depth: Depth::Global,
            visible: None,
            echo_window: 50,
            echo_min_length: 4,
            include_names: false,
            echo_dialogue: true,
            character_echoes: false,
            echo_ignore: Vec::new(),
            repeat_min: 4,
            repeat_max: 6,
            repeat_count: 3,
            long_sentence: 40,
            rhythm_run: 4,
            rhythm_tolerance: 3,
            starter_run: 3,
            drift_run: 3,
            min_drift_sentences: drift::MIN_SENTENCES,
            min_dominance_percent: drift::MIN_DOMINANCE,
            agreement_in_quotes: false,
            agreement_strategy: AgreementStrategy::default(),
            agreement_min_margin: 6,
            extract_evidence: true,
            cast: crate::Cast::default(),
            max_source_bytes: 128 * 1024 * 1024,
            memory_budget_bytes: 512 * 1024 * 1024,
            language: "en".to_string(),
        }
    }
}
impl AnalysisConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !(1..=32).contains(&self.agreement_min_margin) {
            return Err("agreement minimum margin must be between 1 and 32");
        }
        if self.repeat_min == 0
            || self.repeat_max < self.repeat_min
            || self.repeat_max > 32
            || self.repeat_count < 2
            || self.rhythm_run == 0
            || self.starter_run == 0
            || self.drift_run == 0
            || self.min_dominance_percent > 100
        {
            return Err("invalid repetition or run bounds");
        }
        let primary = self.language.split(['-', '_']).next().unwrap_or_default();
        if !(2..=3).contains(&primary.len())
            || !primary.bytes().all(|b| b.is_ascii_alphabetic())
            || self.language.len() > 255
            || self
                .language
                .split(['-', '_'])
                .skip(1)
                .any(|s| !(1..=8).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return Err("language must be a BCP 47 tag, such as en, es or pt-BR");
        }
        if self.cast.validate().is_err() {
            return Err("the cast gives a name to two characters, or names more than one narrator");
        }
        Ok(())
    }
    fn validate_source(&self, source: &str) -> Result<(), &'static str> {
        self.validate()?;
        if source.len() > self.max_source_bytes {
            return Err("source exceeds the configured byte limit");
        }
        if self.visible.is_some_and(|span| span.get(source).is_none()) {
            return Err("viewport must be a UTF-8 byte range in the current revision");
        }
        Ok(())
    }
    /// Whether the language and opt-in settings support a diagnostic, independent of scheduling.
    pub fn supports(&self, diagnostic: Diagnostic) -> bool {
        diagnostic.supports(&self.language)
            || diagnostic == Diagnostic::Echoes && self.character_echoes && echoes::character_pairs(&self.language)
    }

    /// The requested diagnostics the language allows.
    fn mask(&self) -> u32 {
        self.diagnostics.iter().filter(|d| self.supports(**d)).fold(0, |m, d| m | d.bit())
    }
    fn requested(&self) -> u32 {
        self.diagnostics.iter().fold(0, |m, d| m | d.bit())
    }
    /// The diagnostics whose findings are counted for habits, when habits are looked for.
    fn habit_mask(&self) -> u32 {
        let sources = habits::SOURCES.into_iter().fold(0, |mask, source| mask | source.bit());
        let enabled = self.mask();
        if enabled & Diagnostic::Tics.bit() == 0 { 0 } else { enabled & sources }
    }
    #[cfg(feature = "graph")]
    fn evidence_mask(&self) -> u32 {
        Diagnostic::ALL.into_iter().filter(|d| d.needs_evidence(self)).fold(0, |m, d| m | d.bit())
    }
}

#[derive(Debug, Clone, Default)]
pub struct CancellationToken(Arc<AtomicBool>);
impl CancellationToken {
    /// Share a single cancellation flag with the caller's existing work. Once set, the flag must stay set.
    pub fn from_flag(flag: Arc<AtomicBool>) -> Self {
        Self(flag)
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Assessment {
    Unassessed,
    Incomplete,
    Finalized,
}

#[derive(Debug, Clone, Serialize)]
pub struct RuleStatus {
    pub diagnostic: Diagnostic,
    pub assessment: Assessment,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrackedFinding {
    pub id: u64,
    /// Stable paragraph ID; zero denotes a finding that is not tracked by paragraph.
    pub owner: u64,
    pub finding: Finding,
    pub related: Option<Span>,
    /// In the finding's revision, replace exactly `finding.span` with this text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replacement: Option<String>,
}

/// Borrowed finding text with absolute ranges in the current revision.
#[derive(Clone, Copy)]
pub struct FindingRef<'a> {
    pub id: u64,
    pub owner: u64,
    pub rule: &'static str,
    pub message: &'a str,
    pub span: Span,
    pub related: Option<Span>,
    pub replacement: Option<&'a str>,
}

impl FindingRef<'_> {
    fn tracked(self) -> TrackedFinding {
        TrackedFinding {
            id: self.id,
            owner: self.owner,
            related: self.related,
            replacement: self.replacement.map(str::to_owned),
            finding: Finding { rule: self.rule, message: self.message.to_owned(), span: self.span },
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct WorkCounters {
    pub retokenized_words: usize,
    pub rescanned_bytes: usize,
    pub reused_paragraphs: usize,
    pub local_paragraphs: usize,
    pub contextual_passes: usize,
    pub global_passes: usize,
    pub echo_paragraphs: usize,
    pub ngram_paragraphs: usize,
    pub usage_paragraphs: usize,
    pub repetition_selections_reused: usize,
    /// Chapters read by Narrative Graph; unchanged chapters are reused from its cache.
    pub evidence_extractions: usize,
    pub agreement_words: usize,
    pub agreement_candidates: usize,
    pub agreement_abstained: usize,
    pub agreement_model_calls: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnalysisDelta {
    pub revision: u64,
    pub sequence: u64,
    pub added: Vec<TrackedFinding>,
    pub removed: Vec<u64>,
    /// Translate surviving spans at the old edit boundary, unless the owner has an explicit move.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suffix_shift: Option<SuffixShift>,
    /// Exceptional paragraph moves override the common shift.
    pub relocated: Vec<Relocation>,
    pub status: Vec<RuleStatus>,
    #[cfg(feature = "graph")]
    pub graph_stamp: crate::GraphStamp,
    #[cfg(feature = "graph")]
    pub evidence: crate::EvidenceStatus,
    pub pending: usize,
    pub cancelled: bool,
    pub resource_limited: bool,
    pub retained_bytes: usize,
    pub work: WorkCounters,
}

impl AnalysisDelta {
    /// Apply to each surviving finding after removals and before additions.
    pub fn relocate(&self, finding: &mut TrackedFinding) {
        let movement = self.relocated.iter().find(|r| r.owner == finding.owner);
        for span in std::iter::once(&mut finding.finding.span).chain(&mut finding.related) {
            if let Some(r) = movement {
                *span = span.shifted(r.to as isize - r.from as isize);
            } else if let Some(shift) = self.suffix_shift {
                *span = shift.apply(*span);
            }
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AnalysisSnapshot {
    pub revision: u64,
    pub sequence: u64,
    pub findings: Vec<TrackedFinding>,
    pub status: Vec<RuleStatus>,
    #[cfg(feature = "graph")]
    pub graph_stamp: crate::GraphStamp,
    #[cfg(feature = "graph")]
    pub evidence: crate::EvidenceStatus,
}

#[derive(Debug, Clone, Serialize)]
pub struct AggregateMeasurements {
    pub revision: u64,
    pub sequence: u64,
    pub counts: analysis::counts::Counts,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readability: Option<crate::stats::readability::Readability>,
}

#[derive(Default)]
struct StyleScan {
    mask: u32,
    sentence: usize,
    word: usize,
    next: analysis::style::SentenceScan,
}

struct RepeatLocation {
    id: u64,
    owner: u64,
    span: Span,
}

impl RepeatLocation {
    fn absolute(&self, doc: &Document) -> Span {
        let start = doc.paragraphs[doc.paragraph_index(self.owner)].span.start;
        Span::new(start + self.span.start, start + self.span.end)
    }
}

struct RepeatBatch {
    phrase: Arc<String>,
    message: String,
    occurrences: Vec<RepeatLocation>,
    ordered: bool,
}

impl RepeatBatch {
    fn retained_bytes(&self) -> usize {
        size_of::<Self>()
            + self.message.capacity()
            + self.phrase.capacity()
            + size_of::<String>()
            + 2 * size_of::<usize>()
            + self.occurrences.capacity() * size_of::<RepeatLocation>()
    }

    fn visit<'a>(&'a self, doc: &Document, visible: Option<Span>, visit: &mut impl FnMut(FindingRef<'a>)) {
        let candidates = match visible {
            Some(v) if self.ordered => {
                let first = self.occurrences.partition_point(|at| at.absolute(doc).end <= v.start);
                let last = self.occurrences.partition_point(|at| at.absolute(doc).start < v.end);
                &self.occurrences[first.min(last)..last]
            }
            _ => self.occurrences.as_slice(),
        };
        for at in candidates {
            let span = at.absolute(doc);
            if visible.is_none_or(|v| overlaps(v, span)) {
                visit(FindingRef {
                    id: at.id,
                    owner: at.owner,
                    rule: "repeated-phrase",
                    message: &self.message,
                    span,
                    related: None,
                    replacement: None,
                });
            }
        }
    }
}

struct EchoScan {
    window: echoes::EchoWindow,
    ignore: crate::lexicon::WordSet,
    output: Range<usize>,
    paragraph: usize,
    sentence: usize,
    word: usize,
}

impl EchoScan {
    fn new(doc: &Document, config: &AnalysisConfig, output: Range<usize>) -> Self {
        let mut paragraph = output.start;
        let mut sentence = 0;
        let mut word = 0;
        let mut remaining = config.echo_window;
        while paragraph > 0 && remaining > 0 {
            paragraph -= 1;
            let seed = &doc.paragraphs[paragraph];
            if echoes::character_pairs(&config.language) {
                for (index, s) in doc.sentences_in(seed).enumerate().rev() {
                    for (at, c) in s.span.slice(&doc.prose).char_indices().rev() {
                        if c.is_alphabetic() {
                            remaining -= 1;
                            if remaining == 0 {
                                sentence = index;
                                word = at;
                                break;
                            }
                        }
                    }
                    if remaining == 0 {
                        break;
                    }
                }
                continue;
            }
            if remaining <= seed.word_count() {
                for (index, s) in doc.sentences_in(seed).enumerate().rev() {
                    if remaining <= s.words.len() {
                        sentence = index;
                        word = s.words.len() - remaining;
                        break;
                    }
                    remaining -= s.words.len();
                }
                break;
            }
            remaining -= seed.word_count();
        }
        Self {
            window: echoes::EchoWindow::from_config(config),
            ignore: crate::lexicon::WordSet::from_list(config.echo_ignore.iter().map(String::as_str)),
            output,
            paragraph,
            sentence,
            word,
        }
    }
}

enum ContextRule {
    Rhythm(rhythm::RhythmStream),
    Starters(starters::StarterStream),
    DialogueTags,
    Drift(drift::DriftStream),
    Style(analysis::style::StyleStream),
    #[cfg(feature = "graph")]
    Clarity(dialogue_tags::Clarity),
}

struct ContextScan {
    rule: ContextRule,
    paragraph: usize,
    sentence: usize,
}

impl ContextScan {
    fn new(diagnostic: Diagnostic, config: &AnalysisConfig) -> Self {
        let rule = match diagnostic {
            Diagnostic::Rhythm => ContextRule::Rhythm(rhythm::RhythmStream::new(
                config.rhythm_run,
                config.rhythm_tolerance,
                config.long_sentence,
            )),
            Diagnostic::Starters => ContextRule::Starters(starters::StarterStream::new(config.starter_run)),
            Diagnostic::DialogueTags => ContextRule::DialogueTags,
            Diagnostic::Transitions
            | Diagnostic::PronounOpenings
            | Diagnostic::Alliteration
            | Diagnostic::VagueWords
            | Diagnostic::StickySentences => ContextRule::Style(analysis::style::StyleStream::new(diagnostic)),
            #[cfg(feature = "graph")]
            Diagnostic::UnclearSpeaker => ContextRule::Clarity(Default::default()),
            Diagnostic::Tense | Diagnostic::Pov => ContextRule::Drift(drift::DriftStream::new(
                if diagnostic == Diagnostic::Tense { drift::Signal::Tense } else { drift::Signal::Person },
                config.drift_run,
                config.min_drift_sentences,
                config.min_dominance_percent,
            )),
            _ => unreachable!("unhandled contextual diagnostic"),
        };
        Self { rule, paragraph: 0, sentence: 0 }
    }

    fn advance(&mut self, doc: &Document, lex: &Lexicons, facts: &mut WordFacts, out: &mut Vec<Finding>) -> bool {
        if let ContextRule::Drift(stream) = &mut self.rule {
            return stream.advance(doc, WORDS_PER_JOB, out);
        }
        for _ in 0..WORDS_PER_JOB {
            #[cfg(feature = "graph")]
            if let ContextRule::Clarity(scan) = &mut self.rule {
                if self.paragraph >= doc.paragraphs.len() {
                    return true;
                }
                scan.observe(doc, self.paragraph, out);
                self.paragraph += 1;
                continue;
            }
            if let ContextRule::DialogueTags = self.rule {
                let Some(&span) = doc.dialogue.get(self.sentence) else { return true };
                self.sentence += 1;
                let attribution = dialogue_tags::nearby(doc, span, lex);
                if let Some(tag) = attribution.tag {
                    match attribution.kind {
                        Some(dialogue_tags::TagKind::Showy) => out.push(Finding {
                            rule: "dialogue-tag",
                            message: format!("\"{}\" is an expressive dialogue tag", doc.text(tag)),
                            span: tag,
                        }),
                        Some(dialogue_tags::TagKind::Beat) => out.push(Finding {
                            rule: "dialogue-beat",
                            message: format!(
                                "\"{}\" is an action, not speech; end the quotation with a period",
                                doc.text(tag)
                            ),
                            span: tag,
                        }),
                        _ => {}
                    }
                    if attribution.adverb && attribution.kind != Some(dialogue_tags::TagKind::Beat) {
                        out.push(Finding {
                            rule: "adverbial-tag",
                            message: format!("\"{}\" is modified by an adverb", doc.text(tag)),
                            span: tag,
                        });
                    }
                }
                continue;
            }
            let Some(p) = doc.paragraphs.get(self.paragraph) else {
                match &mut self.rule {
                    ContextRule::Rhythm(stream) => stream.finish(out),
                    ContextRule::Starters(stream) => stream.finish(doc, out),
                    ContextRule::Style(_) => {}
                    _ => unreachable!("rule has its own cursor"),
                }
                return true;
            };
            match &mut self.rule {
                ContextRule::Rhythm(stream) => {
                    if !stream.observe(doc, p, self.sentence, out) {
                        continue;
                    }
                }
                ContextRule::Starters(stream) => stream.observe(doc, p, self.sentence, out),
                ContextRule::Style(stream) => stream.observe(doc, doc.sentence(p, self.sentence), lex, facts, out),
                _ => unreachable!("rule has its own cursor"),
            }
            self.sentence += 1;
            if self.sentence == p.sentence_count() {
                self.paragraph += 1;
                self.sentence = 0;
            }
        }
        false
    }

    fn retained_bytes(&self) -> usize {
        match &self.rule {
            ContextRule::Rhythm(stream) => stream.retained_bytes(),
            ContextRule::Drift(stream) => stream.retained_bytes(),
            _ => 0,
        }
    }
}

const WORDS_PER_JOB: usize = 512;

#[derive(Debug, Clone, Copy)]
enum Job {
    Local(usize),
    Echo,
    RepetitionParagraph(usize),
    ReleaseRepeats,
    #[cfg(feature = "graph")]
    ReleaseEvidence,
    #[cfg(feature = "graph")]
    Evidence,
    UsageParagraph(usize),
    Usage,
    Wider(Diagnostic),
    /// Counts the words the local style rules flagged. Its findings are kept with the document-wide
    /// ones of [`Diagnostic::Tics`].
    Habits,
}

#[derive(Default)]
struct HabitScan {
    paragraph: usize,
    tally: habits::Tally<Arc<String>>,
}

pub struct AnalysisEngine {
    usage: usage::Usage,
    habits: Option<HabitScan>,
    #[cfg(feature = "graph")]
    graph_generation: u64,
    #[cfg(feature = "graph")]
    expected_graph: Option<crate::GraphKey>,
    #[cfg(feature = "graph")]
    supplied: Option<crate::GraphInput>,
    #[cfg(feature = "graph")]
    withdrawn: bool,
    doc: Document,
    lex: Arc<Lexicons>,
    /// `lex` adapted to the configured language, when that language has its own stop words.
    view: Option<Arc<Lexicons>>,
    config: AnalysisConfig,
    revision: u64,
    sequence: u64,
    next_finding: u64,
    local: Vec<LocalCache>,
    style: HashMap<usize, StyleScan>,
    facts: WordFacts,
    wider: BTreeMap<Diagnostic, Vec<TrackedFinding>>,
    contextual: BTreeMap<Diagnostic, ContextScan>,
    queue: VecDeque<Job>,
    counters: WorkCounters,
    assessed: [usize; Diagnostic::ALL.len()],
    finding_bytes: usize,
    messages: Messages,
    repetition: Option<repetition::RepetitionIndex>,
    repeat_scan: Option<repetition::RepetitionScan>,
    repeats: Vec<RepeatBatch>,
    repeat_bytes: usize,
    repeat_checking: bool,
    retired_repeats: Vec<RepeatBatch>,
    retired_repeat_bytes: usize,
    finding_count: usize,
    echo_scan: Option<EchoScan>,
    echo_finalized: bool,
    #[cfg(feature = "graph")]
    echo_names: Option<foldhash::HashSet<String>>,
    #[cfg(feature = "graph")]
    retired_graph: Option<Arc<crate::narrative_graph::DocumentAnalysis>>,
    #[cfg(feature = "graph")]
    chapters: crate::evidence::ChapterReader,
}

impl AnalysisEngine {
    pub fn new(
        name: impl Into<String>,
        source: impl Into<String>,
        format: Format,
        config: AnalysisConfig,
        lex: impl Into<Arc<Lexicons>>,
    ) -> Result<Self, &'static str> {
        let source = source.into();
        config.validate_source(&source)?;
        let doc = Document::mechanical(name, source, format);
        Ok(Self::from_validated(doc, config, lex.into()))
    }

    /// Start an editor session with explicit UTF-8 block starts after separator line feeds.
    ///
    /// # Errors
    /// Rejects invalid settings, source size, viewport or block offsets.
    pub fn with_blocks(
        name: impl Into<String>,
        source: String,
        starts: Vec<usize>,
        config: AnalysisConfig,
        lex: impl Into<Arc<Lexicons>>,
    ) -> Result<Self, &'static str> {
        config.validate_source(&source)?;
        let doc = Document::with_blocks(name, source, starts)?;
        Ok(Self::from_validated(doc, config, lex.into()))
    }

    pub fn from_document(
        doc: Document,
        config: AnalysisConfig,
        lex: impl Into<Arc<Lexicons>>,
    ) -> Result<Self, &'static str> {
        config.validate_source(&doc.source)?;
        Ok(Self::from_validated(doc, config, lex.into()))
    }

    fn from_validated(#[allow(unused_mut)] mut doc: Document, config: AnalysisConfig, lex: Arc<Lexicons>) -> Self {
        #[cfg(feature = "graph")]
        {
            doc.set_cast(Arc::new(config.cast.clone()));
            doc.set_language(&config.language);
        }
        let counters = WorkCounters {
            retokenized_words: doc.word_count(),
            rescanned_bytes: doc.source.len(),
            ..Default::default()
        };
        let mut engine = Self {
            usage: Default::default(),
            habits: None,
            #[cfg(feature = "graph")]
            graph_generation: 0,
            #[cfg(feature = "graph")]
            expected_graph: None,
            #[cfg(feature = "graph")]
            supplied: None,
            #[cfg(feature = "graph")]
            withdrawn: false,
            doc,
            lex,
            view: None,
            config,
            revision: 0,
            sequence: 0,
            next_finding: 1,
            local: Vec::new(),
            style: HashMap::new(),
            facts: WordFacts::default(),
            wider: BTreeMap::new(),
            contextual: BTreeMap::new(),
            queue: VecDeque::new(),
            counters,
            assessed: [0; Diagnostic::ALL.len()],
            finding_bytes: 0,
            messages: Messages::default(),
            repetition: None,
            repeat_scan: None,
            repeats: Vec::new(),
            repeat_bytes: 0,
            repeat_checking: false,
            retired_repeats: Vec::new(),
            retired_repeat_bytes: 0,
            finding_count: 0,
            echo_scan: None,
            echo_finalized: false,
            #[cfg(feature = "graph")]
            echo_names: None,
            #[cfg(feature = "graph")]
            retired_graph: None,
            #[cfg(feature = "graph")]
            chapters: Default::default(),
        };
        engine.view = engine.language_view();
        engine.requeue();
        engine
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }
    /// Keep the analyzed document and its coverage when closing a session.
    pub fn into_document(self) -> Document {
        self.doc
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn config(&self) -> &AnalysisConfig {
        &self.config
    }
    pub fn pending(&self) -> usize {
        self.queue.len()
    }
    pub fn counters(&self) -> &WorkCounters {
        &self.counters
    }
    pub fn finding_count(&self) -> usize {
        self.finding_count
    }
    pub fn snapshot(&self, visible: Option<Span>) -> AnalysisSnapshot {
        AnalysisSnapshot {
            revision: self.revision,
            sequence: self.sequence,
            findings: self.findings(visible),
            status: self.status(),
            #[cfg(feature = "graph")]
            graph_stamp: self.graph_stamp(),
            #[cfg(feature = "graph")]
            evidence: self.evidence_status(),
        }
    }
    pub fn measurements(&self, readability: bool) -> AggregateMeasurements {
        AggregateMeasurements {
            revision: self.revision,
            sequence: self.sequence,
            counts: analysis::counts::Counts::of(&self.doc),
            readability: (readability && Diagnostic::Agreement.supports(&self.config.language))
                .then(|| analysis::readability::document(&self.doc)),
        }
    }

    /// An edit is accepted only against its exact base revision.
    pub fn replace(&mut self, revision: u64, span: Span, replacement: &str) -> Result<AnalysisDelta, &'static str> {
        self.edit(revision, span, replacement, None)
    }

    /// Replace text and its block separators in a document created with `Document::with_blocks`.
    /// Each start is relative to the replacement, immediately after a separator line feed.
    /// Reclassifying a hard break as a separator also advances the revision.
    ///
    /// # Errors
    /// Rejects stale revisions, invalid spans or block starts, and oversized edits before mutation.
    pub fn replace_blocks(
        &mut self,
        revision: u64,
        span: Span,
        replacement: &str,
        starts: &[usize],
    ) -> Result<AnalysisDelta, &'static str> {
        self.edit(revision, span, replacement, Some(starts))
    }

    fn edit(
        &mut self,
        revision: u64,
        span: Span,
        replacement: &str,
        starts: Option<&[usize]>,
    ) -> Result<AnalysisDelta, &'static str> {
        if revision != self.revision {
            return Err("edit revision is obsolete");
        }
        if span.start > span.end || span.end > self.doc.source.len() {
            return Err("edit range is invalid");
        }
        if replacement.len() > self.config.max_source_bytes - (self.doc.source.len() - span.len()) {
            return Err("source exceeds the configured byte limit");
        }
        let same_text = self.doc.source.get(span.start..span.end) == Some(replacement);
        if starts.is_none() && same_text {
            return Ok(self.delta(Vec::new(), Vec::new(), Vec::new(), false, false));
        }
        let had_pending = self.pending() != 0;
        #[cfg(feature = "graph")]
        let had_evidence = (self.echo_finalized || self.echo_scan.is_some()) && self.doc.has_evidence();
        #[cfg(feature = "graph")]
        let previous_names = (had_evidence && !self.config.include_names).then(|| self.doc.names.clone());
        #[cfg(not(feature = "graph"))]
        let lose_evidence = false;
        let track_runs = [Diagnostic::Rhythm, Diagnostic::Starters]
            .into_iter()
            .any(|d| self.wider.contains_key(&d) && !self.contextual.contains_key(&d));
        let old_count = self.doc.paragraphs.len();
        let change = self.doc.edit(span, replacement, starts, track_runs)?;
        let mut removed = Vec::new();
        if change.changed {
            if let Some(view) = &mut self.config.visible
                && !same_text
            {
                let replacement_end = span.start + replacement.len();
                if view.start >= span.end {
                    view.start = replacement_end + (view.start - span.end);
                    view.end = replacement_end + (view.end - span.end);
                } else if view.end > span.start {
                    view.start = view.start.min(span.start);
                    view.end = replacement_end + view.end.saturating_sub(span.end);
                }
            }
            #[cfg(feature = "graph")]
            let lose_evidence = had_evidence
                && (!self.doc.has_evidence() || self.expected_graph.is_some())
                && (!self.config.echo_dialogue
                    || !self.config.include_names && (!self.config.extract_evidence || self.expected_graph.is_some()));
            #[cfg(feature = "graph")]
            {
                self.chapters.interrupt();
                self.graph_generation += 1;
                self.withdrawn = self.expected_graph.take().is_some();
                if self.withdrawn {
                    self.doc.retire_graph();
                }
                if !self.doc.has_evidence() {
                    self.supplied = None;
                }
                self.echo_names = previous_names
                    .or_else(|| self.echo_names.take())
                    .filter(|_| !lose_evidence && !self.doc.has_evidence() && !self.config.include_names);
                if change.retired_graph.is_some() {
                    self.retired_graph = change.retired_graph;
                }
            }
            self.revision += 1;
            self.counters.retokenized_words = self.counters.retokenized_words.saturating_add(change.retokenized_words);
            self.counters.rescanned_bytes = self.counters.rescanned_bytes.saturating_add(change.rescanned_bytes);
            self.counters.reused_paragraphs = self.counters.reused_paragraphs.saturating_add(change.reused);
            if let Some(index) = &mut self.repetition
                && !self.repeat_checking
            {
                index.reset_candidate_changes();
            }
            self.habits = None;
            self.facts.release(&change.released_symbols);
            for (id, slot) in change.removed_slots {
                self.usage.remove(slot, &mut removed, &mut self.messages);
                self.style.remove(&slot);
                if let Some(index) = &mut self.repetition {
                    index.remove_at_threshold(id, self.config.repeat_count);
                }
                if let Some(slot) = self.local.get_mut(slot) {
                    let cache = std::mem::take(slot);
                    self.finding_bytes -= cache.findings.capacity() * size_of::<RelativeFinding>();
                    for d in Diagnostic::ALL.into_iter().filter(|d| d.local()) {
                        self.assessed[d as usize] -= usize::from(cache.assessed & d.bit() != 0);
                    }
                    for finding in cache.findings {
                        self.messages.release(&finding.message);
                        self.finding_bytes -= finding.retained_bytes();
                        removed.push(finding.id);
                    }
                }
            }
            let paragraphs = &self.doc.paragraphs;
            let affected = change.region.clone().unwrap_or(0..paragraphs.len());
            let mut requeue = change.region.clone();
            // Agreement, idioms, filter words and hedges leave quotations alone, so they follow their changes.
            let mut quote_mask = Diagnostic::Cliches.bit() | Diagnostic::Filter.bit() | Diagnostic::Hedges.bit();
            if !self.config.agreement_in_quotes || self.config.agreement_strategy != AgreementStrategy::Incumbent {
                quote_mask |= AGREEMENT_MASK;
            }
            quote_mask &= self.local_mask();
            if quote_mask != 0 {
                for id in change.quote_changed {
                    let index = self.doc.paragraph_index(id);
                    let slot = paragraphs[index].slot;
                    if let Some(cache) = self.local.get_mut(slot) {
                        if let Some(scan) = self.style.get_mut(&slot) {
                            scan.mask &= !quote_mask;
                            if scan.mask == 0 {
                                self.style.remove(&slot);
                            }
                        }
                        invalidate_local(
                            cache,
                            quote_mask,
                            &mut self.assessed,
                            &mut self.messages,
                            &mut self.finding_bytes,
                            &mut removed,
                        );
                        if let Some(range) = &mut requeue {
                            range.start = range.start.min(index);
                            range.end = range.end.max(index + 1);
                        }
                    }
                }
            }
            let echo_active =
                self.config.mask() & Diagnostic::Echoes.bit() != 0 && self.config.depth >= Depth::Contextual;
            if self.echo_finalized || self.echo_scan.is_some() {
                let mut echo_affected = affected.clone();
                if change.region.is_some() {
                    let first_inserted = change.inserted.first().copied().unwrap_or(u64::MAX);
                    let mut dirty = paragraphs[affected.clone()]
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| {
                            p.id >= first_inserted
                                || (p.span.end >= span.start && p.span.start <= span.start + replacement.len())
                        })
                        .map(|(i, _)| affected.start + i);
                    if let Some(first) = dirty.next() {
                        echo_affected = first..dirty.last().unwrap_or(first) + 1;
                    } else {
                        let end = paragraphs.partition_point(|p| p.span.end < span.start);
                        echo_affected = end..end;
                    }
                }
                if lose_evidence || change.region.is_none() {
                    self.facts.echoes = Default::default();
                    echo_affected = 0..paragraphs.len();
                } else {
                    let mut remaining = self.config.echo_window;
                    while echo_affected.end < paragraphs.len() && remaining > 0 {
                        remaining = remaining.saturating_sub(paragraphs[echo_affected.end].word_count());
                        echo_affected.end += 1;
                    }
                    if let Some(scan) = &self.echo_scan {
                        // An interrupted scan still owes its unfinished suffix, rebased over the splice.
                        let old_end = old_count - (paragraphs.len() - affected.end);
                        let from = scan.paragraph.max(scan.output.start);
                        let to = scan.output.end;
                        let rebase = |i: usize, edge: usize| {
                            if i <= affected.start {
                                i
                            } else if i >= old_end {
                                affected.end + (i - old_end)
                            } else {
                                edge
                            }
                        };
                        echo_affected.start = echo_affected.start.min(rebase(from, affected.start));
                        echo_affected.end = echo_affected.end.max(rebase(to, affected.end));
                    }
                }
                for p in &paragraphs[echo_affected.clone()] {
                    if let Some(cache) = self.local.get_mut(p.slot) {
                        cache.findings.retain(|f| {
                            if f.diagnostic() == Diagnostic::Echoes {
                                self.messages.release(&f.message);
                                self.finding_bytes -= f.retained_bytes();
                                removed.push(f.id);
                                false
                            } else {
                                true
                            }
                        });
                    }
                }
                self.echo_finalized = false;
                self.echo_scan = echo_active.then(|| EchoScan::new(&self.doc, &self.config, echo_affected));
            }
            self.finding_count -= removed.len();
            let keep_repeats = self.wider.contains_key(&Diagnostic::Repetition)
                && change.region.is_some()
                && change.relocated.is_empty()
                && self.repetition.as_ref().is_some_and(|index| !index.changed_candidate());
            let mut keep = 0;
            if keep_repeats {
                self.repeat_checking = true;
                keep |= Diagnostic::Repetition.bit();
            }
            if change.same_sentence_shape {
                for diagnostic in [Diagnostic::Rhythm, Diagnostic::Starters] {
                    if self.contextual.contains_key(&diagnostic) {
                        continue;
                    }
                    keep |= diagnostic.bit();
                    if let Some(shift) = change.suffix_shift
                        && let Some(findings) = self.wider.get_mut(&diagnostic)
                    {
                        for f in findings {
                            f.finding.span = shift.apply(f.finding.span);
                        }
                    }
                }
            }
            self.invalidate_speech_usage(&mut removed);
            self.invalidate_wider(!keep, &mut removed);
            if !keep_repeats {
                self.retire_repeats(&mut removed);
            }
            self.requeue_range(if had_pending { None } else { requeue });
        }
        let mut delta = self.delta(Vec::new(), removed, change.relocated, false, false);
        delta.suffix_shift = change.suffix_shift;
        Ok(delta)
    }

    /// Selection changes preserve unaffected caches. Parameter changes invalidate their dependents.
    pub fn configure(&mut self, config: AnalysisConfig) -> Result<AnalysisDelta, &'static str> {
        if config == self.config {
            return Ok(self.delta(Vec::new(), Vec::new(), Vec::new(), false, false));
        }
        config.validate_source(&self.doc.source)?;
        let old = &self.config;
        let mut dirty = old.mask() & !config.mask();
        dirty |= Diagnostic::ALL
            .into_iter()
            .filter(|diagnostic| config.depth < diagnostic.depth() && old.depth >= diagnostic.depth())
            .fold(0, |mask, diagnostic| mask | diagnostic.bit());
        if (old.habit_mask(), old.depth == Depth::Global) != (config.habit_mask(), config.depth == Depth::Global) {
            dirty |= Diagnostic::Tics.bit();
        }
        #[cfg(feature = "graph")]
        let retire_automatic = old.extract_evidence
            && !config.extract_evidence
            && self.supplied.is_none()
            && self.expected_graph.is_none();
        let language_changed = old.language != config.language;
        if language_changed {
            dirty |= Diagnostic::Echoes.bit() | Diagnostic::Repetition.bit();
        }
        #[cfg(feature = "graph")]
        if old.cast != config.cast || language_changed || retire_automatic {
            self.chapters = Default::default();
            self.graph_generation += 1;
            self.expected_graph = None;
            self.supplied = None;
            self.withdrawn = false;
            self.doc.retire_graph();
            self.doc.set_cast(Arc::new(config.cast.clone()));
            self.doc.set_language(&config.language);
            dirty |= old.evidence_mask() | config.evidence_mask();
        }
        #[cfg(feature = "graph")]
        if old.extract_evidence != config.extract_evidence {
            self.chapters.interrupt();
            self.withdrawn = false;
        }
        if (
            old.echo_window,
            old.echo_min_length,
            old.include_names,
            old.echo_dialogue,
            old.character_echoes,
            &old.echo_ignore,
        ) != (
            config.echo_window,
            config.echo_min_length,
            config.include_names,
            config.echo_dialogue,
            config.character_echoes,
            &config.echo_ignore,
        ) {
            dirty |= Diagnostic::Echoes.bit();
        }
        if (old.repeat_min, old.repeat_max, old.repeat_count)
            != (config.repeat_min, config.repeat_max, config.repeat_count)
        {
            dirty |= Diagnostic::Repetition.bit();
        }
        if (old.long_sentence, old.rhythm_run, old.rhythm_tolerance)
            != (config.long_sentence, config.rhythm_run, config.rhythm_tolerance)
        {
            dirty |= Diagnostic::Rhythm.bit();
        }
        if old.starter_run != config.starter_run {
            dirty |= Diagnostic::Starters.bit();
        }
        if (old.agreement_in_quotes, old.agreement_strategy, old.agreement_min_margin)
            != (config.agreement_in_quotes, config.agreement_strategy, config.agreement_min_margin)
        {
            dirty |= AGREEMENT_MASK;
        }
        if (old.drift_run, old.min_drift_sentences, old.min_dominance_percent)
            != (config.drift_run, config.min_drift_sentences, config.min_dominance_percent)
        {
            dirty |= Diagnostic::Tense.bit() | Diagnostic::Pov.bit();
        }
        #[cfg(feature = "graph")]
        let reset_voice = old.cast != config.cast || language_changed || retire_automatic;
        self.config = config;
        if language_changed {
            self.facts = WordFacts::default();
            self.view = self.language_view();
        }
        if self
            .repetition
            .as_ref()
            .is_some_and(|index| index.bounds() != (self.config.repeat_min, self.config.repeat_max))
            || self.config.mask() & Diagnostic::Repetition.bit() == 0
            || self.config.depth < Depth::Global
        {
            self.repetition = None;
        }
        #[allow(unused_mut)]
        let mut removed = self.invalidate_mask(dirty);
        #[cfg(feature = "graph")]
        if reset_voice {
            self.invalidate_speech_usage(&mut removed);
        }
        self.requeue();
        Ok(self.delta(Vec::new(), removed, Vec::new(), false, false))
    }

    fn language_view(&self) -> Option<Arc<Lexicons>> {
        self.lex.for_language(&self.config.language).map(Arc::new)
    }

    pub fn set_lexicons(&mut self, lex: impl Into<Arc<Lexicons>>) -> AnalysisDelta {
        let lex = lex.into();
        if Arc::ptr_eq(&lex, &self.lex) {
            return self.delta(Vec::new(), Vec::new(), Vec::new(), false, false);
        }
        self.lex = lex;
        self.facts = WordFacts::default();
        self.view = self.language_view();
        let removed = self.invalidate_mask(u32::MAX);
        self.requeue();
        self.delta(Vec::new(), removed, Vec::new(), false, false)
    }

    #[cfg(feature = "graph")]
    pub fn set_evidence(
        &mut self,
        revision: u64,
        evidence: Arc<crate::narrative_graph::DocumentAnalysis>,
    ) -> Result<AnalysisDelta, &'static str> {
        self.set_graph_document(revision, evidence)
    }

    /// Current evidence guard for this engine, including same-text configuration changes.
    #[cfg(feature = "graph")]
    pub fn graph_stamp(&self) -> crate::GraphStamp {
        crate::GraphStamp { revision: self.revision, generation: self.graph_generation }
    }

    /// Coverage of the current masked prose. A pending input occupies no worker.
    #[cfg(feature = "graph")]
    pub fn evidence_status(&self) -> crate::EvidenceStatus {
        self.doc.evidence_status().clone()
    }

    #[cfg(feature = "graph")]
    fn check_stamp(&self, expected: crate::GraphStamp) -> Result<(), &'static str> {
        if expected != self.graph_stamp() {
            return Err("obsolete Graph revision or generation");
        }
        Ok(())
    }

    /// Register the exact input identity before dispatch, retiring incompatible evidence.
    ///
    /// # Errors
    /// Rejects stale guards, incompatible readers, unsupported languages and malformed keys.
    #[cfg(feature = "graph")]
    pub fn expect_graph(
        &mut self,
        expected: crate::GraphStamp,
        key: crate::GraphKey,
    ) -> Result<AnalysisDelta, &'static str> {
        self.check_stamp(expected)?;
        key.validate()?;
        if self.doc.format != key.format
            || self.config.language != key.language
            || narrative_graph::Language::from_tag(&key.language).is_none()
        {
            return Err("Graph format or language differs from the document");
        }
        if self.expected_graph.as_ref() == Some(&key) {
            return Ok(self.delta(Vec::new(), Vec::new(), Vec::new(), false, false));
        }
        self.expected_graph = Some(key);
        self.supplied = None;
        self.withdrawn = false;
        self.doc.retire_graph();
        Ok(self.evidence_changed(self.config.evidence_mask(), true))
    }

    /// Attach a coordinated read to its original request. Use the exact input bytes sent to Graph.
    ///
    /// # Errors
    /// Rejects obsolete requests, wrong sources, insufficient scope and invalid evidence atomically.
    #[cfg(feature = "graph")]
    pub fn supply_graph(
        &mut self,
        expected: crate::GraphStamp,
        key: &crate::GraphKey,
        prose: &str,
        input: crate::GraphInput,
    ) -> Result<AnalysisDelta, &'static str> {
        self.check_stamp(expected)?;
        if self.expected_graph.as_ref() != Some(key) || prose != self.doc.prose.as_str() {
            return Err("Graph source or extraction inputs differ");
        }
        if matches!(input, crate::GraphInput::NamesAndDialogue(_)) && key.scope == crate::GraphScope::Full {
            return Err("a full Graph read is required");
        }
        self.install_evidence(input)
    }

    /// Revoke the current read or pending request and suppress automatic replacement until an edit.
    ///
    /// # Errors
    /// A stale guard cannot clear a newer result.
    #[cfg(feature = "graph")]
    pub fn clear_graph(&mut self, expected: crate::GraphStamp) -> Result<AnalysisDelta, &'static str> {
        self.check_stamp(expected)?;
        if self.withdrawn {
            return Ok(self.delta(Vec::new(), Vec::new(), Vec::new(), false, false));
        }
        self.doc.retire_graph();
        self.expected_graph = None;
        self.supplied = None;
        self.withdrawn = true;
        Ok(self.evidence_changed(self.config.evidence_mask(), true))
    }

    /// Attach a trusted bare Graph document at a text revision. Bare documents carry no source
    /// or option identity. Asynchronous producers must use `expect_graph` and `supply_graph`.
    ///
    /// # Errors
    /// Rejects obsolete revisions, invalid source ranges and bypassing a coordinated request.
    #[cfg(feature = "graph")]
    pub fn set_graph_document(
        &mut self,
        revision: u64,
        evidence: Arc<crate::narrative_graph::DocumentAnalysis>,
    ) -> Result<AnalysisDelta, &'static str> {
        if revision != self.revision || self.expected_graph.is_some() || self.withdrawn {
            return Err("evidence revision is obsolete, withdrawn or bound to another request");
        }
        self.install_evidence(crate::GraphInput::Full(evidence))
    }

    #[cfg(feature = "graph")]
    fn install_evidence(&mut self, input: crate::GraphInput) -> Result<AnalysisDelta, &'static str> {
        if matches!(&input, crate::GraphInput::Full(graph) if self.doc.graph.as_ref().is_some_and(|g| Arc::ptr_eq(g,graph)))
            || self.supplied.as_ref() == Some(&input)
        {
            return Ok(self.delta(Vec::new(), Vec::new(), Vec::new(), false, false));
        }
        let change = self.doc.install_graph(input.clone())?;
        let first = self.supplied.is_none();
        let mut dirty = self.config.evidence_mask();
        if !first {
            if !change.speech {
                dirty &= Diagnostic::Echoes.bit() | Diagnostic::UnclearSpeaker.bit();
            }
            if !(change.names && !self.config.include_names || change.speech && !self.config.echo_dialogue) {
                dirty &= !Diagnostic::Echoes.bit();
            }
            if !change.speakers {
                dirty &= !Diagnostic::UnclearSpeaker.bit();
            }
        }
        self.supplied = Some(input);
        self.withdrawn = false;
        Ok(self.evidence_changed(dirty, first || change.speech))
    }

    #[cfg(feature = "graph")]
    fn evidence_changed(&mut self, dirty: u32, speech: bool) -> AnalysisDelta {
        self.graph_generation += 1;
        self.chapters.interrupt();
        self.echo_names = None;
        let mut removed = self.invalidate_mask(dirty);
        if speech {
            self.invalidate_speech_usage(&mut removed);
        }
        self.requeue();
        self.delta(Vec::new(), removed, Vec::new(), false, false)
    }

    /// Reanalyze the revision's masked prose in standalone mode.
    ///
    /// # Errors
    /// Rejects stale revisions, coordinated inputs and invalid feedback.
    #[cfg(feature = "graph")]
    pub fn set_graph_feedback(
        &mut self,
        revision: u64,
        feedback: &crate::narrative_graph::Context,
    ) -> Result<AnalysisDelta, &'static str> {
        if revision != self.revision
            || self.expected_graph.is_some()
            || !self.config.extract_evidence
            || self.doc.evidence_status().speech == crate::Coverage::Unsupported
        {
            return Err("obsolete revision or standalone extraction disabled");
        }
        self.counters.evidence_extractions = self.counters.evidence_extractions.saturating_add(1);
        let read = narrative_graph::analyze_long_document_in(
            &self.doc.prose,
            &self.doc.graph_options(),
            feedback,
            &[],
            Default::default(),
        )
        .map_err(|_| "Narrative Graph rejected the evidence")?;
        self.install_evidence(read.into())
    }

    pub fn clear_caches(&mut self) -> AnalysisDelta {
        self.doc.clear_caches();
        #[cfg(feature = "graph")]
        {
            self.chapters = Default::default();
            self.retired_graph = None;
        }
        let removed = self.invalidate_mask(u32::MAX);
        self.facts = WordFacts::default();
        self.local = Vec::new();
        self.style = HashMap::new();
        self.messages = Messages::default();
        self.finding_bytes = 0;
        self.repetition = None;
        self.retired_repeats = Vec::new();
        self.retired_repeat_bytes = 0;
        self.requeue();
        self.queue.shrink_to_fit();
        self.delta(Vec::new(), removed, Vec::new(), false, false)
    }

    /// Runs at most max_jobs work units; cancellation is checked before every unit.
    pub fn advance(&mut self, max_jobs: usize, cancellation: &CancellationToken) -> AnalysisDelta {
        self.advance_while(max_jobs, cancellation, || true)
    }

    /// Native deadline is cooperative: a single analyzer unit may overrun the budget.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn advance_for(
        &mut self,
        max_jobs: usize,
        milliseconds: u64,
        cancellation: &CancellationToken,
    ) -> AnalysisDelta {
        let start = std::time::Instant::now();
        self.advance_while(max_jobs, cancellation, || start.elapsed().as_millis() < u128::from(milliseconds))
    }

    fn advance_while(
        &mut self,
        max_jobs: usize,
        cancellation: &CancellationToken,
        mut within_budget: impl FnMut() -> bool,
    ) -> AnalysisDelta {
        let mut added = Vec::new();
        #[allow(unused_mut)]
        let mut removed = Vec::new();
        let mut limited = false;
        let mut priority = None;
        for _ in 0..max_jobs {
            if cancellation.is_cancelled() || !within_budget() {
                break;
            }
            if self.queue.is_empty() {
                break;
            }
            if self.retained_bytes() > self.config.memory_budget_bytes {
                #[cfg(feature = "graph")]
                if self.retired_graph.take().is_some() {
                    self.queue.retain(|job| !matches!(job, Job::ReleaseEvidence));
                    continue;
                }
                if !self.retired_repeats.is_empty() {
                    self.release_repeats();
                    if self.retired_repeats.is_empty() {
                        self.queue.retain(|job| !matches!(job, Job::ReleaseRepeats));
                    }
                    continue;
                }
                limited = true;
                break;
            }
            let next_priority = self.queue.front().map(|job| match job {
                Job::Local(_) => 1,
                #[cfg(feature = "graph")]
                Job::ReleaseEvidence => 2,
                #[cfg(feature = "graph")]
                Job::Evidence => 2,
                Job::Echo | Job::ReleaseRepeats => 2,
                Job::UsageParagraph(_) | Job::Usage => 3,
                Job::RepetitionParagraph(_) | Job::Habits => 3,
                Job::Wider(d) => {
                    if d.depth() == Depth::Global {
                        3
                    } else {
                        2
                    }
                }
            });
            if priority.is_some() && priority != next_priority {
                break;
            }
            priority = next_priority;
            let Some(job) = self.queue.pop_front() else { break };
            match job {
                Job::Local(index) => {
                    if !self.advance_style(index, &mut added) {
                        self.queue.push_front(job);
                    }
                }
                Job::Echo => {
                    if !self.advance_echo(&mut added) {
                        self.queue.push_front(job);
                    }
                }
                Job::ReleaseRepeats => {
                    self.release_repeats();
                    if !self.retired_repeats.is_empty() {
                        self.queue.push_front(job);
                    }
                }
                #[cfg(feature = "graph")]
                Job::ReleaseEvidence => drop(self.retired_graph.take()),
                #[cfg(feature = "graph")]
                Job::Evidence if self.needs_full_read() => {
                    self.chapters.interrupt();
                    let context = self.doc.cast.context().with_threads(1).with_cancellation(cancellation.0.clone());
                    self.counters.evidence_extractions = self.counters.evidence_extractions.saturating_add(1);
                    let read = narrative_graph::analyze_long_document_in(
                        &self.doc.prose,
                        &self.doc.graph_options(),
                        &context,
                        &[],
                        Default::default(),
                    );
                    if cancellation.is_cancelled() {
                        self.queue.push_front(job);
                        break;
                    }
                    let upgraded = self.doc.has_evidence();
                    match read {
                        Ok(read) => {
                            if let Err(error) = self.doc.install_graph(read.into()) {
                                self.doc.fail_graph(error.to_owned());
                            }
                        }
                        Err(error) => self.doc.fail_graph(error.to_string()),
                    }
                    if upgraded {
                        removed.extend(self.invalidate_mask(self.config.evidence_mask()));
                        self.invalidate_speech_usage(&mut removed);
                    }
                    self.finish_read(&mut removed);
                }
                #[cfg(feature = "graph")]
                Job::Evidence => {
                    let limit = crate::evidence::capacity();
                    if let Progress::Extracted(chapters) = self.chapters.advance(&mut self.doc, limit, &cancellation.0)
                    {
                        self.counters.evidence_extractions =
                            self.counters.evidence_extractions.saturating_add(chapters);
                        self.queue.push_front(job);
                    } else {
                        self.finish_read(&mut removed);
                    }
                }
                Job::UsageParagraph(index) => {
                    if !self.observe_usage(index, &mut added) {
                        self.queue.push_front(job);
                    }
                }
                Job::Usage => {
                    if !self.advance_usage(&mut added, &mut removed) {
                        self.queue.push_front(job);
                    }
                }
                Job::RepetitionParagraph(index) => {
                    let repetition = self.repetition.as_mut().expect("index job has an index");
                    if repetition.insert_chunk(&self.doc.paragraphs[index], WORDS_PER_JOB, self.config.repeat_count) {
                        self.counters.ngram_paragraphs = self.counters.ngram_paragraphs.saturating_add(1);
                    } else {
                        self.queue.push_front(job);
                    }
                }
                Job::Wider(Diagnostic::Repetition) => {
                    if self.repeat_checking {
                        self.repeat_checking = false;
                        if self.repetition.as_ref().is_some_and(|index| !index.changed_candidate()) {
                            self.counters.repetition_selections_reused =
                                self.counters.repetition_selections_reused.saturating_add(1);
                            continue;
                        }
                        self.wider.remove(&Diagnostic::Repetition);
                        self.discard_repeats(&mut removed);
                    }
                    if !self.advance_repetition(&mut added) {
                        self.queue.push_front(job);
                    }
                }
                Job::Wider(diagnostic) => {
                    let mut findings = Vec::new();
                    let scan =
                        self.contextual.entry(diagnostic).or_insert_with(|| ContextScan::new(diagnostic, &self.config));
                    let done = scan.advance(
                        &self.doc,
                        self.view.as_deref().unwrap_or(&self.lex),
                        &mut self.facts,
                        &mut findings,
                    );
                    self.store_wider(diagnostic, findings, &mut added);
                    if !done {
                        self.queue.push_front(job);
                    } else {
                        self.contextual.remove(&diagnostic);
                        if diagnostic.depth() == Depth::Global {
                            self.counters.global_passes = self.counters.global_passes.saturating_add(1);
                        } else {
                            self.counters.contextual_passes = self.counters.contextual_passes.saturating_add(1);
                        }
                    }
                }
                Job::Habits => {
                    let scan = self.habits.get_or_insert_default();
                    let end = (scan.paragraph + WORDS_PER_JOB).min(self.doc.paragraphs.len());
                    for p in &self.doc.paragraphs[scan.paragraph..end] {
                        if let Some(cache) = self.local.get(p.slot) {
                            let findings = cache.findings.iter().map(|f| {
                                let projected = f.project(p.id, p.span.start);
                                (projected.rule, f.message.clone(), projected.span)
                            });
                            scan.tally.add(&self.doc, p, findings);
                        }
                    }
                    scan.paragraph = end;
                    if end < self.doc.paragraphs.len() {
                        self.queue.push_front(job);
                        continue;
                    }
                    let findings =
                        self.habits.take().expect("started a habit scan").tally.findings(self.doc.word_count());
                    self.store_wider(Diagnostic::Tics, findings, &mut added);
                    self.counters.global_passes = self.counters.global_passes.saturating_add(1);
                }
            }
        }
        self.delta(added, removed, Vec::new(), cancellation.is_cancelled(), limited)
    }

    #[cfg(feature = "graph")]
    fn finish_read(&mut self, removed: &mut Vec<u64>) {
        self.graph_generation += 1;
        if self.echo_names.take().is_some_and(|previous| {
            previous != self.doc.names || self.doc.evidence_status().names != crate::Coverage::Complete
        }) {
            removed.extend(self.invalidate_mask(Diagnostic::Echoes.bit()));
        }
        self.requeue();
    }

    fn store_wider(&mut self, diagnostic: Diagnostic, findings: Vec<Finding>, added: &mut Vec<TrackedFinding>) {
        let stored = self.wider.entry(diagnostic).or_default();
        for finding in findings {
            let id = self.next_finding;
            self.next_finding += 1;
            let tracked = TrackedFinding { id, owner: 0, finding, related: None, replacement: None };
            added.push(tracked.clone());
            self.finding_bytes += finding_bytes(&tracked);
            self.finding_count += 1;
            stored.push(tracked);
        }
    }

    /// Explicit materialization, optionally restricted to an overlapping viewport.
    pub fn findings(&self, visible: Option<Span>) -> Vec<TrackedFinding> {
        let mut out = Vec::new();
        self.visit_findings(visible, |finding| out.push(finding.tracked()));
        out.sort_by(|a, b| {
            (a.finding.span, a.finding.rule, &a.finding.message).cmp(&(
                b.finding.span,
                b.finding.rule,
                &b.finding.message,
            ))
        });
        out
    }

    /// Explain the agreement choices at a UTF-8 byte in the requested revision.
    /// Returns an empty result outside an analyzed word or with the original rules.
    ///
    /// # Errors
    /// Returns an error for a stale revision or an invalid UTF-8 offset.
    pub fn explain_agreement(&self, revision: u64, byte: usize) -> Result<Option<AgreementExplanation>, &'static str> {
        if revision != self.revision {
            return Err("agreement revision is obsolete");
        }
        if byte > self.doc.source.len() || !self.doc.source.is_char_boundary(byte) {
            return Err("invalid UTF-8 position");
        }
        if self.local_mask() & AGREEMENT_MASK == 0 || self.config.agreement_strategy == AgreementStrategy::Incumbent {
            return Ok(None);
        }
        let Some((p, s)) = self.doc.locate_sentence(byte) else { return Ok(None) };
        let at = s.words.partition_point(|w| w.span.end <= byte);
        if s.words.get(at).is_none_or(|w| w.span.start > byte) {
            return Ok(None);
        }
        Ok(agreement::explain(&self.doc, p, s, at, &self.config, revision))
    }

    /// Apply an active agreement finding by ID and return the resulting revision delta.
    ///
    /// # Errors
    /// Returns an error if the revision is stale, the finding was withdrawn, or the edit cannot be applied.
    pub fn apply_agreement(&mut self, revision: u64, id: u64) -> Result<AnalysisDelta, &'static str> {
        if revision != self.revision {
            return Err("agreement revision is obsolete");
        }
        let (span, replacement) = self
            .doc
            .paragraphs
            .iter()
            .find_map(|p| {
                let finding = self
                    .local
                    .get(p.slot)?
                    .findings
                    .iter()
                    .find(|f| f.id == id && f.diagnostic() == Diagnostic::Agreement)?;
                let current = finding.project(p.id, p.span.start);
                Some((current.span, current.replacement?.to_owned()))
            })
            .ok_or("agreement finding is no longer active")?;
        self.replace(revision, span, &replacement)
    }

    /// Visit findings with borrowed messages. Order is unspecified.
    pub fn visit_findings<'a>(&'a self, visible: Option<Span>, mut visit: impl FnMut(FindingRef<'a>)) {
        let first = visible.map_or(0, |v| self.doc.paragraphs.partition_point(|p| p.span.end <= v.start));
        let last = visible
            .map_or(self.doc.paragraphs.len(), |v| self.doc.paragraphs.partition_point(|p| p.span.start < v.end));
        for p in &self.doc.paragraphs[first.min(last)..last] {
            self.usage.visit(p, visible, &mut visit);
            let Some(cache) = self.local.get(p.slot) else { continue };
            for f in &cache.findings {
                let current = f.project(p.id, p.span.start);
                if visible.is_none_or(|v| overlaps(v, current.span)) {
                    visit(current);
                }
            }
        }
        for finding in self.wider.values().flatten() {
            if visible.is_none_or(|v| overlaps(v, finding.finding.span)) {
                visit(FindingRef {
                    id: finding.id,
                    owner: 0,
                    rule: finding.finding.rule,
                    message: &finding.finding.message,
                    span: finding.finding.span,
                    related: finding.related,
                    replacement: finding.replacement.as_deref(),
                });
            }
        }
        for repeat in &self.repeats {
            repeat.visit(&self.doc, visible, &mut visit);
        }
    }

    pub fn status(&self) -> Vec<RuleStatus> {
        let requested = self.config.requested();
        let in_progress = self.style.values().fold(0, |mask, scan| mask | scan.mask);
        Diagnostic::ALL
            .into_iter()
            .filter(|d| requested & d.bit() != 0)
            .map(|diagnostic| {
                let assessment = if self.config.depth < diagnostic.depth() || !self.config.supports(diagnostic) {
                    Assessment::Unassessed
                } else if diagnostic.local() {
                    let count = self.assessed[diagnostic as usize];
                    let counting = diagnostic == Diagnostic::Tics && self.habits_wanted();
                    if count == self.doc.paragraphs.len() && (!counting || self.wider.contains_key(&diagnostic)) {
                        Assessment::Finalized
                    } else if count > 0 || in_progress & diagnostic.bit() != 0 {
                        Assessment::Incomplete
                    } else {
                        Assessment::Unassessed
                    }
                } else if diagnostic == Diagnostic::Usage {
                    if self.usage.finished && self.doc.complete_speech() {
                        Assessment::Finalized
                    } else if self.usage.started() {
                        Assessment::Incomplete
                    } else {
                        Assessment::Unassessed
                    }
                } else if self.contextual.contains_key(&diagnostic)
                    || (diagnostic == Diagnostic::Repetition && self.repeat_checking)
                {
                    Assessment::Incomplete
                } else if self.wider.contains_key(&diagnostic)
                    || (diagnostic == Diagnostic::Echoes && self.echo_finalized)
                {
                    Assessment::Finalized
                } else if (diagnostic == Diagnostic::Repetition && self.repetition.is_some())
                    || (diagnostic == Diagnostic::Echoes && self.echo_scan.is_some())
                {
                    Assessment::Incomplete
                } else {
                    Assessment::Unassessed
                };
                RuleStatus { diagnostic, assessment }
            })
            .collect()
    }

    pub fn retained_bytes(&self) -> usize {
        self.doc.retained_bytes()
            + {
                #[cfg(feature = "graph")]
                {
                    self.chapters.retained_bytes()
                }
                #[cfg(not(feature = "graph"))]
                {
                    0
                }
            }
            + self.finding_bytes
            + self.usage.retained_bytes()
            + self.habits.as_ref().map_or(0, |scan| scan.tally.retained_bytes())
            + self
                .style
                .values()
                .map(|scan| {
                    size_of::<(u64, StyleScan)>() + scan.next.tags.get().map_or(0, |tags| tags.retained_bytes())
                })
                .sum::<usize>()
            + self.messages.retained_bytes()
            + self.facts.retained_bytes()
            + self.repeat_bytes
            + self.retired_repeat_bytes
            + self.contextual.values().map(ContextScan::retained_bytes).sum::<usize>()
            + self.repeat_scan.as_ref().map_or(0, repetition::RepetitionScan::retained_bytes)
            + self.local.capacity() * size_of::<LocalCache>()
            + self.repetition.as_ref().map_or(0, repetition::RepetitionIndex::retained_bytes)
            + self.echo_scan.as_ref().map_or(0, |scan| scan.window.retained_bytes())
            + self.queue.capacity() * std::mem::size_of::<Job>()
    }

    fn store_local(
        &mut self,
        index: usize,
        finding: Finding,
        related: Option<Span>,
        replacement: Option<String>,
        added: &mut Vec<TrackedFinding>,
    ) {
        let p = &self.doc.paragraphs[index];
        let id = self.next_finding;
        self.next_finding += 1;
        let message = self.messages.intern(&finding.message);
        let stored =
            RelativeFinding::new(id, message, finding.rule, finding.span, related, replacement.clone(), p.span.start);
        let findings = &mut self.local[p.slot].findings;
        let capacity = findings.capacity();
        if capacity == 0 {
            findings.reserve_exact(1);
        }
        self.finding_bytes += stored.retained_bytes();
        findings.push(stored);
        self.finding_bytes += (findings.capacity() - capacity) * size_of::<RelativeFinding>();
        self.finding_count += 1;
        added.push(TrackedFinding { id, owner: p.id, finding, related, replacement });
    }

    fn advance_repetition(&mut self, added: &mut Vec<TrackedFinding>) -> bool {
        let index = self.repetition.as_ref().expect("n-gram index precedes diagnostics");
        let scan = self.repeat_scan.get_or_insert_with(|| repetition::RepetitionScan::new(index));
        let done = scan.advance(
            index,
            &self.doc,
            self.view.as_deref().unwrap_or(&self.lex),
            self.config.repeat_count,
            WORDS_PER_JOB,
            |occurrence| {
                let batch = if let Some(last) = self.repeats.last_mut()
                    && Arc::ptr_eq(&last.phrase, &occurrence.phrase)
                {
                    last
                } else {
                    let message = format!("\"{}\" appears {} times", occurrence.phrase, occurrence.count);

                    self.repeats.push(RepeatBatch {
                        phrase: occurrence.phrase,
                        message,
                        occurrences: Vec::new(),
                        ordered: true,
                    });
                    let added = self.repeats.last_mut().expect("inserted repetition batch");
                    self.repeat_bytes += added.retained_bytes();
                    added
                };
                let id = self.next_finding;
                self.next_finding += 1;
                let span = occurrence.span;
                if batch.ordered && batch.occurrences.last().is_some_and(|previous| previous.absolute(&self.doc) > span)
                {
                    batch.ordered = false;
                }
                let capacity = batch.occurrences.capacity();
                let owner = occurrence.owner;
                let start = self.doc.paragraphs[self.doc.paragraph_index(owner)].span.start;
                batch.occurrences.push(RepeatLocation {
                    id,
                    owner,
                    span: Span::new(span.start - start, span.end - start),
                });
                self.repeat_bytes += (batch.occurrences.capacity() - capacity) * size_of::<RepeatLocation>();
                self.finding_count += 1;
                added.push(TrackedFinding {
                    id,
                    owner,
                    related: None,
                    replacement: None,
                    finding: Finding { rule: "repeated-phrase", message: batch.message.clone(), span },
                });
            },
        );
        if done {
            self.repeat_scan = None;
            self.wider.insert(Diagnostic::Repetition, Vec::new());
            self.counters.global_passes = self.counters.global_passes.saturating_add(1);
        }
        done
    }

    fn advance_style(&mut self, index: usize, added: &mut Vec<TrackedFinding>) -> bool {
        let mask = self.local_mask();
        let p = &self.doc.paragraphs[index];
        let cache = &mut self.local[p.slot];
        let mut scan = self
            .style
            .remove(&p.slot)
            .unwrap_or_else(|| StyleScan { mask: mask & !cache.assessed, ..Default::default() });
        let mut findings = Vec::new();
        let mut repairs = Vec::new();
        let mut remaining = WORDS_PER_JOB;
        while remaining > 0 && scan.sentence < p.sentence_count() {
            let sentence = self.doc.sentence(p, scan.sentence);
            let end = (scan.word + remaining).min(sentence.words.len());
            if scan.mask & STYLE_MASK != 0 {
                let mut style = analysis::style::LocalStyle {
                    lex: self.view.as_deref().unwrap_or(&self.lex),
                    mask: scan.mask,
                    facts: &mut self.facts,
                };
                findings.extend(style.find_words(&self.doc.prose, p, sentence, scan.word..end, &mut scan.next));
            }
            if scan.mask & AGREEMENT_MASK != 0 {
                self.counters.agreement_words = self.counters.agreement_words.saturating_add(end - scan.word);
                for i in scan.word..end {
                    let check = agreement::check(&self.doc, p, sentence, i, &self.config, &scan.next.tags);
                    self.counters.agreement_model_calls =
                        self.counters.agreement_model_calls.saturating_add(usize::from(check.model_used));
                    match check.decision {
                        agreement::Decision::OutsideScope => {}
                        agreement::Decision::Abstain => {
                            self.counters.agreement_candidates = self.counters.agreement_candidates.saturating_add(1);
                            self.counters.agreement_abstained = self.counters.agreement_abstained.saturating_add(1);
                        }
                        agreement::Decision::Accepted => {
                            self.counters.agreement_candidates = self.counters.agreement_candidates.saturating_add(1)
                        }
                        agreement::Decision::Repair { span, subject, replacement } => {
                            self.counters.agreement_candidates = self.counters.agreement_candidates.saturating_add(1);
                            repairs.push((span, subject, replacement, check.subject));
                        }
                    }
                }
            }
            remaining -= (end - scan.word).max(1);
            if end == sentence.words.len() {
                scan.sentence += 1;
                scan.word = 0;
                scan.next = Default::default();
            } else {
                scan.word = end;
            }
        }
        if scan.sentence == p.sentence_count() {
            cache.assessed |= scan.mask;
            for d in Diagnostic::ALL.into_iter().filter(|d| d.local() && scan.mask & d.bit() != 0) {
                self.assessed[d as usize] += 1;
            }
            self.counters.local_paragraphs = self.counters.local_paragraphs.saturating_add(1);
        } else {
            self.style.insert(p.slot, scan);
        }
        let done = cache.assessed & mask == mask;
        for finding in findings {
            self.store_local(index, finding, None, None, added);
        }
        for (span, subject, replacement, reading) in repairs {
            let message = if let Some(reading) = reading {
                let person = reading.description();
                let relation = match reading.relation {
                    AgreementRelation::Subject | AgreementRelation::Interrupted => "subject",
                    AgreementRelation::Relative => "relative clause's subject",
                    AgreementRelation::Coordinated => "coordinated subject",
                    AgreementRelation::Inverted => "subject after the verb",
                    AgreementRelation::Existential => "subject after ‘there’",
                };
                format!("Use “{replacement}” to agree with the {person} {relation}.")
            } else {
                format!("Use “{replacement}” to agree with the subject.")
            };
            let finding = Finding { rule: agreement::RULE, span, message };
            self.store_local(index, finding, Some(subject), Some(replacement), added);
        }
        done
    }

    fn advance_echo(&mut self, added: &mut Vec<TrackedFinding>) -> bool {
        let mut scan = self.echo_scan.take().expect("echo job has a scan");
        let mut remaining = WORDS_PER_JOB;
        while remaining > 0 && scan.paragraph < scan.output.end {
            let p = &self.doc.paragraphs[scan.paragraph];
            let index = scan.paragraph;
            let mut input = echoes::Input {
                doc: &self.doc,
                lex: self.view.as_deref().unwrap_or(&self.lex),
                ignore: &scan.ignore,
                facts: &mut self.facts,
            };
            let mut found = Vec::new();
            let done = scan
                .window
                .observe(&mut input, (index, scan.sentence), &mut scan.word, &mut remaining, |hit| found.push(hit));
            if done {
                scan.word = 0;
                scan.sentence += 1;
            }
            let output = scan.paragraph >= scan.output.start;
            if scan.sentence == p.sentence_count() {
                self.counters.echo_paragraphs = self.counters.echo_paragraphs.saturating_add(usize::from(output));
                scan.paragraph += 1;
                scan.sentence = 0;
            }
            if !output {
                continue;
            }
            for e in found {
                self.store_local(
                    index,
                    Finding {
                        rule: "echo",
                        message: format!("echo: \"{}\" repeated within {} {}", e.word, e.distance, scan.window.unit()),
                        span: e.second,
                    },
                    Some(e.first),
                    None,
                    added,
                );
            }
        }
        if scan.paragraph < scan.output.end {
            self.echo_scan = Some(scan);
            return false;
        }
        self.counters.contextual_passes = self.counters.contextual_passes.saturating_add(1);
        self.echo_finalized = true;
        true
    }

    #[cfg(feature = "graph")]
    fn needs_full_read(&self) -> bool {
        self.config.depth >= Diagnostic::UnclearSpeaker.depth()
            && self.config.mask() & Diagnostic::UnclearSpeaker.bit() != 0
            && self.doc.evidence_status().speakers == crate::Coverage::Pending
            && matches!(self.doc.evidence_status().speech, crate::Coverage::Pending | crate::Coverage::Complete)
    }

    fn ready(&self, diagnostic: Diagnostic) -> bool {
        if diagnostic == Diagnostic::UnclearSpeaker {
            #[cfg(feature = "graph")]
            return self.doc.evidence_status().speakers == crate::Coverage::Complete;
            #[cfg(not(feature = "graph"))]
            return false;
        }
        if diagnostic == Diagnostic::Echoes {
            return echoes::ready(&self.doc, &self.config);
        }
        !diagnostic.needs_evidence(&self.config) || self.doc.complete_speech()
    }

    fn local_mask(&self) -> u32 {
        if self.config.depth < Depth::Local { 0 } else { self.config.mask() & LOCAL_MASK }
    }
    fn requeue(&mut self) {
        self.requeue_range(None);
    }

    fn requeue_range(&mut self, range: Option<Range<usize>>) {
        self.queue.clear();
        let range = range.unwrap_or(0..self.doc.paragraphs.len());
        let enabled = self.config.mask();
        let mask = enabled & LOCAL_MASK;
        if self.config.depth >= Depth::Local && mask != 0
            || self.config.depth >= Depth::Contextual
                && enabled & (Diagnostic::Usage.bit() | Diagnostic::Echoes.bit()) != 0
        {
            self.local.resize_with(self.doc.slot_count, LocalCache::default);
        }
        if self.config.depth >= Depth::Local && mask != 0 {
            for visible in [true, false] {
                for (i, p) in self.doc.paragraphs[range.clone()].iter().enumerate() {
                    if self.config.visible.is_some_and(|v| overlaps(v, p.span)) != visible {
                        continue;
                    }
                    if self.local.get(p.slot).map_or(0, |c| c.assessed) & mask != mask {
                        self.queue.push_back(Job::Local(range.start + i));
                    }
                }
            }
        }

        if !self.retired_repeats.is_empty() {
            self.queue.push_back(Job::ReleaseRepeats);
        }
        #[cfg(feature = "graph")]
        if self.retired_graph.is_some() {
            self.queue.push_back(Job::ReleaseEvidence);
        }
        #[cfg(feature = "graph")]
        let reading = (self.doc.evidence_status().speech == crate::Coverage::Pending || self.needs_full_read())
            && self.config.extract_evidence
            && !self.withdrawn
            && self.expected_graph.is_none()
            && self.supplied.is_none()
            && narrative_graph::Language::from_tag(&self.config.language).is_some()
            && self.config.diagnostics.iter().any(|d| {
                enabled & d.bit() != 0
                    && d.depth() <= self.config.depth
                    && (if *d == Diagnostic::Usage {
                        !self.doc.complete_speech()
                    } else {
                        d.needs_evidence(&self.config) && !self.ready(*d)
                    })
            });
        #[cfg(not(feature = "graph"))]
        let reading = false;
        #[cfg(feature = "graph")]
        if reading {
            self.queue.push_back(Job::Evidence);
        }
        for depth in [Depth::Contextual, Depth::Global] {
            if depth == Depth::Global && self.config.depth >= depth && enabled & Diagnostic::Repetition.bit() != 0 {
                let index = self.repetition.get_or_insert_with(|| {
                    repetition::RepetitionIndex::new(self.config.repeat_min, self.config.repeat_max)
                });
                for (i, p) in self.doc.paragraphs[range.clone()].iter().enumerate() {
                    if !index.contains(p.id) {
                        self.queue.push_back(Job::RepetitionParagraph(range.start + i));
                    }
                }
            }
            for diagnostic in Diagnostic::ALL {
                if diagnostic.local()
                    || diagnostic.depth() != depth
                    || depth > self.config.depth
                    || enabled & diagnostic.bit() == 0
                    || (self.wider.contains_key(&diagnostic)
                        && !self.contextual.contains_key(&diagnostic)
                        && !(diagnostic == Diagnostic::Repetition && self.repeat_checking))
                {
                    continue;
                }
                if !self.ready(diagnostic) {
                    if diagnostic == Diagnostic::Echoes && !reading {
                        self.echo_scan = None;
                    }
                    continue;
                }
                if diagnostic == Diagnostic::Echoes {
                    if !self.echo_finalized {
                        self.echo_scan.get_or_insert_with(|| {
                            EchoScan::new(&self.doc, &self.config, 0..self.doc.paragraphs.len())
                        });
                        self.queue.push_back(Job::Echo);
                    }
                    continue;
                }
                if diagnostic == Diagnostic::Usage {
                    if !self.usage.finished {
                        for (i, p) in self.doc.paragraphs[range.clone()].iter().enumerate() {
                            if !self.usage.observed(p) {
                                self.queue.push_back(Job::UsageParagraph(range.start + i));
                            }
                        }
                        self.queue.push_back(Job::Usage);
                    }
                    continue;
                }
                self.queue.push_back(Job::Wider(diagnostic));
            }
        }
        if self.habits_wanted() && !self.wider.contains_key(&Diagnostic::Tics) {
            self.queue.push_back(Job::Habits);
        }
    }

    fn habits_wanted(&self) -> bool {
        self.config.depth == Depth::Global && self.config.habit_mask() != 0
    }

    // Append repetition IDs last so a smaller withdrawal cannot force a copy of the entire batch.
    fn withdraw_repeats(&mut self, removed: &mut Vec<u64>) {
        self.repeat_scan = None;
        self.repeat_checking = false;
        let count = self.repeats.iter().map(|batch| batch.occurrences.len()).sum::<usize>();
        self.finding_count -= count;
        removed.reserve(count);
        for batch in &self.repeats {
            removed.extend(batch.occurrences.iter().map(|at| at.id));
        }
    }

    fn discard_repeats(&mut self, removed: &mut Vec<u64>) {
        self.withdraw_repeats(removed);
        self.repeats.clear();
        self.repeat_bytes = 0;
    }

    fn retire_repeats(&mut self, removed: &mut Vec<u64>) {
        self.withdraw_repeats(removed);
        if !self.repeats.is_empty() {
            self.retired_repeat_bytes += std::mem::take(&mut self.repeat_bytes);
            debug_assert!(self.retired_repeats.is_empty());
            self.retired_repeats = std::mem::take(&mut self.repeats);
        }
    }

    fn release_repeats(&mut self) {
        for _ in 0..64 {
            let Some(batch) = self.retired_repeats.pop() else { break };
            self.retired_repeat_bytes -= batch.retained_bytes();
        }
        if self.retired_repeats.is_empty() {
            self.retired_repeats = Vec::new();
        }
    }

    fn invalidate_wider(&mut self, mask: u32, removed: &mut Vec<u64>) {
        self.contextual.retain(|d, _| mask & d.bit() == 0);
        self.wider.retain(|d, findings| {
            if mask & d.bit() == 0 {
                return true;
            }
            self.finding_count -= findings.len();
            self.finding_bytes -= findings.iter().map(finding_bytes).sum::<usize>();
            removed.extend(findings.iter().map(|f| f.id));
            false
        });
    }

    fn invalidate_mask(&mut self, mask: u32) -> Vec<u64> {
        let mut removed = Vec::new();
        if mask & Diagnostic::Usage.bit() != 0 {
            self.usage.clear(&mut removed, &mut self.messages);
        }
        if mask & Diagnostic::Tics.bit() != 0 {
            self.habits = None;
        }
        self.style.retain(|_, scan| {
            scan.mask &= !mask;
            scan.mask != 0
        });
        if mask & Diagnostic::Echoes.bit() != 0 {
            self.facts.echoes = Default::default();
            self.echo_scan = None;
            self.echo_finalized = false;
            #[cfg(feature = "graph")]
            {
                self.echo_names = None;
            }
        }
        for cache in self
            .local
            .iter_mut()
            .filter(|_| mask & (LOCAL_MASK | Diagnostic::Echoes.bit() | Diagnostic::Usage.bit()) != 0)
        {
            invalidate_local(
                cache,
                mask,
                &mut self.assessed,
                &mut self.messages,
                &mut self.finding_bytes,
                &mut removed,
            );
        }
        self.finding_count -= removed.len();
        self.invalidate_wider(mask, &mut removed);
        if mask & Diagnostic::Repetition.bit() != 0 {
            self.discard_repeats(&mut removed);
        }
        removed
    }
    fn delta(
        &mut self,
        added: Vec<TrackedFinding>,
        removed: Vec<u64>,
        relocated: Vec<Relocation>,
        cancelled: bool,
        resource_limited: bool,
    ) -> AnalysisDelta {
        self.sequence += 1;
        AnalysisDelta {
            revision: self.revision,
            sequence: self.sequence,
            added,
            removed,
            suffix_shift: None,
            relocated,
            status: self.status(),
            #[cfg(feature = "graph")]
            graph_stamp: self.graph_stamp(),
            #[cfg(feature = "graph")]
            evidence: self.evidence_status(),
            pending: self.queue.len(),
            cancelled,
            resource_limited,
            retained_bytes: self.retained_bytes(),
            work: self.counters.clone(),
        }
    }
}

fn overlaps(a: Span, b: Span) -> bool {
    a.start.max(b.start) < a.end.min(b.end)
}

fn finding_bytes(f: &TrackedFinding) -> usize {
    std::mem::size_of::<TrackedFinding>()
        + f.finding.message.capacity()
        + f.replacement.as_ref().map_or(0, String::capacity)
}

fn invalidate_local(
    cache: &mut LocalCache,
    mask: u32,
    assessed: &mut [usize; Diagnostic::ALL.len()],
    messages: &mut Messages,
    finding_bytes: &mut usize,
    removed: &mut Vec<u64>,
) {
    for d in Diagnostic::ALL.into_iter().filter(|d| d.local() && mask & cache.assessed & d.bit() != 0) {
        assessed[d as usize] -= 1;
    }
    cache.assessed &= !mask;
    cache.findings.retain(|f| {
        if mask & f.diagnostic().bit() == 0 {
            return true;
        }
        removed.push(f.id);
        messages.release(&f.message);
        *finding_bytes -= f.retained_bytes();
        false
    });
}

fn diagnostic_for(rule: &str) -> Diagnostic {
    match rule {
        "echo" => Diagnostic::Echoes,
        "homonym" => Diagnostic::Usage,
        agreement::RULE => Diagnostic::Agreement,
        rule => analysis::style::diagnostic(rule).expect("only local rules are cached by paragraph"),
    }
}
