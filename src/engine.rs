//! Retained, revisioned analysis. Work is resumed by the caller between editing events.
use crate::analysis::{self, dialogue_tags, echoes, pov, repetition, rhythm, starters, tense};
use crate::{Document, Finding, Format, Lexicons, Span};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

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
}
impl Diagnostic {
    pub const ALL: [Self; 14] = [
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
    ];
    fn bit(self) -> u16 {
        1 << self as u8
    }
    fn local(self) -> bool {
        (self as u8) < Self::Rhythm as u8
    }
    fn depth(self) -> Depth {
        if self.local() {
            Depth::Local
        } else if matches!(self, Self::Repetition | Self::Tense | Self::Pov) {
            Depth::Global
        } else {
            Depth::Contextual
        }
    }
    fn needs_evidence(self, config: &AnalysisConfig) -> bool {
        matches!(self, Self::Tense | Self::Pov | Self::DialogueTags) || self == Self::Echoes && !config.include_names
    }
}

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
    pub visible: Option<Span>,
    pub echo_window: usize,
    pub echo_min_length: usize,
    pub include_names: bool,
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
    /// Invoke Narrative Graph only in a deferred work unit when evidence is needed.
    pub extract_evidence: bool,
    /// Admission limit for source bytes, independent of the retained-state budget.
    pub max_source_bytes: usize,
    /// Stops scheduling additional work when estimated retained buffers exceed this limit.
    pub memory_budget_bytes: usize,
}
impl Default for AnalysisConfig {
    fn default() -> Self {
        Self {
            diagnostics: Diagnostic::ALL.to_vec(),
            depth: Depth::Global,
            visible: None,
            echo_window: 50,
            echo_min_length: 4,
            include_names: false,
            repeat_min: 4,
            repeat_max: 6,
            repeat_count: 3,
            long_sentence: 40,
            rhythm_run: 4,
            rhythm_tolerance: 3,
            starter_run: 3,
            drift_run: 3,
            min_drift_sentences: 0,
            min_dominance_percent: 0,
            extract_evidence: true,
            max_source_bytes: 128 * 1024 * 1024,
            memory_budget_bytes: 512 * 1024 * 1024,
        }
    }
}
impl AnalysisConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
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
        Ok(())
    }
    fn mask(&self) -> u16 {
        self.diagnostics.iter().fold(0, |m, d| m | d.bit())
    }
}

