use std::io::{self, Write};

use anyhow::{Context as _, Result, bail};
use bluepencil::analysis::counts::Counts;
use bluepencil::analysis::dialogue::{self, DialogueRatio};
use bluepencil::analysis::diversity::{self, Diversity};
use bluepencil::analysis::readability::{Availability, ReadabilityMethod};
use bluepencil::analysis::{echoes, frequency, overuse, ranked, repetition, rhythm, starters, style};
use bluepencil::dismiss::Dismissed;
use bluepencil::engine::FindingRef;
use bluepencil::stats::readability::{Readability, ReadabilityTotals};
use bluepencil::stats::{Summary, per_thousand};
use bluepencil::{Diagnostic, Document, Finding, Lexicons, review};
use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::ReportArgs;
use crate::context::{Context, parallel};
use crate::output::human::{minutes, thousands};
use crate::output::table::{Align, Table};
use crate::output::{html, json, write_stdout};

#[derive(Serialize, JsonSchema)]
pub struct ReportOutput {
    pub total: Metrics,
    pub files: Vec<Metrics>,
    pub revisions: Vec<RevisionItem>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct RevisionItem {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub rule: String,
    pub message: String,
    pub excerpt: String,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Metrics {
    pub name: String,
    pub counts: Counts,
    /// Legacy scores. Use them only when readability_availability is complete.
    pub readability: Readability,
    pub readability_method: ReadabilityMethod,
    pub readability_availability: Availability,
    pub readability_totals: Option<ReadabilityTotals>,
    pub diversity: Diversity,
    pub dialogue: DialogueRatio,
    pub sentence_lengths: Summary,
    pub echoes: usize,
    pub adverbs: usize,
    pub filter: usize,
    pub hedges: usize,
    pub cliches: usize,
    pub tics: usize,
    pub passive: usize,
    pub nominal: usize,
    pub overused: usize,
    pub repeated_starter_runs: usize,
    pub monotonous_runs: usize,
    pub long_sentences: usize,
    pub top_words: Vec<(String, usize)>,
    pub top_repeats: Vec<(String, usize)>,
    pub top_starters: Vec<(String, usize)>,
    /// Metrics unavailable for the language, sample or evidence coverage.
    /// Counts for these metrics must not be read as totals.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unassessed: Vec<&'static str>,
}

impl Metrics {
    pub fn cell(&self, metric: &str, value: String) -> String {
        if self.unassessed.contains(&metric) { "n/a".to_string() } else { value }
    }

    pub fn per_1k(&self, n: usize) -> f64 {
        per_thousand(n, self.counts.words)
    }

    pub fn readability_note(&self) -> Option<&'static str> {
        match self.readability_availability {
            Availability::Complete => None,
            Availability::UnsupportedLanguage => Some(NOT_ASSESSED),
            Availability::InsufficientSample => Some("insufficient sample"),
        }
    }
}

/// A total needs coverage of every input, even when some files can be reported individually.
pub fn unassessed(ctx: &Context, docs: &[Document]) -> Vec<&'static str> {
    [
        ("echoes", Diagnostic::Echoes),
        ("adverbs", Diagnostic::Adverbs),
        ("filter", Diagnostic::Filter),
        ("hedges", Diagnostic::Hedges),
        ("cliches", Diagnostic::Cliches),
        ("tics", Diagnostic::Tics),
        ("passive", Diagnostic::Passive),
        ("nominal", Diagnostic::Nominalizations),
        // Syllables and word frequencies are English, like the passive voice rule.
        ("readability", Diagnostic::Passive),
        ("overused", Diagnostic::Passive),
        ("repeated_starter_runs", Diagnostic::Starters),
        ("monotonous_runs", Diagnostic::Rhythm),
        ("long_sentences", Diagnostic::Rhythm),
        // Word counts, like sentence rhythm, need spaces between words.
        ("sentence_lengths", Diagnostic::Rhythm),
        ("diversity", Diagnostic::Rhythm),
        ("dialogue", Diagnostic::Rhythm),
    ]
    .into_iter()
    .filter(|(name, diagnostic)| {
        !ctx.analysis.supports(*diagnostic)
            || match *name {
                "echoes" => docs.iter().any(|doc| !echoes::ready(doc, &ctx.analysis)),
                "overused" => docs.iter().any(|doc| doc.evidence_status().names != bluepencil::Coverage::Complete),
                "dialogue" => docs.iter().any(|doc| !doc.complete_speech()),
                _ => false,
            }
    })
    .map(|(name, _)| name)
    .collect()
}

