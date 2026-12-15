mod chart;

use chart::{Chart, ChartData};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::sync::OnceLock;

use bluepencil::analysis::counts::Counts;
use bluepencil::config::{Config, Project};
use bluepencil::dismiss::{self, Dismissed};
use bluepencil::engine::FindingRef;
use bluepencil::fixes;
use bluepencil::location::SourceIndex;
use bluepencil::text::normalize::visible;
use bluepencil::{AnalysisConfig, AnalysisEngine, CancellationToken, Document, Format, Span, review};
use serde::Serialize;

pub const BROWSER_INPUT_BYTES: usize = 16 * 1024 * 1024;
const LEGACY_FINDINGS: usize = 150;

#[derive(Serialize)]
pub struct FindingView {
    rule: &'static str,
    message: String,
    excerpt: String,
    line: usize,
    column: usize,
    start: usize,
    end: usize,
    priority: u8,
    /// The sentence a dismissal quotes; empty when there is none.
    passage: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    related: Option<RangeView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fix: Option<FixView>,
}

#[derive(Serialize)]
pub struct RangeView {
    start: usize,
    end: usize,
}

/// Replace `start..end` with `text`.
#[derive(Serialize)]
pub struct FixView {
    title: String,
    start: usize,
    end: usize,
    text: String,
    correction: bool,
}

#[derive(Serialize)]
pub struct Summary {
    words: usize,
    sentences: usize,
    paragraphs: usize,
    total_findings: usize,
    rule_counts: BTreeMap<&'static str, usize>,
    length: usize,
    chapters: usize,
}

#[derive(Serialize)]
pub struct LegacyAnalysis {
    words: usize,
    sentences: usize,
    paragraphs: usize,
    findings: Vec<FindingView>,
    truncated: bool,
}

#[derive(Serialize)]
pub struct VisibleReview {
    findings: Vec<FindingView>,
    total: usize,
    truncated: bool,
    rule_counts: BTreeMap<&'static str, usize>,
    complete: bool,
}

#[derive(Serialize)]
pub struct ProgressSummary {
    words: usize,
    length: usize,
    total_findings: usize,
    complete: bool,
    completed: usize,
    total: usize,
}

pub struct BrowserManuscript {
    engine: AnalysisEngine,
    rule_counts: BTreeMap<&'static str, usize>,
    counts: Counts,
    stage: usize,
    chart_data: OnceLock<ChartData>,
    finished: bool,
    project: Project,
    dismissed: OnceLock<Dismissed>,
    max_bytes: usize,
}

pub fn parse_format(format: &str) -> Result<Format, &'static str> {
    Format::from_name(format).ok_or("Choose Markdown, Fountain, HTML, LaTeX, or plain text.")
}

fn validate_size(bytes: usize, max_bytes: usize) -> Result<(), String> {
    if bytes > max_bytes {
        return Err(format!(
            "This document exceeds the {} MiB analysis limit. Open a smaller document or use the CLI.",
            max_bytes / (1024 * 1024)
        ));
    }
    Ok(())
}

impl BrowserManuscript {
    pub fn new(source: &str, format: Format, max_bytes: usize) -> Result<Self, String> {
        validate_size(source.len(), max_bytes)?;
        let project = project(Config::default(), &HashMap::new())?;
        let config = AnalysisConfig { max_source_bytes: max_bytes, ..project.config.analysis() };
        Ok(Self {
            engine: AnalysisEngine::new("Your manuscript", source, format, config, project.lexicons.clone())
                .map_err(str::to_owned)?,
            rule_counts: BTreeMap::new(),
            counts: Counts::default(),
            stage: 0,
            chart_data: OnceLock::new(),
            finished: false,
            project,
            dismissed: OnceLock::new(),
            max_bytes,
        })
    }

    /// Applies the text of a `bluepencil.toml`, with the contents of the files it lists by path.
    /// Nothing changes when the configuration is wrong.
    pub fn configure(&mut self, config: &str, lists: &HashMap<String, String>) -> Result<(), String> {
        let mut next = project(Config::parse(config).map_err(|err| err.to_string())?, lists)?;
        next.share_lexicons(&self.project);
        let visible = self.engine.config().visible;
        let config = AnalysisConfig { max_source_bytes: self.max_bytes, visible, ..next.config.analysis() };
        self.engine.configure(config).map_err(str::to_owned)?;
        self.engine.set_lexicons(next.lexicons.clone());
        self.project = next;
        self.restart();
        Ok(())
    }

    fn restart(&mut self) {
        self.chart_data.take();
        self.dismissed.take();
        self.finished = false;
        self.stage = 0;
    }

    pub fn is_finished(&self) -> bool {
        self.engine.pending() == 0 && self.finished
    }

    pub fn stages(&self) -> usize {
        self.stage + self.engine.pending()
    }