#[derive(Debug, Clone, Default)]
pub struct CancellationToken(Arc<AtomicBool>);
impl CancellationToken {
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
    /// Stable paragraph ID; zero denotes a finding with wider dependencies.
    pub owner: u64,
    pub finding: Finding,
    pub related: Option<Span>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Relocation {
    pub owner: u64,
    pub from: usize,
    pub to: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct WorkCounters {
    pub retokenized_words: usize,
    pub reused_paragraphs: usize,
    pub local_paragraphs: usize,
    pub contextual_passes: usize,
    pub global_passes: usize,
    pub echo_paragraphs: usize,
    pub ngram_paragraphs: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnalysisDelta {
    pub revision: u64,
    pub sequence: u64,
    pub added: Vec<TrackedFinding>,
    pub removed: Vec<u64>,
    /// Translate existing findings for this owner by to-from, without retransmitting them.
    pub relocated: Vec<Relocation>,
    pub status: Vec<RuleStatus>,
    pub pending: usize,
    pub cancelled: bool,
    pub resource_limited: bool,
    pub retained_bytes: usize,
    pub work: WorkCounters,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnalysisSnapshot {
    pub revision: u64,
    pub sequence: u64,
    pub findings: Vec<TrackedFinding>,
    pub status: Vec<RuleStatus>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AggregateMeasurements {
    pub revision: u64,
    pub sequence: u64,
    pub counts: analysis::counts::Counts,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readability: Option<crate::stats::readability::Readability>,
}

#[derive(Debug)]
struct LocalCache {
    offset: usize,
    assessed: u16,
    findings: Vec<TrackedFinding>,
}
#[derive(Debug, Clone, Copy)]
enum Job {
    Local(usize),
    RepetitionParagraph(usize),
    Evidence,
    Wider(Diagnostic),
}

pub struct AnalysisEngine {
    doc: Document,
    lex: Arc<Lexicons>,
    config: AnalysisConfig,
    revision: u64,
    sequence: u64,
    next_finding: u64,
    local: BTreeMap<u64, LocalCache>,
    wider: BTreeMap<Diagnostic, Vec<TrackedFinding>>,
    queue: VecDeque<Job>,
    counters: WorkCounters,
    assessed: [usize; 7],
    retained: usize,
    repetition: Option<repetition::RepetitionIndex>,
    finding_count: usize,
    echoes: Option<echoes::EchoIndex>,
}

impl AnalysisEngine {
    pub fn new(
        name: impl Into<String>,
        source: impl Into<String>,
        format: Format,
        config: AnalysisConfig,
        lex: impl Into<Arc<Lexicons>>,
    ) -> Result<Self, &'static str> {
        config.validate()?;
        let source = source.into();
        if source.len() > config.max_source_bytes {
            return Err("source exceeds the configured byte limit");
        }
        let doc = Document::mechanical(name, source, format);
        Self::from_document(doc, config, lex)
    }

    pub fn from_document(
        doc: Document,
        config: AnalysisConfig,
        lex: impl Into<Arc<Lexicons>>,
    ) -> Result<Self, &'static str> {
        config.validate()?;
        if doc.source.len() > config.max_source_bytes {
            return Err("source exceeds the configured byte limit");
        }
        let counters = WorkCounters { retokenized_words: doc.word_count(), ..Default::default() };
        let retained = doc.retained_bytes();
        let mut engine = Self {
            doc,
            lex: lex.into(),
            config,
            revision: 0,
            sequence: 0,
            next_finding: 1,
            local: BTreeMap::new(),
            wider: BTreeMap::new(),
            queue: VecDeque::new(),
            counters,
            assessed: [0; 7],
            retained,
            repetition: None,
            finding_count: 0,
            echoes: None,
        };
        engine.requeue();
        Ok(engine)
    }

    pub fn document(&self) -> &Document {
        &self.doc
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
        }
    }
    pub fn measurements(&self, readability: bool) -> AggregateMeasurements {
        AggregateMeasurements {
            revision: self.revision,
            sequence: self.sequence,
            counts: analysis::counts::Counts::of(&self.doc),
            readability: readability.then(|| analysis::readability::document(&self.doc)),
        }
    }

    /// An edit is accepted only against its exact base revision.
    pub fn replace(&mut self, revision: u64, span: Span, replacement: &str) -> Result<AnalysisDelta, &'static str> {
        if revision != self.revision {
            return Err("edit revision is obsolete");
        }
        if span.start > span.end || span.end > self.doc.source.len() {
            return Err("edit range is invalid");
        }
        if self.doc.source.len() - span.len() + replacement.len() > self.config.max_source_bytes {
            return Err("source exceeds the configured byte limit");
        }
        let change = self.doc.replace(span, replacement)?;
        let mut removed = Vec::new();
        let mut relocated = Vec::new();
        if change.changed {
            self.revision += 1;
            self.counters.retokenized_words += change.retokenized_words;
            self.counters.reused_paragraphs += change.reused;
            for id in change.removed {
                if let Some(index) = &mut self.repetition {
                    index.remove(id);
                }
                if let Some(cache) = self.local.remove(&id) {
                    self.finding_count -= cache.findings.len();
                    for d in Diagnostic::ALL.into_iter().filter(|d| d.local()) {
                        self.assessed[d as usize] -= usize::from(cache.assessed & d.bit() != 0);
                    }
                    removed.extend(cache.findings.into_iter().map(|f| f.id));
                }
            }
            for p in &self.doc.paragraphs {
                if let Some(cache) = self.local.get_mut(&p.id) {
                    if cache.offset != p.span.start {
                        relocated.push(Relocation { owner: p.id, from: cache.offset, to: p.span.start });
                        cache.offset = p.span.start;
                    }
                }
            }
            self.invalidate_wider(&mut removed);
            self.recount_memory();
            self.requeue();
        }
        Ok(self.delta(Vec::new(), removed, relocated, false, false))
    }

    /// Selection changes preserve unaffected caches. Parameter changes invalidate their dependents.
    pub fn configure(&mut self, config: AnalysisConfig) -> Result<AnalysisDelta, &'static str> {
        if config == self.config {
            return Ok(self.delta(Vec::new(), Vec::new(), Vec::new(), false, false));
        }
        config.validate()?;
        if self.doc.source.len() > config.max_source_bytes {
            return Err("source exceeds the configured byte limit");
        }
        let old = &self.config;
        let mut dirty = old.mask() & !config.mask();
        if (old.echo_window, old.echo_min_length, old.include_names)
            != (config.echo_window, config.echo_min_length, config.include_names)
        {
            dirty |= Diagnostic::Echoes.bit();
            self.echoes = None;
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
        if (old.drift_run, old.min_drift_sentences, old.min_dominance_percent)
            != (config.drift_run, config.min_drift_sentences, config.min_dominance_percent)
        {
            dirty |= Diagnostic::Tense.bit() | Diagnostic::Pov.bit();
        }
        self.config = config;
        if self.config.mask() & Diagnostic::Echoes.bit() == 0 {
            self.echoes = None;
        }
        if self
            .repetition
            .as_ref()
            .is_some_and(|index| index.bounds() != (self.config.repeat_min, self.config.repeat_max))
            || self.config.mask() & Diagnostic::Repetition.bit() == 0
        {
            self.repetition = None;
        }
        let removed = self.invalidate_mask(dirty);
        self.recount_memory();
        self.requeue();
        Ok(self.delta(Vec::new(), removed, Vec::new(), false, false))
    }

    pub fn set_lexicons(&mut self, lex: impl Into<Arc<Lexicons>>) -> AnalysisDelta {
        let lex = lex.into();
        if Arc::ptr_eq(&lex, &self.lex) {
            return self.delta(Vec::new(), Vec::new(), Vec::new(), false, false);
        }
        self.lex = lex;
        self.echoes = None;
        let removed = self.invalidate_mask(u16::MAX);
        self.requeue();
        self.delta(Vec::new(), removed, Vec::new(), false, false)
    }

    #[cfg(feature = "graph")]
    pub fn set_evidence(
        &mut self,
        revision: u64,
        evidence: Arc<crate::narrative_graph::DocumentAnalysis>,
    ) -> Result<AnalysisDelta, &'static str> {
        if revision != self.revision {
            return Err("evidence revision is obsolete");
        }
        if self.doc.graph.as_ref().is_some_and(|current| Arc::ptr_eq(current, &evidence)) {
            return Ok(self.delta(Vec::new(), Vec::new(), Vec::new(), false, false));
        }
        self.doc.set_graph(evidence)?;
        let dirty = Diagnostic::ALL.into_iter().filter(|d| d.needs_evidence(&self.config)).fold(0, |m, d| m | d.bit());
        let removed = self.invalidate_mask(dirty);
        self.requeue();
        Ok(self.delta(Vec::new(), removed, Vec::new(), false, false))
    }