/// What the rules find in one document, outside its dismissed passages.
struct Reading<'a> {
    doc: &'a Document,
    /// Located findings with the confidence of each.
    findings: Vec<(u8, Finding)>,
    style: [usize; 7],
    openers: Vec<(String, usize)>,
    repeats: Vec<(String, usize)>,
}

impl<'a> Reading<'a> {
    fn new(ctx: &Context, doc: &'a Document) -> Self {
        let lex: &Lexicons = &ctx.lexicons;
        let cfg = &ctx.config;
        let dismissed = ctx.dismissals.within(doc);
        let echoes = echoes::configured(doc, lex, &ctx.analysis);
        let mut findings: Vec<_> = echoes
            .into_iter()
            .map(|echo| Finding {
                rule: "echo",
                message: format!("\"{}\" repeats {}", echo.word, words_later(echo.distance, ctx.echo_unit())),
                span: echo.second,
            })
            .filter(|finding| !dismissed.covers(finding.rule, finding.span))
            .map(|finding| weigh(doc, &dismissed, finding))
            .collect();
        let mut openers = Vec::new();
        if ctx.analysis.supports(Diagnostic::Starters) {
            let starters = starters::starters(doc, cfg.starters.run);
            findings
                .extend(dismissed.kept(starters.findings).into_iter().map(|finding| weigh(doc, &dismissed, finding)));
            openers = starters.sentence;
        }
        if ctx.analysis.supports(Diagnostic::Rhythm) {
            let rhythm = rhythm::rhythm(doc, cfg.rhythm.run, cfg.rhythm.tolerance, cfg.rhythm.long);
            findings.extend(dismissed.kept(rhythm.findings).into_iter().map(|finding| weigh(doc, &dismissed, finding)));
        }
        let assessed: Vec<_> = style::LOCAL_DIAGNOSTICS.into_iter().filter(|d| ctx.analysis.supports(*d)).collect();
        let local = dismissed.kept(style::find(doc, lex, &assessed));
        let style = style::counts(&local);
        findings.extend(local.into_iter().map(|finding| weigh(doc, &dismissed, finding)));
        let repeat = &cfg.repeats;
        let repeats = if ctx.analysis.supports(Diagnostic::Repetition) {
            dismissed.repeats(repetition::repeats(doc, lex, repeat.min, repeat.max, repeat.count), repeat.count)
        } else {
            Vec::new()
        };
        Self { doc, findings, style, openers, repeats: repeats.into_iter().map(|r| (r.phrase, r.count)).collect() }
    }

    fn count(&self, rule: &str) -> usize {
        self.findings.iter().filter(|(_, finding)| finding.rule == rule).count()
    }
}

fn weigh(doc: &Document, dismissed: &Dismissed, finding: Finding) -> (u8, Finding) {
    let seen = FindingRef {
        id: 0,
        owner: 0,
        rule: finding.rule,
        message: &finding.message,
        span: finding.span,
        related: None,
        replacement: None,
    };
    (review::confidence(doc, dismissed, &seen), finding)
}

pub fn measure(ctx: &Context, docs: &[Document], name: &str) -> Metrics {
    let readings: Vec<_> = docs.iter().map(|doc| Reading::new(ctx, doc)).collect();
    summarize(ctx, docs, &readings, name)
}

