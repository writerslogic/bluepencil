mod chart;

use chart::{Chart, ChartData};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::sync::OnceLock;

use bluepencil::analysis::counts::Counts;
use bluepencil::config::{Config, Project};
use bluepencil::dismiss::{self, Dismissed};
use bluepencil::engine::{FindingRef, RuleStatus};
use bluepencil::fixes;
use bluepencil::location::SourceIndex;
use bluepencil::text::normalize::visible;
use bluepencil::{
    AnalysisConfig, AnalysisEngine, CancellationToken, Document, EvidenceStatus, Format, GraphStamp, Span, review,
};
use serde::Serialize;

pub const BROWSER_INPUT_BYTES: usize = 16 * 1024 * 1024;
const LEGACY_FINDINGS: usize = 150;
const VISIBLE_FINDINGS: usize = 1000;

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
struct ReviewStatus {
    graph_stamp: GraphStamp,
    evidence: EvidenceStatus,
    status: Vec<RuleStatus>,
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
    #[serde(flatten)]
    review: ReviewStatus,
}

#[derive(Serialize)]
pub struct LegacyAnalysis {
    words: usize,
    sentences: usize,
    paragraphs: usize,
    findings: Vec<FindingView>,
    truncated: bool,
    #[serde(flatten)]
    review: ReviewStatus,
}

#[derive(Serialize)]
pub struct VisibleReview {
    findings: Vec<FindingView>,
    total: usize,
    truncated: bool,
    rule_counts: BTreeMap<&'static str, usize>,
    complete: bool,
    #[serde(flatten)]
    review: ReviewStatus,
}

#[derive(Serialize)]
pub struct ProgressSummary {
    words: usize,
    length: usize,
    total_findings: usize,
    complete: bool,
    completed: usize,
    total: usize,
    #[serde(flatten)]
    review: ReviewStatus,
}