    pub fn progress(&self) -> ProgressSummary {
        ProgressSummary {
            words: self.engine.document().word_count(),
            length: self.engine.document().source_index().length,
            total_findings: self.engine.finding_count(),
            complete: self.is_finished(),
            completed: self.stage,
            total: self.stages(),
        }
    }

    pub fn next_stage(&self) -> &'static str {
        if self.is_finished() { "Analysis complete" } else { "Updating prose analysis" }
    }

    pub fn advance(&mut self) -> Result<(), String> {
        if self.is_finished() {
            return Ok(());
        }
        let pending = self.engine.pending();
        let delta = self.engine.advance(8, &CancellationToken::default());
        if delta.resource_limited {
            return Err(
                "Analysis reached the browser memory budget. Select fewer diagnostics or use the CLI.".to_owned()
            );
        }
        self.stage += pending - delta.pending;
        if self.engine.pending() == 0 {
            self.finish();
        }
        Ok(())
    }

    pub fn replace(&mut self, from: usize, to: usize, replacement: &str) -> Result<(), String> {
        if from > to || to > self.engine.document().source_index().length {
            return Err("invalid UTF-16 edit range".to_owned());
        }
        let doc = self.engine.document();
        let start = doc.source_index().checked_byte(&doc.source, from).ok_or("edit splits a UTF-16 surrogate pair")?;
        let end = doc.source_index().checked_byte(&doc.source, to).ok_or("edit splits a UTF-16 surrogate pair")?;
        self.engine.replace(self.engine.revision(), Span::new(start, end), replacement).map_err(str::to_owned)?;
        self.restart();
        Ok(())
    }

    pub fn prioritize(&mut self, from: usize, to: usize) -> Result<(), String> {
        let span = self.byte_range(from, to).map_err(str::to_owned)?;
        let mut config = self.engine.config().clone();
        config.visible = Some(span);
        self.engine.configure(config).map_err(str::to_owned)?;
        Ok(())
    }

    fn finish(&mut self) {
        let mut counts = BTreeMap::new();
        self.visit(None, |finding| *counts.entry(finding.rule).or_default() += 1);
        self.rule_counts = counts;
        self.counts = Counts::of(self.engine.document());
        self.finished = true;
    }

    pub fn summary(&self) -> Result<Summary, &'static str> {
        if !self.is_finished() {
            return Err("Analysis is still running.");
        }
        Ok(Summary {
            words: self.counts.words,
            sentences: self.counts.sentences,
            paragraphs: self.counts.paragraphs,
            total_findings: self.rule_counts.values().sum(),
            rule_counts: self.rule_counts.clone(),
            length: self.engine.document().source_index().length,
            chapters: self.chart_data.get_or_init(|| self.build_chart()).chapter_count(),
        })
    }

    fn byte_range(&self, from: usize, to: usize) -> Result<Span, &'static str> {
        if from > to || to > self.engine.document().source_index().length {
            return Err("Choose a passage within this manuscript.");
        }
        Ok(Span::new(
            self.engine.document().source_index().byte(&self.engine.document().source, from),
            self.engine.document().source_index().byte(&self.engine.document().source, to),
        ))
    }

    pub fn visible(&self, from: usize, to: usize, enabled: &str) -> Result<VisibleReview, &'static str> {
        let span = self.byte_range(from, to)?;
        if enabled.len() > 1024 {
            return Err("Choose available finding types.");
        }
        let enabled: Vec<String> = serde_json::from_str(enabled).map_err(|_| "Choose available finding types.")?;
        if enabled.iter().any(|rule| priority(rule) == 0) {
            return Err("Choose available finding types.");
        }
        let enabled: HashSet<_> = enabled.iter().map(String::as_str).collect();
        let mut selected = Vec::new();
        let mut rule_counts = BTreeMap::new();
        self.visit(Some(span), |finding| {
            *rule_counts.entry(finding.rule).or_default() += 1;
            if enabled.contains(finding.rule) {
                selected.push(finding);
            }
        });
        selected.sort_unstable_by_key(|f| (f.span, f.rule));
        let total = selected.len();
        let findings =
            views(self.engine.document(), self.engine.document().source_index(), &selected[..total.min(1000)]);
        Ok(VisibleReview { findings, total, truncated: total > 1000, rule_counts, complete: self.is_finished() })
    }

    fn visit<'a>(&'a self, visible: Option<Span>, visit: impl FnMut(FindingRef<'a>)) {
        let dismissed = self.dismissed.get_or_init(|| self.project.dismissals.within(self.engine.document()));
        review::visit(&self.engine, dismissed, visible, visit);
    }

    fn build_chart(&self) -> ChartData {
        let mut starts = Vec::new();
        self.visit(None, |finding| starts.push(finding.span.start));
        starts.sort_unstable();
        ChartData::from_finding_starts(self.engine.document(), &starts)
    }

    pub fn chart(&self, from: usize, to: usize, scope: &str, detail: &str) -> Result<Chart, &'static str> {
        if !self.is_finished() {
            return Err("Analysis is still running.");
        }
        let span = self.byte_range(from, to)?;
        self.chart_data.get_or_init(|| self.build_chart()).view(
            &self.engine.document().source,
            self.engine.document().source_index(),
            span,
            scope,
            detail,
        )
    }

    /// Each passage of about 500 words placed among human and AI-written reference stories.
    pub fn style_chart(&self) -> bluepencil::analysis::stylometry::StyleChart {
        bluepencil::analysis::stylometry::chart(std::slice::from_ref(self.engine.document()), &self.project.lexicons)
    }

    pub fn legacy_analysis(&self) -> LegacyAnalysis {
        let mut selected = Vec::new();
        self.visit(None, |finding| {
            let position =
                selected.partition_point(|f: &FindingRef<'_>| (f.span, f.rule) < (finding.span, finding.rule));
            if position < LEGACY_FINDINGS {
                if selected.len() == LEGACY_FINDINGS {
                    selected.pop();
                }
                selected.insert(position, finding);
            }
        });
        LegacyAnalysis {
            words: self.counts.words,
            sentences: self.counts.sentences,
            paragraphs: self.counts.paragraphs,
            findings: views(self.engine.document(), self.engine.document().source_index(), &selected),
            truncated: self.rule_counts.values().sum::<usize>() > LEGACY_FINDINGS,
        }
    }
}