    pub fn clear_caches(&mut self) -> AnalysisDelta {
        self.doc.clear_caches();
        let removed = self.invalidate_mask(u16::MAX);
        self.local.clear();
        self.repetition = None;
        self.echoes = None;
        self.requeue();
        self.queue.shrink_to_fit();
        self.recount_memory();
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
        let mut limited = false;
        let mut priority = None;
        for _ in 0..max_jobs {
            if cancellation.is_cancelled() || !within_budget() {
                break;
            }
            if self.retained > self.config.memory_budget_bytes {
                limited = true;
                break;
            }
            let next_priority = self.queue.front().map(|job| match job {
                Job::Local(_) => 1,
                Job::Evidence => 2,
                Job::RepetitionParagraph(_) => 3,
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
                    let p = &self.doc.paragraphs[index];
                    let mask = self.local_mask() & !self.local.get(&p.id).map_or(0, |c| c.assessed);
                    let findings = analysis::style::find_paragraph(p, &self.lex, mask);
                    let (owner, offset) = (p.id, p.span.start);
                    let mut stored = Vec::with_capacity(findings.len());
                    for mut finding in findings {
                        let id = self.next_finding;
                        self.next_finding += 1;
                        added.push(TrackedFinding { id, owner, finding: finding.clone(), related: None });
                        finding.span.start -= offset;
                        finding.span.end -= offset;
                        stored.push(TrackedFinding { id, owner, finding, related: None });
                    }
                    let cache = self.local.entry(owner).or_insert_with(|| LocalCache {
                        offset,
                        assessed: 0,
                        findings: Vec::new(),
                    });
                    cache.assessed |= mask;
                    for d in Diagnostic::ALL.into_iter().filter(|d| d.local()) {
                        if mask & d.bit() != 0 {
                            self.assessed[d as usize] += 1;
                        }
                    }
                    self.retained += stored.iter().map(finding_bytes).sum::<usize>();
                    self.finding_count += stored.len();
                    cache.findings.extend(stored);
                    self.counters.local_paragraphs += 1;
                }
                Job::Evidence => {
                    #[cfg(feature = "graph")]
                    self.doc.ensure_graph();
                }
                Job::RepetitionParagraph(index) => {
                    if let Some(repetition) = &mut self.repetition {
                        let before = repetition.retained_bytes();
                        repetition.insert(&self.doc.paragraphs[index]);
                        self.counters.ngram_paragraphs += 1;
                        self.retained += repetition.retained_bytes() - before;
                    }
                }
                Job::Wider(diagnostic) => {
                    let findings: Vec<_> = if diagnostic == Diagnostic::Echoes {
                        let echoes = self.echoes.get_or_insert_with(|| {
                            echoes::EchoIndex::new(
                                self.config.echo_window,
                                self.config.echo_min_length,
                                self.config.include_names,
                            )
                        });
                        self.counters.echo_paragraphs += echoes.refresh(&self.doc, &self.lex);
                        echoes
                            .echoes(&self.doc)
                            .into_iter()
                            .map(|e| {
                                (
                                    Finding {
                                        rule: "echo",
                                        message: format!("echo: \"{}\" repeated within {} words", e.word, e.distance),
                                        span: e.second,
                                    },
                                    Some(e.first),
                                )
                            })
                            .collect()
                    } else if diagnostic == Diagnostic::Repetition {
                        repeat_findings(
                            self.repetition.as_ref().expect("repetition index precedes diagnostics").repeats(
                                &self.doc,
                                &self.lex,
                                self.config.repeat_count,
                            ),
                        )
                        .into_iter()
                        .map(|f| (f, None))
                        .collect()
                    } else {
                        wider_findings(&self.doc, &self.lex, &self.config, diagnostic)
                            .into_iter()
                            .map(|f| (f, None))
                            .collect()
                    };
                    let mut stored = Vec::with_capacity(findings.len());
                    for (finding, related) in findings {
                        let id = self.next_finding;
                        self.next_finding += 1;
                        let tracked = TrackedFinding { id, owner: 0, finding, related };
                        added.push(tracked.clone());
                        stored.push(tracked);
                    }
                    self.finding_count += stored.len();
                    self.wider.insert(diagnostic, stored);
                    self.retained += self.wider[&diagnostic].iter().map(finding_bytes).sum::<usize>();
                    if diagnostic.depth() == Depth::Global {
                        self.counters.global_passes += 1;
                    } else {
                        self.counters.contextual_passes += 1;
                    }
                    if diagnostic == Diagnostic::Echoes {
                        self.recount_memory();
                    }
                }
            }
        }
        self.delta(added, Vec::new(), Vec::new(), cancellation.is_cancelled(), limited)
    }