pub struct BrowserManuscript {
    engine: AnalysisEngine,
    rule_counts: BTreeMap<&'static str, usize>,
    counts: Counts,
    stage: usize,
    chart_data: OnceLock<ChartData>,
    finished: Option<GraphStamp>,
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
            finished: None,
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
        self.finished = None;
        self.stage = 0;
    }

    pub fn is_finished(&self) -> bool {
        self.engine.pending() == 0 && self.finished == Some(self.engine.graph_stamp())
    }

    fn review_status(&self) -> ReviewStatus {
        ReviewStatus {
            graph_stamp: self.engine.graph_stamp(),
            evidence: self.engine.evidence_status(),
            status: self.engine.status(),
        }
    }

    pub fn stages(&self) -> usize {
        self.stage + self.engine.pending()
    }

    pub fn progress(&self) -> ProgressSummary {
        let complete = self.is_finished();
        ProgressSummary {
            words: self.engine.document().word_count(),
            length: self.engine.document().source_index().length,
            total_findings: if complete { self.review_total() } else { self.engine.finding_count() },
            complete,
            completed: self.stage,
            total: self.stages(),
            review: self.review_status(),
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
        // Finishing a Graph read can enqueue more work than this batch completed.
        self.stage += pending.saturating_sub(delta.pending);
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
        self.chart_data.take();
        let mut counts = BTreeMap::new();
        self.visit(None, |finding| *counts.entry(finding.rule).or_default() += 1);
        self.rule_counts = counts;
        self.counts = Counts::of(self.engine.document());
        self.finished = Some(self.engine.graph_stamp());
    }

    fn review_total(&self) -> usize {
        self.rule_counts.values().sum()
    }

    pub fn summary(&self) -> Result<Summary, &'static str> {
        if !self.is_finished() {
            return Err("Analysis is still running.");
        }
        Ok(Summary {
            words: self.counts.words,
            sentences: self.counts.sentences,
            paragraphs: self.counts.paragraphs,
            total_findings: self.review_total(),
            rule_counts: self.rule_counts.clone(),
            length: self.engine.document().source_index().length,
            chapters: self.chart_data.get_or_init(|| self.build_chart()).chapter_count(),
            review: self.review_status(),
        })
    }

    fn byte_range(&self, from: usize, to: usize) -> Result<Span, &'static str> {
        if from > to || to > self.engine.document().source_index().length {
            return Err("Choose a passage within this manuscript.");
        }
        let doc = self.engine.document();
        let byte =
            |at| doc.source_index().checked_byte(&doc.source, at).ok_or("passage splits a UTF-16 surrogate pair");
        Ok(Span::new(byte(from)?, byte(to)?))
    }

    pub fn visible(&self, from: usize, to: usize, enabled: &str) -> Result<VisibleReview, &'static str> {
        let span = self.byte_range(from, to)?;
        if enabled.len() > 1024 {
            return Err("Choose available finding types.");
        }
        let enabled: Vec<String> = serde_json::from_str(enabled).map_err(|_| "Choose available finding types.")?;
        if enabled.iter().any(|rule| !rule_names().any(|name| name == rule)) {
            return Err("Choose available finding types.");
        }
        let enabled: HashSet<_> = enabled.iter().map(String::as_str).collect();
        let mut rule_counts = BTreeMap::new();
        let selected = self.first_findings(Some(span), VISIBLE_FINDINGS, |rule| {
            *rule_counts.entry(rule).or_default() += 1;
            enabled.contains(rule)
        });
        let total = enabled.iter().filter_map(|&rule| rule_counts.get(rule)).sum();
        Ok(VisibleReview {
            findings: self.views(&selected),
            total,
            truncated: total > selected.len(),
            rule_counts,
            complete: self.is_finished(),
            review: self.review_status(),
        })
    }

    fn dismissed(&self) -> &Dismissed {
        self.dismissed.get_or_init(|| self.project.dismissals.within(self.engine.document()))
    }

    fn visit<'a>(&'a self, visible: Option<Span>, visit: impl FnMut(FindingRef<'a>)) {
        review::visit(&self.engine, self.dismissed(), self.project.config.review.confidence, visible, visit);
    }

    fn first_findings<'a>(
        &'a self,
        visible: Option<Span>,
        limit: usize,
        mut include: impl FnMut(&'static str) -> bool,
    ) -> Vec<FindingRef<'a>> {
        let order = |f: &FindingRef<'a>| (f.span, f.rule, f.message);
        let mut selected = Vec::new();
        self.visit(visible, |finding| {
            if include(finding.rule) {
                selected.push(finding);
                // Later diagnostics can precede earlier ones. Keep the first page of each two-page batch.
                if selected.len() == 2 * limit {
                    selected.select_nth_unstable_by_key(limit, order);
                    selected.truncate(limit);
                }
            }
        });
        selected.sort_unstable_by_key(order);
        selected.truncate(limit);
        selected
    }

    fn views(&self, findings: &[FindingRef<'_>]) -> Vec<FindingView> {
        let doc = self.engine.document();
        views(doc, doc.source_index(), self.dismissed(), findings)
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
        let selected = self.first_findings(None, LEGACY_FINDINGS, |_| true);
        LegacyAnalysis {
            words: self.counts.words,
            sentences: self.counts.sentences,
            paragraphs: self.counts.paragraphs,
            findings: self.views(&selected),
            truncated: self.review_total() > LEGACY_FINDINGS,
            review: self.review_status(),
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

fn views(
    doc: &Document,
    source_index: &SourceIndex,
    dismissed: &Dismissed,
    findings: &[FindingRef<'_>],
) -> Vec<FindingView> {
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
                priority: review::confidence(doc, dismissed, finding),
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

#[cfg(test)]
mod review_tests {
    use super::*;
    use bluepencil::{Coverage, Diagnostic, engine::Assessment};

    #[test]
    fn bounded_reviews_keep_reading_order_and_total_counts() {
        let line = "She moved very slowly.\n\n";
        let source = line.repeat(VISIBLE_FINDINGS + 1);
        let mut book = BrowserManuscript::new(&source, Format::Plain, BROWSER_INPUT_BYTES).unwrap();
        book.project.config.review.confidence = 0;
        let config = AnalysisConfig {
            diagnostics: vec![Diagnostic::Hedges, Diagnostic::Adverbs, Diagnostic::Starters],
            ..book.engine.config().clone()
        };
        book.engine.configure(config).unwrap();
        while !book.is_finished() {
            book.advance().unwrap();
        }
        for count in [VISIBLE_FINDINGS - 1, VISIBLE_FINDINGS, VISIBLE_FINDINGS + 1] {
            let page = book.visible(0, count * line.len(), r#"["intensifier"]"#).unwrap();
            assert_eq!(page.total, count);
            assert_eq!(page.truncated, count > VISIBLE_FINDINGS);
            assert_eq!(page.rule_counts["adverb"], count);
            assert_eq!(page.findings.len(), count.min(VISIBLE_FINDINGS));
        }
        let all = review::findings(&book.engine, book.dismissed(), 0, None);
        assert!(all.len() > 2 * VISIBLE_FINDINGS);
        let rules = serde_json::to_string(&rule_names().collect::<Vec<_>>()).unwrap();
        let page = book.visible(0, source.len(), &rules).unwrap();
        assert_eq!(page.total, all.len());
        let legacy = book.legacy_analysis();
        for (limit, findings) in [(VISIBLE_FINDINGS, page.findings), (LEGACY_FINDINGS, legacy.findings)] {
            assert_eq!(findings.len(), limit);
            for (view, expected) in findings.iter().zip(&all) {
                assert_eq!(
                    (view.start, view.rule, view.message.as_str()),
                    (expected.span.start, expected.rule, expected.message)
                );
            }
        }
    }

    #[test]
    fn completed_progress_counts_only_reviewed_findings() {
        let mut book = BrowserManuscript::new("She moved very slowly.", Format::Plain, BROWSER_INPUT_BYTES).unwrap();
        let config = "[[dismiss]]\npassage = \"She moved very slowly.\"";
        book.configure(config, &HashMap::new()).unwrap();
        while !book.is_finished() {
            assert_eq!(book.progress().total_findings, book.engine.finding_count());
            book.advance().unwrap();
        }
        assert!(book.engine.finding_count() > 0);
        assert_eq!(book.progress().total_findings, 0);
        assert_eq!(book.summary().unwrap().total_findings, 0);
    }

    #[test]
    fn evidence_removal_at_the_same_revision_retires_charts_and_review_results() {
        let mut book = BrowserManuscript::new("“Wait,” she whispered.", Format::Plain, BROWSER_INPUT_BYTES).unwrap();
        while !book.is_finished() {
            book.advance().unwrap();
        }
        let stamp = book.summary().unwrap().review.graph_stamp;
        assert!(book.chart_data.get().is_some());
        let cleared = book.engine.clear_graph(stamp).unwrap();
        assert_eq!(cleared.graph_stamp.revision, stamp.revision);
        assert_ne!(cleared.graph_stamp.generation, stamp.generation);
        assert!(book.summary().is_err());
        assert!(book.chart(0, 0, "whole", "auto").is_err());
        assert!(!book.progress().complete);
        while !book.is_finished() {
            book.advance().unwrap();
        }
        assert!(book.chart_data.get().is_none());
        let visible = book.visible(0, 0, "[]").unwrap();
        assert!(visible.complete);
        assert_eq!(visible.review.graph_stamp, cleared.graph_stamp);
        assert_eq!(visible.review.evidence.speech, Coverage::Pending);
        assert!(
            visible.review.status.iter().any(|rule| {
                rule.diagnostic == Diagnostic::DialogueTags && rule.assessment == Assessment::Unassessed
            })
        );
        let summary = serde_json::to_value(book.summary().unwrap()).unwrap();
        assert_eq!(summary["graph_stamp"]["generation"], cleared.graph_stamp.generation);
        assert_eq!(summary["evidence"]["speech"], "pending");
        assert!(summary["status"].is_array());
    }

    #[test]
    fn browser_passage_queries_reject_split_surrogates() {
        let mut book = BrowserManuscript::new("🌊 Café.", Format::Plain, BROWSER_INPUT_BYTES).unwrap();
        assert!(book.visible(0, 1, "[]").is_err());
        assert!(book.prioritize(1, 2).is_err());
        assert!(book.replace(1, 2, "a").is_err());
        assert_eq!(book.byte_range(0, 2).unwrap(), Span::new(0, 4));
    }
}