/// The metrics of `docs` taken together. `readings` are theirs, in the same order.
fn summarize(ctx: &Context, docs: &[Document], readings: &[Reading], name: &str) -> Metrics {
    let lex: &Lexicons = &ctx.lexicons;
    let mut unassessed = unassessed(ctx, docs);
    let readability_totals = (!unassessed.contains(&"readability")).then(|| {
        docs.iter().map(Document::readability_totals).fold(ReadabilityTotals::default(), ReadabilityTotals::merge)
    });
    let readability_availability = match readability_totals {
        None => Availability::UnsupportedLanguage,
        Some(totals) if totals.words == 0 || totals.sentences == 0 => {
            unassessed.push("readability");
            Availability::InsufficientSample
        }
        Some(_) => Availability::Complete,
    };
    let count = |rule: &str| readings.iter().map(|reading| reading.count(rule)).sum::<usize>();
    let style = |slot: usize| readings.iter().map(|reading| reading.style[slot]).sum::<usize>();
    let lengths: Vec<usize> = docs.iter().flat_map(Document::sentences).map(|s| s.words.len()).collect();
    Metrics {
        name: name.to_string(),
        counts: docs.iter().map(Counts::of).fold(Counts::default(), Counts::merge),
        readability: readability_totals.map(ReadabilityTotals::score).unwrap_or_default(),
        readability_method: ReadabilityMethod::BluePencil,
        readability_availability,
        readability_totals,
        diversity: diversity::documents(docs, 50),
        dialogue: docs
            .iter()
            .filter(|doc| doc.complete_speech())
            .map(dialogue::ratio)
            .fold(DialogueRatio::default(), DialogueRatio::merge),
        sentence_lengths: Summary::of(&lengths),
        echoes: count("echo"),
        adverbs: style(0),
        filter: style(1),
        hedges: style(2),
        cliches: style(3),
        tics: style(4),
        passive: style(5),
        nominal: style(6),
        overused: if unassessed.contains(&"overused") { 0 } else { overuse::overused(docs, lex, 3.0, 3).len() },
        repeated_starter_runs: count("repeated-starter"),
        monotonous_runs: count("monotony"),
        long_sentences: count("long-sentence"),
        top_words: frequency::top(docs, lex, false, 3, 15),
        top_repeats: most_frequent(readings.iter().flat_map(|reading| &reading.repeats), 10),
        top_starters: most_frequent(readings.iter().flat_map(|reading| &reading.openers), 8),
        unassessed,
    }
}

fn most_frequent<'a>(entries: impl Iterator<Item = &'a (String, usize)>, limit: usize) -> Vec<(String, usize)> {
    let mut entries = ranked(entries.map(|(entry, count)| (entry.as_str(), *count)));
    entries.truncate(limit);
    entries
}

pub(super) fn words_later(distance: usize, unit: &str) -> String {
    let unit = if distance == 1 { unit.trim_end_matches('s') } else { unit };
    format!("{distance} {unit} later")
}

fn revision_item(doc: &Document, finding: &Finding) -> RevisionItem {
    let pos = doc.position(finding.span.start);
    let sentence = doc.sentence_at(finding.span.start).map_or(finding.span, |s| s.span);
    RevisionItem {
        file: doc.name.clone(),
        line: pos.line,
        column: pos.column,
        rule: finding.rule.to_string(),
        message: finding.message.clone(),
        excerpt: crate::output::excerpt_around(doc, sentence, finding.span, 220),
    }
}

/// At most this many suggestions come from one rule.
const PER_RULE: usize = 3;
/// Findings within this many bytes of each other read as one crowded passage.
const PASSAGE: usize = 600;

struct Candidate<'a> {
    doc: &'a Document,
    finding: Finding,
    priority: u8,
    /// Other findings in the same passage.
    crowd: usize,
}