fn project(config: Config, lists: &HashMap<String, String>) -> Result<Project, String> {
    let read = |path: &std::path::Path| {
        let found = path.to_str().and_then(|path| lists.get(path));
        found.cloned().ok_or_else(|| io::ErrorKind::NotFound.into())
    };
    Project::new(config, read).map_err(|err| err.to_string())
}

/// The word-list files a `bluepencil.toml` names, relative to it.
pub fn list_files(config: &str) -> Result<Vec<String>, String> {
    let config = Config::parse(config).map_err(|err| err.to_string())?;
    Ok(config.lexicon.files.values().flatten().map(|path| path.to_string_lossy().into_owned()).collect())
}

/// The rules this engine reports.
pub fn rule_names() -> impl Iterator<Item = &'static str> {
    bluepencil::rules::RULES.iter().map(|(name, ..)| *name)
}

fn priority(rule: &str) -> u8 {
    match rule {
        "subject-verb-agreement" => 110,
        "repeated-phrase" => 100,
        "repeated-starter" => 95,
        "echo" => 90,
        "nominal" => 80,
        "tense-drift" | "pov-drift" => 75,
        "dialogue-beat" => 70,
        "dialogue-tag" => 65,
        "adverbial-tag" => 60,
        "cliche" | "cliche-idiom" | "cliche-fiction" | "cliche-essay" | "redundancy" | "ai-prose" => 55,
        "long-sentence" => 50,
        "monotony" => 45,
        "passive" => 35,
        "filter" => 30,
        "pacing" => 25,
        "hedge" | "filler" | "intensifier" | "tic" => 20,
        "adverb" => 10,
        _ => 0,
    }
}

fn views(doc: &Document, source_index: &SourceIndex, findings: &[FindingRef<'_>]) -> Vec<FindingView> {
    findings
        .iter()
        .map(|finding| {
            let start = source_index.position(&doc.source, finding.span.start);
            let end = source_index.position(&doc.source, finding.span.end);
            let utf16 = |byte| source_index.position(&doc.source, byte).utf16;
            let paragraph = doc.paragraphs.get(doc.paragraphs.partition_point(|p| p.span.end <= finding.span.start));
            let sentence = paragraph
                .and_then(|p| p.sentences.get(p.sentences.partition_point(|s| s.span.end <= finding.span.start)));
            let context = sentence
                .filter(|sentence| sentence.span.start <= finding.span.start)
                .map_or(finding.span, |sentence| sentence.span);
            FindingView {
                rule: finding.rule,
                message: finding.message.to_owned(),
                excerpt: excerpt(doc.readable(), context, finding.span.start),
                line: start.line,
                column: start.column,
                start: start.utf16,
                end: end.utf16,
                priority: priority(finding.rule),
                passage: dismiss::passage(doc, finding.span),
                related: finding.related.map(|span| RangeView { start: utf16(span.start), end: utf16(span.end) }),
                fix: fixes::fix(doc, finding).map(|fix| FixView {
                    title: fix.title,
                    start: utf16(fix.span.start),
                    end: utf16(fix.span.end),
                    text: fix.text,
                    correction: fix.correction,
                }),
            }
        })
        .collect()
}

fn excerpt(source: &str, context: Span, at: usize) -> String {
    let mut start = context.start.max(at.saturating_sub(100));
    while !source.is_char_boundary(start) {
        start += 1;
    }
    let text: String = source[start..context.end].chars().take(240).collect();
    let end = start + text.len();
    let text = visible(&text).split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{}{text}{}", if start > context.start { "…" } else { "" }, if end < context.end { "…" } else { "" })
}

#[cfg(test)]
mod tests;