    /// Explicit materialization, optionally restricted to an overlapping viewport.
    pub fn findings(&self, visible: Option<Span>) -> Vec<TrackedFinding> {
        let mut out = Vec::new();
        let first = visible.map_or(0, |v| self.doc.paragraphs.partition_point(|p| p.span.end <= v.start));
        let last = visible
            .map_or(self.doc.paragraphs.len(), |v| self.doc.paragraphs.partition_point(|p| p.span.start < v.end));
        for p in &self.doc.paragraphs[first.min(last)..last] {
            let Some(cache) = self.local.get(&p.id) else { continue };
            for f in &cache.findings {
                let mut span = f.finding.span;
                span.start += cache.offset;
                span.end += cache.offset;
                if visible.is_none_or(|v| overlaps(v, span)) {
                    let mut f = f.clone();
                    f.finding.span = span;
                    out.push(f);
                }
            }
        }
        out.extend(
            self.wider.values().flatten().filter(|f| visible.is_none_or(|v| overlaps(v, f.finding.span))).cloned(),
        );
        out.sort_by(|a, b| {
            (a.finding.span, a.finding.rule, &a.finding.message).cmp(&(
                b.finding.span,
                b.finding.rule,
                &b.finding.message,
            ))
        });
        out
    }

    pub fn status(&self) -> Vec<RuleStatus> {
        Diagnostic::ALL
            .into_iter()
            .filter(|d| self.config.mask() & d.bit() != 0)
            .map(|diagnostic| {
                let assessment = if diagnostic.local() {
                    let count = self.assessed[diagnostic as usize];
                    if count == self.doc.paragraphs.len() {
                        Assessment::Finalized
                    } else if count > 0 {
                        Assessment::Incomplete
                    } else {
                        Assessment::Unassessed
                    }
                } else if self.wider.contains_key(&diagnostic) {
                    Assessment::Finalized
                } else if diagnostic == Diagnostic::Repetition && self.repetition.is_some() {
                    Assessment::Incomplete
                } else {
                    Assessment::Unassessed
                };
                RuleStatus { diagnostic, assessment }
            })
            .collect()
    }