/// The places most worth a writer's attention: the best example of each kind first, taken from
/// the passages with the most findings and from different parts of the manuscript.
fn revisions(ctx: &Context, readings: Vec<Reading>) -> Vec<RevisionItem> {
    let mut candidates = Vec::new();
    for Reading { doc, findings, .. } in readings {
        let mut starts: Vec<usize> = findings.iter().map(|(_, f)| f.span.start).collect();
        starts.sort_unstable();
        candidates.extend(findings.into_iter().map(|(priority, finding)| {
            let at = finding.span.start;
            let from = starts.partition_point(|&start| start + PASSAGE / 2 < at);
            let to = starts.partition_point(|&start| start <= at + PASSAGE / 2);
            Candidate { doc, finding, priority, crowd: to - from - 1 }
        }));
    }
    candidates.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then_with(|| b.crowd.cmp(&a.crowd))
            .then_with(|| a.doc.name.cmp(&b.doc.name))
            .then_with(|| a.finding.span.start.cmp(&b.finding.span.start))
    });

    let mut chosen: Vec<(usize, Candidate)> = Vec::new();
    for candidate in candidates {
        let same_rule = || chosen.iter().map(|(_, c)| c).filter(|c| c.finding.rule == candidate.finding.rule);
        let apart = candidate.doc.source.len() / 20;
        let repeats = same_rule().any(|c| {
            c.finding.message == candidate.finding.message
                || c.doc.name == candidate.doc.name
                    && c.finding.span.start.abs_diff(candidate.finding.span.start) < apart
        });
        let round = same_rule().count();
        if round < PER_RULE && !repeats {
            chosen.push((round, candidate));
        }
    }
    chosen.sort_by_key(|(round, candidate)| (*round, std::cmp::Reverse(candidate.priority)));
    chosen.into_iter().take(ctx.limit.min(50)).map(|(_, c)| revision_item(c.doc, &c.finding)).collect()
}

pub fn run(ctx: &Context, args: &ReportArgs) -> Result<()> {
    if args.trend_since.is_some() && args.html.is_none() {
        bail!("--trend-since needs --html to write the chart to");
    }

    let docs = ctx.chaptered_documents(&args.input)?;
    crate::exit::finish(write_report(ctx, args, &docs))
}

fn write_report(ctx: &Context, args: &ReportArgs, docs: &[Document]) -> Result<()> {
    let readings = parallel(docs.iter().collect(), |doc| Reading::new(ctx, doc));
    let (total, files) = std::thread::scope(|scope| {
        let total = scope.spawn(|| summarize(ctx, docs, &readings, "all files"));
        let files = if docs.len() > 1 {
            parallel(docs.iter().zip(&readings).collect(), |(doc, reading)| {
                summarize(ctx, std::slice::from_ref(doc), std::slice::from_ref(reading), &doc.name)
            })
        } else {
            Vec::new()
        };
        (total.join().expect("summarizing does not panic"), files)
    });
    let revisions = revisions(ctx, readings);

    if let Some(path) = &args.html {
        let trend = match &args.trend_since {
            Some(since) => super::trend::collect(ctx, docs, since, args.trend_points)?,
            None => Vec::new(),
        };
        std::fs::write(path, html::report(&total, &files, &revisions, &trend))
            .with_context(|| format!("writing {}", path.display()))?;
    }
    if ctx.json {
        return json::print(&ReportOutput { total, files, revisions });
    }
    write_stdout(|out| {
        if let Some(path) = &args.html {
            writeln!(out, "Wrote {}\n", path.display())?;
        }
        print_human(out, &total, &files)?;
        if !revisions.is_empty() {
            writeln!(out, "\nREVIEW NEXT")?;
            for item in revisions.iter().take(5) {
                writeln!(out, "{}:{}:{}  {}  {}", item.file, item.line, item.column, item.rule, item.message)?;
                writeln!(out, "    {}", item.excerpt)?;
            }
        }
        Ok(())
    })
}

const NOT_ASSESSED: &str = "not assessed in this language";