    pub fn retained_bytes(&self) -> usize {
        self.retained + self.queue.capacity() * std::mem::size_of::<Job>()
    }

    fn recount_memory(&mut self) {
        self.retained = self.doc.retained_bytes()
            + self.repetition.as_ref().map_or(0, repetition::RepetitionIndex::retained_bytes)
            + self.echoes.as_ref().map_or(0, echoes::EchoIndex::retained_bytes)
            + self
                .local
                .values()
                .map(|c| {
                    c.findings.capacity() * std::mem::size_of::<TrackedFinding>()
                        + c.findings.iter().map(|f| f.finding.message.capacity()).sum::<usize>()
                })
                .sum::<usize>()
            + self
                .wider
                .values()
                .map(|v| {
                    v.capacity() * std::mem::size_of::<TrackedFinding>()
                        + v.iter().map(|f| f.finding.message.capacity()).sum::<usize>()
                })
                .sum::<usize>();
    }

    fn local_mask(&self) -> u16 {
        if self.config.depth < Depth::Local { 0 } else { self.config.mask() & ((1 << Diagnostic::Rhythm as u8) - 1) }
    }
    fn requeue(&mut self) {
        self.queue.clear();
        let mask = self.local_mask();
        if mask != 0 {
            for visible in [true, false] {
                for (i, p) in self.doc.paragraphs.iter().enumerate() {
                    if self.config.visible.is_some_and(|v| overlaps(v, p.span)) != visible {
                        continue;
                    }
                    if self.local.get(&p.id).map_or(0, |c| c.assessed) & mask != mask {
                        self.queue.push_back(Job::Local(i));
                    }
                }
            }
        }
        #[cfg(feature = "graph")]
        let evidence_missing = self.doc.graph.is_none();
        #[cfg(not(feature = "graph"))]
        let evidence_missing = false;
        let needs_evidence = self
            .config
            .diagnostics
            .iter()
            .any(|d| !d.local() && d.depth() <= self.config.depth && d.needs_evidence(&self.config));
        if evidence_missing && needs_evidence && self.config.extract_evidence {
            self.queue.push_back(Job::Evidence);
        }
        for depth in [Depth::Contextual, Depth::Global] {
            if depth == Depth::Global
                && self.config.depth >= depth
                && self.config.mask() & Diagnostic::Repetition.bit() != 0
            {
                let index = self.repetition.get_or_insert_with(|| {
                    repetition::RepetitionIndex::new(self.config.repeat_min, self.config.repeat_max)
                });
                for (i, p) in self.doc.paragraphs.iter().enumerate() {
                    if !index.contains(p.id) {
                        self.queue.push_back(Job::RepetitionParagraph(i));
                    }
                }
            }
            for diagnostic in Diagnostic::ALL {
                if diagnostic.local()
                    || diagnostic.depth() != depth
                    || depth > self.config.depth
                    || self.config.mask() & diagnostic.bit() == 0
                    || self.wider.contains_key(&diagnostic)
                {
                    continue;
                }
                if evidence_missing && !self.config.extract_evidence && diagnostic.needs_evidence(&self.config) {
                    continue;
                }
                self.queue.push_back(Job::Wider(diagnostic));
            }
        }
    }
    fn invalidate_wider(&mut self, removed: &mut Vec<u64>) {
        for findings in std::mem::take(&mut self.wider).into_values() {
            self.finding_count -= findings.len();
            removed.extend(findings.into_iter().map(|f| f.id));
        }
    }
    fn invalidate_mask(&mut self, mask: u16) -> Vec<u64> {
        let mut removed = Vec::new();
        for cache in self.local.values_mut() {
            for d in Diagnostic::ALL.into_iter().filter(|d| d.local()) {
                if mask & cache.assessed & d.bit() != 0 {
                    self.assessed[d as usize] -= 1;
                }
            }
            cache.assessed &= !mask;
            cache.findings.retain(|f| {
                if mask & diagnostic_for(f.finding.rule).bit() != 0 {
                    removed.push(f.id);
                    false
                } else {
                    true
                }
            });
        }
        self.wider.retain(|d, findings| {
            if mask & d.bit() != 0 {
                removed.extend(findings.iter().map(|f| f.id));
                false
            } else {
                true
            }
        });
        self.recount_memory();
        self.finding_count -= removed.len();
        removed
    }
    fn delta(
        &mut self,
        added: Vec<TrackedFinding>,
        mut removed: Vec<u64>,
        relocated: Vec<Relocation>,
        cancelled: bool,
        resource_limited: bool,
    ) -> AnalysisDelta {
        self.sequence += 1;
        removed.sort_unstable();
        AnalysisDelta {
            revision: self.revision,
            sequence: self.sequence,
            added,
            removed,
            relocated,
            status: self.status(),
            pending: self.queue.len(),
            cancelled,
            resource_limited,
            retained_bytes: self.retained_bytes(),
            work: self.counters.clone(),
        }
    }
}

fn overlaps(a: Span, b: Span) -> bool {
    a.start < b.end && b.start < a.end
}

fn finding_bytes(f: &TrackedFinding) -> usize {
    std::mem::size_of::<TrackedFinding>() + f.finding.message.capacity()
}

fn diagnostic_for(rule: &str) -> Diagnostic {
    match rule {
        "adverb" => Diagnostic::Adverbs,
        "filter" => Diagnostic::Filter,
        "hedge" => Diagnostic::Hedges,
        "cliche" => Diagnostic::Cliches,
        "tic" => Diagnostic::Tics,
        "passive" => Diagnostic::Passive,
        "nominal" => Diagnostic::Nominalizations,
        _ => unreachable!("only local rules are cached by paragraph"),
    }
}

fn wider_findings(doc: &Document, lex: &Lexicons, config: &AnalysisConfig, diagnostic: Diagnostic) -> Vec<Finding> {
    match diagnostic {
        Diagnostic::Rhythm => {
            rhythm::rhythm(doc, config.rhythm_run, config.rhythm_tolerance, config.long_sentence).findings
        }
        Diagnostic::Starters => starters::starters(doc, config.starter_run).findings,
        Diagnostic::Tense => {
            let r = tense::tense(doc, config.drift_run);
            let total = r.past_sentences + r.present_sentences;
            if total >= config.min_drift_sentences
                && r.past_sentences.max(r.present_sentences) * 100 >= total * config.min_dominance_percent
            {
                r.findings
            } else {
                Vec::new()
            }
        }
        Diagnostic::Pov => {
            let r = pov::pov(doc, config.drift_run);
            let total = r.first_sentences + r.second_sentences + r.third_sentences;
            if total >= config.min_drift_sentences
                && r.first_sentences.max(r.second_sentences).max(r.third_sentences) * 100
                    >= total * config.min_dominance_percent
            {
                r.findings
            } else {
                Vec::new()
            }
        }
        Diagnostic::DialogueTags => dialogue_tags::attributions(doc, lex)
            .into_iter()
            .flat_map(|a| {
                let mut out = Vec::new();
                if let Some(span) = a.tag {
                    if a.kind == Some(dialogue_tags::TagKind::Showy) {
                        out.push(Finding {
                            rule: "dialogue-tag",
                            message: format!("\"{}\" is an expressive dialogue tag", doc.text(span)),
                            span,
                        });
                    }
                    if a.adverb {
                        out.push(Finding {
                            rule: "adverbial-tag",
                            message: format!("\"{}\" is modified by an adverb", doc.text(span)),
                            span,
                        });
                    }
                }
                out
            })
            .collect(),
        _ => unreachable!("local diagnostics are scheduled by paragraph"),
    }
}

fn repeat_findings(repeats: Vec<repetition::Repeat>) -> Vec<Finding> {
    repeats
        .into_iter()
        .flat_map(|r| {
            r.spans.into_iter().map(move |span| Finding {
                rule: "repeated-phrase",
                message: format!("\"{}\" appears {} times", r.phrase, r.count),
                span,
            })
        })
        .collect()
}