fn print_human(out: &mut dyn Write, m: &Metrics, files: &[Metrics]) -> io::Result<()> {
    let assessed = |metric: &str| !m.unassessed.contains(&metric);
    let c = &m.counts;
    let r = &m.readability;
    let s = &m.sentence_lengths;
    writeln!(out, "OVERVIEW")?;
    writeln!(
        out,
        "  {} words, {} sentences, {} paragraphs",
        thousands(c.words),
        thousands(c.sentences),
        thousands(c.paragraphs)
    )?;
    writeln!(out, "  reading time {}, read aloud {}", minutes(c.reading_minutes), minutes(c.speaking_minutes))?;
    writeln!(out, "\nSTYLE")?;
    if assessed("sentence_lengths") {
        writeln!(
            out,
            "  sentence length   mean {:.1}, median {:.1}, sd {:.1}, longest {}",
            s.mean, s.median, s.stdev, s.max
        )?;
    } else {
        writeln!(out, "  sentence length   {NOT_ASSESSED}")?;
    }
    if let Some(note) = m.readability_note() {
        writeln!(out, "  readability       {note}")?;
    } else {
        writeln!(
            out,
            "  readability       ease {:.1}, grade {:.1}, fog {:.1}",
            r.flesch_reading_ease, r.flesch_kincaid_grade, r.gunning_fog
        )?;
    }
    if assessed("diversity") {
        writeln!(
            out,
            "  diversity         MATTR {:.3} ({} unique words)",
            m.diversity.mattr,
            thousands(m.diversity.unique)
        )?;
    } else {
        writeln!(out, "  diversity         {NOT_ASSESSED}")?;
    }
    if assessed("dialogue") {
        writeln!(out, "  dialogue          {:.0}% of words", m.dialogue.ratio * 100.0)?;
    } else if assessed("sentence_lengths") {
        writeln!(out, "  dialogue          speech coverage unavailable or incomplete")?;
    } else {
        writeln!(out, "  dialogue          {NOT_ASSESSED}")?;
    }

    writeln!(out, "\nFLAGS (per 1,000 words)")?;
    let mut t = Table::new(&[("", Align::Left), ("count", Align::Right), ("per 1k", Align::Right)]);
    for (label, metric, n) in [
        ("echoes", "echoes", m.echoes),
        ("adverbs", "adverbs", m.adverbs),
        ("filter words", "filter", m.filter),
        ("hedges", "hedges", m.hedges),
        ("cliches", "cliches", m.cliches),
        ("tics", "tics", m.tics),
        ("passive", "passive", m.passive),
        ("nominal", "nominal", m.nominal),
        ("overused", "overused", m.overused),
        ("repeated openers", "repeated_starter_runs", m.repeated_starter_runs),
        ("monotonous runs", "monotonous_runs", m.monotonous_runs),
        ("long sentences", "long_sentences", m.long_sentences),
    ] {
        if assessed(metric) {
            t.row(vec![format!("  {label}"), n.to_string(), format!("{:.1}", m.per_1k(n))]);
        } else {
            t.row(vec![format!("  {label}"), "n/a".to_string(), "n/a".to_string()]);
        }
    }
    writeln!(out, "{t}")?;

    for (title, rows) in
        [("TOP WORDS", &m.top_words), ("TOP OPENERS", &m.top_starters), ("REPEATED PHRASES", &m.top_repeats)]
    {
        if !rows.is_empty() {
            writeln!(out, "\n{title}")?;
            let joined: Vec<String> = rows.iter().map(|(w, n)| format!("{w} ({n})")).collect();
            writeln!(out, "  {}", joined.join(", "))?;
        }
    }

    if !files.is_empty() {
        writeln!(out, "\nBY FILE")?;
        let mut t = Table::new(&[
            ("file", Align::Left),
            ("words", Align::Right),
            ("grade", Align::Right),
            ("mattr", Align::Right),
            ("dialogue", Align::Right),
            ("echoes/1k", Align::Right),
            ("adverbs/1k", Align::Right),
        ]);
        for f in files {
            t.row(vec![
                f.name.clone(),
                thousands(f.counts.words),
                f.cell("readability", format!("{:.1}", f.readability.flesch_kincaid_grade)),
                f.cell("diversity", format!("{:.3}", f.diversity.mattr)),
                f.cell("dialogue", format!("{:.0}%", f.dialogue.ratio * 100.0)),
                f.cell("echoes", format!("{:.1}", f.per_1k(f.echoes))),
                f.cell("adverbs", format!("{:.1}", f.per_1k(f.adverbs))),
            ]);
        }
        writeln!(out, "{t}")?;
    }
    Ok(())
}
